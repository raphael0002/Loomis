//! WebSocket sync (ADR 0002). Each connection catches up from its cursor (or gets a snapshot),
//! then streams every committed change its member may read, in `sync_id` order.
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use axum::extract::ws::{CloseFrame, Message, WebSocket};
use domain::{
    ChannelId, ChosenStatus, IssueId, ProjectId, Shown, Shows, UserId, WorkspaceId, call_about,
};
use protocol::{
    CallNow, Change, ClientMessage, Envelope, Here, InCall, Mutation, Op, PROTOCOL_VERSION,
    ProtocolError, RejectCode, Row, ServerMessage, StatusOf, TimeZoneRow, WeekApprovalRow, decode,
    decode_row, encode, encode_row,
};
use sqlx::PgPool;
use tokio::{
    sync::{
        Notify, OnceCell, Semaphore,
        broadcast::{self, error::RecvError},
    },
    time::{Instant, MissedTickBehavior},
};
use uuid::Uuid;

use crate::{
    auth,
    calls::{self, Soon},
    chat,
    db::{
        self, DbError, IssueRecord, NotificationRecord, RecurringRecord, TemplateRecord,
        TimeEntryRecord, Tx, ViewRecord,
    },
    history, insights,
    limit::REPORTS,
    mail, moderation, money,
    mutate::{self, MutationError},
    presence::{Board, Limits, Move, Seen, Talk},
    push::{self, PhoneRing, Phones},
    status,
    view::View,
    voice::{self, Access, LiveKit, Place},
};

/// How long work that everyone's workspaces share waits for the writer of one.
const WRITER_WAIT: Duration = Duration::from_secs(3);

/// Committed batches a connection may fall behind by before it is told to reconnect.
const LIVE_BUFFER: usize = 1024;
/// All that is kept of the newest batches, of every workspace together, for those who are behind.
const LIVE_BYTES: usize = 32 * 1024 * 1024;
/// Further behind than this many changes, or than `CURSOR_MAX_AGE`, gets a snapshot.
const SNAPSHOT_GAP: i64 = 10_000;
const CURSOR_MAX_DAYS: i32 = 7;
/// The same in bytes: all of it is held until it is sent.
const SNAPSHOT_GAP_BYTES: i64 = 16 * 1024 * 1024;
/// How many are brought up to date at once by the whole server while it reads their rows, and by
/// one person until they have them. The others wait: after a restart everyone is back at once, so
/// few turns make a long queue, and all of the pool's connections would leave none for writes.
// ponytail: a count, not a sum of bytes; count bytes once one workspace outgrows some 100 MB.
const READERS: usize = 12;
const READERS_PER_USER: usize = 3;
/// Change log rows older than this are pruned nightly, but each project keeps its oldest (the
/// floor `lost_or_found_history` reads). Past `CURSOR_MAX_DAYS`, a client is snapshotted anyway.
pub(crate) const LOG_KEEP_DAYS: i32 = 30;
/// Target payload per frame. A single row can reach ~800 KB and goes alone, under the 1 MiB cap.
const CHUNK_BYTES: usize = 512 * 1024;
/// Every beat: ping the client, re-check the session and reload what the member may read.
const HEARTBEAT: Duration = Duration::from_secs(30);
/// Silence (not even a pong) for this long means the peer is gone.
const IDLE_LIMIT: Duration = Duration::from_secs(75);
/// A peer that stops reading is dropped instead of parking its task.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// Open sockets per user; one more closes their oldest, which is most likely a dead one.
const SOCKETS_PER_USER: usize = 10;
/// Shortest gap between two Insights reports on one connection.
const REPORT_EVERY: Duration = Duration::from_secs(1);
/// Messages one connection may send at once, more than a full offline queue (1,000 writes), and
/// the gap it is held to after that.
const BURST: u32 = 1_200;
const PACE: Duration = Duration::from_millis(10);

/// Live fan-out within this process. The server runs as one process (systemd), so publishing
/// under a per-workspace mutex makes delivery order equal commit order.
pub(crate) struct Hub {
    // ponytail: one entry per workspace ever connected; evict idle ones if workspaces reach
    // the thousands.
    workspaces: Mutex<HashMap<WorkspaceId, Arc<Channel>>>,
    revoked: broadcast::Sender<Uuid>,
    sockets: Mutex<HashMap<UserId, OpenSockets>>,
    readers: Semaphore,
    next_socket: AtomicU64,
    /// When people set their status last.
    // ponytail: not stored, so after a restart of the server a choice made offline before wins
    // over a newer one from before the restart; a column would tell.
    chosen_ms: Mutex<HashMap<UserId, i64>>,
    /// What is committed, for phones; none when they are not notified.
    phones: Option<Phones>,
    /// What carries the calls; none when this server has no voice.
    voice: Option<Arc<LiveKit>>,
    /// Whose calls are to be looked at.
    calls: Arc<Soon>,
    recent: Arc<Recent>,
}

/// The newest batches, up to `LIVE_BYTES`. Only this keeps them: a connection that is still to send
/// one that is gone from here has fallen behind, however many batches that is.
#[derive(Default)]
struct Recent(Mutex<(usize, VecDeque<Batch>)>);

struct Batch {
    bytes: usize,
    _changes: Arc<[Change]>,
}

impl Recent {
    fn keep(&self, changes: Arc<[Change]>) {
        // What cannot be encoded is not sent, and the socket that tries says so.
        let sizes = changes
            .iter()
            .map(|change| encode_row(&change.row).map_or(0, |row| row.len()));
        let bytes = sizes.sum();
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (held, batches) = &mut *kept;
        *held += bytes;
        batches.push_back(Batch {
            bytes,
            _changes: changes,
        });
        while (*held > LIVE_BYTES && batches.len() > 1) || batches.len() > LIVE_BUFFER {
            let Some(oldest) = batches.pop_front() else {
                break;
            };
            *held -= oldest.bytes;
        }
    }
}

/// What one person has open.
struct OpenSockets {
    all: VecDeque<OpenSocket>,
    readers: Arc<Semaphore>,
}

/// An admitted socket's id and the signal that pushes it out.
type OpenSocket = (u64, Arc<Notify>);

/// One admitted socket; dropping it frees the place. `evicted` fires when a newer socket of the
/// same user pushed this one out.
pub(crate) struct Slot {
    hub: Arc<Hub>,
    user: UserId,
    id: u64,
    evicted: Arc<Notify>,
    /// Shared with the other sockets of this person.
    readers: Arc<Semaphore>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut sockets = self
            .hub
            .sockets
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(open) = sockets.get_mut(&self.user) {
            open.all.retain(|(id, _)| *id != self.id);
            if open.all.is_empty() {
                sockets.remove(&self.user);
            }
        }
    }
}

/// What a report covers (`None` for the whole workspace), the cursor it was made at, and it.
type SentReport = (Option<ProjectId>, Option<i64>, ServerMessage);

struct Channel {
    workspace: WorkspaceId,
    phones: Option<Phones>,
    /// How many of its batches may wait for the phones.
    phone_share: Arc<Semaphore>,
    voice: Option<Arc<LiveKit>>,
    calls: Arc<Soon>,
    recent: Arc<Recent>,
    changes: broadcast::Sender<Weak<[Change]>>,
    write: Arc<tokio::sync::Mutex<()>>,
    presence: Board,
    /// Set once `presence` holds what is stored of people.
    loaded: OnceCell<()>,
}

impl Channel {
    /// Tells every socket here, and the phones, what was committed.
    fn publish(&self, changes: Vec<Change>) {
        if changes.is_empty() {
            return;
        }
        let changes: Arc<[Change]> = changes.into();
        if let Some(voice) = &self.voice {
            if changes.iter().any(|change| voice::may_take(&change.row)) {
                voice.watch(self.workspace);
            }
            if changes.iter().any(|change| voice::may_change(&change.row)) {
                voice.look_soon();
                self.calls.look_at(self.workspace);
            }
        }
        if let Some(phones) = &self.phones
            && changes.iter().any(|change| push::may_ring(&change.row))
            && !phones.tell(&self.phone_share, self.workspace, &changes)
        {
            tracing::warn!("too much waits for phones; notifications dropped");
        }
        // No receivers means no one to tell.
        if self.changes.receiver_count() > 0 {
            let batch = Arc::downgrade(&changes);
            self.recent.keep(changes);
            self.changes.send(batch).ok();
        }
    }

    /// Makes every socket here start over, as if it had fallen behind.
    fn resync(&self) {
        self.changes.send(Arc::downgrade(&Arc::from([]))).ok();
    }
}

/// A workspace writer outside the sync socket: holds the lock from before the transaction until
/// after `publish`, like a client mutation does.
pub(crate) struct Writer {
    channel: Arc<Channel>,
    _held: tokio::sync::OwnedMutexGuard<()>,
}

impl Writer {
    /// Call after the commit.
    pub(crate) fn publish(&self, changes: Vec<Change>) {
        self.channel.publish(changes);
    }

    /// The same for changes that may not fit in one message, such as an import's.
    pub(crate) fn publish_in_parts(&self, changes: Vec<Change>) {
        let sized = changes.into_iter().map(|change| {
            // What cannot be encoded is not sent, and the socket that tries says so.
            let size = encode_row(&change.row).map_or(0, |row| row.len());
            (change, size)
        });
        for part in chunks(sized.collect()) {
            self.publish(part);
        }
    }

    /// After a commit that may or may not have landed: every socket here resyncs.
    pub(crate) fn resync(&self) {
        self.channel.resync();
    }
}

impl Hub {
    pub(crate) fn new(phones: Option<Phones>, voice: Option<Arc<LiveKit>>) -> Self {
        Self {
            workspaces: Mutex::new(HashMap::new()),
            revoked: broadcast::channel(LIVE_BUFFER).0,
            sockets: Mutex::new(HashMap::new()),
            readers: Semaphore::new(READERS),
            next_socket: AtomicU64::new(0),
            chosen_ms: Mutex::default(),
            phones,
            voice,
            calls: Arc::default(),
            recent: Arc::default(),
        }
    }

    pub(crate) fn calls(&self) -> &Soon {
        &self.calls
    }

    pub(crate) fn voice(&self) -> Option<&Arc<LiveKit>> {
        self.voice.as_ref()
    }

    /// Admits one more socket for `user`, pushing out their oldest past `SOCKETS_PER_USER`.
    pub(crate) fn admit(self: &Arc<Self>, user: UserId) -> Slot {
        let (id, evicted) = (
            self.next_socket.fetch_add(1, Ordering::Relaxed),
            Arc::new(Notify::new()),
        );
        let mut sockets = self.sockets.lock().unwrap_or_else(PoisonError::into_inner);
        let open = sockets.entry(user).or_insert_with(|| OpenSockets {
            all: VecDeque::new(),
            readers: Arc::new(Semaphore::new(READERS_PER_USER)),
        });
        open.all.push_back((id, Arc::clone(&evicted)));
        if open.all.len() > SOCKETS_PER_USER
            && let Some((_, oldest)) = open.all.pop_front()
        {
            oldest.notify_one();
        }
        Slot {
            hub: Arc::clone(self),
            user,
            id,
            evicted,
            readers: Arc::clone(&open.readers),
        }
    }

    fn channel(&self, workspace: WorkspaceId) -> Arc<Channel> {
        let mut workspaces = self
            .workspaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Arc::clone(workspaces.entry(workspace).or_insert_with(|| {
            Arc::new(Channel {
                workspace,
                phones: self.phones.clone(),
                phone_share: Arc::new(Semaphore::new(push::WAITING_EACH)),
                voice: self.voice.clone(),
                calls: Arc::clone(&self.calls),
                recent: Arc::clone(&self.recent),
                changes: broadcast::channel(LIVE_BUFFER).0,
                write: Arc::new(tokio::sync::Mutex::new(())),
                presence: Board::new(),
                loaded: OnceCell::new(),
            })
        }))
    }

    pub(crate) async fn writer(&self, workspace: WorkspaceId) -> Writer {
        let channel = self.channel(workspace);
        let held = Arc::clone(&channel.write).lock_owned().await;
        Writer {
            channel,
            _held: held,
        }
    }

    /// `writer` for work that everyone's workspaces share: it does not wait long for one of them.
    pub(crate) async fn writer_soon(&self, workspace: WorkspaceId) -> Result<Writer, DbError> {
        tokio::time::timeout(WRITER_WAIT, self.writer(workspace))
            .await
            .map_err(|_| DbError::Busy)
    }

    /// Whose phone stays silent for something new in `workspace`, and who gets no email of it yet.
    pub(crate) async fn unrung(
        &self,
        pool: &PgPool,
        workspace: WorkspaceId,
    ) -> Result<HashSet<UserId>, DbError> {
        let channel = self.known(pool, workspace).await?;
        Ok(channel.presence.unrung(mail::now_ms()))
    }

    /// Whom telling those who are here reaches in `workspace`.
    pub(crate) async fn here(
        &self,
        pool: &PgPool,
        workspace: WorkspaceId,
    ) -> Result<HashSet<UserId>, DbError> {
        let channel = self.known(pool, workspace).await?;
        Ok(channel.presence.here(mail::now_ms()))
    }

    /// Whether `user` appears offline in `workspace`.
    pub(crate) fn hides(&self, workspace: WorkspaceId, user: UserId) -> bool {
        (self.channel(workspace).presence).hides(user, mail::now_ms())
    }

    /// The status `user` has in `workspace`; none when they never set one and never left.
    pub(crate) async fn chosen(
        &self,
        pool: &PgPool,
        workspace: WorkspaceId,
        user: UserId,
    ) -> Result<Option<ChosenStatus>, DbError> {
        let channel = self.known(pool, workspace).await?;
        Ok(channel.presence.known(user))
    }

    /// Tells what anyone in `workspace` set their status to.
    pub(crate) async fn statuses(
        &self,
        pool: &PgPool,
        workspace: WorkspaceId,
    ) -> Result<impl Fn(UserId) -> ChosenStatus, DbError> {
        let channel = self.known(pool, workspace).await?;
        Ok(move |user| channel.presence.chosen(user))
    }

    /// `user` sets their status in `workspace`.
    pub(crate) async fn choose(
        &self,
        pool: &PgPool,
        workspace: WorkspaceId,
        user: UserId,
        chosen: ChosenStatus,
    ) -> Result<(), DbError> {
        let channel = self.known(pool, workspace).await?;
        // Two devices at once: what is stored last is what stands.
        let _held = channel.write.lock().await;
        let now = mail::now_ms();
        let parting = channel.presence.parting(user, &chosen, now);
        let outward = channel.presence.outward(user, &chosen, now);
        status::store(pool, workspace, user, &chosen, &outward, parting).await?;
        channel.presence.choose(user, chosen, now);
        Ok(())
    }

    /// Whether a status that `user` set at `set_ms` counts: not when they set a newer one, on
    /// another device.
    pub(crate) fn takes_status(&self, user: UserId, set_ms: i64) -> bool {
        let chosen_ms = self.chosen_ms.lock();
        let mut chosen_ms = chosen_ms.unwrap_or_else(PoisonError::into_inner);
        let last = chosen_ms.entry(user).or_insert(set_ms);
        *last = set_ms.max(*last);
        *last == set_ms
    }

    /// The workspace's channel, with what is stored of its people in it.
    async fn known(&self, pool: &PgPool, workspace: WorkspaceId) -> Result<Arc<Channel>, DbError> {
        let channel = self.channel(workspace);
        let load = async || {
            let people = status::load(pool, workspace).await?;
            channel.presence.load(people, mail::now_ms());
            Ok::<_, DbError>(())
        };
        channel.loaded.get_or_try_init(load).await?;
        Ok(channel)
    }

    /// Tells every workspace whose status changed. Returns whose last device left, and when they
    /// were last at one.
    pub(crate) fn tick(&self) -> Vec<(WorkspaceId, Vec<(UserId, i64)>)> {
        self.each_board(|presence| presence.tick(mail::now_ms()))
    }

    /// When everyone who is here was last at a device.
    pub(crate) fn present(&self) -> Vec<(WorkspaceId, Vec<(UserId, i64)>)> {
        self.each_board(|presence| presence.present(mail::now_ms()))
    }

    fn each_board<T>(&self, of: impl Fn(&Board) -> Vec<T>) -> Vec<(WorkspaceId, Vec<T>)> {
        let workspaces = self
            .workspaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        workspaces
            .values()
            .map(|channel| (channel.workspace, of(&channel.presence)))
            .filter(|(_, found)| !found.is_empty())
            .collect()
    }

    /// The voice channel of each person in `workspace` who is in one.
    pub(crate) fn talking(&self, workspace: WorkspaceId) -> HashMap<UserId, ChannelId> {
        let talking = self.channel(workspace).presence.talking().into_iter();
        talking
            .filter_map(|(user, talk)| Some((user, talk.channel?)))
            .collect()
    }

    /// How everyone in `workspace` is who is in a call.
    pub(crate) fn in_calls_of(&self, workspace: WorkspaceId) -> HashMap<UserId, InCall> {
        self.channel(workspace).presence.everyone_in_calls()
    }

    /// The channels to whose call someone may still return who lost the connection.
    pub(crate) fn awaited(&self, workspace: WorkspaceId) -> HashSet<ChannelId> {
        self.channel(workspace).presence.awaited()
    }

    /// When the call that goes on in a channel began.
    pub(crate) fn began(&self, workspace: WorkspaceId, channel: ChannelId) -> Option<i64> {
        let calls = self.channel(workspace).presence.calls(Some(channel));
        calls.first()?.began_ms
    }

    /// Tells the devices of `user` how the rings stand.
    pub(crate) fn tell_rings(&self, workspace: WorkspaceId, user: UserId) {
        self.channel(workspace).presence.ring(user);
    }

    /// Rings phones, and stops them.
    pub(crate) fn ring_phones(&self, workspace: WorkspaceId, rings: Vec<PhoneRing>) {
        if let Some(phones) = &self.phones
            && !rings.is_empty()
            && !phones.ring(workspace, rings)
        {
            tracing::warn!("too much waits for phones; rings dropped");
        }
    }

    /// Takes someone off the list of who is in `channel`'s call; with `since_ms` only if they were
    /// there all the time since. Whether they were.
    pub(crate) fn take_out(
        &self,
        (workspace, channel): Place,
        user: UserId,
        since_ms: Option<i64>,
    ) -> bool {
        let presence = &self.channel(workspace).presence;
        let there = presence.take_out(user, channel, since_ms);
        self.calls.look_at(workspace);
        there
    }

    /// Shows everyone in `channel` what moderators took from someone in its call.
    pub(crate) fn limit(&self, (workspace, channel): Place, user: UserId, limits: Limits) {
        self.channel(workspace)
            .presence
            .limit(user, channel, limits);
    }

    /// Shows everyone in `channel` what someone shows in its call.
    pub(crate) fn show(&self, (workspace, channel): Place, user: UserId, shows: Shows) {
        self.channel(workspace).presence.show(user, channel, shows);
    }

    /// Asks someone's app to go from one call to another; since when they are in the first, or
    /// `None` when their app would not understand.
    pub(crate) fn send_on(
        &self,
        (workspace, from): Place,
        to: ChannelId,
        user: UserId,
        by: UserId,
    ) -> Option<i64> {
        self.channel(workspace)
            .presence
            .send_on(user, (from, to), by)
    }

    /// How many people are in calls, over all workspaces.
    pub(crate) fn in_calls(&self) -> usize {
        let workspaces = self
            .workspaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        workspaces
            .values()
            .map(|channel| channel.presence.talking().len())
            .sum()
    }

    /// Closes every socket opened with `session`.
    pub(crate) fn revoke(&self, session: Uuid) {
        // No receivers means no open sockets; nothing to close.
        self.revoked.send(session).ok();
    }
}

#[derive(Debug, thiserror::Error)]
enum SyncError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error("socket: {0}")]
    Socket(#[from] axum::Error),
    #[error("peer stopped reading")]
    Stalled,
    #[error(transparent)]
    Readers(#[from] tokio::sync::AcquireError),
}

impl From<sqlx::Error> for SyncError {
    fn from(error: sqlx::Error) -> Self {
        Self::Db(error.into())
    }
}

/// How a connection ends.
enum End {
    /// The client left or the socket broke; nothing more to say.
    Gone,
    Close(u16, &'static str),
}

const CLOSE_POLICY: u16 = 1008;
const CLOSE_UNSUPPORTED: u16 = 1003;
const CLOSE_PROTOCOL: u16 = 1002;
const CLOSE_INTERNAL: u16 = 1011;
const CLOSE_TRY_AGAIN: u16 = 1013;
const CLOSE_GOING_AWAY: u16 = 1001;
/// Application range (4000-4999): the client backs off and retries, as for any unknown code.
const CLOSE_TOO_MANY: u16 = 4029;

pub(crate) struct Connection {
    pool: PgPool,
    hub: Arc<Hub>,
    workspace: WorkspaceId,
    session: Uuid,
    user: UserId,
    view: View,
    /// Highest `sync_id` the client has been brought up to; `None` until its `Hello`.
    cursor: Option<i64>,
    slot: Slot,
    /// The issue this client last said it has open.
    looking: Option<IssueId>,
    /// Who this client was last told looks at what; absent means nothing.
    told: HashMap<UserId, IssueId>,
    /// Its app knows every status; one of version 0.2 only who is online or away.
    knows_statuses: bool,
    /// The status this client was last told each person has; absent means offline.
    statuses: HashMap<UserId, Shown>,
    /// It was told that whoever it does not know of is offline.
    whole: bool,
    /// Which voice channel this client was last told each person is in; absent means none.
    voices: HashMap<UserId, ChannelId>,
    /// How this client was last told each person is in their call.
    how: HashMap<UserId, InCall>,
    /// The calls this client was last told of.
    calls: HashMap<ChannelId, CallNow>,
    /// When this client was last sent a report, to pace the next.
    reported: Option<Instant>,
    /// When the messages so far would have ended, sent one every `PACE`.
    paid: Instant,
    /// The last report sent: what it covers, the cursor it was made at, and the answer. A report
    /// is only as fresh as the rows, so the same cursor gets the same answer without the work.
    report: Option<SentReport>,
}

impl Drop for Connection {
    // Also when the task is cancelled mid-await, so no one is left looking forever.
    fn drop(&mut self) {
        let presence = &self.hub.channel(self.workspace).presence;
        let talked = presence.talks_at(self.slot.id, self.user).is_some();
        presence.leave(self.slot.id, self.user, mail::now_ms());
        if talked {
            self.hub.calls.look_at(self.workspace);
        }
    }
}

impl Connection {
    pub(crate) fn new(
        pool: PgPool,
        hub: Arc<Hub>,
        workspace: WorkspaceId,
        session: Uuid,
        user: UserId,
        view: View,
    ) -> Self {
        Self {
            slot: hub.admit(user),
            pool,
            hub,
            workspace,
            session,
            user,
            view,
            cursor: None,
            looking: None,
            told: HashMap::new(),
            knows_statuses: false,
            statuses: HashMap::new(),
            whole: false,
            voices: HashMap::new(),
            how: HashMap::new(),
            calls: HashMap::new(),
            reported: None,
            paid: Instant::now(),
            report: None,
        }
    }

    pub(crate) async fn run(mut self, mut socket: WebSocket) {
        let end = match self.serve(&mut socket).await {
            Ok(end) => end,
            Err(SyncError::Socket(_) | SyncError::Stalled) => End::Gone,
            Err(error) => {
                tracing::error!(%error, "sync connection failed");
                End::Close(CLOSE_INTERNAL, "internal error")
            }
        };
        // Signed out or no longer a member: not in a call either.
        if matches!(end, End::Close(CLOSE_POLICY, _)) {
            self.end_call();
        }
        if let End::Close(code, reason) = end {
            let frame = CloseFrame {
                code,
                reason: reason.into(),
            };
            // The client may already be gone; there is no one left to tell.
            tokio::time::timeout(SEND_TIMEOUT, socket.send(Message::Close(Some(frame))))
                .await
                .ok();
        }
    }

    async fn serve(&mut self, socket: &mut WebSocket) -> Result<End, SyncError> {
        let channel = self.hub.known(&self.pool, self.workspace).await?;
        // Subscribe before reading anything, so no commit falls between catch-up and live.
        let mut live = channel.changes.subscribe();
        let mut revoked = self.hub.revoked.subscribe();
        let mut moves = channel.presence.subscribe();
        if !self.session_live().await? {
            return Ok(End::Close(CLOSE_POLICY, "signed out"));
        }
        let mut heartbeat = tokio::time::interval_at(Instant::now() + HEARTBEAT, HEARTBEAT);
        heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut heard = Instant::now();
        let evicted = Arc::clone(&self.slot.evicted);
        loop {
            let end = tokio::select! {
                // What others changed goes out before the next message is taken: someone who comes
                // back with a full queue would fall behind them, and see none of it finish.
                biased;
                () = evicted.notified() => Some(End::Close(CLOSE_TOO_MANY, "too many connections")),
                session = revoked.recv() => match session {
                    Ok(session) if session != self.session => None,
                    Err(RecvError::Lagged(_)) if self.session_live().await? => None,
                    Ok(_) | Err(_) => Some(End::Close(CLOSE_POLICY, "signed out")),
                },
                _ = heartbeat.tick() => self.beat(socket, heard).await?,
                batch = live.recv() => match batch {
                    Ok(batch) => match batch.upgrade() {
                        Some(batch) => self.forward(socket, &batch).await?,
                        None => Some(End::Close(CLOSE_TRY_AGAIN, "fell behind")),
                    },
                    Err(RecvError::Lagged(_)) => Some(End::Close(CLOSE_TRY_AGAIN, "fell behind")),
                    Err(RecvError::Closed) => Some(End::Gone),
                },
                seen = moves.recv() => match seen {
                    Ok(news) => {
                        self.pass_on(socket, news).await?;
                        None
                    }
                    Err(RecvError::Lagged(_)) => {
                        self.tell_chosen(socket, &channel).await?;
                        self.retell(socket, &channel).await?;
                        None
                    }
                    Err(RecvError::Closed) => Some(End::Gone),
                },
                incoming = socket.recv() => match incoming {
                    Some(Ok(message)) => {
                        let end = self.receive(socket, &channel, message).await?;
                        // The time an answer took, a whole picture on a slow line say, is not
                        // silence of theirs.
                        heard = Instant::now();
                        end
                    }
                    Some(Err(_)) | None => Some(End::Gone),
                },
            };
            if let Some(end) = end {
                return Ok(end);
            }
        }
    }

    /// A session lives until revoked or until its refresh token expires; the client rotates
    /// access tokens without reconnecting.
    async fn session_live(&self) -> Result<bool, SyncError> {
        let live = sqlx::query_scalar!(
            r#"SELECT 1 AS "live!" FROM sessions
               WHERE id = $1 AND revoked_at IS NULL AND refresh_expires_at > now()"#,
            self.session
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(live.is_some())
    }

    async fn beat(
        &mut self,
        socket: &mut WebSocket,
        heard: Instant,
    ) -> Result<Option<End>, SyncError> {
        if heard.elapsed() > IDLE_LIMIT {
            return Ok(Some(End::Close(CLOSE_GOING_AWAY, "idle")));
        }
        if !self.session_live().await? {
            return Ok(Some(End::Close(CLOSE_POLICY, "signed out")));
        }
        if let Some(end) = self.refresh_view(socket).await? {
            return Ok(Some(end));
        }
        send_message(socket, Message::Ping(Vec::new().into())).await?;
        Ok(None)
    }

    /// Re-reads what the member may see and, where that no longer fits the client's copy, sends a
    /// snapshot. Whoever reloads the view must do both: the next one finds nothing changed.
    async fn refresh_view(&mut self, socket: &mut WebSocket) -> Result<Option<End>, SyncError> {
        let before = (self.view.reach(), self.view.channel_reach());
        let access = self.view.access();
        let managed = self.view.managed();
        let moderated = self.view.moderated();
        if !self.reload_view().await? {
            return Ok(Some(End::Close(CLOSE_POLICY, "membership ended")));
        }
        self.check_call().await?;
        let Some(cursor) = self.cursor else {
            return Ok(None);
        };
        // What this client may learn about others changed with its access.
        let channel = self.hub.channel(self.workspace);
        self.retell(socket, &channel).await?;
        // A project that is new to them brings its own rows; one they knew only a snapshot fits.
        let now = self.view.managed();
        let lead_moved =
            (managed.symmetric_difference(&now)).any(|project| before.0.contains(project));
        // Money, people, invitations and bans come or go whole with a role: only a snapshot is
        // right.
        if access != self.view.access()
            || moderated != self.view.moderated()
            || lead_moved
            || self.lost_or_found_history(&before, cursor).await?
        {
            return self.catch_up(socket, None).await;
        }
        Ok(None)
    }

    /// Takes the member out of the call they are in from here, once they may not be there.
    async fn check_call(&self) -> Result<(), SyncError> {
        let channel = self.hub.channel(self.workspace);
        if let Some(place) = channel.presence.talks_at(self.slot.id, self.user)
            && self.may_talk(place).await?.is_none()
        {
            self.end_call();
        }
        Ok(())
    }

    /// What the member may do in the call of `channel`; `None` when they may not be there.
    async fn may_talk(&self, channel: ChannelId) -> Result<Option<Access>, SyncError> {
        let Some(voice) = &self.hub.voice else {
            return Ok(None);
        };
        // Taken out, which their app may not have noticed: only a new pass brings them back.
        if voice.is_barred((self.workspace, channel), self.user) {
            return Ok(None);
        }
        let mut tx = db::begin_read(&self.pool, self.workspace).await?;
        let access = voice::access(&mut tx, self.user, Some(self.session), channel).await?;
        tx.commit().await?;
        Ok(access)
    }

    fn end_call(&self) {
        let presence = &self.hub.channel(self.workspace).presence;
        let place = presence.talks_at(self.slot.id, self.user);
        if let (Some(voice), Some(place)) = (&self.hub.voice, place) {
            presence.talk(self.slot.id, self.user, None);
            self.hub.calls.look_at(self.workspace);
            voice.put_out((self.workspace, place), self.user);
        }
    }

    /// Re-reads what the member may see; `false` when they are no longer an active member.
    async fn reload_view(&mut self) -> Result<bool, SyncError> {
        let mut tx = db::begin_read(&self.pool, self.workspace).await?;
        let view = View::load(&mut tx, self.user, Some(self.session)).await?;
        tx.commit().await?;
        Ok(view.map(|view| self.view = view).is_some())
    }

    async fn receive(
        &mut self,
        socket: &mut WebSocket,
        channel: &Channel,
        message: Message,
    ) -> Result<Option<End>, SyncError> {
        let bytes = match message {
            Message::Binary(bytes) => bytes,
            Message::Text(_) => return Ok(Some(End::Close(CLOSE_UNSUPPORTED, "binary only"))),
            Message::Close(_) => return Ok(Some(End::Gone)),
            Message::Ping(_) | Message::Pong(_) => return Ok(None),
        };
        let wait = hold(&mut self.paid, Instant::now());
        // A timer rounds up to a millisecond, even for nothing.
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        let envelope = match decode::<ClientMessage>(&bytes) {
            Ok(envelope) => envelope,
            // ADR 0005: the version is read before the body, so the reply names the envelope.
            Err(ProtocolError::UnsupportedVersion { id, .. }) => {
                let reply = ServerMessage::Reject {
                    mutation: id,
                    code: RejectCode::VersionTooOld,
                };
                send(socket, reply).await?;
                return Ok(Some(End::Close(CLOSE_PROTOCOL, "unsupported version")));
            }
            Err(_) => return Ok(Some(End::Close(CLOSE_PROTOCOL, "malformed message"))),
        };
        match envelope.body {
            // One catch-up per connection: each can load a whole workspace.
            ClientMessage::Hello { .. } if self.cursor.is_some() => {
                Ok(Some(End::Close(CLOSE_POLICY, "one hello per connection")))
            }
            ClientMessage::Hello { last_sync_id, here } => {
                self.hello(socket, last_sync_id, here).await
            }
            ClientMessage::Mutate(mutation) => {
                let reply = self.mutate(channel, mutation).await?;
                send(socket, reply).await?;
                Ok(None)
            }
            ClientMessage::LoadInsights { project } => {
                // A report reads a whole project, so one connection gets at most one a second;
                // a burst of changes to a watched project costs one report a second.
                if let Some(last) = self.reported {
                    tokio::time::sleep_until(last + REPORT_EVERY).await;
                }
                // Nothing changed since the last report: the same answer, without the work.
                if let Some((was, cursor, reply)) = &self.report
                    && *was == project
                    && *cursor == self.cursor
                {
                    let reply = reply.clone();
                    self.reported = Some(Instant::now());
                    send(socket, reply).await?;
                    return Ok(None);
                }
                let Some(_turn) = REPORTS.take(self.user).await else {
                    return Ok(Some(End::Close(CLOSE_TRY_AGAIN, "too many reports")));
                };
                let mut tx = db::begin_read(&self.pool, self.workspace).await?;
                // They may have lost a right while they waited.
                let view = View::load(&mut tx, self.user, Some(self.session)).await?;
                let Some(view) = view else {
                    return Ok(Some(End::Close(CLOSE_TRY_AGAIN, "no longer a member")));
                };
                let reply = insights::load(&mut tx, &view, project).await?;
                tx.commit().await?;
                self.reported = Some(Instant::now());
                self.report = Some((project, self.cursor, reply.clone()));
                send(socket, reply).await?;
                Ok(None)
            }
            ask @ (ClientMessage::LoadHistory { .. } | ClientMessage::LoadMessages { .. }) => {
                self.load(socket, ask).await
            }
            ClientMessage::Presence { viewing } => {
                self.look_at(channel, viewing).await?;
                Ok(None)
            }
            ClientMessage::Typing {
                channel: place,
                thread,
            } => {
                if self.view.posts_in(place) {
                    let now = mail::now_ms();
                    channel.presence.types(self.user, place, thread, now);
                }
                Ok(None)
            }
            ClientMessage::Here(here) => {
                self.is_here(channel, here);
                Ok(None)
            }
            ClientMessage::SetStatus { status, age_ms } => {
                self.set_status(status, age_ms).await?;
                self.tell_chosen(socket, channel).await?;
                Ok(None)
            }
            told @ (ClientMessage::Voice { .. }
            | ClientMessage::CallState { .. }
            | ClientMessage::CallAbout { .. }) => {
                self.told_of_call(channel, told).await?;
                Ok(None)
            }
            // From newer clients.
            ClientMessage::Unknown => Ok(None),
        }
    }

    /// The app says which call it is in, how, or what the call is about.
    async fn told_of_call(&self, channel: &Channel, told: ClientMessage) -> Result<(), SyncError> {
        match told {
            ClientMessage::Voice { channel: place } => {
                // Asked anew: `self.view` may not know yet the channel they just made.
                let place = match place {
                    Some(place) => self
                        .may_talk(place)
                        .await?
                        .map(|access| (place, access.limits)),
                    None => None,
                };
                let ended = channel.presence.talk(self.slot.id, self.user, place);
                self.hub.calls.look_at(self.workspace);
                if let (Some(voice), Some(ended)) = (&self.hub.voice, ended) {
                    voice.put_out((self.workspace, ended), self.user);
                }
            }
            ClientMessage::CallState { muted, sound_off } => {
                (channel.presence).tell(self.slot.id, self.user, muted, sound_off);
            }
            ClientMessage::CallAbout {
                channel: place,
                about,
            } => {
                if let Ok(about) = call_about(&about)
                    && self
                        .may_talk(place)
                        .await?
                        .is_some_and(|access| access.speaks)
                {
                    channel.presence.set_about(place, about);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Answers with a page of an issue's history or of messages, as the member may read them at
    /// this moment: `self.view` may not know yet that they were removed. It stays as it is, as
    /// only `refresh_view` can tell the client what changed.
    async fn load(
        &self,
        socket: &mut WebSocket,
        ask: ClientMessage,
    ) -> Result<Option<End>, SyncError> {
        let mut tx = db::begin_read(&self.pool, self.workspace).await?;
        let Some(view) = View::load(&mut tx, self.user, Some(self.session)).await? else {
            return Ok(Some(End::Close(CLOSE_POLICY, "membership ended")));
        };
        let reply = match ask {
            ClientMessage::LoadHistory { issue, before } => {
                Some(history::load(&mut tx, &view, issue, before).await?)
            }
            ClientMessage::LoadMessages { scope, before } => {
                chat::load(&mut tx, &view, scope, before).await?
            }
            _ => None,
        };
        tx.commit().await?;
        if let Some(reply) = reply {
            send(socket, reply).await?;
        }
        Ok(None)
    }

    /// Where this socket's person looks now; an issue they cannot see counts as nothing.
    async fn look_at(
        &mut self,
        channel: &Channel,
        viewing: Option<IssueId>,
    ) -> Result<(), SyncError> {
        if viewing == self.looking {
            return Ok(());
        }
        self.looking = viewing;
        let viewing = match viewing {
            Some(issue) => {
                let mut tx = db::begin_read(&self.pool, self.workspace).await?;
                let project = sqlx::query_scalar!(
                    "SELECT project_id FROM issues WHERE id = $1",
                    issue.as_uuid()
                )
                .fetch_optional(&mut *tx)
                .await?;
                tx.commit().await?;
                project
                    .map(ProjectId::from_uuid)
                    .filter(|&project| self.view.sees_project(project))
                    .map(|project| (issue, project))
            }
            None => None,
        };
        channel.presence.set(
            self.slot.id,
            Seen {
                user: self.user,
                viewing,
            },
        );
        Ok(())
    }

    /// Tells the client what someone else just did, once it has caught up, as far as it may know.
    async fn pass_on(&mut self, socket: &mut WebSocket, moved: Move) -> Result<(), SyncError> {
        match moved {
            Move::Looks(seen) => self.relay(socket, seen).await,
            Move::Statuses(changed) => {
                let changed = changed.iter().cloned();
                self.relay_statuses(socket, changed.collect(), false).await
            }
            Move::Settled if self.cursor.is_some() => {
                let channel = self.hub.channel(self.workspace);
                self.tell_statuses(socket, &channel).await
            }
            Move::Chosen(user) if user == self.user && self.cursor.is_some() => {
                let channel = self.hub.channel(self.workspace);
                self.tell_chosen(socket, &channel).await
            }
            Move::Rings(user) if user == self.user => self.tell_rings(socket).await,
            Move::Settled | Move::Chosen(_) | Move::Rings(_) => Ok(()),
            Move::Types {
                user,
                channel,
                thread,
            } => {
                let told = self.cursor.is_some() && user != self.user;
                if !told || !self.view.sees_channel(channel) {
                    return Ok(());
                }
                let typing = ServerMessage::Typing {
                    channel,
                    thread,
                    user,
                };
                send(socket, typing).await
            }
            Move::Talks(talk) => self.relay_voice(socket, talk).await,
            Move::How(user) => self.relay_how(socket, user).await,
            Move::Call(channel) => self.relay_call(socket, channel).await,
            Move::Moved {
                socket: of,
                from,
                to,
                by,
            } => {
                if of != self.slot.id {
                    return Ok(());
                }
                send(socket, ServerMessage::Moved { from, to, by }).await
            }
        }
    }

    /// Tells the client what rings for its person and whom they ring. Only once it caught up, as a
    /// ring names a channel.
    async fn tell_rings(&self, socket: &mut WebSocket) -> Result<(), SyncError> {
        if self.cursor.is_none() || self.hub.voice.is_none() {
            return Ok(());
        }
        let mut tx = db::begin_read(&self.pool, self.workspace).await?;
        let rings = calls::rings_of(&mut tx, self.user).await?;
        tx.commit().await?;
        send(socket, ServerMessage::Rings(rings)).await
    }

    /// Tells the client which voice channel someone is in, when that changed for it; one it may
    /// not read is none.
    async fn relay_voice(
        &mut self,
        socket: &mut WebSocket,
        Talk { user, channel }: Talk,
    ) -> Result<(), SyncError> {
        let channel = channel.filter(|&channel| self.view.sees_channel(channel));
        if self.cursor.is_none() || self.voices.get(&user).copied() == channel {
            return Ok(());
        }
        match channel {
            Some(channel) => self.voices.insert(user, channel),
            None => self.voices.remove(&user),
        };
        // An app forgets how someone was in a call with the call.
        self.how.remove(&user);
        send(socket, ServerMessage::Voice { user, channel }).await
    }

    /// Tells the client how someone is in their call, when that changed for it and it knows that
    /// they are in it.
    async fn relay_how(&mut self, socket: &mut WebSocket, user: UserId) -> Result<(), SyncError> {
        let now = self.hub.channel(self.workspace).presence.in_call(user);
        let known = self.voices.get(&user);
        let Some(now) = now.filter(|now| known == Some(&now.channel)) else {
            return Ok(());
        };
        if self.how.insert(user, now) == Some(now) {
            return Ok(());
        }
        send(socket, ServerMessage::InCall(now)).await
    }

    /// Tells the client when `channel`'s call began and what it is about, or that it is over, when
    /// that changed for it.
    async fn relay_call(
        &mut self,
        socket: &mut WebSocket,
        channel: ChannelId,
    ) -> Result<(), SyncError> {
        let now = (self.hub.channel(self.workspace).presence)
            .calls(Some(channel))
            .pop()
            .filter(|_| self.view.sees_channel(channel));
        if self.cursor.is_none() || self.calls.get(&channel) == now.as_ref() {
            return Ok(());
        }
        let told = if let Some(now) = now {
            self.calls.insert(channel, now.clone());
            now
        } else {
            self.calls.remove(&channel);
            CallNow {
                channel,
                began_ms: None,
                about: String::new(),
            }
        };
        send(socket, ServerMessage::Call(told)).await
    }

    /// Records whether this person is at this device.
    fn is_here(&self, channel: &Channel, here: Here) {
        let (id, now) = (self.slot.id, mail::now_ms());
        (channel.presence).set_here(id, self.session, self.user, here, now);
    }

    /// Sets this person's status as they chose it `age_ms` ago; what cannot be changes nothing.
    async fn set_status(&self, status: ChosenStatus, age_ms: u64) -> Result<(), DbError> {
        let now = mail::now_ms();
        let Ok(chosen) = status.checked(now) else {
            return Ok(());
        };
        let set_ms = now.saturating_sub_unsigned(age_ms);
        let (pool, hub) = (&self.pool, &self.hub);
        status::choose(pool, hub, self.workspace, self.user, chosen, set_ms).await
    }

    /// Tells the client what its person set their status to.
    async fn tell_chosen(
        &self,
        socket: &mut WebSocket,
        channel: &Channel,
    ) -> Result<(), SyncError> {
        if !self.knows_statuses {
            return Ok(());
        }
        let status = channel.presence.chosen(self.user);
        send(socket, ServerMessage::Chosen { status }).await
    }

    /// Tells the client the `people` whose status changed for it, in one message; someone it may
    /// not know about is offline. `whole` when whoever is missing is offline too.
    async fn relay_statuses(
        &mut self,
        socket: &mut WebSocket,
        people: Vec<(UserId, Shown)>,
        whole: bool,
    ) -> Result<(), SyncError> {
        if self.cursor.is_none() {
            return Ok(());
        }
        let mut changed = Vec::new();
        for (user, shown) in people {
            let sees = user == self.user || self.view.sees_online(user);
            let status = if sees { shown } else { Shown::default() };
            let before = if status == Shown::default() {
                self.statuses.remove(&user)
            } else {
                self.statuses.insert(user, status.clone())
            };
            let before = before.unwrap_or_default();
            let same = if self.knows_statuses {
                before == status
            } else {
                user == self.user || before.presence.plain() == status.presence.plain()
            };
            if !same {
                changed.push(StatusOf { user, status });
            }
        }
        if self.knows_statuses {
            if whole {
                let statuses = self.statuses.iter();
                changed = statuses
                    .map(|(&user, status)| StatusOf {
                        user,
                        status: status.clone(),
                    })
                    .collect();
            }
            if whole || !changed.is_empty() {
                let people = changed;
                send(socket, ServerMessage::Statuses { people, whole }).await?;
            }
            return Ok(());
        }
        for StatusOf { user, status } in changed {
            let online = status.presence.plain();
            send(socket, ServerMessage::Online { user, online }).await?;
        }
        Ok(())
    }

    /// Brings the client's picture of everyone's status up to date.
    async fn tell_statuses(
        &mut self,
        socket: &mut WebSocket,
        channel: &Channel,
    ) -> Result<(), SyncError> {
        let (mut now, settled) = channel.presence.statuses();
        if settled {
            for user in self.statuses.keys() {
                now.entry(*user).or_default();
            }
        }
        let whole = settled && !std::mem::replace(&mut self.whole, settled);
        (self.relay_statuses(socket, now.into_iter().collect(), whole)).await
    }

    /// Tells the client where someone else looks, once it has caught up, and only when that
    /// changed for it: a move it may not see is not news.
    async fn relay(&mut self, socket: &mut WebSocket, seen: Seen) -> Result<(), SyncError> {
        if self.cursor.is_none() || seen.user == self.user {
            return Ok(());
        }
        let viewing = if self.view.sees_online(seen.user) {
            seen.told(|project| self.view.sees_project(project))
        } else {
            None
        };
        if self.told.get(&seen.user).copied() == viewing {
            return Ok(());
        }
        match viewing {
            Some(issue) => self.told.insert(seen.user, issue),
            None => self.told.remove(&seen.user),
        };
        send(
            socket,
            ServerMessage::Presence {
                user: seen.user,
                viewing,
            },
        )
        .await
    }

    /// Brings the client's picture of who is online, looks at what and is in which call up to
    /// date, after it caught up or missed moves.
    async fn retell(&mut self, socket: &mut WebSocket, channel: &Channel) -> Result<(), SyncError> {
        let current = channel.presence.current();
        let gone: Vec<UserId> = self
            .told
            .keys()
            .filter(|user| !current.contains_key(user))
            .copied()
            .collect();
        for user in gone {
            self.relay(
                socket,
                Seen {
                    user,
                    viewing: None,
                },
            )
            .await?;
        }
        for seen in current.into_values() {
            self.relay(socket, seen).await?;
        }
        self.tell_statuses(socket, channel).await?;
        let talking = channel.presence.talking();
        let known = self.voices.keys().chain(talking.keys()).copied();
        for user in known.collect::<HashSet<_>>() {
            let talk = talking.get(&user).copied().unwrap_or(Talk {
                user,
                channel: None,
            });
            self.relay_voice(socket, talk).await?;
            self.relay_how(socket, user).await?;
        }
        let going = channel.presence.calls(None);
        let going = going.into_iter().map(|call| call.channel);
        let known: HashSet<_> = self.calls.keys().copied().chain(going).collect();
        for channel in known {
            self.relay_call(socket, channel).await?;
        }
        self.tell_rings(socket).await
    }

    async fn mutate(
        &self,
        channel: &Channel,
        mutation: Mutation,
    ) -> Result<ServerMessage, SyncError> {
        let id = mutation.id;
        if self.hub.voice.is_none() && matches!(mutation.op, Op::CreateChannel { voice: true, .. })
        {
            return Ok(ServerMessage::Reject {
                mutation: id,
                code: RejectCode::Invalid,
            });
        }
        // Held across commit and publish: publish order is commit order.
        let write = channel.write.lock().await;
        match mutate::apply_live(
            &self.hub,
            &self.pool,
            self.workspace,
            self.user,
            Some(self.session),
            mutation,
        )
        .await
        {
            Ok(applied) => {
                for session in applied.signed_out {
                    self.hub.revoke(session);
                }
                channel.publish(applied.changes);
                // Let go first: two people with the same workspaces would wait on each other.
                drop(write);
                if applied.renamed {
                    let here = Some(self.workspace);
                    auth::announce(&self.pool, &self.hub, self.user, here).await;
                }
                Ok(ServerMessage::Ack {
                    mutation: id,
                    sync_id: applied.sync_id,
                })
            }
            Err(MutationError::Rejected(code)) => Ok(ServerMessage::Reject { mutation: id, code }),
            Err(MutationError::Db(error)) if error.permanent() => {
                // Retrying would fail the same way, forever: refuse it so the client undoes it.
                tracing::warn!(%error, "the database refused a mutation");
                Ok(ServerMessage::Reject {
                    mutation: id,
                    code: RejectCode::Invalid,
                })
            }
            Err(MutationError::Db(error)) => {
                // A failed commit may still have committed; without a publish, other sockets
                // would skip that change.
                channel.resync();
                Err(error.into())
            }
        }
    }

    async fn forward(
        &mut self,
        socket: &mut WebSocket,
        batch: &[Change],
    ) -> Result<Option<End>, SyncError> {
        let Some(last) = batch.last() else {
            return Ok(Some(End::Close(CLOSE_TRY_AGAIN, "resync")));
        };
        if self.cursor.is_none_or(|cursor| last.sync_id <= cursor) {
            return Ok(None);
        }
        if self.view.outdated_by(batch)
            && let Some(end) = self.refresh_view(socket).await?
        {
            return Ok(Some(end));
        }
        let archives = |change: &Change| matches!(&change.row, Row::Channel(row) if row.archived);
        if batch.iter().any(archives) {
            self.check_call().await?;
        }
        // A snapshot just sent may hold this batch already.
        let Some(cursor) = self.cursor.filter(|&cursor| cursor < last.sync_id) else {
            return Ok(None);
        };
        let mut changes = Vec::new();
        for change in batch.iter().filter(|change| change.sync_id > cursor) {
            if self.keeps_back(&change.row) {
                continue;
            }
            if let Some(row) = self.view.shown(change.row.clone()) {
                let (sync_id, size) = (change.sync_id, encode_row(&row)?.len());
                changes.push((Change { sync_id, row }, size));
            }
        }
        self.cursor = Some(last.sync_id);
        if !changes.is_empty() {
            send_delta(socket, changes, last.sync_id).await?;
        }
        Ok(None)
    }

    /// Whether `row`, as it happens, would show that someone who appears offline is reading. They are
    /// seen to have read it with the next they read.
    fn keeps_back(&self, row: &Row) -> bool {
        let Row::ChannelRead(read) = row else {
            return false;
        };
        let presence = &self.hub.channel(self.workspace).presence;
        read.user != self.user && presence.hides(read.user, mail::now_ms())
    }

    /// Whether the member lost a project or a channel, or gained one with changes from before
    /// `cursor`: either way their copy is wrong and only a snapshot fixes it. One created after
    /// `cursor` streams in whole.
    async fn lost_or_found_history(
        &self,
        (projects, channels): &(HashSet<ProjectId>, HashSet<ChannelId>),
        cursor: i64,
    ) -> Result<bool, SyncError> {
        let (reach, channel_reach) = (self.view.reach(), self.view.channel_reach());
        if !projects.is_subset(&reach) || !channels.is_subset(&channel_reach) {
            return Ok(true);
        }
        let gained: Vec<Uuid> = reach.difference(projects).map(|p| p.as_uuid()).collect();
        let joined: Vec<Uuid> = channel_reach
            .difference(channels)
            .map(|c| c.as_uuid())
            .collect();
        if gained.is_empty() && joined.is_empty() {
            return Ok(false);
        }
        let mut tx = db::begin_read(&self.pool, self.workspace).await?;
        let oldest = sqlx::query_scalar!(
            "SELECT min(sync_id) FROM change_log WHERE project_id = ANY($1)",
            &gained
        )
        .fetch_one(&mut *tx)
        .await?;
        let new = sqlx::query_scalar!(
            r#"SELECT count(*) AS "new!" FROM change_log
               WHERE sync_id > $1 AND entity = 'channel' AND op = 'insert'
                 AND entity_id = ANY($2)"#,
            cursor,
            &joined
        )
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        let streamed = usize::try_from(new).is_ok_and(|new| new == joined.len());
        Ok(!streamed || oldest.is_some_and(|oldest| oldest <= cursor))
    }

    async fn hello(
        &mut self,
        socket: &mut WebSocket,
        cursor: i64,
        here: Option<Here>,
    ) -> Result<Option<End>, SyncError> {
        self.knows_statuses = here.is_some();
        let channel = self.hub.channel(self.workspace);
        status::bring(&self.pool, &self.hub, self.workspace, self.user).await?;
        // Before what they missed, which must not sound when they are not to be disturbed.
        self.tell_chosen(socket, &channel).await?;
        let end = self.catch_up(socket, Some(cursor)).await?;
        if end.is_none() {
            self.is_here(&channel, here.unwrap_or(Here::ACTIVE));
            if self.hub.voice.is_some() {
                send(socket, ServerMessage::VoiceOffered).await?;
            }
            self.retell(socket, &channel).await?;
        }
        Ok(end)
    }

    /// Brings the client from `cursor` to the newest commit: missed changes, or a snapshot.
    /// `None` forces the snapshot.
    async fn catch_up(
        &mut self,
        socket: &mut WebSocket,
        cursor: Option<i64>,
    ) -> Result<Option<End>, SyncError> {
        let evicted = Arc::clone(&self.slot.evicted);
        tokio::select! {
            biased;
            // It may read so slowly that this would take for ever.
            () = evicted.notified() => {
                Ok(Some(End::Close(CLOSE_TOO_MANY, "too many connections")))
            }
            end = self.bring_up(socket, cursor) => end,
        }
    }

    async fn bring_up(
        &mut self,
        socket: &mut WebSocket,
        cursor: Option<i64>,
    ) -> Result<Option<End>, SyncError> {
        let readers = Arc::clone(&self.slot.readers);
        let _mine = readers.acquire().await?;
        let hub = Arc::clone(&self.hub);
        let reading = hub.readers.acquire().await?;
        let mut tx = db::begin_read(&self.pool, self.workspace).await?;
        // Same instant as the rows below, so the filter matches them exactly.
        let Some(view) = View::load(&mut tx, self.user, Some(self.session)).await? else {
            return Ok(Some(End::Close(CLOSE_POLICY, "membership ended")));
        };
        self.view = view;
        let head =
            sqlx::query_scalar!(r#"SELECT COALESCE(max(sync_id), 0) AS "head!" FROM change_log"#)
                .fetch_one(&mut *tx)
                .await?;
        let resume = match cursor {
            Some(cursor) if resumable(&mut tx, cursor, head).await? => Some(cursor),
            _ => None,
        };
        let changes = match resume {
            Some(cursor) => missed(&mut tx, cursor, &self.view).await?,
            None => None,
        };
        if let Some(mut changes) = changes {
            let untold = chat::untold(&mut tx, self.user).await?;
            tx.commit().await?;
            drop(reading);
            changes.retain(|(change, _)| match &change.row {
                Row::ChannelRead(read) => {
                    (untold.get(&(read.channel, read.user))).is_none_or(|&told| read.up_to <= told)
                }
                _ => true,
            });
            send_delta(socket, changes, head).await?;
        } else {
            let rows = snapshot(&mut tx, &self.view).await?;
            tx.commit().await?;
            drop(reading);
            send_snapshot(socket, rows, head).await?;
        }
        self.cursor = Some(head);
        Ok(None)
    }
}

/// Whether the change log still covers the client's gap (ADR 0002 thresholds).
async fn resumable(tx: &mut Tx, cursor: i64, head: i64) -> Result<bool, SyncError> {
    if cursor <= 0 || cursor > head {
        return Ok(false);
    }
    // The newest row up to it: its own may be gone, as a message keeps only its last one.
    let recent = sqlx::query_scalar!(
        r#"SELECT created_at > now() - make_interval(days => $2) AS "recent!"
           FROM change_log WHERE sync_id <= $1 ORDER BY sync_id DESC LIMIT 1"#,
        cursor,
        CURSOR_MAX_DAYS
    )
    .fetch_optional(&mut **tx)
    .await?;
    if recent != Some(true) {
        return Ok(false);
    }
    let behind = sqlx::query!(
        r#"SELECT count(*) AS "rows!", COALESCE(sum(bytes), 0)::bigint AS "bytes!" FROM
           (SELECT octet_length(payload) AS bytes FROM change_log
             WHERE sync_id > $1 LIMIT $2) gap"#,
        cursor,
        SNAPSHOT_GAP + 1
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(behind.rows <= SNAPSHOT_GAP && behind.bytes <= SNAPSHOT_GAP_BYTES)
}

/// Missed changes the member may read, each with its stored (= encoded) size. `None` when one of
/// them changed what they may see: their copy was made with other access, so only a snapshot fits.
async fn missed(
    tx: &mut Tx,
    cursor: i64,
    view: &View,
) -> Result<Option<Vec<(Change, usize)>>, SyncError> {
    let rows = sqlx::query!(
        "SELECT sync_id, op, payload FROM change_log WHERE sync_id > $1 ORDER BY sync_id",
        cursor
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut changes = Vec::with_capacity(rows.len());
    let mut made = HashSet::new();
    for row in rows {
        let missed = decode_row(&row.payload)?;
        if view.changed_by(&missed) {
            return Ok(None);
        }
        match &missed {
            Row::Channel(channel) if row.op == "insert" => {
                made.insert(channel.id);
            }
            // Let into a channel that was there before, or taken out of one.
            Row::ChannelMember(member)
                if member.user == view.user()
                    && !view.public(member.channel)
                    && !made.contains(&member.channel) =>
            {
                return Ok(None);
            }
            _ => {}
        }
        if let Some(shown) = view.shown(missed) {
            let change = Change {
                sync_id: row.sync_id,
                row: shown,
            };
            changes.push((change, row.payload.len()));
        }
    }
    Ok(Some(changes))
}

/// The projects a snapshot reads from, for `= ANY`.
fn reach_of(view: &View) -> Vec<uuid::Uuid> {
    view.reach()
        .iter()
        .map(|project| project.as_uuid())
        .collect()
}

/// Current rows the member may read, parents before children.
// ponytail: whole workspace in memory; stream with a cursor if one outgrows a few hundred MB.
async fn snapshot(tx: &mut Tx, view: &View) -> Result<Vec<Row>, SyncError> {
    let mut rows = vec![Row::Workspace(db::workspace_row(tx).await?)];
    // Roles first: a member's role is one of them.
    rows.extend(db::role_rows(tx, None).await?.into_iter().map(Row::Role));
    rows.extend(
        db::member_rows(tx, None)
            .await?
            .into_iter()
            .map(Row::Member),
    );
    let projects = sqlx::query_as!(
        db::ProjectRecord,
        r#"SELECT id, key, name, color, lead_id, visibility, health,
               archived_at IS NOT NULL AS "archived!",
               start_date - DATE '1970-01-01' AS start, target_date - DATE '1970-01-01' AS target,
               linked_moves
           FROM projects ORDER BY created_at"#
    )
    .fetch_all(&mut **tx)
    .await?;
    for project in projects {
        rows.push(Row::Project(project.try_into()?));
    }
    let roles = sqlx::query!("SELECT project_id, user_id, role FROM project_members")
        .fetch_all(&mut **tx)
        .await?;
    for role in roles {
        rows.push(Row::ProjectMember(protocol::ProjectMemberRow {
            project: ProjectId::from_uuid(role.project_id),
            user: UserId::from_uuid(role.user_id),
            role: Some(db::project_role(&role.role)?),
        }));
    }
    let states = sqlx::query!(
        "SELECT id, project_id, name, category, sort_key FROM workflow_states \
         WHERE archived_at IS NULL ORDER BY project_id, sort_key"
    )
    .fetch_all(&mut **tx)
    .await?;
    for state in states {
        rows.push(Row::State(protocol::StateRow {
            id: domain::WorkflowStateId::from_uuid(state.id),
            project: domain::ProjectId::from_uuid(state.project_id),
            name: state.name,
            category: db::category(&state.category)?,
            sort_key: db::sort_key(state.sort_key)?,
        }));
    }
    let issues = sqlx::query_as!(
        IssueRecord,
        r#"SELECT id, project_id, number, title, description_md, state_id, type AS issue_type,
               priority, assignee_id, sort_key, archived_at IS NOT NULL AS "archived!",
               parent_id, milestone_id, release_id, cycle_id,
               ARRAY(SELECT label_id FROM issue_labels WHERE issue_id = issues.id
                     ORDER BY label_id) AS "labels!",
               due_date - DATE '1970-01-01' AS due, due_minute,
               estimate_points AS estimate,
               start_date - DATE '1970-01-01' AS start,
               (SELECT COALESCE(sum(minutes), 0) FROM time_entries
                 WHERE issue_id = issues.id AND archived_at IS NULL)::bigint AS "logged!",
               triage, dates_locked, first_start_date - DATE '1970-01-01' AS first_start,
               first_due_date - DATE '1970-01-01' AS first_due, bar_color
           FROM issues ORDER BY project_id, number"#
    )
    .fetch_all(&mut **tx)
    .await?;
    for issue in issues {
        rows.push(Row::Issue(issue.try_into()?));
    }
    rows.extend(planning(tx, view).await?);
    rows.extend(own(tx, view).await?);
    rows.extend(chat::snapshot(tx, view).await?);
    rows.extend(moderation::rows(tx).await?);
    if view.rates() || view.budgets() {
        rows.extend(money::rows(tx, view.rates()).await?);
    }
    let invitations = db::invitation_rows(tx, None).await?;
    rows.extend(invitations.into_iter().map(Row::Invitation));
    rows.push(Row::TimeZone(TimeZoneRow {
        name: db::time_zone(tx).await?,
    }));
    rows.push(Row::Calendar(db::calendar(tx).await?));
    Ok(rows.into_iter().filter_map(|row| view.shown(row)).collect())
}

/// Live labels, milestones and cycles, with what is planned and linked, and the files.
async fn planning(tx: &mut Tx, view: &View) -> Result<Vec<Row>, SyncError> {
    let reach = reach_of(view);
    let mut rows = Vec::new();
    let labels = sqlx::query!(
        "SELECT id, project_id, name, color FROM labels WHERE archived_at IS NULL \
         ORDER BY project_id, lower(name)"
    )
    .fetch_all(&mut **tx)
    .await?;
    rows.extend(labels.into_iter().map(|label| {
        Row::Label(protocol::LabelRow {
            id: domain::LabelId::from_uuid(label.id),
            project: ProjectId::from_uuid(label.project_id),
            name: label.name,
            color: label.color,
            archived: false,
        })
    }));
    let milestones = sqlx::query_as!(
        db::MilestoneRecord,
        r#"SELECT id, project_id, name, description,
               target_date - DATE '1970-01-01' AS target, sort_key, false AS "archived!",
               dates_locked, kind, released_on - DATE '1970-01-01' AS released
           FROM milestones WHERE archived_at IS NULL ORDER BY project_id, sort_key"#
    )
    .fetch_all(&mut **tx)
    .await?;
    for milestone in milestones {
        rows.push(Row::Milestone(milestone.try_into()?));
    }
    let cycles = sqlx::query_as!(
        db::CycleRecord,
        r#"SELECT id, project_id, number, starts_on - DATE '1970-01-01' AS "starts!",
               ends_on - DATE '1970-01-01' AS "ends!", false AS "archived!",
               coalesce(name, '') AS "name!", coalesce(goal, '') AS "goal!",
               (completed_at AT TIME ZONE (SELECT time_zone FROM workspaces))::date
                   - DATE '1970-01-01' AS completed
           FROM cycles WHERE archived_at IS NULL ORDER BY project_id, number"#
    )
    .fetch_all(&mut **tx)
    .await?;
    for cycle in cycles {
        rows.push(Row::Cycle(cycle.try_into()?));
    }
    rows.extend(files(tx, &reach).await?);
    rows.extend(templates_and_repeats(tx).await?);
    let links = db::plan_links(tx, None).await?;
    rows.extend(
        links
            .into_iter()
            .map(|(project, state)| Row::plan_link(project, state)),
    );
    // github_repos has no row-level security: the transaction's workspace is named.
    let repos = sqlx::query_as!(
        db::RepoRecord,
        r#"SELECT id, project_id, full_name, false AS "archived!",
               (extract(epoch FROM last_delivery_at) * 1000)::bigint AS last_delivery_ms,
               last_error, (extract(epoch FROM last_error_at) * 1000)::bigint AS last_error_ms
           FROM github_repos
           WHERE workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid
             AND archived_at IS NULL
           ORDER BY project_id, full_name"#
    )
    .fetch_all(&mut **tx)
    .await?;
    for repo in repos {
        rows.push(Row::Repo(repo.into()));
    }
    let links = sqlx::query_as!(
        db::GitLinkRecord,
        r#"SELECT id, issue_id, project_id, repo_id, kind, external, title, url, state,
               (extract(epoch FROM updated_at) * 1000)::bigint AS "updated_ms!",
               archived_at IS NOT NULL AS "archived!", checks
           FROM git_links ORDER BY issue_id, updated_at"#
    )
    .fetch_all(&mut **tx)
    .await?;
    for link in links {
        rows.push(Row::GitLink(link.try_into()?));
    }
    Ok(rows)
}

/// The folders of these projects and the metadata of their files (never bytes).
async fn files(tx: &mut Tx, reach: &[Uuid]) -> Result<Vec<Row>, SyncError> {
    let mut rows = Vec::new();
    let folders = sqlx::query_as!(
        db::FolderRecord,
        r#"SELECT id, project_id, parent_id, name, archived_at IS NOT NULL AS "archived!"
           FROM folders WHERE project_id = ANY($1)"#,
        reach
    )
    .fetch_all(&mut **tx)
    .await?;
    rows.extend(folders.into_iter().map(|folder| Row::Folder(folder.into())));
    let attachments = sqlx::query_as!(
        db::AttachmentRecord,
        r#"SELECT id, issue_id, project_id AS "project_id!", filename, size, mime, uploader_id,
               (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
               archived_at IS NOT NULL AS "archived!", folder_id
           FROM attachments WHERE project_id = ANY($1)
           ORDER BY issue_id, created_at"#,
        reach
    )
    .fetch_all(&mut **tx)
    .await?;
    for attachment in attachments {
        rows.push(Row::Attachment(attachment.try_into()?));
    }
    Ok(rows)
}

/// Live issue templates and recurring issues, with their projects.
async fn templates_and_repeats(tx: &mut Tx) -> Result<Vec<Row>, SyncError> {
    let mut rows = Vec::new();
    let templates = sqlx::query_as!(
        TemplateRecord,
        r#"SELECT id, project_id, name, title, description_md, issue_type, priority,
               labels, estimate, false AS "archived!"
           FROM issue_templates WHERE archived_at IS NULL ORDER BY project_id, name"#
    )
    .fetch_all(&mut **tx)
    .await?;
    for template in templates {
        rows.push(Row::Template(template.try_into()?));
    }
    let recurring = sqlx::query_as!(
        RecurringRecord,
        r#"SELECT id, project_id, template_id, every_days,
               next_on - DATE '1970-01-01' AS "next_on!", false AS "archived!"
           FROM recurring_issues WHERE archived_at IS NULL ORDER BY project_id, next_on"#
    )
    .fetch_all(&mut **tx)
    .await?;
    for repeat in recurring {
        rows.push(Row::Recurring(repeat.try_into()?));
    }
    let hooks = sqlx::query!(
        r#"SELECT id, project_id, kind, url, archived_at IS NOT NULL AS "archived!"
           FROM webhooks ORDER BY project_id, created_at"#
    )
    .fetch_all(&mut **tx)
    .await?;
    for hook in hooks {
        rows.push(Row::Webhook(protocol::WebhookRow {
            id: domain::WebhookId::from_uuid(hook.id),
            project: ProjectId::from_uuid(hook.project_id),
            kind: db::webhook_kind(&hook.kind)?,
            url: hook.url,
            archived: hook.archived,
        }));
    }
    Ok(rows)
}

/// The member's own rows: saved views and the newest of their notifications.
async fn own(tx: &mut Tx, view: &View) -> Result<Vec<Row>, SyncError> {
    let reach = reach_of(view);
    let mut rows = Vec::new();
    let views = sqlx::query_as!(
        ViewRecord,
        r#"SELECT id, project_id, owner_id, name, filter::text AS "filter!", grouping, ordering,
               layout, false AS "archived!"
           FROM saved_views WHERE owner_id = $1 AND archived_at IS NULL ORDER BY created_at"#,
        view.user().as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    for saved in views {
        rows.push(Row::View(saved.try_into()?));
    }
    // The newest only, of the projects they still see; older ones stay on the server.
    let notifications = sqlx::query_as!(
        NotificationRecord,
        r#"SELECT n.id, n.user_id, n.kind, n.issue_id AS "issue_id!", i.project_id, n.comment_id, n.actor_id,
               (extract(epoch FROM n.created_at) * 1000)::bigint AS "created_ms!",
               n.read_at IS NOT NULL AS "read!"
           FROM notifications n JOIN issues i ON i.id = n.issue_id
           LEFT JOIN comments c ON c.id = n.comment_id
           WHERE n.user_id = $1 AND i.project_id = ANY($3) AND c.archived_at IS NULL
           ORDER BY n.created_at DESC LIMIT $2"#,
        view.user().as_uuid(),
        i64::try_from(domain::INBOX_MAX).unwrap_or(i64::MAX),
        &reach
    )
    .fetch_all(&mut **tx)
    .await?;
    rows.extend(
        notifications
            .into_iter()
            .map(|record| Row::Notification(record.into())),
    );
    // Your recent entries and any running timer; older ones stay on the server.
    let entries = sqlx::query_as!(
        TimeEntryRecord,
        r#"SELECT id, issue_id, project_id, user_id,
               work_date - DATE '1970-01-01' AS "day!",
               (extract(epoch FROM started_at) * 1000)::bigint AS started_ms,
               (extract(epoch FROM ended_at) * 1000)::bigint AS ended_ms,
               minutes, billable, note, source, archived_at IS NOT NULL AS "archived!"
           FROM time_entries
           WHERE user_id = $1 AND archived_at IS NULL
             AND (work_date >= current_date - $2::integer
                  OR (source = 'timer' AND ended_at IS NULL))
           ORDER BY work_date, created_at"#,
        view.user().as_uuid(),
        domain::ENTRY_SNAPSHOT_DAYS
    )
    .fetch_all(&mut **tx)
    .await?;
    for entry in entries {
        // As the stream does: time in a project you no longer see stays on the server.
        rows.extend(view.shown(Row::TimeEntry(entry.try_into()?)));
    }
    // Everyone's weeks go out; the view keeps your own and those you decide.
    let approvals = sqlx::query_as!(
        crate::mutate::ApprovalRecord,
        r#"SELECT user_id, week_start - DATE '1970-01-01' AS "week_start!", status, note, decided_by
           FROM week_approvals ORDER BY week_start, user_id"#
    )
    .fetch_all(&mut **tx)
    .await?;
    let waiting = crate::mutate::waiting_minutes(tx, None).await?;
    for record in approvals {
        let mut week = WeekApprovalRow::try_from(record)?;
        week.minutes = waiting.get(&(week.user, week.week_start)).copied();
        rows.extend(view.shown(Row::WeekApproval(week)));
    }
    let weeks = crate::notices::week_rows(tx, view.user(), None).await?;
    rows.extend(weeks.into_iter().map(Row::WeekNotice));
    let renewals = crate::renewals::notice_rows(tx, view.user(), None).await?;
    rows.extend(renewals.into_iter().map(Row::RenewalNotice));
    Ok(rows)
}

/// Splits `(item, encoded size)` pairs into runs of about `CHUNK_BYTES`; at least one run.
fn chunks<T>(items: Vec<(T, usize)>) -> Vec<Vec<T>> {
    let mut chunks = vec![Vec::new()];
    let mut bytes = 0;
    for (item, item_bytes) in items {
        let current = chunks
            .last_mut()
            .filter(|chunk| chunk.is_empty() || bytes + item_bytes <= CHUNK_BYTES);
        if let Some(chunk) = current {
            chunk.push(item);
            bytes += item_bytes;
        } else {
            chunks.push(vec![item]);
            bytes = item_bytes;
        }
    }
    chunks
}

async fn send_delta(
    socket: &mut WebSocket,
    changes: Vec<(Change, usize)>,
    head: i64,
) -> Result<(), SyncError> {
    let parts = chunks(changes);
    let count = parts.len();
    for (index, changes) in parts.into_iter().enumerate() {
        let up_to = match changes.last() {
            Some(change) if index + 1 < count => change.sync_id,
            _ => head,
        };
        send(socket, ServerMessage::Delta { changes, up_to }).await?;
    }
    Ok(())
}

async fn send_snapshot(socket: &mut WebSocket, rows: Vec<Row>, head: i64) -> Result<(), SyncError> {
    let mut sized = Vec::with_capacity(rows.len());
    for row in rows {
        let bytes = encode_row(&row)?.len();
        sized.push((row, bytes));
    }
    let parts = chunks(sized);
    let count = parts.len();
    for (index, rows) in parts.into_iter().enumerate() {
        let last = index + 1 == count;
        send(
            socket,
            ServerMessage::Snapshot {
                rows,
                up_to: head,
                last,
            },
        )
        .await?;
    }
    Ok(())
}

async fn send(socket: &mut WebSocket, body: ServerMessage) -> Result<(), SyncError> {
    let frame = encode(&Envelope {
        v: PROTOCOL_VERSION,
        id: Uuid::now_v7(),
        body,
    })?;
    send_message(socket, Message::Binary(frame.into())).await
}

async fn send_message(socket: &mut WebSocket, message: Message) -> Result<(), SyncError> {
    tokio::time::timeout(SEND_TIMEOUT, socket.send(message))
        .await
        .map_err(|_| SyncError::Stalled)??;
    Ok(())
}

/// How long a message that came at `now` waits, so a flood slows only its own connection.
fn hold(paid: &mut Instant, now: Instant) -> Duration {
    *paid = (*paid).max(now) + PACE;
    paid.duration_since(now).saturating_sub(PACE * BURST)
}

#[cfg(test)]
mod tests;
