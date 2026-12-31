//! Outgoing webhooks: what a delivery posts, how it is signed, and the job that sends it with
//! retries. A hook is per project; deliveries wait in a table until they are sent.
mod reach;

use std::{
    collections::HashMap,
    fmt::Write as _,
    time::{Duration, Instant},
};

use futures_util::{TryStreamExt, stream};
use hmac::{Hmac, KeyInit, Mac};
use protocol::{IssueRow, WebhookKind};
use serde_json::json;
use sha2::Sha256;
use sqlx::PgPool;
use uuid::Uuid;

use crate::db::{self, DbError};
pub use reach::HookReach;

/// Deliveries tried in one run. The next run comes after the due jobs of others.
const BATCH: i64 = 50;
/// Hooks sent to at once, and how long one of them has in a run: what it leaves waits for the next.
const HOOKS_AT_ONCE: usize = 8;
const HOOK_TIME: Duration = Duration::from_secs(10);
/// Attempts before a delivery is given up.
const TRIES_MAX: i32 = 8;

/// The `X-Loomis-Signature` value: `sha256=` and the HMAC-SHA256 of `body` under `secret`, hex.
pub(crate) fn signature(secret: &str, body: &[u8]) -> String {
    let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()) else {
        return String::new();
    };
    mac.update(body);
    let tag = mac.finalize().into_bytes();
    let hex = tag
        .iter()
        .fold(String::with_capacity(64), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        });
    format!("sha256={hex}")
}

/// `text` as Markdown that shows it as it is.
fn plain_markdown(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    for letter in text.chars() {
        if letter.is_ascii_punctuation() && !matches!(letter, '.' | ',' | ':' | '-' | '/') {
            plain.push('\\');
        }
        plain.push(letter);
    }
    plain
}

/// The body a hook of `kind` posts: Slack a text, Teams a ``MessageCard``, anything else the event.
pub(crate) fn body(
    kind: WebhookKind,
    event: &str,
    text: &str,
    detail: &serde_json::Value,
) -> String {
    match kind {
        // `<!channel>` would call everybody, and `<address|words>` hide an address.
        WebhookKind::Slack => {
            let text = text.replace('&', "&amp;");
            let text = text.replace('<', "&lt;").replace('>', "&gt;");
            json!({ "text": text }).to_string()
        }
        WebhookKind::Teams => json!({
            "@type": "MessageCard",
            "@context": "http://schema.org/extensions",
            "summary": text,
            "themeColor": "6366F1",
            "title": event,
            "text": plain_markdown(text),
        })
        .to_string(),
        WebhookKind::Generic | WebhookKind::Unknown => json!({
            "event": event,
            "text": text,
            "detail": detail,
        })
        .to_string(),
    }
}

/// Queues one delivery per live hook of `project` for a changed issue, and wakes the sending
/// job. Nothing is read beyond the hooks when a project has none.
pub(crate) async fn queue_issue(
    tx: &mut db::Tx,
    workspace: domain::WorkspaceId,
    issue: &IssueRow,
    event: &str,
) -> Result<(), DbError> {
    let hooks = sqlx::query!(
        "SELECT id, kind FROM webhooks WHERE project_id = $1 AND archived_at IS NULL",
        issue.project.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    if hooks.is_empty() {
        return Ok(());
    }
    let named = sqlx::query!(
        r#"SELECT p.key, s.name AS state
           FROM projects p JOIN workflow_states s ON s.project_id = p.id AND s.id = $2
           WHERE p.id = $1"#,
        issue.project.as_uuid(),
        issue.state.as_uuid()
    )
    .fetch_one(&mut **tx)
    .await?;
    let text = format!(
        "{}-{}: {} ({})",
        named.key, issue.number, issue.title, named.state
    );
    let detail = json!({
        "issue": issue.id,
        "project": issue.project,
        "state": issue.state,
        "priority": issue.priority,
    });
    for hook in hooks {
        let kind = db::webhook_kind(&hook.kind)?;
        let payload = body(kind, event, &text, &detail);
        sqlx::query!(
            "INSERT INTO webhook_deliveries (id, workspace_id, webhook_id, event, payload) \
             VALUES ($1, $2, $3, $4, $5::text::jsonb)",
            Uuid::now_v7(),
            workspace.as_uuid(),
            hook.id,
            event,
            payload
        )
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query!(
        "INSERT INTO jobs (id, workspace_id, kind, run_at) VALUES ($1, $2, 'webhooks', now()) \
         ON CONFLICT (workspace_id, kind) DO UPDATE SET run_at = least(jobs.run_at, now())",
        Uuid::now_v7(),
        workspace.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

struct Due {
    id: Uuid,
    webhook_id: Uuid,
    payload: String,
    url: String,
    secret: String,
}

/// Sends what is due in `workspace`, a batch at most, then sets the job's next run: now if more is
/// due, the earliest retry, or a day of quiet. A failed delivery backs off (2^attempts minutes, an
/// hour at most) and is given up after `TRIES_MAX`.
pub(crate) async fn deliver(
    pool: &PgPool,
    workspace: domain::WorkspaceId,
    reach: HookReach,
) -> Result<(), DbError> {
    let http = reach.client().map_err(|_| DbError::Stored("http client"))?;
    let mut tx = db::begin_job(pool, workspace).await?;
    let due = sqlx::query_as!(
        Due,
        r#"SELECT d.id, d.webhook_id, d.payload::text AS "payload!", w.url, w.secret
           FROM webhook_deliveries d JOIN webhooks w ON w.id = d.webhook_id
           WHERE d.sent_at IS NULL AND d.next_at <= now() AND w.archived_at IS NULL
           ORDER BY d.next_at LIMIT $1"#,
        BATCH
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let mut hooks: HashMap<Uuid, Vec<Due>> = HashMap::new();
    for delivery in due {
        hooks.entry(delivery.webhook_id).or_default().push(delivery);
    }
    let http = &http;
    stream::iter(hooks.into_values().map(Ok::<_, DbError>))
        .try_for_each_concurrent(HOOKS_AT_ONCE, |due| {
            send_to_hook(pool, workspace, reach, http, due)
        })
        .await?;
    let mut tx = db::begin_files(pool, workspace).await?;
    crate::jobs::hold(&mut tx, workspace, "webhooks").await?;
    sqlx::query!(
        "UPDATE jobs SET run_at = greatest(now(), COALESCE(
             (SELECT min(d.next_at) FROM webhook_deliveries d JOIN webhooks w ON w.id = d.webhook_id
              WHERE d.sent_at IS NULL AND w.archived_at IS NULL),
             now() + interval '1 day'))
         WHERE workspace_id = $1 AND kind = 'webhooks'",
        workspace.as_uuid()
    )
    .execute(&mut *tx)
    .await?;
    Ok(tx.commit().await?)
}

/// Sends the deliveries of one hook in their order, for as long as `HOOK_TIME` lasts.
async fn send_to_hook(
    pool: &PgPool,
    workspace: domain::WorkspaceId,
    reach: HookReach,
    http: &reqwest::Client,
    due: Vec<Due>,
) -> Result<(), DbError> {
    let started = Instant::now();
    for delivery in due {
        if started.elapsed() > HOOK_TIME {
            break;
        }
        let outcome = if reach.allows(&delivery.url) {
            let signed = signature(&delivery.secret, delivery.payload.as_bytes());
            let request = http
                .post(&delivery.url)
                .header("content-type", "application/json")
                .header("x-loomis-signature", signed)
                .body(delivery.payload);
            match request.send().await {
                Ok(response) if response.status().is_success() => Ok(()),
                Ok(response) => Err(format!("status {}", response.status())),
                Err(error) => Err(error.without_url().to_string()),
            }
        } else {
            Err("not a public address".to_owned())
        };
        let mut tx = db::begin_job(pool, workspace).await?;
        match outcome {
            Ok(()) => {
                sqlx::query!(
                    "UPDATE webhook_deliveries SET sent_at = now(), attempts = attempts + 1 \
                     WHERE id = $1",
                    delivery.id
                )
                .execute(&mut *tx)
                .await?;
            }
            Err(error) => {
                sqlx::query!(
                    r#"UPDATE webhook_deliveries SET attempts = attempts + 1,
                           next_at = now() + least(power(2, attempts + 1), 60) * interval '1 minute',
                           last_error = $2,
                           sent_at = CASE WHEN attempts + 1 >= $3 THEN now() END
                       WHERE id = $1"#,
                    delivery.id,
                    error.chars().take(500).collect::<String>(),
                    TRIES_MAX
                )
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
