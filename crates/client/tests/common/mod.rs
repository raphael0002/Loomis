//! Shared by the engine, sim and wss tests: an in-process server, sessions, a fault-injecting
//! TCP proxy, temp caches and a wait helper.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    dead_code,
    reason = "shared test helpers; each binary uses a subset"
)]

use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use client::{Cache, Config, Engine, Model};
use domain::{UserId, WorkspaceId};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::AbortHandle,
};
use uuid::Uuid;

pub(crate) const WAIT: Duration = Duration::from_secs(10);

/// Starts the server on a random port; returns its address.
pub(crate) async fn start(pool: PgPool) -> SocketAddr {
    start_with(pool, None).await
}

pub(crate) async fn start_with(pool: PgPool, livekit: Option<server::LiveKit>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(server::serve(
        listener,
        pool,
        None,
        None,
        livekit,
        std::future::pending(),
    ));
    addr
}

/// A live session for `user`; returns (access token, refresh token).
pub(crate) async fn session(pool: &PgPool, user: UserId) -> (String, String) {
    let token = format!("token-{}", Uuid::now_v7());
    let refresh = format!("{token}-refresh");
    let hash = |t: &str| Sha256::digest(t.as_bytes()).to_vec();
    sqlx::query(
        "INSERT INTO sessions (id, user_id, access_hash, refresh_hash, access_expires_at, refresh_expires_at) \
         VALUES ($1, $2, $3, $4, now() + interval '1 hour', now() + interval '1 day')",
    )
    .bind(Uuid::now_v7())
    .bind(user.as_uuid())
    .bind(hash(&token))
    .bind(hash(&refresh))
    .execute(pool)
    .await
    .unwrap();
    (token, refresh)
}

pub(crate) async fn scoped_exec(pool: &PgPool, workspace: WorkspaceId, sql: &str, binds: &[Uuid]) {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()));
    for bind in binds {
        query = query.bind(*bind);
    }
    query.execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
}

pub(crate) async fn member(
    pool: &PgPool,
    workspace: WorkspaceId,
    name: &str,
    role: &str,
) -> UserId {
    let user = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, email, name) VALUES ($1, $2 || '@example.com', $2)")
        .bind(user)
        .bind(format!("{name}-{user}"))
        .execute(pool)
        .await
        .unwrap();
    let sql =
        format!("INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, '{role}')");
    scoped_exec(pool, workspace, &sql, &[workspace.as_uuid(), user]).await;
    UserId::from_uuid(user)
}

/// A cache file in the temp dir, removed (with its WAL files) on drop.
pub(crate) struct TempCache(pub(crate) PathBuf);

impl TempCache {
    pub(crate) fn new() -> Self {
        Self(std::env::temp_dir().join(format!("loomis-engine-{}.sqlite", Uuid::now_v7())))
    }

    pub(crate) fn wipe(&self) {
        for suffix in ["", "-wal", "-shm"] {
            std::fs::remove_file(format!("{}{suffix}", self.0.display())).ok();
        }
        std::fs::remove_dir_all(self.0.with_extension("seen")).ok();
    }
}

impl Drop for TempCache {
    fn drop(&mut self) {
        self.wipe();
    }
}

pub(crate) fn engine(
    server: SocketAddr,
    workspace: WorkspaceId,
    user: UserId,
    token: &str,
    cache: &TempCache,
) -> Engine {
    let config = Config {
        server: format!("http://{server}"),
        workspace,
        user,
        token: token.to_owned(),
    };
    Engine::start(config, Cache::open(&cache.0).unwrap()).unwrap()
}

/// Waits until `done` holds for the engine's model.
pub(crate) async fn wait_for(engine: &Engine, what: &str, done: impl Fn(&Model) -> bool) {
    let mut status = engine.watch();
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if done(&engine.model()) {
            return;
        }
        if tokio::time::timeout_at(deadline, status.changed())
            .await
            .is_err()
        {
            panic!("timed out waiting for {what}");
        }
    }
}

/// A TCP proxy in front of the server that can cut connections or swallow client bytes.
pub(crate) struct Proxy {
    pub(crate) addr: SocketAddr,
    links: Arc<Mutex<Vec<AbortHandle>>>,
    swallow: Arc<AtomicBool>,
    refuse: Arc<AtomicBool>,
    /// Bytes from clients that still get through before the connection breaks.
    budget: Arc<AtomicUsize>,
    accept: AbortHandle,
}

impl Proxy {
    pub(crate) async fn start(upstream: SocketAddr) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let links: Arc<Mutex<Vec<AbortHandle>>> = Arc::default();
        let swallow: Arc<AtomicBool> = Arc::default();
        let refuse: Arc<AtomicBool> = Arc::default();
        let budget = Arc::new(AtomicUsize::new(usize::MAX));
        let (accepted, swallowing, refusing) = (links.clone(), swallow.clone(), refuse.clone());
        let left = Arc::clone(&budget);
        let accept = tokio::spawn(async move {
            while let Ok((inbound, _)) = listener.accept().await {
                if refusing.load(Ordering::SeqCst) {
                    continue;
                }
                let Ok(outbound) = TcpStream::connect(upstream).await else {
                    continue;
                };
                inbound.set_nodelay(true).ok();
                outbound.set_nodelay(true).ok();
                let (client_read, client_write) = inbound.into_split();
                let (server_read, server_write) = outbound.into_split();
                let up = tokio::spawn(pump(
                    client_read,
                    server_write,
                    Some((Arc::clone(&swallowing), Arc::clone(&left))),
                ));
                let down = tokio::spawn(pump(server_read, client_write, None));
                let mut links = accepted.lock().unwrap();
                links.push(up.abort_handle());
                links.push(down.abort_handle());
            }
        })
        .abort_handle();
        Self {
            addr,
            links,
            swallow,
            refuse,
            budget,
            accept,
        }
    }

    /// Drops every open connection; new ones are accepted again.
    pub(crate) fn cut(&self) {
        for link in self.links.lock().unwrap().drain(..) {
            link.abort();
        }
    }

    /// Breaks the connection once clients have sent this many more bytes, even inside a message.
    pub(crate) fn cut_after(&self, bytes: usize) {
        self.budget.store(bytes, Ordering::SeqCst);
    }

    /// While set, bytes from clients are read and dropped.
    pub(crate) fn swallow(&self, on: bool) {
        self.swallow.store(on, Ordering::SeqCst);
    }

    /// While set, new connections are closed at once (server unreachable).
    pub(crate) fn refuse(&self, on: bool) {
        self.refuse.store(on, Ordering::SeqCst);
    }
}

async fn pump(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    client: Option<(Arc<AtomicBool>, Arc<AtomicUsize>)>,
) {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let Ok(read) = from.read(&mut buffer).await else {
            return;
        };
        if read == 0 {
            return;
        }
        let mut through = read;
        if let Some((swallow, budget)) = &client {
            if swallow.load(Ordering::SeqCst) {
                continue;
            }
            let left = budget.load(Ordering::SeqCst);
            if left != usize::MAX {
                through = read.min(left);
                budget.store(left - through, Ordering::SeqCst);
            }
        }
        if to.write_all(&buffer[..through]).await.is_err() || through < read {
            return;
        }
    }
}

/// Closes the listener and every link, so a long simulator run does not run out of sockets.
impl Drop for Proxy {
    fn drop(&mut self) {
        self.accept.abort();
        self.cut();
    }
}
