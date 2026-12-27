//! Phone notifications through Firebase Cloud Messaging: which phones ring for a committed change,
//! and sending to them. What passes through Google names people, and tasks by number only: no
//! titles, no message text, no money. Nothing waits for it, and what a restart loses is still in
//! the Inbox.
use std::{
    collections::{BTreeMap, HashMap},
    convert::Infallible,
    sync::Arc,
    time::{Duration, Instant},
};

use aws_lc_rs::{rand::SystemRandom, rsa::KeyPair, signature::RSA_PKCS1_SHA256};
use axum::{Json, extract::State, http::StatusCode};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use domain::{ChannelKind, IssueId, UserId, WorkspaceId, rings_phone, toast_worthy};
use protocol::{
    Change, ChatNoticeKind, MessageRow, NotificationKind, PUSH_TOKEN_MAX, PushDevice, Row,
    WeekNoticeKind,
};
use reqwest::header::RETRY_AFTER;
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;
use tokio::{
    sync::{Mutex, mpsc},
    task::JoinSet,
};
use uuid::Uuid;

use crate::{
    api::ApiError,
    auth, chat,
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
    mail,
    sync::Hub,
    view::View,
};

const API: &str = "https://fcm.googleapis.com";
const SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";
/// How long a login asks to last, the most Google allows, and how early it is renewed.
const LOGIN_SECONDS: u64 = 3600;
const RENEW_EARLY: Duration = Duration::from_secs(60);
/// How long Google keeps a notification for a phone that is off.
const KEEP: &str = "86400s";
/// Batches of changes that may wait; past that a notification is dropped, never a write held up.
const WAITING_MAX: usize = 256;
/// Notifications on their way at once.
const AT_ONCE: usize = 32;
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(1);
/// Google asks for a minute after "too many"; where it asks for more, the notification is dropped.
const QUOTA_PAUSE: Duration = Duration::from_secs(60);

/// What was committed in a workspace, for the phones.
pub(crate) type News = (WorkspaceId, Arc<[Change]>);

pub(crate) fn queue() -> (mpsc::Sender<News>, mpsc::Receiver<News>) {
    mpsc::channel(WAITING_MAX)
}

/// Whether a change may ring a phone at all.
pub(crate) const fn may_ring(row: &Row) -> bool {
    matches!(
        row,
        Row::Notification(_) | Row::ChatNotice(_) | Row::WeekNotice(_) | Row::Message(_)
    )
}

/// The account that sends, from the key file Firebase makes for a server. It holds a private key,
/// so it does not implement `Debug`.
pub struct Firebase {
    project: String,
    email: String,
    key: KeyPair,
    token_uri: String,
    api: String,
    http: reqwest::Client,
    login: Mutex<Option<(String, Instant)>>,
}

#[derive(Deserialize)]
struct ServiceAccount {
    project_id: String,
    client_email: String,
    private_key: String,
    token_uri: String,
}

#[derive(Deserialize)]
struct Login {
    access_token: String,
    expires_in: u64,
}

#[derive(Deserialize)]
struct Refusal {
    error: RefusalBody,
}

#[derive(Deserialize)]
struct RefusalBody {
    #[serde(default)]
    details: Vec<RefusalDetail>,
}

#[derive(Deserialize)]
struct RefusalDetail {
    #[serde(rename = "errorCode")]
    code: Option<String>,
}

enum Refused {
    /// The app is gone from that phone, or got another token.
    Gone,
    /// Worth another try, after at least this long.
    Later(Duration),
    Never(StatusCode),
}

impl Firebase {
    /// From the content of the key file, or that in base64, which no settings file or page
    /// changes on its way; `None` when it is not one.
    pub fn from_key(file: &str) -> Option<Self> {
        let decoded = STANDARD.decode(file.trim()).ok();
        let json = decoded.as_deref().unwrap_or(file.as_bytes());
        let account: ServiceAccount = serde_json::from_slice(json).ok()?;
        let key: String = account
            .private_key
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .collect();
        Some(Self {
            project: account.project_id,
            email: account.client_email,
            key: KeyPair::from_pkcs8(&STANDARD.decode(key).ok()?).ok()?,
            token_uri: account.token_uri,
            api: API.into(),
            http: auth::http_client().ok()?,
            login: Mutex::new(None),
        })
    }

    /// Sends to `api` instead of Google, as a test receives it.
    #[must_use]
    pub fn at(self, api: &str) -> Self {
        Self {
            api: api.into(),
            ..self
        }
    }

    /// Asks Google for an access token in the account's name (RFC 7523), or reuses the last one.
    async fn access(&self) -> Result<String, Refused> {
        let mut login = self.login.lock().await;
        if let Some((token, until)) = &*login
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let assertion = self.assertion().ok_or(Refused::Later(PAUSE))?;
        let answer = self
            .http
            .post(&self.token_uri)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", &assertion),
            ])
            .send()
            .await
            .map_err(|_| Refused::Later(PAUSE))?;
        let status = answer.status();
        if !status.is_success() {
            let busy = status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS;
            return Err(if busy {
                Refused::Later(PAUSE)
            } else {
                Refused::Never(status)
            });
        }
        let new: Login = answer.json().await.map_err(|_| Refused::Later(PAUSE))?;
        let life = Duration::from_secs(new.expires_in.min(LOGIN_SECONDS));
        let until = Instant::now() + life.saturating_sub(RENEW_EARLY);
        *login = Some((new.access_token.clone(), until));
        Ok(new.access_token)
    }

    fn assertion(&self) -> Option<String> {
        let now = auth::unix_now();
        let claims = json!({
            "iss": self.email,
            "scope": SCOPE,
            "aud": self.token_uri,
            "iat": now,
            "exp": now.checked_add(LOGIN_SECONDS)?,
        });
        let signed = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT"}"#),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let mut signature = vec![0; self.key.public_modulus_len()];
        let random = SystemRandom::new();
        self.key
            .sign(
                &RSA_PKCS1_SHA256,
                &random,
                signed.as_bytes(),
                &mut signature,
            )
            .ok()?;
        Some(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }

    async fn send(&self, push: &Push) -> Result<(), Refused> {
        let access = self.access().await?;
        let url = format!("{}/v1/projects/{}/messages:send", self.api, self.project);
        let priority = if push.urgent { "HIGH" } else { "NORMAL" };
        let answer = self
            .http
            .post(url)
            .bearer_auth(access)
            .json(&json!({"message": {
                "token": push.token,
                "data": *push.data,
                "android": {"priority": priority, "ttl": KEEP},
            }}))
            .send()
            .await
            .map_err(|_| Refused::Later(PAUSE))?;
        let status = answer.status();
        if status.is_success() {
            return Ok(());
        }
        let asked = answer
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok()?.parse().ok())
            .map_or(PAUSE, Duration::from_secs);
        Err(match status {
            StatusCode::UNAUTHORIZED => {
                *self.login.lock().await = None;
                Refused::Later(PAUSE)
            }
            StatusCode::NOT_FOUND if unregistered(answer).await => Refused::Gone,
            StatusCode::TOO_MANY_REQUESTS => Refused::Later(asked.max(QUOTA_PAUSE)),
            _ if status.is_server_error() => Refused::Later(asked),
            _ => Refused::Never(status),
        })
    }
}

async fn unregistered(answer: reqwest::Response) -> bool {
    let refusal: Option<Refusal> = answer.json().await.ok();
    refusal.is_some_and(|refusal| {
        let mut details = refusal.error.details.iter();
        details.any(|detail| detail.code.as_deref() == Some("UNREGISTERED"))
    })
}

/// One notification for one phone. The phone writes the words, in its language.
struct Push {
    token: String,
    /// Wakes a sleeping phone: what is for this person, not for a whole channel.
    urgent: bool,
    data: Arc<BTreeMap<&'static str, String>>,
}

/// Sends what is committed to the phones it is for, for as long as the server runs.
pub(crate) async fn work(
    pool: PgPool,
    hub: Arc<Hub>,
    firebase: Firebase,
    mut news: mpsc::Receiver<News>,
) -> Infallible {
    let firebase = Arc::new(firebase);
    let mut told = HashMap::new();
    let mut sending = JoinSet::new();
    loop {
        let (workspace, changes) = tokio::select! {
            Some(batch) = news.recv() => batch,
            Some(_) = sending.join_next() => continue,
            else => std::future::pending().await,
        };
        let pushes = match pushes(&pool, &hub, workspace, &changes, &mut told).await {
            Ok(pushes) => pushes,
            Err(error) => {
                tracing::warn!(%error, "phone notifications not made");
                continue;
            }
        };
        for push in pushes {
            if sending.len() >= AT_ONCE {
                sending.join_next().await;
            }
            sending.spawn(deliver(pool.clone(), Arc::clone(&firebase), push));
        }
    }
}

async fn deliver(pool: PgPool, firebase: Arc<Firebase>, push: Push) {
    for attempt in 0..TRIES {
        match firebase.send(&push).await {
            Ok(()) => return,
            Err(Refused::Gone) => {
                let forgotten =
                    sqlx::query!("DELETE FROM push_devices WHERE token = $1", push.token)
                        .execute(&pool)
                        .await;
                if let Err(error) = forgotten {
                    tracing::warn!(%error, "a phone that is gone stays listed");
                }
                return;
            }
            Err(Refused::Never(status)) => {
                tracing::warn!(%status, "Firebase refused a phone notification");
                return;
            }
            Err(Refused::Later(wait)) if wait <= QUOTA_PAUSE && attempt + 1 < TRIES => {
                tokio::time::sleep(wait.max(PAUSE * 4_u32.pow(attempt))).await;
            }
            Err(Refused::Later(_)) => break,
        }
    }
    tracing::warn!("a phone notification was given up");
}

/// Whom a change rings, before their devices and access are looked at.
struct Ring {
    users: Vec<UserId>,
    urgent: bool,
    data: BTreeMap<&'static str, String>,
}

/// The notifications `changes` make: each thing once (`told` remembers), for people who are not
/// active on a device, on phones whose sign-in is still good, and only what they may read.
async fn pushes(
    pool: &PgPool,
    hub: &Hub,
    workspace: WorkspaceId,
    changes: &[Change],
    told: &mut HashMap<Uuid, i64>,
) -> Result<Vec<Push>, DbError> {
    let now = mail::now_ms();
    told.retain(|_, created| toast_worthy(*created, now));
    let mut tx = db::begin_read(pool, workspace).await?;
    let mut pushes = Vec::new();
    for change in changes {
        let (id, created) = match &change.row {
            Row::Notification(row) if !row.read => (row.id.as_uuid(), row.created_ms),
            Row::ChatNotice(row) if !row.read => (row.id.as_uuid(), row.created_ms),
            Row::WeekNotice(row) if !row.read => (row.id.as_uuid(), row.created_ms),
            Row::Message(row) if new_to_channel(row) => (row.id.as_uuid(), row.created_ms),
            _ => continue,
        };
        if !toast_worthy(created, now) || told.insert(id, created).is_some() {
            continue;
        }
        let Some(mut ring) = ring(&mut tx, &change.row).await? else {
            continue;
        };
        let online = hub.online(workspace);
        ring.users
            .retain(|user| rings_phone(online.get(user).copied().unwrap_or_default()));
        ring.data.insert("id", id.to_string());
        ring.data.insert("workspace", workspace.to_string());
        let data = Arc::new(ring.data);
        for (token, user, session) in devices(&mut tx, &ring.users).await? {
            // ponytail: one view per phone; share it per person if channels reach hundreds.
            let view = View::load(&mut tx, user, Some(session)).await?;
            if view.is_some_and(|view| view.shown(change.row.clone()).is_some()) {
                pushes.push(Push {
                    token,
                    urgent: ring.urgent,
                    data: Arc::clone(&data),
                });
            }
        }
    }
    tx.commit().await?;
    Ok(pushes)
}

/// An answer rings through its notice, if at all.
const fn new_to_channel(message: &MessageRow) -> bool {
    message.thread.is_none()
        && message.event.is_none()
        && message.edited_ms.is_none()
        && !message.deleted
}

async fn ring(tx: &mut Tx, row: &Row) -> Result<Option<Ring>, DbError> {
    let mut data = BTreeMap::new();
    let (users, urgent, by) = match row {
        Row::Notification(row) => {
            let kind = match row.kind {
                NotificationKind::Mention => "mention",
                NotificationKind::Assigned => "assigned",
                NotificationKind::Comment => "comment",
                NotificationKind::Moved => "moved",
                NotificationKind::PullOpened => "pull_opened",
                NotificationKind::PullMerged => "pull_merged",
                NotificationKind::PullClosed => "pull_closed",
                NotificationKind::Unknown => return Ok(None),
            };
            data.insert("kind", kind.into());
            data.insert("task", task(tx, row.issue).await?);
            data.insert("issue", row.issue.to_string());
            data.insert("project", row.project.to_string());
            if let Some(comment) = row.comment {
                data.insert("comment", comment.to_string());
            }
            (vec![row.user], true, row.actor)
        }
        Row::ChatNotice(row) => {
            let kind = match row.kind {
                ChatNoticeKind::Mention => "mention",
                ChatNoticeKind::Reply => "reply",
                // Phones of version 0.2 say nothing for a kind they do not know.
                ChatNoticeKind::Shout => {
                    data.insert("shout", "true".into());
                    "message"
                }
                ChatNoticeKind::Unknown => return Ok(None),
            };
            data.insert("kind", kind.into());
            data.insert("channel", row.channel.to_string());
            data.insert("message", row.message.to_string());
            if let Some(thread) = row.thread {
                data.insert("thread", thread.to_string());
            }
            (vec![row.user], true, Some(row.actor))
        }
        Row::WeekNotice(row) => {
            let kind = match row.kind {
                WeekNoticeKind::Submitted => "week_submitted",
                WeekNoticeKind::Approved => "week_approved",
                WeekNoticeKind::Rejected => "week_rejected",
                WeekNoticeKind::Unknown => return Ok(None),
            };
            data.insert("kind", kind.into());
            data.insert("user", row.owner.to_string());
            data.insert("week", row.week_start.days().to_string());
            (vec![row.user], false, Some(row.actor))
        }
        Row::Message(row) => {
            data.insert("kind", "message".into());
            data.insert("channel", row.channel.to_string());
            data.insert("message", row.id.to_string());
            let (users, direct) = listeners(tx, row).await?;
            (users, direct, Some(row.author))
        }
        _ => return Ok(None),
    };
    if let Some(by) = by {
        let name = sqlx::query_scalar!("SELECT name FROM users WHERE id = $1", by.as_uuid())
            .fetch_one(&mut **tx)
            .await?;
        data.insert("by", name);
    }
    Ok(Some(Ring {
        users,
        urgent,
        data,
    }))
}

/// `WEB-12`.
async fn task(tx: &mut Tx, issue: IssueId) -> Result<String, DbError> {
    let task = sqlx::query!(
        "SELECT p.key, i.number FROM issues i JOIN projects p ON p.id = i.project_id \
         WHERE i.id = $1",
        issue.as_uuid()
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(format!("{}-{}", task.key, task.number))
}

/// Who hears every message of this one's channel and has not read it, and whether the channel is
/// between two people. Those it mentions, answers or shouts to hear of it through their notice.
async fn listeners(tx: &mut Tx, message: &MessageRow) -> Result<(Vec<UserId>, bool), DbError> {
    let members = sqlx::query!(
        r#"SELECT cm.user_id, cm.notify, c.kind,
               coalesce(cm.muted_until > now(), false) AS "muted!"
           FROM channel_members cm JOIN channels c ON c.id = cm.channel_id
           WHERE cm.channel_id = $1 AND cm.user_id <> $2 AND cm.read_up_to < $3
             AND NOT EXISTS (SELECT 1 FROM notifications n
                             WHERE n.message_id = $4 AND n.user_id = cm.user_id)"#,
        message.channel.as_uuid(),
        message.author.as_uuid(),
        message.number,
        message.id.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut users = Vec::with_capacity(members.len());
    let mut direct = false;
    for member in members {
        direct = chat::channel_kind(&member.kind)? == ChannelKind::Direct;
        if chat::hears(&member.notify, member.muted)?.rings(false) {
            users.push(UserId::from_uuid(member.user_id));
        }
    }
    Ok((users, direct))
}

/// The phones of `users` whose sign-in still holds, unused for no longer than this workspace
/// allows: token, person and session.
async fn devices(tx: &mut Tx, users: &[UserId]) -> Result<Vec<(String, UserId, Uuid)>, DbError> {
    let users: Vec<Uuid> = users.iter().map(|user| user.as_uuid()).collect();
    let found = sqlx::query!(
        "SELECT d.token, s.user_id, s.id FROM push_devices d \
         JOIN sessions s ON s.id = d.session_id, workspaces w \
         WHERE s.user_id = ANY($1) AND s.revoked_at IS NULL AND s.refresh_expires_at > now() \
           AND (w.idle_days IS NULL \
                OR s.last_used_at > now() - make_interval(days => w.idle_days::int))",
        &users
    )
    .fetch_all(&mut **tx)
    .await?;
    Ok(found
        .into_iter()
        .map(|phone| (phone.token, UserId::from_uuid(phone.user_id), phone.id))
        .collect())
}

/// `PUT /push-device`: notifications for the caller's sign-in go to this phone from now on, and
/// no longer for whoever was signed in on it before.
pub(crate) async fn register(
    State(state): State<AppState>,
    session: Authenticated,
    Json(device): Json<PushDevice>,
) -> Result<StatusCode, ApiError> {
    let token = device.token;
    if token.is_empty()
        || token.len() > PUSH_TOKEN_MAX
        || !token.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(ApiError::Invalid("token"));
    }
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    sqlx::query!(
        "DELETE FROM push_devices WHERE token = $1 AND session_id <> $2",
        token,
        session.id
    )
    .execute(&mut *tx)
    .await
    .map_err(DbError::from)?;
    sqlx::query!(
        "INSERT INTO push_devices (session_id, token) VALUES ($1, $2) \
         ON CONFLICT (session_id) DO UPDATE SET token = EXCLUDED.token, updated_at = now()",
        session.id,
        token
    )
    .execute(&mut *tx)
    .await
    .map_err(DbError::from)?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /push-device`: no more notifications for the caller's sign-in.
pub(crate) async fn unregister(
    State(state): State<AppState>,
    session: Authenticated,
) -> Result<StatusCode, ApiError> {
    sqlx::query!("DELETE FROM push_devices WHERE session_id = $1", session.id)
        .execute(&state.pool)
        .await
        .map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
