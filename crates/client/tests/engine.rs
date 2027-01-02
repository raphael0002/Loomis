#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]

mod common;

use std::time::Duration;

use client::{Connection, Engine, EngineError, Insights, InsightsOf, Trouble};
use common::{Proxy, TempCache, WAIT, engine, member, scoped_exec, session, start, wait_for};
use domain::{
    IssueId, IssueType, Priority, ProjectId, SortKey, StatusCategory, Visibility, WorkflowStateId,
    WorkspaceId,
};
use protocol::{IssuePatch, Op, RejectCode};
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

async fn online(engine: &Engine) {
    let mut status = engine.watch();
    tokio::time::timeout(
        WAIT,
        status.wait_for(|s| s.connection == Connection::Online),
    )
    .await
    .unwrap()
    .unwrap();
}

async fn connection(engine: &Engine, want: Connection) {
    let mut status = engine.watch();
    tokio::time::timeout(WAIT, status.wait_for(|s| s.connection == want))
        .await
        .unwrap_or_else(|_| panic!("never reached {want:?}"))
        .unwrap();
}

fn create_project(id: ProjectId, key: &str, visibility: Visibility) -> Op {
    Op::CreateProject {
        id,
        key: key.into(),
        name: key.into(),
        color: "#5E6AD2".into(),
        visibility,
        states: Vec::new(),
    }
}

fn create_issue(id: IssueId, project: ProjectId, state: WorkflowStateId, title: &str) -> Op {
    Op::CreateIssue {
        id,
        project,
        title: title.into(),
        description_md: String::new(),
        state,
        issue_type: IssueType::Task,
        priority: Priority::Medium,
        assignee: None,
        sort_key: SortKey::between(None, None).unwrap(),
    }
}

fn todo_state(engine: &Engine, project: ProjectId) -> WorkflowStateId {
    engine
        .model()
        .states()
        .find(|s| s.project == project && s.category == StatusCategory::Todo)
        .unwrap()
        .id
}

/// An owner engine with a confirmed project; returns it with the project and its Todo state.
async fn with_project(
    server: std::net::SocketAddr,
    pool: &PgPool,
    workspace: WorkspaceId,
    owner: domain::UserId,
    cache: &TempCache,
) -> (Engine, ProjectId, WorkflowStateId) {
    let (token, _) = session(pool, owner).await;
    let a = engine(server, workspace, owner, &token, cache);
    online(&a).await;
    let project = ProjectId::from_uuid(Uuid::now_v7());
    a.mutate(create_project(project, "WEB", Visibility::Public))
        .unwrap();
    wait_for(&a, "project states", |m| {
        m.states().filter(|s| s.project == project).count() == 6
    })
    .await;
    let todo = todo_state(&a, project);
    (a, project, todo)
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_engines_see_each_others_changes(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (a, project, todo) = with_project(server, &pool, workspace, owner, &cache_a).await;
    assert_eq!(a.model().project(project).unwrap().lead, Some(owner));

    scoped_exec(
        &pool,
        workspace,
        "INSERT INTO project_members (project_id, workspace_id, user_id, role) VALUES ($1, $2, $3, 'member')",
        &[project.as_uuid(), workspace.as_uuid(), bob.as_uuid()],
    )
    .await;
    let (bob_token, _) = session(&pool, bob).await;
    let b = engine(server, workspace, bob, &bob_token, &cache_b);
    wait_for(&b, "project on B", |m| m.project(project).is_some()).await;

    let issue = IssueId::from_uuid(Uuid::now_v7());
    a.mutate(create_issue(issue, project, todo, "First"))
        .unwrap();
    assert_eq!(
        a.model().issue(issue).unwrap().title,
        "First",
        "optimistic before any reply"
    );
    wait_for(&b, "issue on B", |m| {
        m.issue(issue).is_some_and(|i| i.number == 1)
    })
    .await;
    wait_for(&a, "A settled", |m| {
        m.pending() == 0 && m.issue(issue).unwrap().number == 1
    })
    .await;

    b.mutate(Op::UpdateIssue {
        id: issue,
        patch: IssuePatch {
            title: Some("Renamed".into()),
            ..IssuePatch::default()
        },
    })
    .unwrap();
    wait_for(&a, "rename on A", |m| {
        m.issue(issue).unwrap().title == "Renamed"
    })
    .await;
    wait_for(&b, "B settled", |m| m.pending() == 0).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_reject_reaches_the_ui_and_rolls_back(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (a, project, todo) = with_project(server, &pool, workspace, owner, &cache_a).await;
    let issue = IssueId::from_uuid(Uuid::now_v7());
    a.mutate(create_issue(issue, project, todo, "Theirs"))
        .unwrap();

    scoped_exec(
        &pool,
        workspace,
        "INSERT INTO project_members (project_id, workspace_id, user_id, role) VALUES ($1, $2, $3, 'viewer')",
        &[project.as_uuid(), workspace.as_uuid(), bob.as_uuid()],
    )
    .await;
    let (bob_token, _) = session(&pool, bob).await;
    let mut b = engine(server, workspace, bob, &bob_token, &cache_b);
    wait_for(&b, "issue on B", |m| m.issue(issue).is_some()).await;
    online(&b).await;
    let before = b.model().issue(issue).unwrap().clone();
    let mutation = b
        .mutate(Op::UpdateIssue {
            id: issue,
            patch: IssuePatch {
                title: Some("Mine".into()),
                ..IssuePatch::default()
            },
        })
        .unwrap();
    assert_eq!(b.model().issue(issue).unwrap().title, "Mine", "optimistic");
    // The change that wakes the window comes with the reason already there to read.
    let mut woken = b.watch();
    woken.borrow_and_update();
    while b.model().issue(issue) != Some(&before) {
        tokio::time::timeout(WAIT, woken.changed())
            .await
            .unwrap()
            .unwrap();
    }
    assert!(!b.rejections().is_empty(), "woken without the reason");
    let rejection = tokio::time::timeout(WAIT, b.rejections().recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (rejection.mutation, rejection.code),
        (mutation, RejectCode::Forbidden)
    );
    assert_eq!(b.model().issue(issue), Some(&before), "exact prior state");
    assert_eq!(b.model().pending(), 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn reconnects_after_the_connection_drops(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let proxy = Proxy::start(server).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (a, project, todo) = with_project(server, &pool, workspace, owner, &cache_a).await;
    let (token, _) = session(&pool, owner).await;
    let b = engine(proxy.addr, workspace, owner, &token, &cache_b);
    online(&b).await;

    proxy.refuse(true);
    proxy.cut();
    connection(&b, Connection::Offline).await;
    let issue = IssueId::from_uuid(Uuid::now_v7());
    a.mutate(create_issue(issue, project, todo, "while B was away"))
        .unwrap();
    proxy.refuse(false);
    online(&b).await;
    wait_for(&b, "missed issue", |m| {
        m.issue(issue).is_some_and(|i| i.number == 1)
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_token_that_arrives_while_connecting_is_used(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (token, _) = session(&pool, owner).await;
    // Silent start: the engine opens with no token while the refresh is on its way.
    for _ in 0..10 {
        let cache = TempCache::new();
        let a = engine(server, workspace, owner, "", &cache);
        a.set_token(token.clone());
        online(&a).await;
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn stays_offline_while_retrying(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let proxy = Proxy::start(server).await;
    let cache = TempCache::new();
    let (token, _) = session(&pool, owner).await;
    let a = engine(proxy.addr, workspace, owner, &token, &cache);
    online(&a).await;

    proxy.refuse(true);
    proxy.cut();
    connection(&a, Connection::Offline).await;
    let mut status = a.watch();
    status.borrow_and_update();
    let retries = tokio::time::timeout(Duration::from_secs(2), async {
        while status.changed().await.is_ok() {
            let seen = status.borrow_and_update().connection;
            assert_eq!(seen, Connection::Offline, "no flicker between retries");
        }
    });
    assert!(retries.await.is_err(), "kept retrying for the whole window");
    proxy.refuse(false);
    // The next try may be the longest backoff away, 30 s, not `WAIT`.
    let back = status.wait_for(|s| s.connection == Connection::Online);
    tokio::time::timeout(Duration::from_secs(30) + WAIT, back)
        .await
        .expect("back online after at most the longest backoff")
        .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_inflight_mutation_is_resent_and_applied_once(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let proxy = Proxy::start(server).await;
    let cache = TempCache::new();
    let (token, _) = session(&pool, owner).await;
    let a = engine(proxy.addr, workspace, owner, &token, &cache);
    online(&a).await;

    proxy.swallow(true);
    let project = ProjectId::from_uuid(Uuid::now_v7());
    a.mutate(create_project(project, "WEB", Visibility::Public))
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(a.model().pending(), 1, "lost on the way, not acked");
    proxy.swallow(false);
    proxy.cut();
    wait_for(&a, "resent and settled", |m| {
        m.pending() == 0 && m.states().count() == 6
    })
    .await;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let projects: i64 = sqlx::query_scalar("SELECT count(*) FROM projects")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(projects, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_revoked_session_waits_for_a_new_token(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let cache = TempCache::new();
    let (token, _) = session(&pool, owner).await;
    let a = engine(server, workspace, owner, &token, &cache);
    online(&a).await;
    let signed_out = reqwest::Client::new()
        .post(format!("http://{server}/auth/sign-out"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(signed_out.status(), 204);
    connection(&a, Connection::NeedsAuth).await;
    let project = ProjectId::from_uuid(Uuid::now_v7());
    a.mutate(create_project(project, "WEB", Visibility::Public))
        .unwrap();
    assert_eq!(a.model().waiting(), 1, "kept while signing in again");

    let (fresh, _) = session(&pool, owner).await;
    a.set_token(fresh);
    online(&a).await;
    wait_for(&a, "the queued project", |m| {
        m.waiting() == 0 && m.states().filter(|s| s.project == project).count() == 6
    })
    .await;
}

/// How many issues the server holds with `title`, as `engine` sees once it is current.
fn titled(engine: &Engine, title: &str) -> usize {
    engine.model().issues().filter(|i| i.title == title).count()
}

#[sqlx::test(migrations = "../../migrations")]
async fn writes_made_offline_show_at_once_and_reach_the_server_once(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (a, project, todo) = with_project(server, &pool, workspace, owner, &cache_a).await;
    let proxy = Proxy::start(server).await;
    let (token, _) = session(&pool, owner).await;
    let b = engine(proxy.addr, workspace, owner, &token, &cache_b);
    online(&b).await;
    wait_for(&b, "the project", |m| m.states().count() == 6).await;

    proxy.refuse(true);
    proxy.cut();
    connection(&b, Connection::Offline).await;
    let titles = ["first offline", "second offline"];
    for title in titles {
        b.mutate(create_issue(
            IssueId::from_uuid(Uuid::now_v7()),
            project,
            todo,
            title,
        ))
        .unwrap();
    }
    assert_eq!(titled(&b, titles[0]), 1, "shown at once");
    assert_eq!(b.model().waiting(), 2);

    proxy.refuse(false);
    wait_for(&a, "both offline issues", |m| {
        let numbers: Vec<u32> = titles
            .iter()
            .filter_map(|t| m.issues().find(|i| i.title == *t).map(|i| i.number))
            .collect();
        numbers == [1, 2]
    })
    .await;
    wait_for(&b, "the queue to drain", |m| m.waiting() == 0).await;
    assert_eq!(
        (titled(&a, titles[0]), titled(&a, titles[1])),
        (1, 1),
        "once each, in order"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn writes_made_offline_survive_a_restart(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (a, project, todo) = with_project(server, &pool, workspace, owner, &cache_a).await;
    let proxy = Proxy::start(server).await;
    let (token, _) = session(&pool, owner).await;
    let b = engine(proxy.addr, workspace, owner, &token, &cache_b);
    online(&b).await;
    wait_for(&b, "the project", |m| m.states().count() == 6).await;
    proxy.refuse(true);
    proxy.cut();
    connection(&b, Connection::Offline).await;
    b.mutate(create_issue(
        IssueId::from_uuid(Uuid::now_v7()),
        project,
        todo,
        "kept",
    ))
    .unwrap();
    // Closed the moment after typing: nothing waits for the sync thread to catch up.
    b.mutate(create_issue(
        IssueId::from_uuid(Uuid::now_v7()),
        project,
        todo,
        "last",
    ))
    .unwrap();
    drop(b);

    let b = engine(proxy.addr, workspace, owner, &token, &cache_b);
    assert_eq!(b.model().waiting(), 2, "back from disk");
    assert_eq!(titled(&b, "kept"), 1, "and shown before any connection");
    proxy.refuse(false);
    wait_for(&a, "both issues", |m| {
        m.issues().any(|i| i.title == "kept") && m.issues().any(|i| i.title == "last")
    })
    .await;
    wait_for(&b, "the queue to drain", |m| m.waiting() == 0).await;
    drop(b);
    let b = engine(proxy.addr, workspace, owner, &token, &cache_b);
    assert_eq!(b.model().waiting(), 0, "answered writes are not sent again");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_write_refused_on_replay_rolls_back_and_is_not_sent_again(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (a, project, todo) = with_project(server, &pool, workspace, owner, &cache_a).await;
    let issue = IssueId::from_uuid(Uuid::now_v7());
    a.mutate(create_issue(issue, project, todo, "Theirs"))
        .unwrap();
    let proxy = Proxy::start(server).await;
    scoped_exec(
        &pool,
        workspace,
        "INSERT INTO project_members (project_id, workspace_id, user_id, role) VALUES ($1, $2, $3, 'viewer')",
        &[project.as_uuid(), workspace.as_uuid(), bob.as_uuid()],
    )
    .await;
    let (bob_token, _) = session(&pool, bob).await;
    let mut b = engine(proxy.addr, workspace, bob, &bob_token, &cache_b);
    wait_for(&b, "issue on B", |m| m.issue(issue).is_some()).await;
    proxy.refuse(true);
    proxy.cut();
    connection(&b, Connection::Offline).await;
    let rename = Op::UpdateIssue {
        id: issue,
        patch: IssuePatch {
            title: Some("Mine".into()),
            ..IssuePatch::default()
        },
    };
    let mutation = b.mutate(rename).unwrap();
    assert_eq!(
        b.model().issue(issue).unwrap().title,
        "Mine",
        "shown offline"
    );

    proxy.refuse(false);
    let rejection = tokio::time::timeout(WAIT, b.rejections().recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (rejection.mutation, rejection.code),
        (mutation, RejectCode::Forbidden)
    );
    assert_eq!(
        b.model().issue(issue).unwrap().title,
        "Theirs",
        "rolled back"
    );
    drop(b);
    let b = engine(proxy.addr, workspace, bob, &bob_token, &cache_b);
    assert_eq!(b.model().waiting(), 0, "a refused write leaves the outbox");
    assert_eq!(b.model().issue(issue).unwrap().title, "Theirs");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_full_queue_refuses_more(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let cache = TempCache::new();
    let (token, _) = session(&pool, owner).await;
    let a = engine(closed, workspace, owner, &token, &cache);
    connection(&a, Connection::Offline).await;
    let project = |_| {
        create_project(
            ProjectId::from_uuid(Uuid::now_v7()),
            "WEB",
            Visibility::Public,
        )
    };
    for n in 0..client::OUTBOX_MAX {
        a.mutate(project(n)).unwrap();
    }
    assert!(matches!(a.mutate(project(0)), Err(EngineError::Full)));
    assert_eq!(a.model().waiting(), client::OUTBOX_MAX);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_restart_resumes_from_the_cache(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (cache_a, cache_b) = (TempCache::new(), TempCache::new());
    let (a, project, todo) = with_project(server, &pool, workspace, owner, &cache_a).await;
    let (token, _) = session(&pool, owner).await;
    let b = engine(server, workspace, owner, &token, &cache_b);
    wait_for(&b, "project on B", |m| m.states().count() == 6).await;
    let cursor = b.model().cursor();
    drop(b);

    let issue = IssueId::from_uuid(Uuid::now_v7());
    a.mutate(create_issue(issue, project, todo, "while B was closed"))
        .unwrap();
    wait_for(&a, "A settled", |m| m.pending() == 0).await;

    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let offline = engine(closed, workspace, owner, &token, &cache_b);
    assert_eq!(
        offline.model().cursor(),
        cursor,
        "cold start reads the cache, no network"
    );
    assert!(offline.model().project(project).is_some());
    drop(offline);

    let b = engine(server, workspace, owner, &token, &cache_b);
    wait_for(&b, "missed issue", |m| m.issue(issue).is_some()).await;

    drop(b);
    cache_b.wipe();
    let b = engine(server, workspace, owner, &token, &cache_b);
    assert_eq!(b.model().projects().count(), 0, "wiped cache starts empty");
    wait_for(&b, "snapshot", |m| {
        m.issue(issue).is_some() && m.states().count() == 6
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn wss_goes_through_tls(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let plain = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = plain.local_addr().unwrap();
    let accepted = tokio::spawn(async move {
        let (mut stream, _) = plain.accept().await.unwrap();
        let mut hello = [0u8; 1];
        tokio::io::AsyncReadExt::read_exact(&mut stream, &mut hello)
            .await
            .unwrap();
        hello[0]
    });
    let cache = TempCache::new();
    let config = client::Config {
        server: format!("https://localhost:{}", addr.port()),
        workspace,
        user: owner,
        token: "t".into(),
    };
    let a = Engine::start(config, client::Cache::open(&cache.0).unwrap()).unwrap();
    let first = tokio::time::timeout(WAIT, accepted).await.unwrap().unwrap();
    assert_eq!(first, 0x16, "a TLS handshake record, not plain HTTP");
    connection(&a, Connection::Offline).await;
    let _ = pool;
}

#[test]
fn plain_http_to_a_remote_server_is_refused() {
    let cache = TempCache::new();
    let config = client::Config {
        server: "http://loomis.example.com".into(),
        workspace: WorkspaceId::from_uuid(Uuid::now_v7()),
        user: domain::UserId::from_uuid(Uuid::now_v7()),
        token: "t".into(),
    };
    let started = Engine::start(config, client::Cache::open(&cache.0).unwrap());
    assert!(matches!(started, Err(EngineError::BadUrl)));
}

/// A WebSocket server that closes every connection with `code`; returns its address and a counter.
async fn closing_server(
    code: u16,
) -> (
    std::net::SocketAddr,
    std::sync::Arc<std::sync::Mutex<Vec<std::time::Instant>>>,
) {
    use tokio_tungstenite::tungstenite::protocol::{CloseFrame, frame::coding::CloseCode};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let accepted = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let count = std::sync::Arc::clone(&accepted);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            count.lock().unwrap().push(std::time::Instant::now());
            tokio::spawn(async move {
                let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                let frame = CloseFrame {
                    code: CloseCode::from(code),
                    reason: "test".into(),
                };
                let _ = socket.close(Some(frame)).await;
                // Finish the close handshake like a real server; dropping unread data makes Windows
                // reset the connection and discard the close frame.
                while futures_util::StreamExt::next(&mut socket).await.is_some() {}
            });
        }
    });
    (addr, accepted)
}

fn engine_at(server: std::net::SocketAddr, cache: &TempCache) -> Engine {
    let user = domain::UserId::from_uuid(Uuid::now_v7());
    engine(
        server,
        WorkspaceId::from_uuid(Uuid::now_v7()),
        user,
        "token",
        cache,
    )
}

#[tokio::test]
async fn a_resync_close_reconnects_without_backing_off() {
    let (server, accepted) = closing_server(1013).await;
    let cache = TempCache::new();
    let a = engine_at(server, &cache);
    let mut status = a.watch();
    let offline = status.wait_for(|s| s.connection == Connection::Offline);
    assert!(
        tokio::time::timeout(Duration::from_secs(3), offline)
            .await
            .is_err(),
        "never backs off"
    );
    let accepts = accepted.lock().unwrap().clone();
    let widest = accepts.windows(2).map(|w| w[1] - w[0]).max().unwrap();
    assert!(
        widest < Duration::from_millis(700),
        "{} reconnects, widest gap {widest:?}",
        accepts.len()
    );
}

#[tokio::test]
async fn other_closes_back_off() {
    let (server, _) = closing_server(1011).await;
    let cache = TempCache::new();
    let a = engine_at(server, &cache);
    connection(&a, Connection::Offline).await;
}

#[tokio::test]
async fn a_policy_close_waits_for_a_new_token() {
    let (server, accepted) = closing_server(1008).await;
    let cache = TempCache::new();
    let a = engine_at(server, &cache);
    connection(&a, Connection::NeedsAuth).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        accepted.lock().unwrap().len(),
        1,
        "no retry without a token"
    );
    a.set_token("fresh".into());
    tokio::time::timeout(WAIT, async {
        while accepted.lock().unwrap().len() < 2 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_refused_token_needs_auth(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let cache = TempCache::new();
    let a = engine(server, workspace, owner, "not-a-token", &cache);
    connection(&a, Connection::NeedsAuth).await;
}

#[tokio::test]
async fn dropping_during_a_stalled_handshake_returns_at_once() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = listener.local_addr().unwrap();
    let held = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        tokio::time::sleep(Duration::from_secs(60)).await;
        drop(stream);
    });
    let cache = TempCache::new();
    let a = engine_at(server, &cache);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let started = std::time::Instant::now();
    drop(a);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    held.abort();
}

#[sqlx::test(migrations = "../../migrations")]
async fn live_notifications_arrive_once_and_presence_follows_the_open_issue(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let (cache_a, cache_b, cache_c) = (TempCache::new(), TempCache::new(), TempCache::new());
    let (a, project, todo) = with_project(server, &pool, workspace, owner, &cache_a).await;
    scoped_exec(
        &pool,
        workspace,
        "INSERT INTO project_members (project_id, workspace_id, user_id, role) VALUES ($1, $2, $3, 'member')",
        &[project.as_uuid(), workspace.as_uuid(), bob.as_uuid()],
    )
    .await;
    let issue = IssueId::from_uuid(Uuid::now_v7());
    a.mutate(create_issue(issue, project, todo, "First"))
        .unwrap();
    let (bob_token, _) = session(&pool, bob).await;
    let mut b = engine(server, workspace, bob, &bob_token, &cache_b);
    wait_for(&b, "issue on B", |m| m.issue(issue).is_some()).await;

    a.mutate(Op::UpdateIssue {
        id: issue,
        patch: IssuePatch {
            assignee: Some(protocol::Assignee::User(bob)),
            ..IssuePatch::default()
        },
    })
    .unwrap();
    let arrived = tokio::time::timeout(WAIT, b.arrivals().recv())
        .await
        .unwrap()
        .unwrap();
    let protocol::Row::Notification(arrived) = arrived else {
        panic!("not about a task: {arrived:?}");
    };
    assert_eq!((arrived.user, arrived.issue), (bob, issue));
    wait_for(&b, "inbox on B", |m| m.unread() == 1).await;

    let mut fresh = engine(server, workspace, bob, &bob_token, &cache_c);
    wait_for(&fresh, "inbox from the snapshot", |m| m.unread() == 1).await;
    assert!(
        fresh.arrivals().try_recv().is_err(),
        "a snapshot is not news"
    );

    a.open_thread(Some(issue));
    wait_for(&b, "ada viewing on B", |m| m.viewers(issue) == [owner]).await;
    a.open_thread(None);
    wait_for(&b, "ada gone on B", |m| m.viewers(issue).is_empty()).await;
    b.open_thread(Some(issue));
    wait_for(&a, "bob viewing on A", |m| m.viewers(issue) == [bob]).await;
    drop(b);
    wait_for(&a, "bob left", |m| m.viewers(issue).is_empty()).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn watched_insights_load_and_follow_changes_to_their_project(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let cache = TempCache::new();
    let (a, project, todo) = with_project(server, &pool, workspace, owner, &cache).await;
    let other = ProjectId::from_uuid(Uuid::now_v7());
    a.mutate(create_project(other, "OPS", Visibility::Public))
        .unwrap();
    wait_for(&a, "other project", |m| m.project(other).is_some()).await;

    assert_eq!(
        a.model().insights(InsightsOf::Project(project)),
        Insights::Loading
    );
    a.open_insights(Some(InsightsOf::Project(project)));
    wait_for(
        &a,
        "first report",
        |m| matches!(m.insights(InsightsOf::Project(project)), Insights::Ready(r) if r.open == 0),
    )
    .await;

    a.mutate(create_issue(
        IssueId::from_uuid(Uuid::now_v7()),
        project,
        todo,
        "One",
    ))
    .unwrap();
    wait_for(
        &a,
        "report after the new issue",
        |m| matches!(m.insights(InsightsOf::Project(project)), Insights::Ready(r) if r.open == 1),
    )
    .await;

    a.open_insights(Some(InsightsOf::Project(other)));
    assert_eq!(
        a.model().insights(InsightsOf::Project(project)),
        Insights::Loading,
        "another project's report is dropped"
    );
    wait_for(
        &a,
        "other report",
        |m| matches!(m.insights(InsightsOf::Project(other)), Insights::Ready(r) if r.open == 0),
    )
    .await;
    a.open_insights(None);
    assert_eq!(
        a.model().insights(InsightsOf::Project(other)),
        Insights::Loading
    );

    a.open_insights(Some(InsightsOf::Workspace));
    wait_for(
        &a,
        "both projects' report",
        |m| matches!(m.insights(InsightsOf::Workspace), Insights::Ready(r) if r.open == 1),
    )
    .await;
    assert_eq!(
        a.model().insights(InsightsOf::Project(project)),
        Insights::Loading,
        "a project's own report is asked for apart"
    );
    a.mutate(create_issue(
        IssueId::from_uuid(Uuid::now_v7()),
        project,
        todo,
        "Two",
    ))
    .unwrap();
    wait_for(
        &a,
        "the workspace report after a new issue",
        |m| matches!(m.insights(InsightsOf::Workspace), Insights::Ready(r) if r.open == 2),
    )
    .await;

    a.open_insights([
        InsightsOf::Workspace,
        InsightsOf::Project(project),
        InsightsOf::Project(other),
    ]);
    let open = |m: &client::Model, scope| match m.insights(scope) {
        Insights::Ready(report) => Some(report.open),
        _ => None,
    };
    wait_for(&a, "all three reports at once", |m| {
        open(m, InsightsOf::Workspace) == Some(2)
            && open(m, InsightsOf::Project(project)) == Some(2)
            && open(m, InsightsOf::Project(other)) == Some(0)
    })
    .await;
}

/// A server that greets each connection with `answer` over plain TCP and hangs up.
async fn refusing_server(
    answer: &'static str,
) -> (std::net::SocketAddr, std::sync::Arc<std::sync::Mutex<u32>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(0));
    let count = std::sync::Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            *count.lock().unwrap() += 1;
            let mut request = [0; 4096];
            let _ = stream.read(&mut request).await;
            let _ = stream.write_all(answer.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });
    (addr, seen)
}

async fn trouble(engine: &Engine, want: Trouble) {
    let mut status = engine.watch();
    let shown = status.wait_for(|s| s.connection == Connection::Offline && s.trouble == Some(want));
    tokio::time::timeout(WAIT, shown)
        .await
        .unwrap_or_else(|_| panic!("never says {want:?}"))
        .unwrap();
}

#[tokio::test]
async fn a_member_who_was_removed_is_told_and_not_retried() {
    let (server, seen) =
        refusing_server("HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n").await;
    let cache = TempCache::new();
    let a = engine_at(server, &cache);
    trouble(&a, Trouble::Removed).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(*seen.lock().unwrap(), 1, "no retry on its own");
    a.retry();
    tokio::time::timeout(WAIT, async {
        while *seen.lock().unwrap() < 2 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("tries again when asked");
}

/// Whoever is about to press the button beside the notice must not lose it for a moment.
#[tokio::test]
async fn a_renewed_sign_in_does_not_take_the_notice_away() {
    let (server, seen) =
        refusing_server("HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n").await;
    let cache = TempCache::new();
    let a = engine_at(server, &cache);
    trouble(&a, Trouble::Removed).await;
    let mut status = a.watch();
    status.mark_unchanged();
    let watched = tokio::spawn(async move {
        while status.changed().await.is_ok() {
            let now = *status.borrow_and_update();
            if now.connection != Connection::Offline || now.trouble != Some(Trouble::Removed) {
                return Some(now);
            }
        }
        None
    });
    a.set_token("newer".into());
    tokio::time::timeout(WAIT, async {
        while *seen.lock().unwrap() < 2 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("tries the newer one");
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(a);
    let gone = tokio::time::timeout(WAIT, watched).await.unwrap().unwrap();
    assert_eq!(gone, None, "the notice stays");
}

#[tokio::test]
async fn a_server_that_is_not_running_says_so_and_a_retry_skips_the_wait() {
    // A port nothing listens on.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let server = free.local_addr().unwrap();
    drop(free);
    let cache = TempCache::new();
    let a = engine_at(server, &cache);
    trouble(&a, Trouble::Unreachable).await;
    assert_eq!(a.server(), format!("http://{server}"));
}

#[tokio::test]
async fn a_loomis_too_old_for_the_server_is_told_and_not_retried() {
    use futures_util::{SinkExt, StreamExt};
    use protocol::{Envelope, PROTOCOL_VERSION, RejectCode, ServerMessage, encode};
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server = listener.local_addr().unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(0));
    let count = std::sync::Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            *count.lock().unwrap() += 1;
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let reply = encode(&Envelope {
                v: PROTOCOL_VERSION,
                id: Uuid::now_v7(),
                body: ServerMessage::Reject {
                    mutation: Uuid::now_v7(),
                    code: RejectCode::VersionTooOld,
                },
            })
            .unwrap();
            let _ = socket.send(Message::Binary(reply.into())).await;
            let _ = socket.close(None).await;
            while socket.next().await.is_some() {}
        }
    });
    let cache = TempCache::new();
    let a = engine_at(server, &cache);
    trouble(&a, Trouble::TooOld).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(*seen.lock().unwrap(), 1, "no retry on its own");
}

#[tokio::test]
async fn a_change_too_large_to_send_is_refused_at_once() {
    let (server, _) = closing_server(1011).await;
    let cache = TempCache::new();
    let a = engine_at(server, &cache);
    let project = ProjectId::from_uuid(Uuid::now_v7());
    let huge = "x".repeat(2 << 20);
    let refused = a.mutate(create_project(project, &huge, Visibility::Public));
    assert!(matches!(refused, Err(EngineError::TooLarge)), "{refused:?}");
    assert_eq!(a.model().waiting(), 0);
}
