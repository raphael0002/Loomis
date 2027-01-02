#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use std::{
    fmt::Write as _,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use common::{issue_op, state_in, with_project};
use domain::{ImportFormat, IssueId, ProjectId, StatusCategory, WebhookId, WorkspaceId};
use hmac::{Hmac, KeyInit, Mac};
use protocol::{Op, RejectCode, Secret, WebhookKind};
use server::{HookReach, Mailer, bootstrap, run_due_jobs, run_due_jobs_with};
use sha2::Sha256;
use sqlx::{PgPool, Postgres, Transaction};
use tokio::net::TcpListener;
use uuid::Uuid;

const SECRET: &str = "a-webhook-secret-of-sixteen-plus";

/// One received request: its signature header and body.
type Seen = Arc<Mutex<Vec<(Option<String>, String)>>>;
/// How many requests the receiver refuses before it accepts one.
type Refuse = Arc<Mutex<u32>>;

async fn receive(
    State((seen, refuse)): State<(Seen, Refuse)>,
    headers: HeaderMap,
    body: String,
) -> StatusCode {
    let signature = headers
        .get("x-loomis-signature")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    seen.lock().unwrap().push((signature, body));
    let mut refuse = refuse.lock().unwrap();
    if *refuse > 0 {
        *refuse -= 1;
        return StatusCode::INTERNAL_SERVER_ERROR;
    }
    StatusCode::OK
}

/// Starts a receiver on a free port, refusing `refuse` requests first; returns its URL.
async fn receiver(refuse: u32) -> (String, Seen) {
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let state = (seen.clone(), Arc::new(Mutex::new(refuse)));
    let app = Router::new()
        .route("/hook", post(receive))
        .with_state(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{address}/hook"), seen)
}

fn connect(id: WebhookId, project: ProjectId, url: &str) -> Op {
    Op::ConnectWebhook {
        id,
        project,
        kind: WebhookKind::Generic,
        url: url.to_owned(),
        secret: Secret::new(SECRET.to_owned()),
    }
}

/// Points the workspace's hooks at this computer, which connecting one refuses to do.
async fn receive_at(pool: &PgPool, workspace: WorkspaceId, url: &str) {
    let mut tx = scoped(pool, workspace).await;
    sqlx::query("UPDATE webhooks SET url = $1")
        .bind(url)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

async fn scoped(pool: &PgPool, workspace: WorkspaceId) -> Transaction<'static, Postgres> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx
}

async fn send(pool: &PgPool, reach: HookReach) {
    let dir = std::env::temp_dir().join("loomis-no-mail");
    run_due_jobs_with(pool, Mailer::local(&dir), reach)
        .await
        .unwrap();
}

/// The signature the server puts on a body.
fn signature(secret: &str, body: &[u8]) -> String {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body);
    let tag = mac.finalize().into_bytes();
    let hex = tag.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    });
    format!("sha256={hex}")
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_hook_posts_a_signed_event_and_retries_a_failure(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo).id;
    // The receiver refuses the first delivery.
    let (url, seen) = receiver(1).await;
    let hook = WebhookId::from_uuid(Uuid::now_v7());
    ada.ack(connect(hook, project, "https://hooks.example.com/x"))
        .await;
    receive_at(&pool, workspace, &url).await;
    let issue = IssueId::from_uuid(Uuid::now_v7());
    ada.ack(issue_op(issue, project, todo, "Login fails")).await;

    // First run: one attempt, refused, so the delivery waits.
    send(&pool, HookReach::Anywhere).await;
    assert_eq!(seen.lock().unwrap().len(), 1, "one attempt");
    // Make the retry due now, then run again: it goes through.
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE webhook_deliveries SET next_at = now() - interval '1 second'")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'webhooks'")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    send(&pool, HookReach::Anywhere).await;
    let seen_rows = seen.lock().unwrap().clone();
    assert_eq!(seen_rows.len(), 2, "the retry arrived");
    for (header, body) in &seen_rows {
        assert_eq!(
            header.as_deref(),
            Some(signature(SECRET, body.as_bytes()).as_str())
        );
        assert!(body.contains("Login fails"), "{body}");
    }
    // Sent, so nothing is left due.
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let unsent: i64 =
        sqlx::query_scalar("SELECT count(*) FROM webhook_deliveries WHERE sent_at IS NULL")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(unsent, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_hook_cannot_reach_inside_the_server(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, project, states) = with_project(&server, &pool, workspace, owner).await;
    let (url, seen) = receiver(0).await;
    let hook = WebhookId::from_uuid(Uuid::now_v7());
    assert_eq!(
        ada.reject(connect(hook, project, &url)).await,
        RejectCode::Invalid,
        "plain http"
    );
    ada.ack(connect(hook, project, "https://localhost/x")).await;

    // Neither a name nor a number that leads back here is posted to, however it was stored.
    let todo = state_in(&states, StatusCategory::Todo).id;
    let port = url.rsplit(':').next().unwrap();
    for inside in [
        "https://localhost/x".to_owned(),
        "https://127.0.0.1/x".to_owned(),
        format!("http://localhost:{port}"),
        url.clone(),
    ] {
        receive_at(&pool, workspace, &inside).await;
        let issue = IssueId::from_uuid(Uuid::now_v7());
        ada.ack(issue_op(issue, project, todo, "Login fails")).await;
        run_due_jobs(&pool).await.unwrap();
        let mut tx = scoped(&pool, workspace).await;
        let failed: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM webhook_deliveries WHERE attempts = 1 AND last_error <> ''",
        )
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert_eq!(failed, 1, "{inside}");
        sqlx::query("DELETE FROM webhook_deliveries")
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
    assert!(seen.lock().unwrap().is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_import_posts_nothing_for_its_tasks(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, project, _) = with_project(&server, &pool, workspace, owner).await;
    let hook = WebhookId::from_uuid(Uuid::now_v7());
    ada.ack(connect(hook, project, "https://hooks.example.com/x"))
        .await;
    let csv = "title,labels\nOld one,bug\nOld two,\n";
    let issues = domain::import(ImportFormat::Csv, csv).unwrap();
    let done = server::import(&pool, workspace, owner, project, ImportFormat::Csv, &issues)
        .await
        .unwrap();
    assert_eq!(done.made, 2);
    let mut tx = scoped(&pool, workspace).await;
    let queued: i64 = sqlx::query_scalar("SELECT count(*) FROM webhook_deliveries")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(queued, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_project_has_ten_hooks_at_most(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, project, _) = with_project(&server, &pool, workspace, owner).await;
    let new = || WebhookId::from_uuid(Uuid::now_v7());
    let url = "https://hooks.example.com/x";
    let first = new();
    ada.ack(connect(first, project, url)).await;
    for _ in 1..10 {
        ada.ack(connect(new(), project, url)).await;
    }
    assert_eq!(
        ada.reject(connect(new(), project, url)).await,
        RejectCode::Invalid
    );
    ada.ack(Op::ArchiveWebhook {
        id: first,
        archived: true,
    })
    .await;
    ada.ack(connect(new(), project, url)).await;
    assert_eq!(
        ada.reject(Op::ArchiveWebhook {
            id: first,
            archived: false
        })
        .await,
        RejectCode::Invalid
    );
}
