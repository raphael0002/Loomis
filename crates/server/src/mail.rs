//! Transactional email: the mailer (Resend, or a local folder for development and tests), the
//! messages Loomis writes, and the job that sends the outbox with retries.
use std::{
    fs::{DirBuilder, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use domain::WorkspaceId;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::db::{self, DbError, Tx};

/// Longest a provider call may take.
const TIMEOUT: Duration = Duration::from_secs(20);
/// Messages tried in one run, and how long it may take: a slow provider does not hold the job, and
/// the due jobs of others come before the next run.
const BATCH: i64 = 20;
const RUN_TIME: Duration = Duration::from_secs(60);
/// Longest subject the outbox takes, in characters.
const SUBJECT_MAX: usize = 200;
/// Attempts before a message is given up.
const TRIES_MAX: i32 = 8;

/// Where mail goes.
#[derive(Clone)]
pub enum Mailer {
    /// The Resend API.
    Resend {
        http: reqwest::Client,
        key: String,
        from: String,
    },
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

/// Makes a folder that nobody else on this computer may read.
fn private_folder(dir: &Path) -> io::Result<()> {
    let mut folder = DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    folder.recursive(true).create(dir)
}

/// Makes a file that nobody else on this computer may read.
fn private_file(path: &Path) -> io::Result<File> {
    let mut file = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
    file.write(true).create_new(true).open(path)
}

impl Mailer {
    /// `RESEND_API_KEY` and `MAIL_FROM` make Resend; otherwise a local folder in the temp
    /// directory (or `LOOMIS_MAIL_DIR`) keeps every message.
    pub fn from_env() -> Self {
        let dir = std::env::var_os("LOOMIS_MAIL_DIR")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join("loomis-mail");
        match (std::env::var("RESEND_API_KEY"), std::env::var("MAIL_FROM")) {
            (Ok(key), Ok(from)) if !key.is_empty() && !from.is_empty() => Self::Resend {
                http: reqwest::Client::new(),
                key,
                from,
            },
            _ => {
                tracing::warn!(dir = %dir.display(), "no email is sent: each is only kept as a file");
                Self::Local { dir }
            }
        }
    }

    /// A local mailbox at `dir`, as a test reads it.
    pub fn local(dir: impl Into<PathBuf>) -> Self {
        Self::Local { dir: dir.into() }
    }

    /// Sends one message; the error is what the outbox keeps for a retry.
    pub(crate) async fn send(
        &self,
        id: Uuid,
        to: &str,
        subject: &str,
        text: &str,
        html: &str,
        off: Option<&str>,
    ) -> Result<(), String> {
        match self {
            Self::Resend { http, key, from } => {
                let mut message = json!({
                    "from": from,
                    "to": [to],
                    "subject": subject,
                    "text": text,
                    "html": html,
                });
                if let Some(off) = off {
                    // The mail program's own "unsubscribe" button.
                    message["headers"] = json!({
                        "List-Unsubscribe": format!("<{off}>"),
                        "List-Unsubscribe-Post": "List-Unsubscribe=One-Click",
                    });
                }
                let response = http
                    .post("https://api.resend.com/emails")
                    .timeout(TIMEOUT)
                    .bearer_auth(key)
                    // Sent again after a lost answer, it still arrives once.
                    .header("Idempotency-Key", id.to_string())
                    .json(&message)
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
                private_folder(dir).map_err(|error| error.to_string())?;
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
                let text =
                    format!("To: {to}\nSubject: {subject}\n\n{text}\n\n-- html --\n{html}\n");
                private_file(&dir.join(name))
                    .and_then(|mut file| file.write_all(text.as_bytes()))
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
    off: Option<&str>,
) -> Result<(), DbError> {
    // One line, whatever a task is called.
    let subject = subject.split_whitespace().collect::<Vec<_>>().join(" ");
    let subject: String = subject.chars().take(SUBJECT_MAX).collect();
    sqlx::query!(
        "INSERT INTO mail_outbox (id, workspace_id, to_email, subject, text_body, html_body, \
             off_url) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
        Uuid::now_v7(),
        workspace.as_uuid(),
        to,
        subject,
        text,
        html,
        off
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

/// Where somebody lets another account of theirs in.
pub(crate) fn account_link(token: &str) -> String {
    link(&format!("auth/account/{token}"))
}

/// Where a workspace's invite link leads.
pub(crate) fn join_link(code: &str) -> String {
    link(&format!("join/{code}"))
}

/// The page that opens a task (`WEB-12`), `inbox`, `chat`, `timesheet` or
/// `approvals` in the app.
pub(crate) fn open_link(workspace: WorkspaceId, what: &str) -> String {
    link(&format!("open/{workspace}/{what}"))
}

/// Where a member chooses what they get by email, without signing in.
pub(crate) fn off_link(workspace: WorkspaceId, id: Uuid) -> String {
    link(&format!("email/{workspace}/{id}"))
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
    let (subject, who) = match invite.inviter {
        Some(inviter) => (
            format!("{inviter} invited you to {} on Loomis", invite.workspace),
            format!(
                "{inviter} invited you to the {} workspace.",
                invite.workspace
            ),
        ),
        None => (
            format!("Join {} on Loomis", invite.workspace),
            format!("You asked to join the {} workspace.", invite.workspace),
        ),
    };
    letter(&Letter {
        subject,
        heading: format!("Join {}", invite.workspace),
        intro: format!("{who} Open Loomis and sign in with {}.", invite.email),
        cards: Vec::new(),
        after: "The link expires in 7 days.".to_owned(),
        button: Some(("Open the invite", invite.link)),
        reason: "If you were not expecting this, ignore it: nothing happens until you sign in."
            .to_owned(),
        off: None,
    })
}

/// What every email of Loomis is made of; all of it plain text.
pub(crate) struct Letter<'a> {
    pub(crate) subject: String,
    pub(crate) heading: String,
    pub(crate) intro: String,
    pub(crate) cards: Vec<Card<'a>>,
    pub(crate) after: String,
    pub(crate) button: Option<(&'a str, &'a str)>,
    /// Why it was sent.
    pub(crate) reason: String,
    /// Where to turn such email off.
    pub(crate) off: Option<&'a str>,
}

/// One thing that happened.
pub(crate) struct Card<'a> {
    pub(crate) line: &'a str,
    pub(crate) title: &'a str,
    pub(crate) text: &'a str,
    pub(crate) link: &'a str,
}

/// The app's colours, light and dark. Outlook reads only the styles on the elements, so those are
/// the light ones; what can read the sheet switches by class.
pub(crate) const SHEET: &str = "\
    :root{color-scheme:light dark;supported-color-schemes:light dark}\
    @media (prefers-color-scheme:dark){\
    .page{background:#0A0A0B!important}\
    .sheet{background:#141416!important;border-color:#27272A!important}\
    .card{background:#1C1C1F!important;border-color:#2E2E33!important}\
    .ink{color:#F4F4F5!important}.soft{color:#A1A1AA!important}\
    .mark,.press{background:#F4F4F5!important;color:#0A0A0B!important}}\
    @media (max-width:600px){.pad{padding:24px 20px!important}}";
pub(crate) const FONT: &str =
    "font-family:'Segoe UI',-apple-system,BlinkMacSystemFont,Roboto,Helvetica,Arial,sans-serif";

/// Subject, plain text and HTML of `letter`.
pub(crate) fn letter(letter: &Letter<'_>) -> (String, String, String) {
    (letter.subject.clone(), plain(letter), html(letter))
}

fn plain(letter: &Letter<'_>) -> String {
    let mut parts = vec![letter.heading.clone(), letter.intro.clone()];
    for card in &letter.cards {
        let lines = [card.line, card.title, card.text, card.link];
        let lines: Vec<&str> = lines.into_iter().filter(|line| !line.is_empty()).collect();
        parts.push(lines.join("\n"));
    }
    if let (Some((label, link)), true) = (letter.button, letter.cards.is_empty()) {
        parts.push(format!("{label}: {link}"));
    }
    parts.extend([letter.after.clone(), letter.reason.clone()]);
    if let Some(off) = letter.off {
        parts.push(format!("Choose what you get by email: {off}"));
    }
    parts.retain(|part| !part.is_empty());
    parts.join("\n\n") + "\n"
}

fn html(letter: &Letter<'_>) -> String {
    let line = |class: &str, style: &str, text: &str| match text {
        "" => String::new(),
        text => format!(
            r#"<p class="{class}" style="margin:0;{style}">{}</p>"#,
            escape(text)
        ),
    };
    let cards: Vec<String> = (letter.cards.iter())
        .map(|card| {
            format!(
                r#"<tr><td style="padding:0 0 12px"><a href="{link}" style="text-decoration:none">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0"><tr><td class="card" style="background:#FAFAFA;border:1px solid #E4E4E7;border-radius:10px;padding:14px 16px">{line}{title}{text}</td></tr></table></a></td></tr>
"#,
                link = escape(card.link),
                line = line("soft", "font-size:13px;line-height:20px;color:#52525B", card.line),
                title = line(
                    "ink",
                    "font-size:15px;line-height:22px;font-weight:600;color:#0A0A0B",
                    card.title
                ),
                text = line(
                    "soft",
                    "padding-top:4px;font-size:14px;line-height:21px;color:#52525B",
                    card.text
                ),
            )
        })
        .collect();
    let button = letter.button.map_or_else(String::new, |(label, link)| {
        format!(
            r#"<tr><td style="padding:8px 0 4px"><table role="presentation" cellpadding="0" cellspacing="0"><tr><td class="press" style="background:#0A0A0B;border-radius:8px"><a class="press" href="{}" style="display:inline-block;padding:12px 20px;{FONT};font-size:14px;line-height:20px;font-weight:600;color:#FFFFFF;text-decoration:none;border-radius:8px">{}</a></td></tr></table></td></tr>
"#,
            escape(link),
            escape(label)
        )
    });
    let off = letter.off.map_or_else(String::new, |off| {
        format!(
            r#" <a class="soft" href="{}" style="color:#52525B;text-decoration:underline">Choose what you get by email</a>."#,
            escape(off)
        )
    });
    format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="color-scheme" content="light dark"><meta name="supported-color-schemes" content="light dark"><title>{subject}</title><style>{SHEET}</style></head>
<body class="page" style="margin:0;padding:0;background:#F4F4F5">
<div style="display:none;max-height:0;overflow:hidden">{preview}</div>
<table class="page" role="presentation" width="100%" cellpadding="0" cellspacing="0" style="background:#F4F4F5"><tr><td align="center" style="padding:32px 12px">
<table class="sheet" role="presentation" width="560" cellpadding="0" cellspacing="0" style="width:100%;max-width:560px;background:#FFFFFF;border:1px solid #E4E4E7;border-radius:14px"><tr><td class="pad" style="padding:32px;{FONT}">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0">
<tr><td style="padding:0 0 24px"><table role="presentation" cellpadding="0" cellspacing="0"><tr><td class="mark" width="28" height="28" align="center" style="background:#0A0A0B;border-radius:7px;font-size:15px;line-height:28px;font-weight:700;color:#FFFFFF">L</td><td class="ink" style="padding-left:10px;font-size:15px;line-height:28px;font-weight:600;color:#0A0A0B">Loomis</td></tr></table></td></tr>
<tr><td class="ink" style="padding:0 0 8px;font-size:22px;line-height:30px;font-weight:600;color:#0A0A0B">{heading}</td></tr>
<tr><td class="soft" style="padding:0 0 20px;font-size:15px;line-height:23px;color:#52525B">{intro}</td></tr>
{cards}{button}<tr><td>{after}</td></tr>
</table></td></tr></table>
<table role="presentation" width="560" cellpadding="0" cellspacing="0" style="width:100%;max-width:560px"><tr><td class="soft" style="padding:20px 32px;{FONT};font-size:12px;line-height:18px;color:#52525B">{reason}{off}</td></tr></table>
</td></tr></table>
</body></html>"#,
        subject = escape(&letter.subject),
        cards = cards.concat(),
        preview = escape(letter.cards.first().map_or(&letter.intro, |card| {
            if card.text.is_empty() {
                card.line
            } else {
                card.text
            }
        })),
        heading = escape(&letter.heading),
        intro = escape(&letter.intro),
        after = line(
            "soft",
            "padding-top:12px;font-size:13px;line-height:20px;color:#52525B",
            &letter.after
        ),
        reason = escape(&letter.reason),
    )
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
/// a day of quiet. A failed message is tried again after 15 seconds, a minute and five, then ever
/// later up to an hour, and is given up after `TRIES_MAX`.
pub(crate) async fn deliver(
    pool: &PgPool,
    workspace: domain::WorkspaceId,
    mailer: &Mailer,
) -> Result<(), DbError> {
    let mut tx = db::begin_job(pool, workspace).await?;
    let due = sqlx::query!(
        r#"SELECT id, to_email, subject, text_body, html_body, off_url
           FROM mail_outbox WHERE sent_at IS NULL AND next_at <= now()
           ORDER BY next_at LIMIT $1
           FOR UPDATE SKIP LOCKED"#,
        BATCH
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let started = Instant::now();
    for message in due {
        if started.elapsed() > RUN_TIME {
            break;
        }
        let outcome = mailer
            .send(
                message.id,
                &message.to_email,
                &message.subject,
                &message.text_body,
                &message.html_body,
                message.off_url.as_deref(),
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
                           next_at = now() + (ARRAY[15, 60, 300, 900, 1800, 3600])
                               [least(attempts + 1, 6)] * interval '1 second',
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
    let mut tx = db::begin_files(pool, workspace).await?;
    crate::jobs::hold(&mut tx, workspace, "mail").await?;
    sqlx::query!(
        "UPDATE jobs SET run_at = greatest(now(), COALESCE(
             (SELECT min(next_at) FROM mail_outbox WHERE sent_at IS NULL),
             now() + interval '1 day'))
         WHERE workspace_id = $1 AND kind = 'mail'",
        workspace.as_uuid()
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
