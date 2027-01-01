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
use domain::{ChannelId, IssueId, UserId, WorkspaceId, toast_worthy};
use protocol::{
    Change, ChatNoticeKind, ChatNoticeRow, MessageRow, NotificationKind, PUSH_TOKEN_MAX,
    PushDevice, Row, WeekNoticeKind,
};
use reqwest::header::RETRY_AFTER;
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;
use tokio::{
    sync::{Mutex, OwnedSemaphorePermit, Semaphore, mpsc},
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
const KEEP: Duration = Duration::from_hours(24);
/// Batches of changes that may wait, and how many of them of one workspace; past that a notification
/// is dropped, never a write held up.
const WAITING_MAX: usize = 256;
pub(crate) const WAITING_EACH: usize = 32;
/// Notifications on their way at once, and how many may wait for that or for another try.
const AT_ONCE: usize = 32;
const UNDER_WAY_MAX: usize = 2_000;
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(1);
/// Google asks for a minute after "too many"; where it asks for more, the notification is dropped.
const QUOTA_PAUSE: Duration = Duration::from_secs(60);

/// What happened in a workspace, for the phones.
pub(crate) enum News {
    /// This was committed. The permit is the place it takes among its workspace's.
    Changes(WorkspaceId, Arc<[Change]>, OwnedSemaphorePermit),
    /// These began to ring, or stopped.
    Rings(WorkspaceId, Vec<PhoneRing>),
}

/// A call that rings on someone's phones, or does no more.
pub(crate) struct PhoneRing {
    pub(crate) user: UserId,
    pub(crate) by: UserId,
    pub(crate) channel: ChannelId,
    /// The phone ends it then by itself; for nobody it rings after that.
    pub(crate) until_ms: i64,
    pub(crate) stops: bool,
}

/// What is to be sent to phones waits here. Rings have a queue of their own: no flood of messages
/// holds them up.
#[derive(Clone)]
pub(crate) struct Phones {
    changes: mpsc::Sender<News>,
    rings: mpsc::Sender<News>,
}

impl Phones {
    /// Whether there was room for what was committed in `workspace`, whose share is `share`.
    pub(crate) fn tell(
        &self,
        share: &Arc<Semaphore>,
        workspace: WorkspaceId,
        changes: &Arc<[Change]>,
    ) -> bool {
        let Ok(place) = Arc::clone(share).try_acquire_owned() else {
            return false;
        };
        let news = News::Changes(workspace, Arc::clone(changes), place);
        self.changes.try_send(news).is_ok()
    }

    pub(crate) fn ring(&self, workspace: WorkspaceId, rings: Vec<PhoneRing>) -> bool {
        self.rings.try_send(News::Rings(workspace, rings)).is_ok()
    }
}

/// The two queues, first the one of what was committed.
pub(crate) fn queues() -> (Phones, [mpsc::Receiver<News>; 2]) {
    let (changes, committed) = mpsc::channel(WAITING_MAX);
    let (rings, ringing) = mpsc::channel(WAITING_MAX);
    (Phones { changes, rings }, [committed, ringing])
}

/// Whether a change may ring a phone at all.
pub(crate) const fn may_ring(row: &Row) -> bool {
    matches!(
        row,
        Row::Notification(_)
            | Row::ChatNotice(_)
            | Row::WeekNotice(_)
            | Row::RenewalNotice(_)
            | Row::Message(_)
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
        let ttl = format!("{}s", push.left().as_secs());
        let answer = self
            .http
            .post(url)
            .bearer_auth(access)
            .json(&json!({"message": {
                "token": push.token,
                "data": *push.data,
                // Every one is shown to somebody who asked for it, so a sleeping phone wakes.
                "android": {"priority": "HIGH", "ttl": ttl},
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
    data: Arc<BTreeMap<&'static str, String>>,
    /// Nothing after this moment, in milliseconds since 1970: a call that rings.
    until_ms: Option<i64>,
}

impl Push {
    /// How much longer it is worth something.
    fn left(&self) -> Duration {
        self.until_ms.map_or(KEEP, |until| {
            Duration::from_millis(u64::try_from(until - mail::now_ms()).unwrap_or(0))
        })
    }
}

/// Sends what is committed to the phones it is for, for as long as the server runs.
pub(crate) async fn work(
    pool: PgPool,
    hub: Arc<Hub>,
    firebase: Firebase,
    [committed, ringing]: [mpsc::Receiver<News>; 2],
) -> Infallible {
    let firebase = Arc::new(firebase);
    tokio::join!(
        send_all(&pool, &hub, &firebase, committed),
        send_all(&pool, &hub, &firebase, ringing)
    )
    .0
}

async fn send_all(
    pool: &PgPool,
    hub: &Hub,
    firebase: &Arc<Firebase>,
    mut news: mpsc::Receiver<News>,
) -> Infallible {
    let slots = Arc::new(Semaphore::new(AT_ONCE));
    let mut told = HashMap::new();
    let mut sending = JoinSet::new();
    loop {
        let news = tokio::select! {
            Some(news) = news.recv() => news,
            Some(_) = sending.join_next() => continue,
            else => std::future::pending().await,
        };
        let pushes = match news {
            News::Changes(workspace, changes, _place) => {
                pushes(pool, hub, workspace, &changes, &mut told).await
            }
            News::Rings(workspace, rings) => calls(pool, workspace, &rings).await,
        };
        let pushes = match pushes {
            Ok(pushes) => pushes,
            Err(error) => {
                tracing::warn!(%error, "phone notifications not made");
                continue;
            }
        };
        for push in pushes {
            if sending.len() >= UNDER_WAY_MAX {
                tracing::warn!("too much is on its way to phones; a notification was dropped");
                continue;
            }
            let slots = Arc::clone(&slots);
            sending.spawn(deliver(pool.clone(), Arc::clone(firebase), slots, push));
        }
    }
}

async fn deliver(pool: PgPool, firebase: Arc<Firebase>, slots: Arc<Semaphore>, push: Push) {
    for attempt in 0..TRIES {
        // Too late to ring.
        if push.left() < Duration::from_secs(1) {
            return;
        }
        // Held only while it is sent, not while it waits for another try.
        let Ok(slot) = slots.acquire().await else {
            return;
        };
        let sent = firebase.send(&push).await;
        drop(slot);
        match sent {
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
    data: BTreeMap<&'static str, String>,
}

/// The notifications `changes` make: each thing once (`told` remembers), for people who are not
/// active on a device and may be disturbed, on phones whose sign-in is still good, and only what they may read.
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
            Row::RenewalNotice(row) if !row.read => (row.id.as_uuid(), row.created_ms),
            Row::Message(row) if new_to_channel(row) => (row.id.as_uuid(), row.created_ms),
            _ => continue,
        };
        if !toast_worthy(created, now) || told.insert(id, created).is_some() {
            continue;
        }
        let Some(mut ring) = ring(&mut tx, &change.row).await? else {
            continue;
        };
        let unrung = hub.unrung(pool, workspace).await?;
        ring.users.retain(|user| !unrung.contains(user));
        ring.data.insert("id", id.to_string());
        ring.data.insert("workspace", workspace.to_string());
        let data = Arc::new(ring.data);
        for (token, user, session) in devices(&mut tx, &ring.users).await? {
            // ponytail: one view per phone; share it per person if channels reach hundreds.
            let view = View::load(&mut tx, user, Some(session)).await?;
            if view.is_some_and(|view| view.shown(change.row.clone()).is_some()) {
                pushes.push(Push {
                    token,
                    data: Arc::clone(&data),
                    until_ms: None,
                });
            }
        }
    }
    tx.commit().await?;
    Ok(pushes)
}

/// The phones of those who are called, whatever other devices they are at: every device rings. A
/// phone knows the channel by its id, and nothing is sent to one that may not read it.
async fn calls(
    pool: &PgPool,
    workspace: WorkspaceId,
    rings: &[PhoneRing],
) -> Result<Vec<Push>, DbError> {
    let mut tx = db::begin_read(pool, workspace).await?;
    let mut pushes = Vec::new();
    for ring in rings {
        let mut data = BTreeMap::from([
            (
                "kind",
                if ring.stops { "ring_stop" } else { "ring" }.to_owned(),
            ),
            ("workspace", workspace.to_string()),
            ("channel", ring.channel.to_string()),
            ("user", ring.by.to_string()),
            ("until", ring.until_ms.to_string()),
        ]);
        if !ring.stops {
            data.insert("by", name(&mut tx, ring.by).await?);
        }
        let data = Arc::new(data);
        for (token, user, session) in devices(&mut tx, &[ring.user]).await? {
            let view = View::load(&mut tx, user, Some(session)).await?;
            if ring.stops || view.is_some_and(|view| view.sees_channel(ring.channel)) {
                pushes.push(Push {
                    token,
                    data: Arc::clone(&data),
                    until_ms: Some(ring.until_ms),
                });
            }
        }
    }
    tx.commit().await?;
    Ok(pushes)
}

async fn name(tx: &mut Tx, user: UserId) -> Result<String, DbError> {
    let name = sqlx::query_scalar!("SELECT name FROM users WHERE id = $1", user.as_uuid())
        .fetch_one(&mut **tx)
        .await?;
    Ok(name)
}

/// Whether the last ring of a missed call was one that phones rang for. That it did not ring is
/// what they wanted; it is in their Inbox.
async fn rang(tx: &mut Tx, notice: &ChatNoticeRow) -> Result<bool, DbError> {
    let how = sqlx::query_scalar!(
        "SELECT r.how FROM rings r JOIN calls c ON c.id = r.call_id \
         WHERE c.message_id = $1 AND r.user_id = $2 ORDER BY r.at DESC LIMIT 1",
        notice.message.as_uuid(),
        notice.user.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(how.as_deref() == Some("loud"))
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
    let (users, by) = match row {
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
            (vec![row.user], row.actor)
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
                ChatNoticeKind::MissedCall if rang(tx, row).await? => "missed_call",
                ChatNoticeKind::Reminder => {
                    data.insert("reminder", "true".into());
                    "message"
                }
                ChatNoticeKind::MissedCall | ChatNoticeKind::Unknown => return Ok(None),
            };
            data.insert("kind", kind.into());
            data.insert("channel", row.channel.to_string());
            data.insert("message", row.message.to_string());
            if let Some(thread) = row.thread {
                data.insert("thread", thread.to_string());
            }
            (vec![row.user], Some(row.actor))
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
            (vec![row.user], Some(row.actor))
        }
        // Never what it costs.
        Row::RenewalNotice(row) => {
            let paid = crate::renewals::rows(tx, Some(row.subscription)).await?;
            let Some(paid) = paid.into_iter().next() else {
                return Ok(None);
            };
            data.insert("kind", "renewal".into());
            data.insert("name", paid.name);
            data.insert("project", row.project.to_string());
            data.insert("subscription", row.subscription.to_string());
            data.insert("day", row.due.days().to_string());
            (vec![row.user], None)
        }
        Row::Message(row) => {
            data.insert("kind", "message".into());
            data.insert("channel", row.channel.to_string());
            data.insert("message", row.id.to_string());
            (listeners(tx, row).await?, Some(row.author))
        }
        _ => return Ok(None),
    };
    if let Some(by) = by {
        data.insert("by", name(tx, by).await?);
    }
    Ok(Some(Ring { users, data }))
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

/// Who hears every message of this one's channel and has not read it. Those it mentions, answers or shouts to hear of it through their notice.
async fn listeners(tx: &mut Tx, message: &MessageRow) -> Result<Vec<UserId>, DbError> {
    let members = sqlx::query!(
        r#"SELECT cm.user_id, cm.notify,
               coalesce(cm.muted_until > now(), false) AS "muted!"
           FROM channel_members cm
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
    for member in members {
        if chat::hears(&member.notify, member.muted)?.rings(false) {
            users.push(UserId::from_uuid(member.user_id));
        }
    }
    Ok(users)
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
    let sessions: Vec<_> = found.iter().map(|phone| phone.id).collect();
    let mut open = db::entries(tx, &sessions).await?;
    open.retain(|entry| entry.closed.is_none());
    Ok(found
        .into_iter()
        .filter(|phone| open.iter().any(|entry| entry.session == phone.id))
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

#[cfg(test)]
mod tests;
