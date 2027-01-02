//! Helpers shared by the sync test binaries: a server, sessions and a headless sync client.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    dead_code,
    reason = "shared test helpers; each binary uses a subset"
)]

use std::{collections::VecDeque, time::Duration};

use domain::{
    IssueId, IssueType, Priority, ProjectId, SortKey, StatusCategory, UserId, Visibility,
    WorkflowStateId, WorkspaceId,
};
use futures_util::{SinkExt, StreamExt};
use protocol::{
    Change, ClientMessage, Envelope, Here, Mutation, Op, PROTOCOL_VERSION, RejectCode, Row,
    ServerMessage, StateRow, decode, encode,
};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async_with_config,
    tungstenite::{Message, client::IntoClientRequest, http::header::AUTHORIZATION},
};
use uuid::Uuid;

pub(crate) type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;
pub(crate) const WAIT: Duration = Duration::from_secs(5);

pub(crate) struct Server {
    pub(crate) http: String,
    pub(crate) ws: String,
}

pub(crate) async fn start(pool: PgPool) -> Server {
    start_with(pool, None).await.0
}

pub(crate) async fn start_with(
    pool: PgPool,
    livekit: Option<server::LiveKit>,
) -> (Server, tokio::task::AbortHandle) {
    start_files(pool, livekit, server::FileStore::database()).await
}

pub(crate) async fn start_files(
    pool: PgPool,
    livekit: Option<server::LiveKit>,
    files: server::FileStore,
) -> (Server, tokio::task::AbortHandle) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let running = tokio::spawn(server::serve_with_files(
        listener,
        pool,
        None,
        None,
        livekit,
        files,
        std::future::pending(),
    ));
    let server = Server {
        http: format!("http://{addr}"),
        ws: format!("ws://{addr}"),
    };
    (server, running.abort_handle())
}

pub(crate) async fn session(pool: &PgPool, user: UserId) -> String {
    let token = format!("token-{}", Uuid::now_v7());
    let hash = |t: &str| Sha256::digest(t.as_bytes()).to_vec();
    sqlx::query(
        "INSERT INTO sessions (id, user_id, access_hash, refresh_hash, access_expires_at, refresh_expires_at) \
         VALUES ($1, $2, $3, $4, now() + interval '1 hour', now() + interval '1 day')",
    )
    .bind(Uuid::now_v7())
    .bind(user.as_uuid())
    .bind(hash(&token))
    .bind(hash(&format!("{token}-refresh")))
    .execute(pool)
    .await
    .unwrap();
    token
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
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
    let sql =
        format!("INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, '{role}')");
    scoped_exec(pool, workspace, &sql, &[workspace.as_uuid(), user]).await;
    UserId::from_uuid(user)
}

pub(crate) async fn open(
    server: &Server,
    workspace: WorkspaceId,
    token: Option<&str>,
) -> Result<Ws, u16> {
    let mut request = format!("{}/sync?workspace={workspace}", server.ws)
        .into_client_request()
        .unwrap();
    if let Some(token) = token {
        request
            .headers_mut()
            .insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());
    }
    match connect_async_with_config(request, None, true).await {
        Ok((ws, _)) => Ok(ws),
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
            Err(response.status().as_u16())
        }
        Err(other) => panic!("connect failed: {other}"),
    }
}

/// The result of `Hello`: snapshot rows or delta changes, and the cursor reached.
#[derive(Default)]
pub(crate) struct CatchUp {
    pub(crate) rows: Vec<Row>,
    pub(crate) changes: Vec<Change>,
    pub(crate) up_to: i64,
    pub(crate) snapshot: bool,
    pub(crate) frames: usize,
}

pub(crate) struct Client {
    pub(crate) ws: Ws,
    pub(crate) inbox: VecDeque<ServerMessage>,
    /// Who is online and who types, kept apart: it comes at any time.
    pub(crate) live: VecDeque<ServerMessage>,
}

impl Client {
    pub(crate) async fn connect(server: &Server, workspace: WorkspaceId, token: &str) -> Self {
        Self {
            ws: open(server, workspace, Some(token)).await.unwrap(),
            inbox: VecDeque::new(),
            live: VecDeque::new(),
        }
    }

    pub(crate) async fn send(&mut self, id: Uuid, body: ClientMessage) {
        let frame = encode(&Envelope {
            v: PROTOCOL_VERSION,
            id,
            body,
        })
        .unwrap();
        self.ws.send(Message::Binary(frame.into())).await.unwrap();
    }

    pub(crate) async fn send_raw(&mut self, message: Message) {
        self.ws.send(message).await.unwrap();
    }

    pub(crate) fn envelope(v: u16, id: Uuid, body: ClientMessage) -> Message {
        let frame = encode(&Envelope { v, id, body }).unwrap();
        Message::Binary(frame.into())
    }

    /// The close code the server ends with; `None` if the socket just drops or stays open.
    pub(crate) async fn close_code(&mut self) -> Option<u16> {
        loop {
            match tokio::time::timeout(WAIT, self.ws.next()).await.ok()?? {
                Ok(Message::Close(frame)) => return frame.map(|f| u16::from(f.code)),
                Err(_) => return None,
                Ok(_) => {}
            }
        }
    }

    /// Decodes a message, putting what is only live aside.
    fn take(&mut self, bytes: &[u8]) -> Option<ServerMessage> {
        let message = decode::<ServerMessage>(bytes).unwrap().body;
        if matches!(
            message,
            ServerMessage::Online { .. }
                | ServerMessage::Statuses { .. }
                | ServerMessage::Chosen { .. }
                | ServerMessage::Typing { .. }
                | ServerMessage::Voice { .. }
                | ServerMessage::VoiceOffered
                | ServerMessage::InCall(_)
                | ServerMessage::Call(_)
                | ServerMessage::Moved { .. }
                | ServerMessage::Rings(_)
        ) {
            self.live.push_back(message);
            return None;
        }
        Some(message)
    }

    /// Takes in one message, whichever kind.
    pub(crate) async fn pump(&mut self) {
        let next = tokio::time::timeout(WAIT, self.ws.next()).await;
        let next = next.expect("timed out").expect("connection closed");
        if let Message::Binary(bytes) = next.unwrap()
            && let Some(message) = self.take(&bytes)
        {
            self.inbox.push_back(message);
        }
    }

    pub(crate) async fn read(&mut self) -> Option<ServerMessage> {
        loop {
            match tokio::time::timeout(WAIT, self.ws.next()).await.ok()?? {
                Ok(Message::Binary(bytes)) => {
                    if let Some(message) = self.take(&bytes) {
                        return Some(message);
                    }
                }
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }

    pub(crate) async fn recv(&mut self) -> ServerMessage {
        match self.inbox.pop_front() {
            Some(message) => message,
            None => self.read().await.expect("connection closed or timed out"),
        }
    }

    /// As an app of version 0.2 does it.
    pub(crate) async fn hello(&mut self, last_sync_id: i64) -> CatchUp {
        self.hello_from(last_sync_id, None).await
    }

    pub(crate) async fn hello_from(&mut self, last_sync_id: i64, here: Option<Here>) -> CatchUp {
        self.send(Uuid::now_v7(), ClientMessage::Hello { last_sync_id, here })
            .await;
        let mut catch_up = CatchUp::default();
        loop {
            catch_up.frames += 1;
            match self.recv().await {
                ServerMessage::Snapshot { rows, up_to, last } => {
                    catch_up.snapshot = true;
                    catch_up.rows.extend(rows);
                    catch_up.up_to = up_to;
                    if last {
                        return catch_up;
                    }
                }
                ServerMessage::Delta { changes, up_to } => {
                    catch_up.changes.extend(changes);
                    catch_up.up_to = up_to;
                    return catch_up;
                }
                other => panic!("unexpected during catch-up: {other:?}"),
            }
        }
    }

    /// Sends a mutation and returns its Ack or Reject; other messages wait in the inbox.
    pub(crate) async fn mutate_with(&mut self, id: Uuid, op: Op) -> ServerMessage {
        self.send(Uuid::now_v7(), ClientMessage::Mutate(Mutation { id, op }))
            .await;
        let mut skipped = VecDeque::new();
        let reply = loop {
            match self.read().await.expect("no reply") {
                ServerMessage::Ack { mutation, .. } | ServerMessage::Reject { mutation, .. }
                    if mutation != id =>
                {
                    panic!("reply for another mutation")
                }
                message @ (ServerMessage::Ack { .. } | ServerMessage::Reject { .. }) => {
                    break message;
                }
                other => skipped.push_back(other),
            }
        };
        self.inbox.extend(skipped);
        reply
    }

    pub(crate) async fn mutate(&mut self, op: Op) -> ServerMessage {
        self.mutate_with(Uuid::now_v7(), op).await
    }

    pub(crate) async fn ack(&mut self, op: Op) -> i64 {
        match self.mutate(op).await {
            ServerMessage::Ack { sync_id, .. } => sync_id,
            other => panic!("expected ack, got {other:?}"),
        }
    }

    pub(crate) async fn reject(&mut self, op: Op) -> RejectCode {
        match self.mutate(op).await {
            ServerMessage::Reject { code, .. } => code,
            other => panic!("expected reject, got {other:?}"),
        }
    }

    /// Live changes until `done` holds for one of them; returns all received.
    pub(crate) async fn changes_until(&mut self, done: impl Fn(&Change) -> bool) -> Vec<Change> {
        let mut seen = Vec::new();
        loop {
            if let ServerMessage::Delta { changes, .. } = self.recv().await {
                let finished = changes.iter().any(&done);
                seen.extend(changes);
                if finished {
                    return seen;
                }
            }
        }
    }

    pub(crate) async fn quiet(&mut self, wait: Duration) -> bool {
        let until = tokio::time::Instant::now() + wait;
        while self.inbox.is_empty() {
            match tokio::time::timeout_at(until, self.ws.next()).await {
                Err(_) => return true,
                Ok(Some(Ok(Message::Binary(bytes)))) if self.take(&bytes).is_none() => {}
                Ok(_) => return false,
            }
        }
        false
    }
}

pub(crate) fn project_op(id: ProjectId, key: &str, visibility: Visibility) -> Op {
    Op::CreateProject {
        id,
        key: key.into(),
        name: "Web".into(),
        color: "#5E6AD2".into(),
        visibility,
        states: Vec::new(),
    }
}

pub(crate) fn issue_op(id: IssueId, project: ProjectId, state: WorkflowStateId, title: &str) -> Op {
    Op::CreateIssue {
        id,
        project,
        title: title.into(),
        description_md: String::new(),
        state,
        issue_type: IssueType::Task,
        priority: Priority::Medium,
        assignee: None,
        sort_key: SortKey::spread(1).unwrap().remove(0),
    }
}

pub(crate) fn new_ids() -> (ProjectId, IssueId) {
    (
        ProjectId::from_uuid(Uuid::now_v7()),
        IssueId::from_uuid(Uuid::now_v7()),
    )
}

pub(crate) fn state_in(changes: &[Change], category: StatusCategory) -> StateRow {
    changes
        .iter()
        .find_map(|c| match &c.row {
            Row::State(s) if s.category == category => Some(s.clone()),
            _ => None,
        })
        .unwrap()
}

pub(crate) fn is_issue(id: IssueId) -> impl Fn(&Change) -> bool {
    move |c| matches!(&c.row, Row::Issue(i) if i.id == id)
}

/// Owner client with a fresh project; returns the project, its states and the client.
pub(crate) async fn with_project(
    server: &Server,
    pool: &PgPool,
    workspace: WorkspaceId,
    owner: UserId,
) -> (Client, ProjectId, Vec<Change>) {
    let mut client = Client::connect(server, workspace, &session(pool, owner).await).await;
    client.hello(0).await;
    let (project, _) = new_ids();
    client
        .ack(project_op(project, "WEB", Visibility::Public))
        .await;
    let changes = client
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
        )
        .await;
    (client, project, changes)
}
