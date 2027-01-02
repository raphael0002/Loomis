//! Keeps the model in step with the server. One OS thread runs a small tokio runtime that owns the
//! socket and the cache, so the UI thread never waits on disk or network. Writes show at once and
//! are sent with a stable id; after a reconnect, unacknowledged writes are sent again and the
//! server applies each id once (ADR 0002). Writes made without a connection wait in the cache's
//! outbox, so they survive a restart and go out in order once Loomis reconnects (P2-M08).
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
        TryLockError,
        atomic::{AtomicI64, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use domain::{
    AttachmentId, ChannelId, ChosenStatus, CommentId, FolderId, IssueId, MessageId, PictureId,
    RepoId, UserId, WorkspaceId, attachment_mime, attachment_name,
};
use futures_util::{SinkExt, StreamExt};
use protocol::{
    AnswerRing, AttachTo, Change, ClientMessage, Envelope, FileDetails, Here, MAX_FRAME,
    MessageFile, MessageRow, MessageScope, Mutation, NEEDS, Needs, NotRung, Op, PROTOCOL_VERSION,
    ProtocolError, RejectCode, RingPeople, Rings, Row, Rung, ServerMessage, StopRing, decode,
    encode,
};
use reqwest::Url;
use tokio::{
    net::TcpStream,
    runtime::Runtime,
    sync::{mpsc, oneshot, watch},
    time::{Instant, sleep_until, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async_with_config,
    tungstenite::{
        self, Message,
        client::IntoClientRequest,
        http::{HeaderValue, StatusCode, header::AUTHORIZATION},
        protocol::WebSocketConfig,
    },
};
use uuid::Uuid;

use crate::{
    auth::{Auth, AuthError, mime_for},
    cache::{Cache, CacheError},
    device::{Device, Draft},
    emoji::Tone,
    files::{FileError, FilePart, Files, Going, Job, NewFile, Seen, Shelf, SoFar, UploadError},
    model::{InsightsOf, Model, Moved, Page, RingKey, touches},
};

const FIRST_RETRY: Duration = Duration::from_millis(250);
const LAST_RETRY: Duration = Duration::from_secs(30);
/// The server pings every 30 s; silence this long means the link is dead.
const IDLE_LIMIT: Duration = Duration::from_secs(75);
/// The server pings every 30 seconds; by the clock on the wall, which runs on while a phone sleeps
/// and `Instant` stands still, a longer silence means the connection may be gone.
const QUIET_MS: i64 = 45_000;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How often a change looks whether the frame reading the model is done.
const WRITE_RETRY: Duration = Duration::from_micros(500);
/// How often a lost connection looks whether the others are still to be shown as they were.
const FADE_EVERY: Duration = Duration::from_secs(5);
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
const CLOSE_READ_TIMEOUT: Duration = Duration::from_secs(1);
const CLOSE_GOING_AWAY: u16 = 1001;
const CLOSE_POLICY: u16 = 1008;
const CLOSE_TRY_AGAIN: u16 = 1013;
/// How often others hear that this person is still typing.
const TYPING_EVERY: Duration = Duration::from_secs(3);
/// Most writes kept for the server while it cannot be reached.
pub const OUTBOX_MAX: usize = 1_000;
/// How often a file looks whether its new folder is on the server.
const FOLDER_LOOK: Duration = Duration::from_millis(100);

pub struct Config {
    /// Base URL of the Loomis server; https, or http for this machine only.
    pub server: String,
    pub workspace: WorkspaceId,
    pub user: UserId,
    pub token: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    Connecting,
    Online,
    /// Waiting to retry; writes wait in the outbox until back online.
    Offline,
    /// The session ended or the token was refused; waits for `set_token`.
    NeedsAuth,
}

/// What keeps an `Offline` Loomis from its server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// No answer, or one that broke off; retried with growing waits.
    Unreachable,
    /// The server no longer speaks this version. Waits for `retry` or a new token.
    TooOld,
    /// This user is no longer a member. Waits for `retry` or a new token.
    Removed,
    /// This sign-in does not open the workspace until that is done. Waits like `Removed`.
    Needs(Needs),
}

/// `version` changes whenever the model does, so the UI knows to redraw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub connection: Connection,
    /// Set while `Offline`.
    pub trouble: Option<Trouble>,
    /// This computer's disk refused the last save: waiting changes would not survive a restart.
    pub unsaved: bool,
    /// The server has answered this connection: what is not in the model now is not there.
    pub current: bool,
    pub version: u64,
}

/// A write the server refused; the model already shows the state before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub mutation: Uuid,
    pub code: RejectCode,
    pub op: Op,
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EngineError {
    /// The sync thread is gone, so nothing can keep a write.
    #[error("Loomis stopped syncing; restart it to save changes")]
    Offline,
    #[error("that text is too long to save")]
    TooLarge,
    #[error("too many changes are waiting for the server")]
    Full,
    #[error("the server address must be https (plain http only for this machine)")]
    BadUrl,
    #[error(transparent)]
    Cache(#[from] CacheError),
    #[error("cannot start the sync thread: {0}")]
    Thread(#[from] std::io::Error),
}

struct Shared {
    device: Arc<Mutex<Device>>,
    /// Written only through `Shared::model`, which never queues for the lock.
    model: RwLock<Model>,
    status: watch::Sender<Status>,
    /// When the server was last heard, in milliseconds since 1970.
    heard_ms: AtomicI64,
}

impl Shared {
    /// The model to change, once nobody reads it. A writer queued in `RwLock::write` holds back
    /// new readers, so a frame that reads twice would wait for it while it waits for the frame;
    /// trying again instead lets the frame finish.
    fn model(&self) -> RwLockWriteGuard<'_, Model> {
        loop {
            match self.model.try_write() {
                Ok(model) => return model,
                Err(TryLockError::Poisoned(poisoned)) => return poisoned.into_inner(),
                Err(TryLockError::WouldBlock) => std::thread::sleep(WRITE_RETRY),
            }
        }
    }

    fn read(&self) -> RwLockReadGuard<'_, Model> {
        self.model.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn device(&self) -> MutexGuard<'_, Device> {
        self.device.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self) {
        self.status.send_modify(|status| status.version += 1);
    }

    fn connection(&self, connection: Connection, trouble: Option<Trouble>) {
        self.status.send_if_modified(|status| {
            let modified = (status.connection, status.trouble) != (connection, trouble);
            (status.connection, status.trouble) = (connection, trouble);
            status.current &= connection == Connection::Online;
            modified
        });
    }

    /// Notes that the server was heard, and gives that moment.
    fn heard(&self) -> Instant {
        self.heard_ms.store(crate::now_ms(), Ordering::Relaxed);
        Instant::now()
    }

    /// Whether the connection has been silent for so long that nothing may count as current.
    fn doubt(&self) -> bool {
        let quiet = crate::now_ms() - self.heard_ms.load(Ordering::Relaxed) > QUIET_MS;
        let doubt = quiet && self.status.borrow().connection == Connection::Online;
        if doubt {
            self.status
                .send_if_modified(|status| std::mem::replace(&mut status.current, false));
        }
        doubt
    }

    // ponytail: a catch-up in several parts counts from its first; the server would have to say
    // which part is the last.
    fn current(&self) {
        self.status
            .send_if_modified(|status| !std::mem::replace(&mut status.current, true));
    }

    fn unsaved(&self, unsaved: bool) {
        self.status.send_if_modified(|status| {
            let modified = status.unsaved != unsaved;
            status.unsaved = unsaved;
            modified
        });
    }
}

enum Command {
    Send(Mutation),
    Token(String),
    /// Connect now instead of waiting.
    Retry,
    /// Connect anew: the connection may have died while the phone slept.
    Renew,
    /// Load this issue's history now and again after each reconnect or snapshot; `None` stops.
    Watch(Option<IssueId>),
    /// Load the watched issue's comments older than this one. Dropped while offline: connecting
    /// loads the thread anew.
    Older(IssueId, CommentId),
    /// Keep these Insights loaded and current, and no others.
    Insights(Vec<InsightsOf>),
    /// Keep what the open conversation shows beside its messages loaded.
    Chat(OpenChat),
    /// Load these messages. Dropped while offline.
    Messages(MessageScope, Option<i64>),
    /// Typing here. Dropped while offline.
    Typing(ChannelId, Option<MessageId>),
    /// At this device, or not.
    Here(Here),
    /// This person's status is set to what `Model::asked_status` has.
    Status,
    /// Something of `Shared::device` changed, for the cache.
    Keep,
    /// In this voice channel, or in none.
    Voice(Option<ChannelId>),
    /// Muted there, and with the sound off.
    CallState(bool, bool),
    /// What a call is about. Dropped while offline.
    CallAbout(ChannelId, String),
}

/// The conversation and the thread on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct OpenChat {
    channel: Option<ChannelId>,
    thread: Option<MessageId>,
    /// The decision log.
    decisions: bool,
}

impl OpenChat {
    /// What to ask the server for, again after each reconnect or snapshot.
    fn scopes(self, model: &Model) -> Vec<ClientMessage> {
        let channel = |channel| MessageScope::Channel { channel };
        let details = |channel| MessageScope::Details { channel };
        let recent = self
            .channel
            .filter(|&channel| model.lacks_messages(channel));
        let thread = self.thread.map(|root| MessageScope::Thread { root });
        let scopes = recent.map(channel).into_iter();
        let scopes = scopes
            .chain(self.channel.map(details))
            .chain(thread)
            .chain(self.decisions.then_some(MessageScope::Decisions));
        let ask = |scope| ClientMessage::LoadMessages {
            scope,
            before: None,
        };
        scopes.map(ask).collect()
    }
}

pub struct Engine {
    shared: Arc<Shared>,
    /// Base URL of the server, without a trailing slash.
    server: String,
    files: Files,
    commands: Option<mpsc::UnboundedSender<Command>>,
    rejections: mpsc::UnboundedReceiver<Rejection>,
    arrivals: mpsc::UnboundedReceiver<Row>,
    rings: mpsc::UnboundedReceiver<MessageRow>,
    /// Writes kept from the last run could not be read back.
    lost: bool,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// Where GitHub posts a connected repo's webhook deliveries.
    pub fn hook_url(&self, repo: RepoId) -> String {
        format!("{}/github/{repo}", self.server)
    }

    /// The workspace this engine syncs.
    pub const fn workspace(&self) -> WorkspaceId {
        self.files.workspace
    }

    /// The address of the server, without a trailing slash.
    pub fn server(&self) -> &str {
        &self.server
    }

    /// Connects now if Loomis is waiting to.
    pub fn retry(&self) {
        if let Some(commands) = &self.commands {
            // A closed channel means the thread is gone; there is nothing left to connect.
            let _ = commands.send(if self.shared.doubt() {
                Command::Renew
            } else {
                Command::Retry
            });
        }
    }

    /// Loads the cache into memory, then connects in the background.
    pub fn start(config: Config, mut cache: Cache) -> Result<Self, EngineError> {
        let url = sync_url(&config.server, config.workspace)?;
        let auth = Auth::new(&config.server).map_err(|_| EngineError::BadUrl)?;
        // The desktop app has two TLS libraries in it, and ends at the first secure connection
        // when none is picked. An error means that one is.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        cache.claim(config.user)?;
        // A cache this build cannot read is refilled by a snapshot instead of blocking startup.
        let (rows, cursor) = if let Ok(loaded) = cache.load() {
            loaded
        } else {
            cache.replace(&[], 0)?;
            (Vec::new(), 0)
        };
        // As with the outbox: what cannot be read must not keep the app from opening.
        let device = Arc::new(Mutex::new(cache.device().unwrap_or_default()));
        let mut model = Model::on(Arc::clone(&device), config.user, rows, cursor);
        // A damaged outbox must not keep the app from opening; its writes are lost either way.
        let (queued, lost) = cache.queued().unwrap_or((Vec::new(), true));
        for mutation in queued {
            model.push(mutation);
        }
        let (status, _) = watch::channel(Status {
            connection: Connection::Connecting,
            trouble: None,
            unsaved: false,
            current: false,
            version: 0,
        });
        let shared = Arc::new(Shared {
            device,
            model: RwLock::new(model),
            status,
            heard_ms: AtomicI64::new(0),
        });
        let (commands, inbox) = mpsc::unbounded_channel();
        let (rejected, rejections) = mpsc::unbounded_channel();
        let (arrived, arrivals) = mpsc::unbounded_channel();
        let (rang, rings) = mpsc::unbounded_channel();
        let (stop, stopped) = oneshot::channel();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let books = Shelf::beside(cache.path().as_deref());
        let files = Files::new(
            auth,
            config.workspace,
            config.token.clone(),
            runtime.handle().clone(),
            (shared.status.subscribe(), books.clone()),
        );
        let mut task = SyncTask {
            shared: Arc::clone(&shared),
            cache,
            books,
            url,
            token: config.token,
            inbox,
            rejected,
            arrived,
            rang,
            watching: None,
            chat: OpenChat::default(),
            here: Here::ACTIVE,
            voice: None,
            call: None,
            typed: None,
            asked: HashSet::new(),
            paged: HashSet::new(),
            look: false,
            told: false,
            insights: Watch::default(),
            greeted: HashSet::new(),
        };
        let thread = std::thread::Builder::new()
            .name("loomis-sync".into())
            .spawn(move || run(&runtime, &mut task, stopped))?;
        Ok(Self {
            shared,
            server: config.server.trim_end_matches('/').to_owned(),
            files,
            commands: Some(commands),
            rejections,
            arrivals,
            rings,
            lost,
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    /// Read access for rendering; reading again while holding it is fine. Drop the guard before
    /// the frame ends, and before `mutate`, `open_thread` or `open_insights` on the same thread:
    /// changes wait for it.
    pub fn model(&self) -> RwLockReadGuard<'_, Model> {
        self.shared.read()
    }

    pub fn watch(&self) -> watch::Receiver<Status> {
        self.shared.status.subscribe()
    }

    pub fn rejections(&mut self) -> &mut mpsc::UnboundedReceiver<Rejection> {
        &mut self.rejections
    }

    /// Whether writes kept from the last run could not be read back, and so were never sent.
    /// True once.
    pub fn take_lost(&mut self) -> bool {
        std::mem::take(&mut self.lost)
    }

    /// This user's unread notifications as they arrive live, for toasts; snapshots and the
    /// cache never add to it.
    pub fn arrivals(&mut self) -> &mut mpsc::UnboundedReceiver<Row> {
        &mut self.arrivals
    }

    /// Messages that ring for this user as they arrive, as each channel is set: mentions, answers
    /// to them, or everything. Like [`Engine::arrivals`], for toasts.
    pub fn rings(&mut self) -> &mut mpsc::UnboundedReceiver<MessageRow> {
        &mut self.rings
    }

    /// Shows `op` at once and sends it, or keeps it for when Loomis reconnects; returns the
    /// mutation id `Rejection`s refer to. `Full` once `OUTBOX_MAX` writes are waiting; `TooLarge`,
    /// and nothing shown, when no message could carry it.
    pub fn mutate(&self, op: Op) -> Result<Uuid, EngineError> {
        if self.model().waiting() >= OUTBOX_MAX {
            return Err(EngineError::Full);
        }
        let op = {
            let model = self.model();
            model.dated(op, model.today())
        };
        let mutation = Mutation {
            id: Uuid::now_v7(),
            op,
        };
        let id = mutation.id;
        if frame(ClientMessage::Mutate(mutation.clone())).is_err() {
            return Err(EngineError::TooLarge);
        }
        self.shared.model().push(mutation.clone());
        self.shared.changed();
        let sent = self
            .commands
            .as_ref()
            .is_some_and(|commands| commands.send(Command::Send(mutation)).is_ok());
        if !sent {
            self.shared.model().reject(id);
            self.shared.changed();
            return Err(EngineError::Offline);
        }
        Ok(id)
    }

    /// Keeps `issue`'s comments and activity loaded: now if online, and again after every
    /// reconnect or snapshot, so its thread stays current while it is open. Other issues' threads
    /// are dropped; `None` drops them all.
    pub fn open_thread(&self, issue: Option<IssueId>) {
        self.shared.model().watch(issue);
        if let Some(commands) = &self.commands {
            // A closed channel means the thread is gone; there is nothing left to load.
            let _ = commands.send(Command::Watch(issue));
        }
    }

    /// Loads the next older comments of the open thread, once at a time. Does nothing offline:
    /// reconnecting loads the thread anew.
    pub fn load_older(&self, issue: IssueId) {
        if self.watch().borrow().connection != Connection::Online {
            return;
        }
        let before = self.shared.model().ask_older(issue);
        if let (Some(before), Some(commands)) = (before, &self.commands) {
            // As in `open_thread`: a closed channel has nothing left to load.
            let _ = commands.send(Command::Older(issue, before));
        }
        self.shared.changed();
    }

    /// Says which conversation and thread are on screen: the channel's pinned messages, decisions
    /// and files, and the thread's answers, then load and stay current, also after a reconnect.
    pub fn open_chat(&self, channel: Option<ChannelId>, thread: Option<MessageId>) {
        self.tell(Command::Chat(OpenChat {
            channel,
            thread,
            decisions: false,
        }));
    }

    /// Says that the decision log is on screen, in place of a conversation: it loads, and stays
    /// current until `open_chat`.
    pub fn open_decisions(&self) {
        self.tell(Command::Chat(OpenChat {
            decisions: true,
            ..OpenChat::default()
        }));
    }

    /// Loads the next older messages of a channel or a thread, once at a time, while
    /// `Model::has_older_messages` says there are some. Does nothing offline.
    pub fn load_older_messages(&self, scope: &MessageScope) {
        if self.watch().borrow().connection != Connection::Online {
            return;
        }
        let before = self.shared.model().ask_older_messages(scope);
        if before.is_some() {
            self.tell(Command::Messages(scope.clone(), before));
        }
    }

    /// Loads messages by id, such as one a link points to; `Model::message` has each once it is
    /// here, and `Model::is_absent` says which the server has not got. Those named by Saved and
    /// Activity load by themselves. Does nothing offline.
    pub fn load_messages(&self, ids: Vec<MessageId>) {
        self.shared.model().expect_messages(&ids);
        self.tell(Command::Messages(MessageScope::Exactly { ids }, None));
    }

    /// Call as this user types a message: others see it, at most every few seconds.
    pub fn typing(&self, channel: ChannelId, thread: Option<MessageId>) {
        self.tell(Command::Typing(channel, thread));
    }

    /// What this person began to write in a channel, or in a thread of it, on this device.
    pub fn draft(&self, channel: ChannelId, thread: Option<MessageId>) -> Option<Draft> {
        self.shared.device().draft((channel, thread))
    }

    /// Keeps what this person has written so far, for this device only; `None`, or a draft with
    /// neither text nor a message it replies to, once it is sent or given up. Cheap enough for
    /// every letter: the disk is written elsewhere.
    pub fn save_draft(&self, channel: ChannelId, thread: Option<MessageId>, draft: Option<Draft>) {
        let mark = self.on_device(|device| device.set_draft((channel, thread), draft));
        if mark {
            self.shared.changed();
        }
    }

    /// The emoji this person uses most, most used first, filled up with common ones; in their
    /// skin tone.
    pub fn often_used(&self) -> Vec<String> {
        self.shared.device().often_used()
    }

    /// Counts `glyph` for [`Engine::often_used`]: call when it is picked or reacted with.
    pub fn used_emoji(&self, glyph: &str) {
        // The workspace's own stand first in every list anyway.
        if domain::custom_emoji(glyph).is_none() {
            self.on_device(|device| device.use_emoji(glyph, crate::now_ms()));
        }
    }

    /// The skin tone this person picked on this device.
    pub fn tone(&self) -> Tone {
        self.shared.device().tone()
    }

    pub fn set_tone(&self, tone: Tone) {
        self.on_device(|device| device.set_tone(tone));
    }

    /// Changes what this device keeps, and has the sync thread write it down.
    fn on_device<T>(&self, change: impl FnOnce(&mut Device) -> T) -> T {
        let (done, tell) = {
            let mut device = self.shared.device();
            (change(&mut device), device.tells())
        };
        if tell {
            self.tell(Command::Keep);
        }
        done
    }

    /// Call when this person left this device, and when they are back.
    pub fn set_here(&self, here: Here) {
        self.tell(Command::Here(here));
    }

    /// Sets this person's status, checked by `ChosenStatus::checked`. It shows at once; made
    /// offline it is told with the next connection.
    pub fn set_status(&self, chosen: ChosenStatus) {
        self.shared.model().ask_status(chosen);
        self.shared.changed();
        self.tell(Command::Status);
    }

    /// Call once this device is in the call of a voice channel, and when it left. While
    /// disconnected it is kept, as the call goes on.
    pub fn set_voice(&self, channel: Option<ChannelId>) {
        self.tell(Command::Voice(channel));
    }

    /// Call right after [`Engine::set_voice`] and whenever this person turned their microphone or
    /// their sound off or on. The server takes an app that says this for one that follows
    /// [`Model::moved`].
    pub fn set_call_state(&self, muted: bool, sound_off: bool) {
        self.tell(Command::CallState(muted, sound_off));
    }

    /// Says what the call in a channel is about, one line of `domain::call_about`; empty takes it
    /// away. Shown once the server took it.
    pub fn set_call_about(&self, channel: ChannelId, about: String) {
        self.tell(Command::CallAbout(channel, about));
    }

    /// A closed channel means the thread is gone; there is nothing left to tell.
    fn tell(&self, command: Command) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }

    /// Keeps the Insights of `scopes` loaded, the first ones first: now if online, and again
    /// after changes that touch them or a reconnect. All others are dropped.
    // ponytail: the server sends one report a second, so a workspace of 60 projects takes a
    // minute to fill; one message for many reports if that is ever too slow.
    pub fn open_insights(&self, scopes: impl IntoIterator<Item = InsightsOf>) {
        let scopes: Vec<_> = scopes.into_iter().collect();
        self.shared.model().watch_insights(&scopes);
        if let Some(commands) = &self.commands {
            // A closed channel means the thread is gone; there is nothing left to load.
            let _ = commands.send(Command::Insights(scopes));
        }
    }

    /// A fresh access token after `NeedsAuth` or a refresh; used from the next connection on.
    pub fn set_token(&self, token: String) {
        token.clone_into(
            &mut self
                .files
                .token
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        if let Some(commands) = &self.commands {
            // A closed channel means the thread is gone; there is nothing left to tell.
            let _ = commands.send(Command::Token(token));
        }
    }
}

/// A folder made a moment ago goes to the server apart from the files for it, which wait here.
async fn folder_there(shared: &Shared, folder: FolderId) -> Result<(), UploadError> {
    loop {
        {
            let model = shared.read();
            if model.folder_arrived(folder) {
                return Ok(());
            }
            if model.folder(folder).is_none() {
                return Err(UploadError::NotAllowed);
            }
        }
        tokio::time::sleep(FOLDER_LOOK).await;
    }
}

/// The answer to a request outside the sync socket, once it is here.
pub type Asked<T> = oneshot::Receiver<Result<T, AuthError>>;

impl Engine {
    /// Uploads `bytes` as a file on an issue or as a project document: its row arrives through sync
    /// like any change. Or for a message to a channel: put the id in `Op::PostMessage`. Several
    /// may run at once.
    pub fn upload(
        &self,
        to: AttachTo,
        name: String,
        bytes: Vec<u8>,
    ) -> oneshot::Receiver<Result<AttachmentId, AuthError>> {
        let shared = Arc::clone(&self.shared);
        self.ask(async move |auth, token, workspace| {
            let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
            let id = auth.upload(&token, workspace, to, &name, bytes).await?;
            if matches!(to, AttachTo::Channel(_)) {
                shared.model().uploaded(&MessageFile {
                    id,
                    mime: attachment_mime(Some(mime_for(&name))),
                    name: attachment_name(&name),
                    size,
                    voice: None,
                });
            }
            Ok(id)
        })
    }

    /// Sends `file` from where it lies: its row arrives through sync, as with `upload`.
    pub fn send_file(&self, to: AttachTo, file: NewFile) -> Going {
        let shared = Arc::clone(&self.shared);
        let (tell, sent) = watch::channel(SoFar::default());
        let done = self.files.job(async move |files| {
            if let AttachTo::Folder(folder) = to {
                folder_there(&shared, folder).await?;
            }
            let size = files.send(to, &file, &tell).await?;
            if matches!(to, AttachTo::Channel(_)) {
                shared.model().uploaded(&MessageFile {
                    id: file.id,
                    mime: attachment_mime(Some(mime_for(&file.name))),
                    name: attachment_name(&file.name),
                    size,
                    voice: None,
                });
            }
            Ok(())
        });
        Going { sent, done }
    }

    /// A part of a file to show: what this device kept of it when there is no connection.
    pub fn file(&self, id: AttachmentId, part: FilePart) -> Job<Result<Seen, FileError>> {
        self.files
            .job(async move |files| files.part(id, part).await)
    }

    /// The picture of someone or of a workspace, from this device when it is here.
    pub fn picture(&self, id: PictureId) -> Asked<Vec<u8>> {
        let (done, result) = oneshot::channel();
        let files = self.files.clone();
        self.files.runtime.spawn(async move {
            let _ = done.send(files.picture(id).await);
        });
        result
    }

    /// Where that picture lies on this device, once it is here.
    pub fn picture_file(&self, id: PictureId) -> Asked<PathBuf> {
        let (done, result) = oneshot::channel();
        let files = self.files.clone();
        self.files.runtime.spawn(async move {
            let _ = done.send(files.picture_file(id).await);
        });
        result
    }

    pub fn file_details(&self, id: AttachmentId) -> Job<Result<FileDetails, FileError>> {
        self.files.job(async move |files| files.details(id).await)
    }

    /// Writes the file as it was uploaded to `to`.
    pub fn save_file(&self, id: AttachmentId, to: PathBuf) -> Job<Result<(), FileError>> {
        self.files.job(async move |files| files.save(id, &to).await)
    }

    /// A copy of the file for the program that opens its kind; never of a program.
    pub fn file_for_program(
        &self,
        id: AttachmentId,
        name: String,
    ) -> Job<Result<PathBuf, FileError>> {
        self.files
            .job(async move |files| files.for_program(id, &name).await)
    }

    /// A browser link to the attachment, valid for a few minutes.
    pub fn attachment_link(&self, id: AttachmentId) -> oneshot::Receiver<Result<Url, AuthError>> {
        self.ask(async move |auth, token, workspace| {
            auth.attachment_link(&token, workspace, id).await
        })
    }

    /// Rings `users` into the call of a channel; [`Model::rings_going`] then says how it goes. For
    /// a conversation of two the channel is `domain::direct_channel`, which need not exist yet.
    /// Gives back whom nothing was tried for, and why.
    pub fn ring(&self, channel: ChannelId, users: Vec<UserId>) -> Asked<Vec<NotRung>> {
        self.ring_into(channel, users, None)
    }

    /// Makes a private voice channel for this person and `users`, and rings them all into it.
    pub fn call_people(
        &self,
        name: String,
        users: Vec<UserId>,
    ) -> (ChannelId, Asked<Vec<NotRung>>) {
        let channel = ChannelId::from_uuid(Uuid::now_v7());
        (channel, self.ring_into(channel, users, Some(name)))
    }

    fn ring_into(
        &self,
        channel: ChannelId,
        users: Vec<UserId>,
        name: Option<String>,
    ) -> Asked<Vec<NotRung>> {
        let (shared, runtime) = (Arc::clone(&self.shared), self.files.runtime.clone());
        self.ask(async move |auth, token, workspace| {
            let ask = RingPeople {
                workspace,
                channel,
                users,
                name,
            };
            let Rung { rings, refused } = auth.ring(&token, "ring", &ask).await?;
            shared.model().wait_to_ring(&refused);
            take_rings(&shared, rings, &runtime);
            Ok(refused)
        })
    }

    /// Stops ringing `user`, or everyone this person rings into that call. Gone here at once, and
    /// back if the server cannot be told.
    pub fn stop_ringing(&self, channel: ChannelId, user: Option<UserId>) -> Asked<()> {
        let hidden = self.shared.model().hide_rings(channel, false, user);
        self.end_ring(hidden, async move |auth, token, workspace| {
            let ask = StopRing {
                workspace,
                channel,
                user,
            };
            auth.ring(&token, "stop", &ask).await
        })
    }

    /// Takes what rings for this person into a channel, on all their devices, or declines it.
    /// `said` goes to the caller with a decline: `domain::short_answer`, empty for none. After
    /// taking it, join the call as any other.
    pub fn answer_ring(&self, channel: ChannelId, accept: bool, said: String) -> Asked<()> {
        let hidden = self.shared.model().hide_rings(channel, true, None);
        self.end_ring(hidden, async move |auth, token, workspace| {
            let ask = AnswerRing {
                workspace,
                channel,
                accept,
                said,
            };
            auth.ring(&token, "answer", &ask).await
        })
    }

    /// Declines what rings in a workspace that is not the open one: a phone rings for all of them.
    pub fn decline_elsewhere(&self, workspace: WorkspaceId, channel: ChannelId) -> Asked<()> {
        self.ask(async move |auth, token, _| {
            let ask = AnswerRing {
                workspace,
                channel,
                accept: false,
                said: String::new(),
            };
            auth.ring::<Rings>(&token, "answer", &ask).await.map(drop)
        })
    }

    /// Puts away how a ring went, on this device.
    pub fn close_ring(&self, channel: ChannelId, user: UserId) {
        self.shared.model().hide_rings(channel, false, Some(user));
        self.shared.changed();
    }

    fn end_ring<F>(
        &self,
        hidden: Vec<RingKey>,
        request: impl FnOnce(Arc<Auth>, String, WorkspaceId) -> F,
    ) -> Asked<()>
    where
        F: Future<Output = Result<Rings, AuthError>> + Send + 'static,
    {
        self.shared.changed();
        let (shared, runtime) = (Arc::clone(&self.shared), self.files.runtime.clone());
        self.ask(|auth, token, workspace| {
            let asked = request(auth, token, workspace);
            async move {
                match asked.await {
                    Ok(rings) => {
                        take_rings(&shared, rings, &runtime);
                        Ok(())
                    }
                    Err(error) => {
                        shared.model().show_rings(&hidden);
                        shared.changed();
                        Err(error)
                    }
                }
            }
        })
    }

    /// Runs one request outside the sync socket, with the newest access token. It goes on when
    /// nobody waits for the answer any more: the window closed.
    pub fn ask<T, F>(
        &self,
        request: impl FnOnce(Arc<Auth>, String, WorkspaceId) -> F,
    ) -> oneshot::Receiver<Result<T, AuthError>>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, AuthError>> + Send + 'static,
    {
        let (done, result) = oneshot::channel();
        let files = &self.files;
        let asked = request(Arc::clone(&files.auth), files.token(), files.workspace);
        self.files.runtime.spawn(async move {
            let _ = done.send(asked.await);
        });
        result
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.commands = None;
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            // The task is cancelled at its next await, so this returns promptly and releases the
            // cache. A panicked thread has nothing left to clean up.
            let _ = thread.join();
        }
    }
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Why a connection ended.
enum Ended {
    Stop,
    Closed(Option<u16>),
    Unauthorized,
    /// Trying again would end the same way.
    Refused(Trouble),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    Now,
    Backoff,
    NeedsAuth,
    Wait(Trouble),
}

/// Why the server refused the socket: removed, unless it names something to do.
fn needs(headers: &tungstenite::http::HeaderMap) -> Trouble {
    let named = headers.get(NEEDS);
    let needs = Needs::ALL.into_iter();
    needs
        .filter(|needs| named.is_some_and(|named| named == needs.name()))
        .map(Trouble::Needs)
        .next()
        .unwrap_or(Trouble::Removed)
}

pub(crate) fn after_close(code: Option<u16>) -> Next {
    match code {
        Some(CLOSE_TRY_AGAIN | CLOSE_GOING_AWAY) => Next::Now,
        Some(CLOSE_POLICY) => Next::NeedsAuth,
        _ => Next::Backoff,
    }
}

/// Full jitter: a uniform delay in `0..=min(30 s, 250 ms × 2^attempt)`.
pub(crate) fn backoff(attempt: u32, random: u64) -> Duration {
    let cap = FIRST_RETRY
        .checked_mul(1 << attempt.min(16))
        .map_or(LAST_RETRY, |cap| cap.min(LAST_RETRY));
    let millis = u128::from(random) * cap.as_millis() / u128::from(u64::MAX);
    Duration::from_millis(u64::try_from(millis).unwrap_or(u64::MAX))
}

pub(crate) fn sync_url(server: &str, workspace: WorkspaceId) -> Result<Url, EngineError> {
    let mut url = Url::parse(server).map_err(|_| EngineError::BadUrl)?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(EngineError::BadUrl);
    }
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    let scheme = match url.scheme() {
        "https" => "wss",
        "http" if local => "ws",
        _ => return Err(EngineError::BadUrl),
    };
    url.set_scheme(scheme).map_err(|()| EngineError::BadUrl)?;
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    let mut url = url.join("sync").map_err(|_| EngineError::BadUrl)?;
    url.query_pairs_mut()
        .append_pair("workspace", &workspace.to_string());
    Ok(url)
}

fn random() -> u64 {
    let mut bytes = [0; 8];
    match getrandom::fill(&mut bytes) {
        Ok(()) => u64::from_le_bytes(bytes),
        // Without OS randomness, wait the longest delay rather than retrying at once.
        Err(_) => u64::MAX,
    }
}

struct SyncTask {
    shared: Arc<Shared>,
    cache: Cache,
    books: Shelf,
    url: Url,
    token: String,
    inbox: mpsc::UnboundedReceiver<Command>,
    rejected: mpsc::UnboundedSender<Rejection>,
    arrived: mpsc::UnboundedSender<Row>,
    rang: mpsc::UnboundedSender<MessageRow>,
    /// The issue whose history to load, and where this user is shown looking, on connect.
    watching: Option<IssueId>,
    insights: Watch,
    chat: OpenChat,
    here: Here,
    /// The voice channel this device is in.
    voice: Option<ChannelId>,
    /// Whether they are muted there and have the sound off, once the app said it.
    call: Option<(bool, bool)>,
    /// Where and when others last heard that this person types.
    typed: Option<(ChannelId, Option<MessageId>, Instant)>,
    /// Messages asked for by id on this connection.
    asked: HashSet<MessageId>,
    /// Channels whose newest messages were asked for on this connection, unopened.
    paged: HashSet<ChannelId>,
    /// The rows may name messages that are not here.
    look: bool,
    /// The watched issue changed: its activity has more to tell.
    told: bool,
    /// Writes the greeting of this connection already sent.
    greeted: HashSet<Uuid>,
}

/// The watched Insights' requests: one in flight at a time, the ones out of date after it.
#[derive(Default)]
struct Watch {
    scopes: Vec<InsightsOf>,
    asked: bool,
    /// Still to ask for, the longest waiting first.
    stale: VecDeque<InsightsOf>,
}

impl Watch {
    /// Watches `scopes` and no others. Those watched before are current already.
    fn watch(&mut self, scopes: Vec<InsightsOf>) {
        self.stale.retain(|scope| scopes.contains(scope));
        for scope in &scopes {
            if !self.scopes.contains(scope) {
                self.mark(*scope);
            }
        }
        self.scopes = scopes;
    }

    fn mark(&mut self, scope: InsightsOf) {
        if !self.stale.contains(&scope) {
            self.stale.push_back(scope);
        }
    }

    fn all_stale(&mut self) {
        self.stale = self.scopes.iter().copied().collect();
    }

    /// Marks what `changes` reach; whether they reach any.
    fn touch(&mut self, changes: &[Change]) -> bool {
        let reached = |scope: &InsightsOf| changes.iter().any(|c| touches(&c.row, *scope));
        let touched: Vec<_> = self.scopes.iter().copied().filter(reached).collect();
        for scope in &touched {
            self.mark(*scope);
        }
        !touched.is_empty()
    }

    /// The one to ask for now: none while an answer is due.
    fn next(&mut self) -> Option<InsightsOf> {
        if self.asked {
            return None;
        }
        let scope = self.stale.pop_front();
        self.asked = scope.is_some();
        scope
    }
}

/// Runs until the engine is dropped; dropping `stop` cancels whatever the task is awaiting.
fn run(runtime: &Runtime, task: &mut SyncTask, stop: oneshot::Receiver<()>) {
    runtime.block_on(async {
        tokio::select! {
            () = task.run() => {}
            _ = stop => {}
        }
    });
    task.keep_the_rest();
}

impl SyncTask {
    /// Puts `mutation` in the outbox before it goes anywhere. Should the disk refuse, the write
    /// still waits in memory and goes out on the next connection; only a restart before then
    /// loses it.
    fn keep(&mut self, mutation: &Mutation) {
        let kept = self.cache.queue(mutation);
        let _ = self.saved(kept);
    }

    /// Notes whether this computer could save; passes `result` on. The first save after a failed
    /// one takes along every write still waiting.
    fn saved(&mut self, result: Result<(), CacheError>) -> Result<(), CacheError> {
        let behind = self.shared.status.borrow().unsaved;
        let mut kept = result.is_ok();
        if kept && behind {
            let model = self.shared.read();
            kept = self.cache.requeue(model.unacked()).is_ok();
        }
        self.shared.unsaved(!kept);
        result
    }

    /// Writes down what changed on this device. What the disk refuses goes along with the next.
    fn keep_device(&mut self) {
        let changes = self.shared.device().take_unkept();
        if changes.is_empty() {
            return;
        }
        let kept = self.cache.keep_device(&changes);
        if self.saved(kept).is_err() {
            self.shared.device().not_kept(&changes);
        }
    }

    /// Takes an answered write out of the outbox. Should the disk refuse, it is sent again on
    /// the next start and answered again: an applied one by its receipt, a refused one refused.
    fn answered(&mut self, mutation: Uuid) {
        let removed = self.cache.unqueue(mutation);
        let _ = self.saved(removed);
    }

    /// Takes back a write that will never be applied, and tells the UI which it was.
    fn refuse(&mut self, mutation: Uuid, code: RejectCode) {
        let op = {
            let model = self.shared.read();
            let mut unacked = model.unacked();
            unacked.find(|m| m.id == mutation).map(|m| m.op.clone())
        };
        if let Some(op) = op {
            self.shared.model().reject(mutation);
            // Before the wake, or the UI looks for the reason too early and never shows it. It may
            // have stopped listening; the model is already rolled back.
            let _ = self.rejected.send(Rejection { mutation, code, op });
            self.shared.changed();
            self.answered(mutation);
        } else {
            self.answered(mutation);
        }
    }

    /// On close: writes still in the channel go to the outbox, to be sent on the next start.
    fn keep_the_rest(&mut self) {
        self.keep_device();
        while let Ok(command) = self.inbox.try_recv() {
            if let Command::Send(mutation) = command {
                self.keep(&mutation);
            }
        }
    }

    async fn run(&mut self) {
        let (mut attempt, mut refused) = (0, false);
        loop {
            // Once retries back off, stay Offline until one gets through: a refused connect
            // can take seconds, and the state should not flicker on every attempt. A renewed
            // token alone rarely opens a closed door either.
            if attempt == 0 && !refused {
                self.shared.connection(Connection::Connecting, None);
            }
            let tried = self.token.clone();
            let (ended, reached) = self.connect().await;
            // Whoever was looking at what is unknown until the next connection says.
            self.forget_presence();
            if reached {
                attempt = 0;
            }
            let next = match ended {
                Ended::Stop => return,
                // A newer token came in while that attempt was refused: try it at once.
                Ended::Unauthorized if self.token != tried => Next::Now,
                Ended::Unauthorized => Next::NeedsAuth,
                Ended::Closed(code) => after_close(code),
                Ended::Refused(trouble) => Next::Wait(trouble),
            };
            refused = matches!(next, Next::Wait(_));
            let carry_on = match next {
                // Retry at once, with a little jitter so a restarting server is not stampeded.
                Next::Now => self.wait(Some(backoff(0, random()))).await,
                Next::Backoff => {
                    self.shared
                        .connection(Connection::Offline, Some(Trouble::Unreachable));
                    let delay = backoff(attempt, random());
                    attempt = attempt.saturating_add(1);
                    self.wait(Some(delay)).await
                }
                Next::NeedsAuth => {
                    self.shared.connection(Connection::NeedsAuth, None);
                    self.wait(None).await
                }
                Next::Wait(trouble) => {
                    self.shared.connection(Connection::Offline, Some(trouble));
                    self.wait(None).await
                }
            };
            if !carry_on {
                return;
            }
        }
    }

    fn forget_presence(&self) -> bool {
        let over = self.shared.model().forget_presence(crate::now_ms());
        self.shared.changed();
        over
    }

    /// Sleeps for `delay`, or until a new token or a retry when `None`. False when the engine is dropped.
    async fn wait(&mut self, delay: Option<Duration>) -> bool {
        let deadline = delay.map(|delay| Instant::now() + delay);
        let mut looks = tokio::time::interval(FADE_EVERY);
        let mut faded = false;
        loop {
            let sleeping = async {
                match deadline {
                    Some(deadline) => sleep_until(deadline).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = sleeping => return true,
                _ = looks.tick(), if !faded => faded = self.forget_presence(),
                command = self.inbox.recv() => match command {
                    None => return false,
                    Some(Command::Token(token)) => {
                        self.token = token;
                        return true;
                    }
                    Some(Command::Retry | Command::Renew) => {
                        self.shared.connection(Connection::Connecting, None);
                        return true;
                    }
                    Some(
                        Command::Older(..)
                        | Command::Messages(..)
                        | Command::Typing(..)
                        | Command::CallAbout(..)
                        | Command::Status,
                    ) => {}
                    Some(Command::Keep) => self.keep_device(),
                    Some(Command::Chat(chat)) => self.chat = chat,
                    Some(Command::Here(here)) => self.here = here,
                    Some(Command::Voice(channel)) => self.moved_to(channel),
                    Some(Command::CallState(muted, off)) => self.call = Some((muted, off)),
                    Some(Command::Watch(issue)) => self.watching = issue,
                    Some(Command::Insights(scopes)) => self.insights.watch(scopes),
                    // Pending in the model; sent with the others once connected.
                    Some(Command::Send(mutation)) => self.keep(&mutation),
                },
            }
        }
    }

    /// One connection, start to end; the flag is true once the server answered, which resets
    /// the backoff.
    async fn connect(&mut self) -> (Ended, bool) {
        let (url, token) = (self.url.clone(), self.token.clone());
        let socket = tokio::select! {
            socket = Self::open(&url, &token) => socket,
            stop = self.hold_commands() => return (stop, false),
        };
        let mut socket = match socket {
            Ok(socket) => socket,
            Err(ended) => return (ended, false),
        };
        let hello = ClientMessage::Hello {
            last_sync_id: self.shared.read().cursor(),
            here: Some(self.here),
        };
        let unacked: Vec<Mutation> = self.shared.read().unacked().cloned().collect();
        // Kept again in case the disk refused one earlier; a kept write is not added twice.
        for mutation in &unacked {
            self.keep(mutation);
        }
        self.greeted = unacked.iter().map(|mutation| mutation.id).collect();
        // First what they chose meanwhile, or the others would see them for a moment as they were.
        let mut greeting = Vec::from_iter(self.shared.read().asked_status());
        greeting.push(hello);
        // A server of version 0.2 does not read it in the greeting.
        if self.here != Here::ACTIVE {
            greeting.push(ClientMessage::Here(self.here));
        }
        greeting.extend(unacked.into_iter().map(ClientMessage::Mutate));
        if let Some(issue) = self.watching {
            self.shared.model().ask_anew(issue);
            greeting.push(ClientMessage::LoadHistory {
                issue,
                before: None,
            });
            greeting.push(ClientMessage::Presence {
                viewing: Some(issue),
            });
        }
        greeting.extend(self.chat.scopes(&self.shared.read()));
        // The call went on without this connection.
        if self.voice.is_some() {
            greeting.push(ClientMessage::Voice {
                channel: self.voice,
            });
            greeting.extend(
                self.call
                    .map(|(muted, sound_off)| ClientMessage::CallState { muted, sound_off }),
            );
        }
        (self.typed, self.look) = (None, false);
        self.asked.clear();
        self.paged.clear();
        self.insights.asked = false;
        self.insights.all_stale();
        if let Some(scope) = self.insights.next() {
            greeting.push(ClientMessage::LoadInsights {
                project: scope.project(),
            });
        }
        for message in greeting {
            let write = match &message {
                ClientMessage::Mutate(mutation) => Some(mutation.id),
                _ => None,
            };
            match (send(&mut socket, message).await, write) {
                (Ok(()), _) => {}
                // One an older Loomis queued: refused here, so it cannot hold back the rest.
                (Err(Unsent::TooLarge), Some(id)) => self.refuse(id, RejectCode::Invalid),
                (Err(_), _) => return (why_closed(&mut socket).await, false),
            }
        }
        self.shared.heard();
        self.shared.model().connected();
        self.shared.connection(Connection::Online, None);
        self.serve(&mut socket).await
    }

    async fn open(url: &Url, token: &str) -> Result<Socket, Ended> {
        let Ok(mut request) = url.as_str().into_client_request() else {
            return Err(Ended::Closed(None));
        };
        let Ok(mut bearer) = HeaderValue::from_str(&format!("Bearer {token}")) else {
            return Err(Ended::Unauthorized);
        };
        bearer.set_sensitive(true);
        request.headers_mut().insert(AUTHORIZATION, bearer);
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_FRAME))
            .max_frame_size(Some(MAX_FRAME));
        match timeout(
            CONNECT_TIMEOUT,
            connect_async_with_config(request, Some(config), true),
        )
        .await
        {
            Ok(Ok((socket, _))) => Ok(socket),
            Ok(Err(tungstenite::Error::Http(response))) => Err(match response.status() {
                StatusCode::UNAUTHORIZED => Ended::Unauthorized,
                StatusCode::FORBIDDEN => Ended::Refused(needs(response.headers())),
                _ => Ended::Closed(None),
            }),
            Ok(Err(_)) | Err(_) => Err(Ended::Closed(None)),
        }
    }

    /// While connecting: keeps new tokens, leaves writes to the resend, stops when dropped.
    async fn hold_commands(&mut self) -> Ended {
        loop {
            match self.inbox.recv().await {
                None => return Ended::Stop,
                Some(Command::Token(token)) => self.token = token,
                Some(
                    Command::Retry
                    | Command::Renew
                    | Command::Older(..)
                    | Command::Messages(..)
                    | Command::Typing(..)
                    | Command::CallAbout(..)
                    | Command::Status,
                ) => {}
                Some(Command::Keep) => self.keep_device(),
                Some(Command::Chat(chat)) => self.chat = chat,
                Some(Command::Here(here)) => self.here = here,
                Some(Command::Voice(channel)) => self.moved_to(channel),
                Some(Command::CallState(muted, off)) => self.call = Some((muted, off)),
                Some(Command::Send(mutation)) => self.keep(&mutation),
                Some(Command::Watch(issue)) => self.watching = issue,
                Some(Command::Insights(scopes)) => self.insights.watch(scopes),
            }
        }
    }

    async fn serve(&mut self, socket: &mut Socket) -> (Ended, bool) {
        let mut answered = false;
        let ended = self.exchange(socket, &mut answered).await;
        (ended, answered)
    }

    /// Handles traffic until the connection ends; sets `answered` on the first server message.
    async fn exchange(&mut self, socket: &mut Socket, answered: &mut bool) -> Ended {
        let mut snapshot: Vec<Row> = Vec::new();
        let mut heard = self.shared.heard();
        loop {
            tokio::select! {
                frame = socket.next() => {
                    heard = self.shared.heard();
                    let message = match frame {
                        Some(Ok(Message::Binary(bytes))) => bytes,
                        Some(Ok(Message::Close(frame))) => {
                            return Ended::Closed(frame.map(|frame| u16::from(frame.code)));
                        }
                        Some(Ok(_)) => continue,
                        Some(Err(_)) | None => return Ended::Closed(None),
                    };
                    let envelope = match decode::<ServerMessage>(&message) {
                        answer if too_old(&answer) => return Ended::Refused(Trouble::TooOld),
                        Ok(envelope) => envelope,
                        Err(_) => return Ended::Closed(None),
                    };
                    *answered = true;
                    match self.receive(envelope.body, &mut snapshot) {
                        Err(_) => return Ended::Closed(None),
                        // A snapshot forgets loaded threads.
                        Ok(Received::Snapshot) => {
                            self.insights.all_stale();
                            if self.reload_history(socket).await.is_err()
                                || self.reload_chat(socket).await.is_err()
                                || self.ask_insights(socket).await.is_err()
                            {
                                return why_closed(socket).await;
                            }
                        }
                        Ok(Received::Touched) => {
                            if self.ask_insights(socket).await.is_err() {
                                return why_closed(socket).await;
                            }
                        }
                        Ok(Received::Other) => {}
                    }
                    if self.look && self.ask_missing(socket).await.is_err() {
                        return why_closed(socket).await;
                    }
                    if std::mem::take(&mut self.told) && self.reload_history(socket).await.is_err() {
                        return why_closed(socket).await;
                    }
                }
                command = self.inbox.recv() => match command {
                    None => return Ended::Stop,
                    Some(Command::Token(token)) => self.token = token,
                    Some(Command::Retry) => {}
                    Some(Command::Renew) => return Ended::Closed(Some(CLOSE_GOING_AWAY)),
                    // The greeting may have sent it already, and the server may even have
                    // answered it: a refused write has no receipt, so sending it again could
                    // apply what the UI already took back.
                    Some(Command::Send(mutation)) => {
                        let waiting = self
                            .shared
                            .read()
                            .unacked()
                            .any(|pending| pending.id == mutation.id);
                        if !waiting {
                            continue;
                        }
                        self.keep(&mutation);
                        if self.greeted.remove(&mutation.id) {
                            continue;
                        }
                        if send(socket, ClientMessage::Mutate(mutation)).await.is_err() {
                            return why_closed(socket).await;
                        }
                    }
                    Some(Command::Watch(issue)) => {
                        self.watching = issue;
                        let shown = send(socket, ClientMessage::Presence { viewing: issue }).await;
                        if shown.is_err() || self.reload_history(socket).await.is_err() {
                            return why_closed(socket).await;
                        }
                    }
                    Some(Command::Older(issue, before)) => {
                        let before = Some(before);
                        let asked = send(socket, ClientMessage::LoadHistory { issue, before });
                        if asked.await.is_err() {
                            return why_closed(socket).await;
                        }
                    }
                    Some(Command::Insights(scopes)) => {
                        self.insights.watch(scopes);
                        if self.ask_insights(socket).await.is_err() {
                            return why_closed(socket).await;
                        }
                    }
                    Some(command) => {
                        if self.tell_chat(socket, command).await.is_err() {
                            return why_closed(socket).await;
                        }
                    }
                },
                () = sleep_until(heard + IDLE_LIMIT) => return Ended::Closed(None),
            }
        }
    }

    /// Erases this device's copies of files that are gone for good.
    fn forget_files(&self, fresh: &[Change]) {
        for change in fresh {
            match &change.row {
                Row::FilePurged(file) => self.books.erase(file.id),
                Row::Purged(task) => {
                    for file in self.shared.read().files_of(task.issue) {
                        self.books.erase(file);
                    }
                }
                _ => {}
            }
        }
    }

    /// Hands on notifications this device sees for the first time, or renewed, unread.
    fn announce(&self, fresh: &[Change]) {
        let model = self.shared.read();
        let told: HashSet<MessageId> = fresh
            .iter()
            .filter_map(|change| match &change.row {
                Row::ChatNotice(notice) => Some(notice.message),
                _ => None,
            })
            .collect();
        for change in fresh {
            let known = match &change.row {
                Row::Notification(row) if !row.read => {
                    let known = model.notification(row.id);
                    known.is_some_and(|known| known.created_ms >= row.created_ms)
                }
                Row::WeekNotice(row) if !row.read => model.week_notice(row.id).is_some(),
                Row::RenewalNotice(row) if !row.read => model.renewal_notice(row.id).is_some(),
                _ => true,
            };
            if !known {
                // The UI may have stopped listening; the Inbox still has it.
                let _ = self.arrived.send(change.row.clone());
            }
            if let Row::Message(message) = &change.row
                && model.rings(message, told.contains(&message.id))
            {
                let _ = self.rang.send(message.clone());
            }
        }
    }

    /// Asks again for the watched issue's history, if any.
    async fn reload_history(&self, socket: &mut Socket) -> Result<(), Unsent> {
        match self.watching {
            Some(issue) => {
                let before = None;
                send(socket, ClientMessage::LoadHistory { issue, before }).await
            }
            None => Ok(()),
        }
    }

    /// In the call of `channel` now, or in none; how they are in it is said anew in each.
    fn moved_to(&mut self, channel: Option<ChannelId>) {
        if channel.is_none() {
            self.call = None;
        }
        self.voice = channel;
    }

    /// Sends what a chat command asks for; none of it is kept for later.
    async fn tell_chat(&mut self, socket: &mut Socket, command: Command) -> Result<(), Unsent> {
        let message = match command {
            Command::Keep => {
                self.keep_device();
                return Ok(());
            }
            Command::Chat(chat) => {
                let same = self.chat == chat;
                self.chat = chat;
                return if same {
                    Ok(())
                } else {
                    self.reload_chat(socket).await
                };
            }
            Command::Messages(scope, before) => ClientMessage::LoadMessages { scope, before },
            Command::Typing(channel, thread) => {
                let now = Instant::now();
                let told = self.typed.is_some_and(|(place, within, at)| {
                    (place, within) == (channel, thread) && now - at < TYPING_EVERY
                });
                if told {
                    return Ok(());
                }
                self.typed = Some((channel, thread, now));
                ClientMessage::Typing { channel, thread }
            }
            Command::Here(here) if self.here != here => {
                self.here = here;
                ClientMessage::Here(here)
            }
            Command::Status => match self.shared.read().asked_status() {
                Some(status) => status,
                None => return Ok(()),
            },
            Command::Voice(channel) => {
                self.moved_to(channel);
                ClientMessage::Voice { channel }
            }
            Command::CallState(muted, sound_off) => {
                self.call = Some((muted, sound_off));
                ClientMessage::CallState { muted, sound_off }
            }
            Command::CallAbout(channel, about) => ClientMessage::CallAbout { channel, about },
            _ => return Ok(()),
        };
        send(socket, message).await
    }

    /// Asks again for what the open conversation shows beside its messages.
    async fn reload_chat(&self, socket: &mut Socket) -> Result<(), Unsent> {
        let messages = self.chat.scopes(&self.shared.read());
        for message in messages {
            send(socket, message).await?;
        }
        Ok(())
    }

    /// Asks for the newest messages of channels that lack them, and for those Saved and Activity
    /// name, a page at a time, each once.
    async fn ask_missing(&mut self, socket: &mut Socket) -> Result<(), Unsent> {
        self.look = false;
        // The open one is asked for as it opens.
        self.paged.extend(self.chat.channel);
        let channels = self.shared.read().missing_channels(&self.paged);
        self.paged.extend(&channels);
        for channel in channels {
            let (scope, before) = (MessageScope::Channel { channel }, None);
            send(socket, ClientMessage::LoadMessages { scope, before }).await?;
        }
        let ids = self.shared.read().missing_messages(&self.asked);
        if ids.is_empty() {
            return Ok(());
        }
        self.asked.extend(&ids);
        let (scope, before) = (MessageScope::Exactly { ids }, None);
        send(socket, ClientMessage::LoadMessages { scope, before }).await
    }

    /// Asks for the next stale Insights, unless an answer is still due.
    async fn ask_insights(&mut self, socket: &mut Socket) -> Result<(), Unsent> {
        let Some(scope) = self.insights.next() else {
            return Ok(());
        };
        let project = scope.project();
        send(socket, ClientMessage::LoadInsights { project }).await
    }

    /// Everything there is, in place of what was known.
    fn start_over(&mut self, rows: Vec<Row>, up_to: i64) -> Result<(), CacheError> {
        let replaced = self.cache.replace(&rows, up_to);
        self.saved(replaced)?;
        {
            let mut model = self.shared.model();
            model.replace(rows, up_to);
            model.caught_up();
        }
        self.shared.current();
        self.asked.clear();
        self.paged.clear();
        self.look = true;
        self.shared.changed();
        Ok(())
    }

    fn receive(
        &mut self,
        message: ServerMessage,
        snapshot: &mut Vec<Row>,
    ) -> Result<Received, CacheError> {
        match message {
            ServerMessage::Ack { mutation, sync_id } => {
                self.shared.model().ack(mutation, sync_id);
                self.answered(mutation);
            }
            ServerMessage::Reject { mutation, code } => {
                self.refuse(mutation, code);
                return Ok(Received::Other);
            }
            ServerMessage::Delta { changes, up_to } => {
                let cursor = self.shared.read().cursor();
                let fresh: Vec<_> = changes.into_iter().filter(|c| c.sync_id > cursor).collect();
                self.announce(&fresh);
                self.forget_files(&fresh);
                let applied = {
                    let model = self.shared.read();
                    let cached = fresh.iter().filter(|change| model.caches(&change.row));
                    self.cache.apply(cached, up_to)
                };
                self.saved(applied)?;
                {
                    let mut model = self.shared.model();
                    model.apply(&fresh, up_to);
                    model.caught_up();
                    let its = |issue| {
                        (fresh.iter())
                            .any(|to| matches!(&to.row, Row::Issue(row) if row.id == issue))
                    };
                    if let Some(issue) = self.watching.filter(|issue| its(*issue)) {
                        model.ask_newer(issue);
                        self.told = true;
                    }
                }
                self.shared.current();
                self.look = true;
                if self.insights.touch(&fresh) {
                    self.shared.changed();
                    return Ok(Received::Touched);
                }
            }
            ServerMessage::Snapshot { rows, up_to, last } => {
                snapshot.extend(rows);
                if !last {
                    return Ok(Received::Other);
                }
                self.start_over(std::mem::take(snapshot), up_to)?;
                return Ok(Received::Snapshot);
            }
            ServerMessage::History {
                issue,
                comments,
                reactions,
                activity,
                complete,
                before,
                older,
                cut,
            } => self.shared.model().load_history(
                issue,
                Page {
                    comments,
                    reactions,
                    activity,
                    complete,
                    before,
                    older,
                    cut,
                },
            ),
            ServerMessage::Insights { project, report } => {
                self.insights.asked = false;
                self.shared.model().load_insights(
                    &self.insights.scopes,
                    project,
                    report.map(|r| *r),
                );
                self.shared.changed();
                // More are waiting, or changes came in while this was being worked out.
                return Ok(if self.insights.stale.is_empty() {
                    Received::Other
                } else {
                    Received::Touched
                });
            }
            ServerMessage::Presence { user, viewing } => self.shared.model().see(user, viewing),
            message @ (ServerMessage::Messages { .. }
            | ServerMessage::Typing { .. }
            | ServerMessage::Online { .. }
            | ServerMessage::Statuses { .. }
            | ServerMessage::Chosen { .. }
            | ServerMessage::VoiceOffered
            | ServerMessage::Voice { .. }
            | ServerMessage::InCall(_)
            | ServerMessage::Call(_)
            | ServerMessage::Moved { .. }
            | ServerMessage::Rings(_)) => self.receive_chat(message)?,
            ServerMessage::Unknown => return Ok(Received::Other),
        }
        self.shared.changed();
        Ok(Received::Other)
    }

    /// `receive` for what chat asked for and what is only live.
    fn receive_chat(&mut self, message: ServerMessage) -> Result<(), CacheError> {
        match message {
            ServerMessage::Messages {
                scope,
                before,
                rows,
                older,
            } => {
                self.look |= matches!(scope, MessageScope::Exactly { .. });
                if self.shared.read().starts_cache(&scope, before) {
                    let page: Vec<Change> = rows.iter().cloned().map(paged).collect();
                    let kept = self.cache.apply(&page, 0);
                    self.saved(kept)?;
                }
                let mut model = self.shared.model();
                model.load_messages(&scope, before, rows, older);
            }
            ServerMessage::Typing {
                channel,
                thread,
                user,
            } => {
                let now = crate::now_ms();
                self.shared.model().hear_typing(channel, thread, user, now);
            }
            ServerMessage::Online { user, online } => self.shared.model().see_online(user, online),
            ServerMessage::Statuses { people, whole } => {
                self.shared.model().see_statuses(people, whole);
            }
            ServerMessage::Chosen { status } => self.shared.model().see_chosen(status),
            ServerMessage::VoiceOffered => self.shared.model().offer_voice(),
            ServerMessage::Voice { user, channel } => self.shared.model().see_voice(user, channel),
            ServerMessage::InCall(call) => self.shared.model().see_in_call(call),
            ServerMessage::Call(call) => self.shared.model().see_call(call),
            ServerMessage::Rings(told) => {
                take_rings(&self.shared, told, &tokio::runtime::Handle::current());
            }
            ServerMessage::Moved { from, to, by } => {
                self.shared.model().see_moved(Moved { from, to, by });
            }
            _ => {}
        }
        Ok(())
    }
}

/// Shows how the rings stand, and shows it again whenever one ends by itself: that needs no word
/// from the server.
fn take_rings(shared: &Arc<Shared>, told: Rings, runtime: &tokio::runtime::Handle) {
    let (ends, round) = {
        let (mut model, now) = (shared.model(), crate::now_ms());
        model.take_rings(told, now);
        (model.ring_ends(now), model.ring_round())
    };
    shared.changed();
    if ends.is_none() {
        return;
    }
    let shared = Arc::clone(shared);
    runtime.spawn(async move {
        loop {
            let now = crate::now_ms();
            let end = {
                let model = shared.read();
                // Newer rings have a timer of their own.
                let current = model.ring_round() == round;
                model.ring_ends(now).filter(|_| current)
            };
            let Some(end) = end else {
                return;
            };
            let wait = u64::try_from(end - now).unwrap_or(0);
            tokio::time::sleep(Duration::from_millis(wait)).await;
            shared.changed();
        }
    });
}

/// A loaded message as the cache takes it: no change of its own, so it moves no cursor.
const fn paged(message: MessageRow) -> Change {
    Change {
        sync_id: 0,
        row: Row::Message(message),
    }
}

/// What a server message did that the connection must follow up on.
enum Received {
    /// The last chunk of a snapshot replaced the model.
    Snapshot,
    /// Some watched Insights are out of date.
    Touched,
    Other,
}

/// Whether the server's `answer` says that it and this Loomis are versions apart.
fn too_old(answer: &Result<Envelope<ServerMessage>, ProtocolError>) -> bool {
    match answer {
        Ok(envelope) => matches!(
            envelope.body,
            ServerMessage::Reject {
                code: RejectCode::VersionTooOld,
                ..
            }
        ),
        Err(error) => matches!(error, ProtocolError::UnsupportedVersion { .. }),
    }
}

/// After a failed send: what the server said before it closed, if anything, tells why.
async fn why_closed(socket: &mut Socket) -> Ended {
    let read = async {
        while let Some(Ok(message)) = socket.next().await {
            match message {
                Message::Binary(bytes) if too_old(&decode(&bytes)) => {
                    return Ended::Refused(Trouble::TooOld);
                }
                Message::Close(frame) => {
                    return Ended::Closed(frame.map(|frame| u16::from(frame.code)));
                }
                _ => {}
            }
        }
        Ended::Closed(None)
    };
    timeout(CLOSE_READ_TIMEOUT, read)
        .await
        .unwrap_or(Ended::Closed(None))
}

/// Why a message did not go out.
enum Unsent {
    TooLarge,
    Closed,
}

fn frame(body: ClientMessage) -> Result<Vec<u8>, ProtocolError> {
    encode(&Envelope {
        v: PROTOCOL_VERSION,
        id: Uuid::now_v7(),
        body,
    })
}

async fn send(socket: &mut Socket, body: ClientMessage) -> Result<(), Unsent> {
    let frame = frame(body).map_err(|_| Unsent::TooLarge)?;
    match timeout(SEND_TIMEOUT, socket.send(Message::Binary(frame.into()))).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(_)) | Err(_) => Err(Unsent::Closed),
    }
}

#[cfg(test)]
mod tests;
