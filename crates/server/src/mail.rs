//! Transactional email: the mailer (Resend, or a local folder for development and tests), the
//! messages Loomis writes, and the job that sends the outbox with retries.
use std::{path::PathBuf, time::Duration};

use domain::WorkspaceId;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::db::{self, DbError, Tx};

/// Longest a provider call may take.
const TIMEOUT: Duration = Duration::from_secs(20);
/// Messages tried in one run, so a slow provider cannot hold the job.
const BATCH: i64 = 20;
/// Attempts before a message is given up.
const TRIES_MAX: i32 = 8;

/// Where mail goes.
#[derive(Clone)]
pub enum Mailer {
    /// The Resend API.
    Resend { key: String, from: String },
    /// A folder on this machine: each message a text file, nothing leaves it.
    Local { dir: PathBuf },
}

/// `LOOMIS_PUBLIC_URL`: where people reach this server, for the links in its mail. A blank one
/// is not set, as in the rest of the settings file.
pub(crate) fn public_url() -> Option<String> {
    std::env::var("LOOMIS_PUBLIC_URL")
        .ok()
        .filter(|url| !url.is_empty())
}

impl Mailer {
    /// `RESEND_API_KEY` and `MAIL_FROM` make Resend; otherwise a local folder in the temp
    /// directory (or `LOOMIS_MAIL_DIR`) keeps every message.
    pub fn from_env() -> Self {
        let dir = std::env::var_os("LOOMIS_MAIL_DIR")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join("loomis-mail");
        match (std::env::var("RESEND_API_KEY"), std::env::var("MAIL_FROM")) {
            (Ok(key), Ok(from)) if !key.is_empty() && !from.is_empty() => {
                Self::Resend { key, from }
            }
            _ => Self::Local { dir },
        }
    }

    /// A local mailbox at `dir`, as a test reads it.
    pub fn local(dir: impl Into<PathBuf>) -> Self {
        Self::Local { dir: dir.into() }
    }

    /// Sends one message; the error is what the outbox keeps for a retry.
    pub(crate) async fn send(
        &self,
        to: &str,
        subject: &str,
        text: &str,
        html: &str,
    ) -> Result<(), String> {
        match self {
            Self::Resend { key, from } => {
                let http = reqwest::Client::builder()
                    .timeout(TIMEOUT)
                    .build()
                    .map_err(|error| error.to_string())?;
                let response = http
                    .post("https://api.resend.com/emails")
                    .bearer_auth(key)
                    .json(&json!({
                        "from": from,
                        "to": [to],
                        "subject": subject,
                        "text": text,
                        "html": html,
                    }))
                    .send()
                    .await
                    .map_err(|error| error.without_url().to_string())?;
                let status = response.status();
                if status.is_success() {
                    return Ok(());
                }
                let body = response.text().await.unwrap_or_default();
                Err(format!(
                    "resend said {status}: {}",
                    body.chars().take(300).collect::<String>()
                ))
            }
            Self::Local { dir } => {
                std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
                let safe: String = to
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '@' || c == '.' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                let name = format!("{}-{}-{safe}.txt", now_ms(), Uuid::now_v7());
                std::fs::write(
                    dir.join(name),
                    format!("To: {to}\nSubject: {subject}\n\n{text}\n\n-- html --\n{html}\n"),
                )
                .map_err(|error| error.to_string())
            }
        }
    }
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// Queues one message in the transaction it belongs to, and the job that sends it.
pub(crate) async fn queue(
    tx: &mut Tx,
    workspace: WorkspaceId,
    to: &str,
    (subject, text, html): (String, String, String),
) -> Result<(), DbError> {
    sqlx::query!(
        "INSERT INTO mail_outbox (id, workspace_id, to_email, subject, text_body, html_body) \
         VALUES ($1, $2, $3, $4, $5, $6)",
        Uuid::now_v7(),
        workspace.as_uuid(),
        to,
        subject,
        text,
        html
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "INSERT INTO jobs (id, workspace_id, kind, run_at) VALUES ($1, $2, 'mail', now()) \
         ON CONFLICT (workspace_id, kind) DO UPDATE SET run_at = least(jobs.run_at, now())",
        Uuid::now_v7(),
        workspace.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Where an invitation's link leads.
pub(crate) fn invite_link(token: &str) -> String {
    link(&format!("auth/invite/{token}"))
}

/// Where a workspace's invite link leads.
pub(crate) fn join_link(code: &str) -> String {
    link(&format!("join/{code}"))
}

fn link(path: &str) -> String {
    let base = public_url().unwrap_or_else(|| "http://127.0.0.1:8080".to_owned());
    format!("{}/{path}", base.trim_end_matches('/'))
}

/// What an invite mail says.
pub(crate) struct Invite<'a> {
    pub(crate) workspace: &'a str,
    /// `None` when its person asked for it.
    pub(crate) inviter: Option<&'a str>,
    pub(crate) email: &'a str,
    pub(crate) link: &'a str,
}

/// The invite's subject, plain text and HTML.
pub(crate) fn invite_message(invite: &Invite<'_>) -> (String, String, String) {
    let subject = match invite.inviter {
        Some(inviter) => format!("{inviter} invited you to {} on Loomis", invite.workspace),
        None => format!("Join {} on Loomis", invite.workspace),
    };
    let who = match invite.inviter {
        Some(inviter) => format!("{inviter} invited you to"),
        None => "You asked to join".to_owned(),
    };
    let text = format!(
        "{who} the {workspace} workspace on Loomis.\n\n\
         Open Loomis and sign in with this address: {email}\n\
         The invite link (expires in 7 days): {link}\n\n\
         If you were not expecting this, ignore it: nothing happens until you sign in.\n",
        workspace = invite.workspace,
        email = invite.email,
        link = invite.link
    );
    let html = format!(
        r#"<!doctype html>
<html><body style="margin:0;background:#F4F4F5;padding:32px 0;font-family:Segoe UI,Helvetica,Arial,sans-serif;color:#18181B">
  <div style="max-width:520px;margin:0 auto;background:#FFFFFF;border:1px solid #E4E4E7;border-radius:12px;padding:32px">
    <div style="font-size:13px;letter-spacing:.08em;text-transform:uppercase;color:#71717A">Loomis</div>
    <h1 style="font-size:22px;margin:12px 0 8px">Join {workspace}</h1>
    <p style="font-size:14px;line-height:1.5;color:#3F3F46;margin:0 0 20px">
      {who} the <strong>{workspace}</strong> workspace.
    </p>
    <p style="font-size:14px;line-height:1.5;color:#3F3F46;margin:0 0 20px">
      Open Loomis and sign in with <strong>{email}</strong>.
    </p>
    <a href="{link}" style="display:inline-block;background:#5B5BD6;color:#FFFFFF;text-decoration:none;font-size:14px;padding:10px 16px;border-radius:8px">Open the invite</a>
    <p style="font-size:12px;line-height:1.5;color:#71717A;margin:24px 0 0">
      The link expires in 7 days. If you were not expecting this, ignore it: nothing happens
      until you sign in.
    </p>
  </div>
</body></html>"#,
        workspace = escape(invite.workspace),
        who = escape(&who),
        email = escape(invite.email),
        link = escape(invite.link),
    );
    (subject, text, html)
}

/// Text for HTML: the five that matter.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Sends every due message of `workspace`, then sets the job's next run: the earliest retry, or
/// a day of quiet. A failed message backs off (2^attempts minutes, an hour at most) and is given
/// up after `TRIES_MAX`.
pub(crate) async fn deliver(
    pool: &PgPool,
    workspace: domain::WorkspaceId,
    mailer: &Mailer,
) -> Result<(), DbError> {
    loop {
        let mut tx = db::begin_job(pool, workspace).await?;
        let due = sqlx::query!(
            r#"SELECT id, to_email, subject, text_body, html_body
               FROM mail_outbox WHERE sent_at IS NULL AND next_at <= now()
               ORDER BY next_at LIMIT $1
               FOR UPDATE SKIP LOCKED"#,
            BATCH
        )
        .fetch_all(&mut *tx)
        .await?;
        if due.is_empty() {
            sqlx::query!(
                "UPDATE jobs SET run_at = COALESCE(
                     (SELECT min(next_at) FROM mail_outbox WHERE sent_at IS NULL),
                     now() + interval '1 day')
                 WHERE workspace_id = $1 AND kind = 'mail'",
                workspace.as_uuid()
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Ok(());
        }
        tx.commit().await?;
        for message in due {
            let outcome = mailer
                .send(
                    &message.to_email,
                    &message.subject,
                    &message.text_body,
                    &message.html_body,
                )
                .await;
            let mut tx = db::begin_job(pool, workspace).await?;
            match outcome {
                Ok(()) => {
                    sqlx::query!(
                        "UPDATE mail_outbox SET sent_at = now(), attempts = attempts + 1 \
                         WHERE id = $1",
                        message.id
                    )
                    .execute(&mut *tx)
                    .await?;
                }
                Err(error) => {
                    sqlx::query!(
                        r#"UPDATE mail_outbox SET attempts = attempts + 1,
                               next_at = now() + least(power(2, attempts + 1), 60) * interval '1 minute',
                               last_error = $2,
                               sent_at = CASE WHEN attempts + 1 >= $3 THEN now() END
                           WHERE id = $1"#,
                        message.id,
                        error.chars().take(500).collect::<String>(),
                        TRIES_MAX
                    )
                    .execute(&mut *tx)
                    .await?;
                }
            }
            tx.commit().await?;
        }
    }
}
