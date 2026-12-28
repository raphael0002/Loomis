//! Voice channels through `LiveKit` (ADR 0011): passes into a call, and taking people out of one. The
//! sound never comes here. Who may listen and speak is decided by `domain`; who is in a call is
//! kept in `presence`. Neither a pass nor the secret is ever logged.
use std::{
    collections::HashMap,
    convert::Infallible,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use axum::{Json, extract::State, http::StatusCode};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use domain::{
    ChannelId, Room, UserId, VOICE_MAX, WorkspaceId, can_post, can_read_channel, voice_has_room,
};
use hmac::{Hmac, KeyInit, Mac};
use protocol::{JoinVoice, Secret, VoicePass};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;
use tokio::time::MissedTickBehavior;
use uuid::Uuid;

use crate::{
    api::ApiError,
    auth, chat,
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
    sync::Hub,
};

/// How long a pass opens the door; the call then goes on without it.
const PASS_SECONDS: u64 = 60;
/// How often `LiveKit`'s list is compared with who may be in each call.
const LOOK_EVERY: Duration = Duration::from_secs(30);
/// `LiveKit` renews the pass of whoever is in a call, each time for ten minutes. For longer than
/// that, someone taken out who comes back without asking Loomis is taken out on sight.
const REMEMBERED: Duration = Duration::from_mins(15);

/// A voice channel, which is a room in `LiveKit`. Channel ids are unique only in their workspace, so
/// a room is named after both: else a workspace could make a channel that opens another's call.
pub(crate) type Place = (WorkspaceId, ChannelId);

fn room_name((workspace, channel): Place) -> String {
    format!("{workspace}.{channel}")
}

/// Any id counts, also one that no app of ours would make: a room not understood is not watched.
fn place(room: &str) -> Option<Place> {
    let (workspace, channel) = room.split_once('.')?;
    let id = |text| Uuid::try_parse(text).ok();
    Some((
        WorkspaceId::from_uuid(id(workspace)?),
        ChannelId::from_uuid(id(channel)?),
    ))
}

/// Someone in a call whose app does not say so to Loomis.
struct Alone {
    since: Instant,
    /// Taken out before: not to be waited for again.
    barred: bool,
}

/// The `LiveKit` server that carries the calls. It holds the secret, so it does not implement
/// `Debug`.
pub struct LiveKit {
    /// Where apps connect.
    url: String,
    /// Where this server asks who is in a call.
    api: String,
    key: String,
    secret: String,
    http: reqwest::Client,
    every: Duration,
    alone: Mutex<HashMap<(Place, UserId), Alone>>,
    failed: AtomicU64,
}

#[derive(Debug, thiserror::Error)]
enum LiveKitError {
    #[error("cannot reach LiveKit: {0}")]
    Http(#[from] reqwest::Error),
    #[error("LiveKit answered {0}")]
    Refused(StatusCode),
    #[error("a pass could not be signed")]
    Unsigned,
}

/// What `LiveKit` says beside an error.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
    code: String,
}

#[derive(Default, Deserialize)]
struct Rooms {
    #[serde(default)]
    rooms: Vec<Named>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Default, Deserialize)]
struct People {
    #[serde(default)]
    participants: Vec<Person>,
}

#[derive(Deserialize)]
struct Person {
    identity: String,
    #[serde(default)]
    permission: Speaks,
}

#[derive(Default, Deserialize)]
struct Speaks {
    #[serde(default)]
    can_publish: bool,
}

impl LiveKit {
    /// Apps connect to `url`, this server asks at `api`; `None` when one is not an address of the
    /// right kind.
    pub fn new(url: &str, api: &str, key: String, secret: String) -> Option<Self> {
        let is = |address: &str, schemes: [&str; 2]| {
            reqwest::Url::parse(address)
                .is_ok_and(|url| url.has_host() && schemes.contains(&url.scheme()))
        };
        if !is(url, ["wss", "ws"]) || !is(api, ["https", "http"]) {
            return None;
        }
        Some(Self {
            url: url.trim_end_matches('/').into(),
            api: api.trim_end_matches('/').into(),
            key,
            secret,
            http: auth::http_client().ok()?,
            every: LOOK_EVERY,
            alone: Mutex::new(HashMap::new()),
            failed: AtomicU64::new(0),
        })
    }

    /// Looks who is in each call this often instead, as a test cannot wait.
    #[must_use]
    pub fn looking_every(self, every: Duration) -> Self {
        Self { every, ..self }
    }

    /// Calls nobody could join although they may, since the start.
    pub(crate) fn failed(&self) -> u64 {
        self.failed.load(Ordering::Relaxed)
    }

    /// `claims` as a signed pass that starts now and lasts `PASS_SECONDS`.
    fn pass(&self, mut claims: Value) -> Result<String, LiveKitError> {
        let now = auth::unix_now();
        claims["iss"] = json!(self.key);
        claims["nbf"] = json!(now);
        claims["exp"] = json!(
            now.checked_add(PASS_SECONDS)
                .ok_or(LiveKitError::Unsigned)?
        );
        signed(&self.secret, &claims.to_string()).ok_or(LiveKitError::Unsigned)
    }

    /// Every right is written out: `LiveKit` grants what a pass does not name.
    fn person_pass(
        &self,
        place: Place,
        user: UserId,
        speaks: bool,
    ) -> Result<String, LiveKitError> {
        self.pass(json!({
            "sub": user,
            "video": {
                "room": room_name(place),
                "roomJoin": true,
                "canSubscribe": true,
                "canPublish": speaks,
                "canPublishSources": if speaks { vec!["microphone"] } else { Vec::new() },
                "canPublishData": false,
                "canUpdateOwnMetadata": false,
            },
            "roomConfig": { "maxParticipants": VOICE_MAX },
        }))
    }

    /// One request to `LiveKit` about `room`, or about all; what is not there is empty.
    async fn ask<T: Default + DeserializeOwned>(
        &self,
        method: &str,
        room: Option<&str>,
        body: Value,
    ) -> Result<T, LiveKitError> {
        let pass = self.pass(json!({ "video": match room {
            Some(room) => json!({ "roomAdmin": true, "room": room }),
            None => json!({ "roomList": true }),
        }}))?;
        let url = format!("{}/twirp/livekit.RoomService/{method}", self.api);
        let request = self.http.post(url).bearer_auth(pass).json(&body);
        let answer = request.send().await?;
        let status = answer.status();
        if status.is_success() {
            return Ok(answer.json().await?);
        }
        let refusal: Refusal = answer.json().await.unwrap_or_default();
        // Another "not found" means that something else answers at that address.
        if refusal.code == "not_found" {
            return Ok(T::default());
        }
        Err(LiveKitError::Refused(status))
    }

    async fn people(&self, room: &str) -> Result<Vec<Person>, LiveKitError> {
        let found: People = self
            .ask("ListParticipants", Some(room), json!({ "room": room }))
            .await?;
        Ok(found.participants)
    }

    async fn remove(&self, room: &str, identity: &str) -> Result<(), LiveKitError> {
        let body = json!({ "room": room, "identity": identity });
        self.ask("RemoveParticipant", Some(room), body)
            .await
            .map(|_: serde::de::IgnoredAny| ())
    }

    /// Whether someone has been in a call for too long without telling Loomis. `connected` is what
    /// their app says now.
    fn too_long_alone(&self, place: Place, user: UserId, connected: bool) -> bool {
        let mut alone = self.alone.lock().unwrap_or_else(PoisonError::into_inner);
        if connected {
            alone.remove(&(place, user));
            return false;
        }
        let now = Instant::now();
        let seen = alone.entry((place, user)).or_insert(Alone {
            since: now,
            barred: false,
        });
        // The third look: the second comes sooner than a lost connection needs to return.
        if !seen.barred && now - seen.since < self.every * 3 / 2 {
            return false;
        }
        *seen = Alone {
            since: now,
            barred: true,
        };
        true
    }

    /// Whether someone was taken out of a call and has no new pass since.
    pub(crate) fn is_barred(&self, place: Place, user: UserId) -> bool {
        let alone = self.alone.lock().unwrap_or_else(PoisonError::into_inner);
        alone.get(&(place, user)).is_some_and(|alone| alone.barred)
    }

    /// Ends someone's part in a call at once: they may not be there any more.
    pub(crate) fn put_out(self: &Arc<Self>, place: Place, user: UserId) {
        let barred = Alone {
            since: Instant::now(),
            barred: true,
        };
        self.alone
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((place, user), barred);
        let livekit = Arc::clone(self);
        tokio::spawn(async move {
            let gone = livekit.remove(&room_name(place), &user.to_string()).await;
            if let Err(error) = gone {
                tracing::warn!(%error, "someone stays in a call until the next look");
            }
        });
    }

    /// Takes out of `room` whoever may not be there.
    async fn tidy(
        &self,
        pool: &PgPool,
        hub: &Hub,
        room: &str,
        place: Place,
    ) -> Result<(), TidyError> {
        let people = self.people(room).await?;
        let (workspace, channel) = place;
        let talking = hub.talking(workspace);
        let mut out = Vec::new();
        let mut tx = db::begin_read(pool, workspace).await?;
        for person in people {
            let stays = match Uuid::try_parse(&person.identity) {
                Ok(user) => {
                    let user = UserId::from_uuid(user);
                    let connected = talking.get(&user) == Some(&channel);
                    let speaks = access(&mut tx, user, None, channel).await?;
                    speaks.is_some_and(|speaks| speaks || !person.permission.can_publish)
                        && !self.too_long_alone(place, user, connected)
                }
                Err(_) => false,
            };
            if !stays {
                out.push(person.identity);
            }
        }
        tx.commit().await?;
        for identity in out {
            match self.remove(room, &identity).await {
                Ok(()) => tracing::info!(%workspace, "someone was taken out of a call"),
                Err(error) => {
                    tracing::warn!(%error, "someone stays in a call until the next look");
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
enum TidyError {
    #[error(transparent)]
    LiveKit(#[from] LiveKitError),
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<sqlx::Error> for TidyError {
    fn from(error: sqlx::Error) -> Self {
        Self::Db(error.into())
    }
}

/// `payload` as a JSON Web Token signed with HMAC-SHA256 (RFC 7515).
fn signed(secret: &str, payload: &str) -> Option<String> {
    let signed = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(r#"{"alg":"HS256","typ":"JWT"}"#),
        URL_SAFE_NO_PAD.encode(payload)
    );
    let mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()).ok()?;
    let signature = mac.chain_update(&signed).finalize().into_bytes();
    Some(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
}

/// Whether `user`, signed in as `session`, may speak in the voice channel; `None` when they may
/// not be there, or it is no open voice channel.
pub(crate) async fn access(
    tx: &mut Tx,
    user: UserId,
    session: Option<Uuid>,
    channel: ChannelId,
) -> Result<Option<bool>, DbError> {
    let Some((actor, _)) = db::acting(tx, user, session).await? else {
        return Ok(None);
    };
    let found = sqlx::query!(
        r#"SELECT c.kind, c.creator_id, c.writers, cm.user_id IS NOT NULL AS "member!",
               coalesce(cm.writes, false) AS "chosen!"
           FROM channels c
           LEFT JOIN channel_members cm ON cm.channel_id = c.id AND cm.user_id = $2
           WHERE c.id = $1 AND c.voice AND c.archived_at IS NULL"#,
        channel.as_uuid(),
        user.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(found) = found else {
        return Ok(None);
    };
    let chosen = found.chosen || found.creator_id == user.as_uuid();
    let room = Room::new(chat::channel_kind(&found.kind)?, found.member)
        .written_by(chat::writers(&found.writers)?, chosen);
    Ok(can_read_channel(&actor, room).then(|| can_post(&actor, room)))
}

/// `POST /voice/join`: where the call is, and a pass into it.
pub(crate) async fn join(
    State(state): State<AppState>,
    session: Authenticated,
    Json(ask): Json<JoinVoice>,
) -> Result<Json<VoicePass>, ApiError> {
    let livekit = state.hub.voice().ok_or(ApiError::NoVoice)?;
    let mut tx = db::begin_read(&state.pool, ask.workspace).await?;
    let speaks = access(&mut tx, session.user, Some(session.id), ask.channel).await?;
    tx.commit().await?;
    let speaks = speaks.ok_or(ApiError::NotFound)?;
    let place = (ask.workspace, ask.channel);
    let failed = |error: LiveKitError| {
        livekit.failed.fetch_add(1, Ordering::Relaxed);
        tracing::warn!(%error, "someone could not join a call");
        ApiError::NoVoice
    };
    let me = session.user.to_string();
    let people = livekit.people(&room_name(place)).await.map_err(failed)?;
    let others = people.iter().filter(|person| person.identity != me).count();
    if !voice_has_room(others) {
        livekit.failed.fetch_add(1, Ordering::Relaxed);
        return Err(ApiError::Full);
    }
    let pass = livekit
        .person_pass(place, session.user, speaks)
        .map_err(failed)?;
    // Someone who is in the call already gains no time by asking again.
    if others == people.len() || livekit.is_barred(place, session.user) {
        livekit
            .alone
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&(place, session.user));
    }
    Ok(Json(VoicePass {
        url: livekit.url.clone(),
        pass: Secret::new(pass),
    }))
}

/// Compares `LiveKit`'s calls with who may be in them, for as long as the server runs: a pass can
/// outlive the access it was given for.
pub(crate) async fn work(pool: PgPool, hub: Arc<Hub>) -> Infallible {
    let Some(livekit) = hub.voice() else {
        match std::future::pending::<Infallible>().await {}
    };
    let mut ticks = tokio::time::interval(livekit.every);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        livekit
            .alone
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|_, alone| alone.since.elapsed() < REMEMBERED);
        let rooms: Rooms = match livekit.ask("ListRooms", None, json!({})).await {
            Ok(rooms) => rooms,
            Err(error) => {
                tracing::warn!(%error, "calls were not looked at");
                continue;
            }
        };
        for room in rooms.rooms {
            let Some(place) = place(&room.name) else {
                continue;
            };
            if let Err(error) = livekit.tidy(&pool, &hub, &room.name, place).await {
                tracing::warn!(%error, "a call was not looked at");
            }
        }
    }
}

#[cfg(test)]
mod tests;
