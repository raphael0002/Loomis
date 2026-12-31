//! Voice channels through `LiveKit` (ADR 0011): passes into a call, and taking people out of one. The
//! sound never comes here. Who may listen and speak is decided by `domain`; who is in a call is
//! kept in `presence`. Neither a pass nor the secret is ever logged.
use std::{
    collections::{HashMap, HashSet},
    convert::Infallible,
    ops::RangeInclusive,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use axum::{Json, extract::State, http::StatusCode};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use domain::{
    ChannelId, Show, Shows, UserId, VOICE_MAX, WorkspaceId, can_post, can_read_channel,
    can_share_screen, has_calls, voice_has_room,
};
use futures_util::{StreamExt, stream};
use hmac::{Hmac, KeyInit, Mac};
use protocol::{JoinVoice, Row, Secret, VoicePass};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;
use tokio::{sync::Notify, time::MissedTickBehavior};
use uuid::Uuid;

use crate::{
    api::ApiError,
    auth, chat,
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
    presence::Limits,
    sync::Hub,
};

mod moderate;
mod show;

pub(crate) use moderate::moderate;
pub(crate) use show::show;

/// How long a pass opens the door; the call then goes on without it.
const PASS_SECONDS: u64 = 60;
/// How often `LiveKit`'s list is compared with who may be in each call.
const LOOK_EVERY: Duration = Duration::from_secs(30);
/// `LiveKit` renews the pass of whoever is in a call, each time for ten minutes. For longer than
/// that, someone taken out who comes back without asking Loomis is taken out on sight, and the
/// calls of a workspace where somebody lost a right are looked at more often.
const REMEMBERED: Duration = Duration::from_mins(15);
/// How long whoever watches keeps a picture back, in milliseconds: from the least, which is time to
/// get a lost piece again, to the most, on a bad line. Without it one lost piece stops the picture.
/// Voices do not wait.
const PICTURE_WAIT_MS: RangeInclusive<u32> = 100..=400;
/// How much more often.
const CLOSER: u32 = 30;
/// Calls looked at together, and how long one may take.
const CALLS_AT_ONCE: usize = 4;
const CALL_TIME: Duration = Duration::from_secs(15);

/// What everyone in one call was let show; `None` until that call was looked at. Whoever changes it
/// holds it.
type Showing = Arc<tokio::sync::Mutex<Option<HashMap<UserId, Shows>>>>;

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
    /// How often they were in the call lately without their app ever saying so.
    silent: u8,
}

/// So many silent stays, and whoever makes them gets no pass: they could listen unseen.
const SILENT_MOST: u8 = 3;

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
    /// The workspaces whose calls are looked at more often, and since when.
    watched: Mutex<HashMap<WorkspaceId, Instant>>,
    /// What each person was let show in each call, for the calls looked at since the start. Locked
    /// as long as `LiveKit` is told, or two who ask at once would both get the last place.
    // ponytail: one lock for all calls; one for each if telling LiveKit ever takes long.
    shown: Mutex<HashMap<Place, Showing>>,
    /// Asks for a look at every call now.
    soon: Notify,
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
    permission: Permission,
    #[serde(default)]
    tracks: Vec<Track>,
}

#[derive(Deserialize)]
struct Track {
    #[serde(default)]
    source: String,
}

impl Person {
    /// What they may send, but for what they send too often: a place is for one screen or camera.
    /// Two can be there for a moment when another one is chosen.
    fn shows(&self) -> Shows {
        let sent = |show| {
            let tracks = self.tracks.iter();
            tracks.filter(|track| track.source == source(show)).count()
        };
        let may = self.permission.shows();
        Show::ALL.into_iter().fold(may, |all, show| {
            all.with(show, may.has(show) && sent(show) <= 2)
        })
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Permission {
    can_publish: bool,
    /// With none named, anything can be published.
    #[serde(rename = "can_publish_sources")]
    sources: HashSet<String>,
    can_subscribe: bool,
}

impl Permission {
    fn shows(&self) -> Shows {
        let has = |show| self.sources.contains(source(show));
        Show::ALL.into_iter().fold(Shows::default(), |all, show| {
            all.with(show, self.can_publish && has(show))
        })
    }

    fn is(&self, rights: Rights) -> bool {
        let sources = rights.sources();
        self.can_subscribe == rights.hears
            && self.can_publish != sources.is_empty()
            && self.sources.len() == sources.len()
            && sources.iter().all(|&one| self.sources.contains(one))
    }
}

/// As `LiveKit` names it.
const fn source(show: Show) -> &'static str {
    match show {
        Show::Screen => "SCREEN_SHARE",
        Show::Camera => "CAMERA",
    }
}

/// What a shared screen plays. Whoever may show a screen may send it.
const SCREEN_SOUND: &str = "SCREEN_SHARE_AUDIO";

/// What `LiveKit` lets someone do.
#[derive(Clone, Copy)]
struct Rights {
    speaks: bool,
    hears: bool,
    shows: Shows,
}

impl Rights {
    fn sources(self) -> Vec<&'static str> {
        let shows = Show::ALL.into_iter().filter(|show| self.shows.has(*show));
        let voice = self.speaks.then_some("MICROPHONE");
        // LiveKit cannot tell a voice from the sound of a screen.
        let sound = (self.speaks && self.shows.has(Show::Screen)).then_some(SCREEN_SOUND);
        let voice = voice.into_iter().chain(shows.map(source));
        voice.chain(sound).collect()
    }
}

/// What someone may do in a call.
#[derive(Clone, Copy)]
pub(crate) struct Access {
    pub(crate) speaks: bool,
    hears: bool,
    /// Whether they may ask to show a screen or a camera.
    shows: bool,
    pub(crate) limits: Limits,
    /// Most people in this call, if someone limited that.
    places: Option<u8>,
}

impl Access {
    /// With what they were let `show`, as far as they still may.
    fn rights(self, show: Shows) -> Rights {
        Rights {
            speaks: self.speaks,
            hears: self.hears,
            shows: if self.shows { show } else { Shows::default() },
        }
    }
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
            watched: Mutex::new(HashMap::new()),
            shown: Mutex::default(),
            soon: Notify::new(),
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

    /// Every right is written out: `LiveKit` grants what a pass does not name. Screens and cameras
    /// are asked for in the call.
    fn person_pass(
        &self,
        place: Place,
        user: UserId,
        access: Access,
    ) -> Result<String, LiveKitError> {
        self.pass(json!({
            "sub": user,
            "video": {
                "room": room_name(place),
                "roomJoin": true,
                "canSubscribe": access.hears,
                "canPublish": access.speaks,
                "canPublishSources": if access.speaks { vec!["microphone"] } else { Vec::new() },
                "canPublishData": false,
                "canUpdateOwnMetadata": false,
            },
            // LiveKit reads it only when the call begins, so a channel's own limit is kept in `join`.
            "roomConfig": {
                "maxParticipants": VOICE_MAX,
                "minPlayoutDelay": PICTURE_WAIT_MS.start(),
                "maxPlayoutDelay": PICTURE_WAIT_MS.end(),
            },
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

    /// Gives someone in a call exactly these rights, whatever their pass said: what they may not
    /// send or hear any more stops at once.
    async fn permit(&self, room: &str, identity: &str, rights: Rights) -> Result<(), LiveKitError> {
        let sources = rights.sources();
        let body = json!({
            "room": room,
            "identity": identity,
            "permission": {
                "canSubscribe": rights.hears,
                "canPublish": !sources.is_empty(),
                "canPublishSources": sources,
                "canPublishData": false,
            },
        });
        self.ask("UpdateParticipant", Some(room), body)
            .await
            .map(|_: serde::de::IgnoredAny| ())
    }

    /// Has every call looked at now, because of who may be in one or speak there.
    pub(crate) fn look_soon(&self) {
        self.soon.notify_one();
    }

    /// Looks at the calls of a workspace more often from now on, for as long as a pass from before
    /// can be used: whoever lost a right may come back with one, also when they are in no call now.
    pub(crate) fn watch(&self, workspace: WorkspaceId) {
        self.watched
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(workspace, Instant::now());
    }

    fn watched(&self) -> HashSet<WorkspaceId> {
        let mut watched = self.watched.lock().unwrap_or_else(PoisonError::into_inner);
        watched.retain(|_, since| since.elapsed() < REMEMBERED);
        watched.keys().copied().collect()
    }

    /// Whether someone has been in a call for too long without telling Loomis. `connected` is what
    /// their app says now.
    fn too_long_alone(&self, place: Place, user: UserId, connected: bool) -> bool {
        let mut alone = self.alone.lock().unwrap_or_else(PoisonError::into_inner);
        // Taken out while this look went on, they were still connected when it began.
        if connected && alone.get(&(place, user)).is_none_or(|alone| !alone.barred) {
            alone.remove(&(place, user));
            return false;
        }
        let now = Instant::now();
        let seen = alone.entry((place, user)).or_insert(Alone {
            since: now,
            barred: false,
            silent: 0,
        });
        // The third ordinary look: the second, or a closer one, comes sooner than a lost connection
        // needs to return.
        if !seen.barred && now - seen.since < self.every * 19 / 10 {
            return false;
        }
        if !seen.barred {
            seen.silent = seen.silent.saturating_add(1);
        }
        (seen.since, seen.barred) = (now, true);
        true
    }

    /// Whether someone was taken out of a call and has no new pass since.
    pub(crate) fn is_barred(&self, place: Place, user: UserId) -> bool {
        let alone = self.alone.lock().unwrap_or_else(PoisonError::into_inner);
        alone.get(&(place, user)).is_some_and(|alone| alone.barred)
    }

    /// Lets someone back into a call only with a new pass.
    fn bar(&self, place: Place, user: UserId) {
        let mut alone = self.alone.lock().unwrap_or_else(PoisonError::into_inner);
        let before = alone.get(&(place, user)).map_or(0, |alone| alone.silent);
        let barred = Alone {
            since: Instant::now(),
            barred: true,
            silent: before,
        };
        alone.insert((place, user), barred);
    }

    /// Lets someone who asks for a pass into a call again. Their app then has as long as before to
    /// say that they are there; whoever left without a word that often is refused.
    fn admit(&self, place: Place, user: UserId) -> bool {
        let mut alone = self.alone.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(seen) = alone.get_mut(&(place, user)) else {
            return true;
        };
        if !seen.barred {
            seen.silent = seen.silent.saturating_add(1);
        }
        if seen.silent >= SILENT_MOST {
            return false;
        }
        (seen.since, seen.barred) = (Instant::now(), false);
        true
    }

    /// Ends someone's part in a call at once: they may not be there any more.
    pub(crate) fn put_out(self: &Arc<Self>, place: Place, user: UserId) {
        self.bar(place, user);
        self.watch(place.0);
        self.look_soon();
        let livekit = Arc::clone(self);
        tokio::spawn(async move { livekit.remove_barred(place, user).await });
    }

    /// Takes someone who is barred out of a call; whoever has a new pass by now is let be.
    async fn remove_barred(&self, place: Place, user: UserId) {
        if !self.is_barred(place, user) {
            return;
        }
        match self.remove(&room_name(place), &user.to_string()).await {
            Ok(()) => tracing::info!(workspace = %place.0, "someone was taken out of a call"),
            Err(error) => {
                tracing::warn!(%error, "someone stays in a call until the next look");
            }
        }
    }

    /// Takes out of `room` whoever may not be there, and corrects what the others may do.
    async fn tidy(&self, pool: &PgPool, hub: &Hub, place: Place) -> Result<(), TidyError> {
        let room = &room_name(place);
        // Before the list: what is given meanwhile would be missing in it.
        let showing = self.showing(place);
        let mut shown = showing.lock().await;
        let people = self.people(room).await?;
        let before = shown.clone();
        let mut now = HashMap::new();
        let (workspace, channel) = place;
        let talking = hub.talking(workspace);
        let (mut strangers, mut out, mut wrong) = (Vec::new(), Vec::new(), Vec::new());
        let mut tx = db::begin_read(pool, workspace).await?;
        for person in people {
            let Ok(user) = Uuid::try_parse(&person.identity).map(UserId::from_uuid) else {
                strangers.push(person.identity);
                continue;
            };
            let connected = talking.get(&user) == Some(&channel);
            let access = access(&mut tx, user, None, channel).await?;
            if access.is_none() {
                self.bar(place, user);
            }
            let Some(access) = access.filter(|_| !self.too_long_alone(place, user, connected))
            else {
                out.push(user);
                continue;
            };
            hub.limit(place, user, access.limits);
            let has = person.shows();
            let given = (before.as_ref()).map_or(has, |before| show::given(before, user));
            let rights = access.rights(show::fitting(&now, has, given));
            now.insert(user, rights.shows);
            if !person.permission.is(rights) {
                wrong.push((person.identity, rights));
            }
        }
        tx.commit().await?;
        for user in before.iter().flatten().map(|(user, _)| user) {
            now.entry(*user).or_default();
        }
        for (&user, &shows) in &now {
            hub.show(place, user, shows);
        }
        now.retain(|_, shows| !shows.is_empty());
        *shown = Some(now);
        if !out.is_empty() || !wrong.is_empty() {
            self.watch(workspace);
        }
        for user in out {
            self.remove_barred(place, user).await;
        }
        for identity in strangers {
            if let Err(error) = self.remove(room, &identity).await {
                tracing::warn!(%error, "a stranger stays in a call until the next look");
            }
        }
        for (identity, rights) in wrong {
            if let Err(error) = self.permit(room, &identity, rights).await {
                tracing::warn!(%error, "someone keeps old rights in a call until the next look");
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

/// Whether this change may take a right in a call from someone.
pub(crate) fn may_take(row: &Row) -> bool {
    match row {
        Row::TimeOut(out) => out.until_ms.is_some(),
        Row::ChannelBan(ban) => !ban.lifted,
        Row::Channel(channel) => channel.voice,
        Row::ChannelMember(member) => member.removed,
        // Active too: they may have a lesser role now, and the row does not say what they had.
        Row::Member(_) | Row::Role(_) => true,
        _ => false,
    }
}

/// Whether this change may take away or give someone a right in a call.
pub(crate) const fn may_change(row: &Row) -> bool {
    matches!(
        row,
        Row::TimeOut(_)
            | Row::ChannelBan(_)
            | Row::Channel(_)
            | Row::ChannelMember(_)
            | Row::Member(_)
            | Row::Role(_)
    )
}

/// What `user`, signed in as `session`, may do in the voice channel; `None` when they may not be
/// there, or it is no open voice channel.
pub(crate) async fn access(
    tx: &mut Tx,
    user: UserId,
    session: Option<Uuid>,
    channel: ChannelId,
) -> Result<Option<Access>, DbError> {
    let Some((actor, _)) = db::acting(tx, user, session).await? else {
        return Ok(None);
    };
    let found = chat::standing(tx, channel, user)
        .await?
        .filter(|found| has_calls(found.room.kind, found.voice) && !found.archived)
        .filter(|found| can_read_channel(&actor, found.room));
    let Some(found) = found else {
        return Ok(None);
    };
    let limits = limits(tx, channel, user).await?;
    Ok(Some(Access {
        speaks: can_post(&actor, found.room) && limits.muted_by.is_none(),
        hears: limits.sound_off_by.is_none(),
        shows: can_share_screen(&actor, found.room),
        limits,
        places: found.call_places,
    }))
}

async fn limits(tx: &mut Tx, channel: ChannelId, user: UserId) -> Result<Limits, DbError> {
    let found = sqlx::query!(
        "SELECT muted_by, sound_off_by FROM call_limits WHERE channel_id = $1 AND user_id = $2",
        channel.as_uuid(),
        user.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(found.map_or_else(Limits::default, |found| Limits {
        muted_by: found.muted_by.map(UserId::from_uuid),
        sound_off_by: found.sound_off_by.map(UserId::from_uuid),
    }))
}

/// Forgets what moderators took from people in a call that is over.
async fn forget_limits(pool: &PgPool, (workspace, channel): Place) -> Result<(), DbError> {
    let mut tx = db::begin_write(pool, workspace).await?;
    sqlx::query!(
        "DELETE FROM call_limits WHERE channel_id = $1",
        channel.as_uuid()
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// `POST /voice/join`: where the call is, and a pass into it.
pub(crate) async fn join(
    State(state): State<AppState>,
    session: Authenticated,
    Json(ask): Json<JoinVoice>,
) -> Result<Json<VoicePass>, ApiError> {
    let livekit = state.hub.voice().ok_or(ApiError::NoVoice)?;
    let mut tx = db::begin_read(&state.pool, ask.workspace).await?;
    let (me, sign_in) = (session.user, Some(session.id));
    let found = access(&mut tx, me, sign_in, ask.channel).await?;
    let mut found = found.ok_or(ApiError::NotFound)?;
    // Whoever is limited keeps it when they leave an empty call and come back: only someone else
    // starts the next one.
    let over = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM call_limits WHERE channel_id = $1)
              AND NOT EXISTS (SELECT 1 FROM call_limits WHERE channel_id = $1 AND user_id = $2)
              AS "over!""#,
        ask.channel.as_uuid(),
        me.as_uuid()
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    let place = (ask.workspace, ask.channel);
    let failed = |error: LiveKitError| {
        livekit.failed.fetch_add(1, Ordering::Relaxed);
        tracing::warn!(%error, "someone could not join a call");
        ApiError::NoVoice
    };
    let identity = me.to_string();
    let people = livekit.people(&room_name(place)).await.map_err(failed)?;
    // Nobody is in it: the last call is over, and what was taken from people there with it.
    if over
        && people.is_empty()
        && !state
            .hub
            .talking(ask.workspace)
            .values()
            .any(|&other| other == ask.channel)
    {
        forget_limits(&state.pool, place).await?;
        let mut tx = db::begin_read(&state.pool, ask.workspace).await?;
        let again = access(&mut tx, me, sign_in, ask.channel).await?;
        tx.commit().await?;
        found = again.ok_or(ApiError::NotFound)?;
    }
    // Counted when someone asks: two who ask at once may both get the last place. LiveKit's own
    // limit is the hard one.
    let others = (people.iter()).filter(|person| person.identity != identity);
    let others = others.count();
    if !voice_has_room(others, found.places) {
        livekit.failed.fetch_add(1, Ordering::Relaxed);
        return Err(ApiError::Full);
    }
    // Someone who is in the call already gains no time by asking again.
    if (others == people.len() || livekit.is_barred(place, me)) && !livekit.admit(place, me) {
        livekit.failed.fetch_add(1, Ordering::Relaxed);
        return Err(ApiError::Forbidden);
    }
    let pass = livekit.person_pass(place, me, found).map_err(failed)?;
    Ok(Json(VoicePass {
        url: livekit.url.clone(),
        pass: Secret::new(pass),
    }))
}

/// Those of `first` first, else each workspace in turn: one with many calls does not hold up the
/// others.
fn in_turn(places: HashSet<Place>, first: &HashSet<WorkspaceId>) -> Vec<Place> {
    let mut places: Vec<_> = places.into_iter().collect();
    let mut calls: HashMap<WorkspaceId, usize> = HashMap::new();
    places.sort_by_cached_key(|(workspace, _)| {
        let nth = calls.entry(*workspace).or_default();
        *nth += 1;
        (!first.contains(workspace), *nth)
    });
    places
}

/// Compares `LiveKit`'s calls with who may be in them, for as long as the server runs: a pass can
/// outlive the access it was given for.
pub(crate) async fn work(pool: PgPool, hub: Arc<Hub>) -> Infallible {
    let Some(livekit) = hub.voice() else {
        match std::future::pending::<Infallible>().await {}
    };
    let mut ticks = tokio::time::interval(livekit.every);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut closer = tokio::time::interval(livekit.every / CLOSER);
    closer.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let watched = livekit.watched();
        let all = tokio::select! {
            _ = ticks.tick() => true,
            () = livekit.soon.notified() => true,
            _ = closer.tick(), if !watched.is_empty() => false,
        };
        livekit
            .alone
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|_, alone| alone.since.elapsed() < REMEMBERED);
        let rooms = match livekit.ask("ListRooms", None, json!({})).await {
            Ok(Rooms { rooms }) => rooms,
            Err(error) => {
                // Not once a second while it is away.
                if all {
                    tracing::warn!(%error, "calls were not looked at");
                }
                continue;
            }
        };
        let places: HashSet<Place> = rooms.iter().filter_map(|room| place(&room.name)).collect();
        livekit.forget_shown(&places);
        let places = in_turn(places, &watched)
            .into_iter()
            .filter(|(workspace, _)| all || watched.contains(workspace));
        stream::iter(places)
            .for_each_concurrent(CALLS_AT_ONCE, |place| {
                let (livekit, pool, hub) = (&livekit, &pool, &hub);
                async move {
                    let tidied = tokio::time::timeout(CALL_TIME, livekit.tidy(pool, hub, place));
                    match tidied.await {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => tracing::warn!(%error, "a call was not looked at"),
                        Err(_) => tracing::warn!("a call took too long to look at"),
                    }
                }
            })
            .await;
    }
}

#[cfg(test)]
mod tests;
