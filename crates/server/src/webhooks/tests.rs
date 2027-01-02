use tokio::net::TcpListener;

use super::*;
use crate::db;

#[sqlx::test(migrations = "../../migrations")]
async fn a_hook_that_never_answers_holds_a_run_no_longer_than_one_try(pool: PgPool) {
    let (workspace, _) = crate::bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", silent.local_addr().unwrap());
    let mut tx = db::begin_files(&pool, workspace).await.unwrap();
    let project = Uuid::now_v7();
    sqlx::query("INSERT INTO projects (id, workspace_id, key, name, color) VALUES ($1, $2, 'WEB', 'Web', '#112233')")
        .bind(project).bind(workspace.as_uuid()).execute(&mut *tx).await.unwrap();
    for _ in 0..2 {
        let hook = Uuid::now_v7();
        sqlx::query("INSERT INTO webhooks (id, workspace_id, project_id, kind, url, secret, created_by)
                     SELECT $1, $2, $3, 'generic', $4, 'sixteen characters', user_id FROM memberships")
            .bind(hook).bind(workspace.as_uuid()).bind(project).bind(&url).execute(&mut *tx).await.unwrap();
        for _ in 0..3 {
            sqlx::query("INSERT INTO webhook_deliveries (id, workspace_id, webhook_id, event, payload) VALUES ($1, $2, $3, 'x', '{}')")
                .bind(Uuid::now_v7()).bind(workspace.as_uuid()).bind(hook).execute(&mut *tx).await.unwrap();
        }
    }
    sqlx::query(
        "INSERT INTO jobs (id, workspace_id, kind, run_at) VALUES ($1, $2, 'webhooks', now())",
    )
    .bind(Uuid::now_v7())
    .bind(workspace.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let started = Instant::now();
    deliver(&pool, workspace, HookReach::Anywhere)
        .await
        .unwrap();
    let took = started.elapsed();
    assert!(took < Duration::from_secs(20), "{took:?}");
    let mut tx = db::begin_files(&pool, workspace).await.unwrap();
    let tried: i64 =
        sqlx::query_scalar("SELECT count(*) FROM webhook_deliveries WHERE attempts > 0")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(tried, 2, "one for each hook");
    let due: bool = sqlx::query_scalar("SELECT run_at <= now() FROM jobs WHERE kind = 'webhooks'")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert!(due, "the rest comes in the next run");
}

#[test]
fn a_title_calls_nobody_and_hides_no_address() {
    let bad = "<!channel> <https://evil.example|Sign in> [Sign in](https://evil.example) a&b";
    let none = serde_json::Value::Null;
    let slack = body(WebhookKind::Slack, "issue", bad, &none);
    assert!(
        !slack.contains('<') && slack.contains("&lt;!channel&gt;"),
        "{slack}"
    );
    assert!(slack.contains("a&amp;b"), "{slack}");
    let teams: serde_json::Value =
        serde_json::from_str(&body(WebhookKind::Teams, "issue", bad, &none)).unwrap();
    let text = teams["text"].as_str().unwrap();
    assert!(text.contains(r"\[Sign in\]\("), "{text}");
}
