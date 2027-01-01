//! The running app: one thread owns the session and answers calls in the order they came.
//! Sign-in and other waits happen beside it and come back as `Mail`.
use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash as _, Hasher as _},
    mem,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use client::{
    Asked, Auth, AuthError, Cache, CacheError, Config, Connection, Ended, Engine, GitHub,
    HOSTED_SERVER, InsightsOf, LastSession, OUTBOX_MAX, Rejection, Seal, Sheet, Status, TokenStore,
    Trouble, UpdateError, Updates, UploadError, Way, address, asks_now, cache_path, caches_of,
    forget, keep_fresh, keep_put_off, put_off,
};
use domain::{
    AttachmentId, ChannelId, ChannelKind, ChosenStatus, MessageId, PictureId, ProjectId,
    QUICK_STATUS, STATUS_TEXT_MAX, Show, TYPING_MS, UPDATE_LOOK_EVERY, UPDATE_LOOK_SOON, UserId,
    WORKSPACE_LOOKS, WorkspaceId, can_run_workspace, workspace_look,
};
use protocol::{
    CallAction, EmailChoices, Here, InviteLinkChange, JoinVoice, Made, Me, MessageScope,
    ModerateCall, MyWorkspace, Needs, Op, Provider, RejectCode, ShowInCall, Tokens, WhyNotRung,
};
use serde_json::Value;
use tokio::{
    runtime::Runtime,
    sync::{Notify, mpsc},
    task::{AbortHandle, JoinHandle},
};
use uuid::Uuid;

use crate::{
    mentions::first_name,
    message::{
        Call, Called, Door, Emoji, EmojiBook, Event, Link, LookShape, Looked, Looking, Mark, Newer,
        NewerFile, NotRung, OwnStatus, Person, QuickText, Reply, Screen, Session, Showing,
        StatusTexts, WorkspaceChoice,
    },
    parcels::{Parcel, Parcels},
    rich::Texts,
    screens::View,
    vault,
    writes::{
        GONE, UNEXPECTED, back, belong, call_name, create_channel, create_project, create_task,
        draft, make_label, open_direct, ops, read_chat, save_draft, save_role, save_view,
        task_from_message, ties,
    },
};

/// How often a screen is read again though nothing arrived: the day may have turned.
const TICK: Duration = Duration::from_secs(60);
const UNDO_STEPS: usize = 50;
/// How many messages the server gives by id at once.
const ASK_MAX: usize = 50;
/// How many emoji a search shows.
const EMOJI_FOUND: usize = 60;

/// What came of Google's account sheet.
pub enum GoogleSheet {
    /// An account was picked: who it is, signed by Google (an ID token).
    Statement(String),
    /// The person closed it.
    Closed,
    /// This phone cannot show it: no Google services, or no account.
    Unavailable,
}

/// The phone's safe could not be opened just now.
#[derive(Debug)]
pub struct NoAnswer;

/// What the phone does for Rust. Called from Rust's own threads.
pub trait Host: Send + Sync + 'static {
    fn reply(&self, id: i64, reply: &[u8]);
    fn event(&self, event: &[u8]);
    /// Opens `url` in the browser; false when it could not.
    fn browse(&self, url: &str) -> bool;
    /// Shows Google's account sheet over the app and waits for the person. The statement is to be
    /// made for `client_id` and hold `nonce`.
    fn google_sheet(&self, _client_id: &str, _nonce: &str) -> GoogleSheet {
        GoogleSheet::Unavailable
    }
    /// An error is not "none kept": what was sealed with a secret would be lost with a new one.
    fn secret(&self, key: &str) -> Result<Option<String>, NoAnswer>;
    /// Keeps a secret, or drops it with `None`; false when it could not.
    fn keep(&self, key: &str, value: Option<&str>) -> bool;
}

mod documents;
mod emoji;
mod entry;
mod extras;
mod files;
mod github;
mod schedule;
mod setup;
mod storage;
mod triage;
mod voice;

pub struct App {
    mail: mpsc::UnboundedSender<Mail>,
}

impl App {
    /// Starts Loomis with its files in `dir`, and signs in again whoever was signed in. An `Err`
    /// is shown to the person as it is.
    pub fn open(dir: PathBuf, device: String, host: Arc<dyn Host>) -> Result<Self, String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("Loomis cannot keep its files: {e}"))?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| format!("Loomis could not start: {e}"))?;
        let (mail, inbox) = mpsc::unbounded_channel();
        let desk = Desk {
            dir,
            device,
            store: vault::store(Arc::clone(&host)),
            host,
            runtime,
            mail: mail.clone(),
            account: None,
            live: None,
            signing_in: None,
            round: 0,
            reason: None,
            before: None,
            screens: Vec::new(),
            sent: HashMap::new(),
            again: None,
            undo: Vec::new(),
            away: true,
            reach: None,
            told: None,
            telling: false,
            choosing: None,
            updates: None,
            looked: None,
            looks_after: UPDATE_LOOK_EVERY,
            hub: github::Hub::default(),
        };
        std::thread::Builder::new()
            .name("loomis".into())
            .spawn(move || desk.run(inbox))
            .map_err(|e| format!("Loomis could not start: {e}"))?;
        Ok(Self { mail })
    }

    /// From now on, looks once a day whether `updates` has a newer version, while the app is in
    /// front.
    pub fn follow_updates(&self, updates: Updates) {
        let _ = self.mail.send(Mail::Updates(updates));
    }

    /// From now on, asks this GitHub instead of github.com.
    pub fn use_github(&self, github: GitHub) {
        let _ = self.mail.send(Mail::GitHub(github));
    }

    /// Takes a `Call` as JSON; `Host::reply` gets the answer under the same `id`.
    pub fn call(&self, id: i64, call: &[u8]) {
        let mail = match serde_json::from_slice(call) {
            Ok(call) => Mail::Call(id, Box::new(call)),
            Err(error) => Mail::Answer(id, Err(format!("Loomis did not understand: {error}"))),
        };
        // Closed only while the process ends.
        let _ = self.mail.send(mail);
    }
}

const SIGN_IN: &str = "Sign in first.";
const CANCELED: &str = "Sign-in canceled.";

type Answer = Result<Done, String>;

/// What a call came to.
struct Done {
    value: Value,
    undo: bool,
}

const DONE: Done = Done {
    value: Value::Null,
    undo: false,
};

fn done(value: impl serde::Serialize) -> Answer {
    let value = serde_json::to_value(value).map_err(|e| e.to_string())?;
    Ok(Done { value, undo: false })
}

/// Why the server gives no place for a screen or a camera.
const fn not_shown(show: Show, error: &AuthError) -> &'static str {
    match (error, show) {
        (AuthError::Server(409), Show::Screen) => {
            "Two people share their screen already. One of them has to stop first."
        }
        (AuthError::Server(409), Show::Camera) => {
            "Nine cameras are on already. One of them has to go off first."
        }
        (AuthError::Server(403), Show::Screen) => {
            "You can\u{2019}t share your screen in this call."
        }
        (AuthError::Server(403), Show::Camera) => "You can\u{2019}t turn on a camera in this call.",
        (AuthError::Server(_), _) => "The call did not take it. Try again in a moment.",
        _ => "You\u{2019}re offline. Try again when you are connected.",
    }
}

enum Mail {
    Call(i64, Box<Call>),
    Answer(i64, Answer),
    /// What is left to do for a call before its answer.
    Rest(i64, extras::Rest),
    /// A file on this phone that can be sent.
    File(i64, Box<Parcel>, PathBuf),
    /// What the server answered, to be put into words.
    Worded(i64, documents::Worded),
    /// There is no smaller picture of a file; it goes there itself.
    Uncopied(i64, AttachmentId, PathBuf),
    /// How many percent of a file are sent, and what came of it.
    SoFar(Uuid, u8),
    Uploaded(Uuid, Result<(), UploadError>),
    /// Something on a screen may have changed.
    Changed,
    Updates(Updates),
    /// A new version is out, and its file for phones still to come.
    UpdateSoon,
    GitHub(GitHub),
    /// The numbers say which sign-in or session it is about: one given up is ignored.
    SignedIn(u64, i64, Result<Box<SignedIn>, String>),
    Token(u64, String),
    /// None when the server was not reached. A call that waits for one of them is answered then.
    Workspaces(
        u64,
        Option<Vec<WorkspaceChoice>>,
        Option<(i64, WorkspaceId)>,
    ),
    /// The server was told where to reach the app, and whether that got through.
    Told(u64, Reach, String, bool),
    Ended(u64),
}

struct SignedIn {
    site: Arc<Site>,
    tokens: Tokens,
    me: Me,
}

/// One Loomis server, and this phone's sign-in there.
struct Site {
    server: String,
    auth: Auth,
    tokens: TokenStore,
}

/// Who is signed in, whichever workspace is open: switching leaves all of this alone, because a
/// refresh token used twice ends the session.
struct Account {
    site: Arc<Site>,
    user: UserId,
    /// Empty until the first refresh after a start.
    access: String,
    workspaces: Vec<WorkspaceChoice>,
    /// Asks for a new access token now.
    wake: Arc<Notify>,
    refreshing: JoinHandle<()>,
}

/// An open workspace.
struct Live {
    engine: Engine,
    last: LastSession,
    watching: AbortHandle,
    /// What the engine was told is on screen.
    chat: Option<(ChannelId, Option<MessageId>)>,
    decisions: bool,
    insights: Vec<InsightsOf>,
    /// Messages the open chat names that were asked for on this connection.
    asked: HashSet<MessageId>,
    /// Since when everything here is as the server has it.
    current: Option<Instant>,
    /// Files that are not sent yet, and the work on the one that is on its way.
    parcels: Parcels,
    sending: Option<AbortHandle>,
    /// The texts on the open screens, so that no change elsewhere has them read again.
    texts: Texts,
    /// How this person has the tasks of a project shown, until the app ends.
    showings: HashMap<ProjectId, Showing>,
    /// How each project's documents show.
    lookings: HashMap<ProjectId, Looking>,
    /// The call this phone is in, as the engine was told.
    in_call: Option<ChannelId>,
}

impl Live {
    /// How much of what was done here the server does not have.
    fn waiting(&self) -> usize {
        self.engine.model().waiting() + self.parcels.len()
    }

    /// What is not here by now does not exist. A long catch-up comes in parts, and the first one
    /// already looks current.
    fn settled(&self) -> bool {
        settles_in(self.current) == Some(Duration::ZERO)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.watching.abort();
        if let Some(sending) = self.sending.take() {
            sending.abort();
        }
    }
}

struct Desk {
    dir: PathBuf,
    device: String,
    store: Arc<keyring_core::CredentialStore>,
    host: Arc<dyn Host>,
    runtime: Runtime,
    mail: mpsc::UnboundedSender<Mail>,
    account: Option<Account>,
    live: Option<Live>,
    /// The call waiting for the browser.
    signing_in: Option<(i64, AbortHandle)>,
    /// Counts sign-ins, those under way too.
    round: u64,
    /// Why the last session ended, for the sign-in screen, and where it was.
    reason: Option<String>,
    before: Option<WorkspaceId>,
    screens: Vec<Screen>,
    /// A digest of what was last sent for each screen; `None` is the session.
    sent: HashMap<Option<Screen>, u64>,
    /// Draws again when whoever is typing may have stopped, or a missing page is surely gone.
    again: Option<AbortHandle>,
    undo: Vec<Vec<Op>>,
    /// No window of the app is in front, as at a start that only a notification caused.
    away: bool,
    /// Where Firebase reaches this app, once Kotlin has said; what the server of this sign-in last
    /// took of it, once that is known; and whether it is being told.
    reach: Option<Reach>,
    told: Option<Reach>,
    telling: bool,
    /// The last request about email on its way.
    choosing: Option<JoinHandle<()>>,
    updates: Option<Updates>,
    /// When it last looked for a newer version. After a failure it tries again the next day.
    looked: Option<SystemTime>,
    /// How long after that it looks by itself again.
    looks_after: Duration,
    hub: github::Hub,
}

/// Where notifications for this app go.
#[derive(Clone, PartialEq)]
enum Reach {
    At(String),
    /// They are turned off.
    Nowhere,
}

impl Desk {
    fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Mail>) {
        self.resume();
        self.publish();
        while let Some(mail) = inbox.blocking_recv() {
            self.handle(mail);
            // Everything already waiting goes into the same round of drawing.
            while let Ok(mail) = inbox.try_recv() {
                self.handle(mail);
            }
            self.load();
            self.next_file();
            self.publish();
            self.look_when_due();
        }
    }

    fn look_when_due(&mut self) {
        if self.updates.is_none() || self.account.is_none() {
            return;
        }
        let looked = self.looked.and_then(|looked| looked.elapsed().ok());
        if self.away || looked.is_some_and(|ago| ago < self.looks_after) {
            return;
        }
        self.look_for_update(None);
    }

    /// Looks for a newer version; whoever asked under `id` hears what came of it.
    fn look_for_update(&mut self, id: Option<i64>) {
        let (Some(updates), Some(account)) = (&self.updates, &self.account) else {
            if let Some(id) = id {
                let why = "This Loomis was not made for a release, so it has no newer one.";
                self.answer(id, Err(why.into()));
            }
            return;
        };
        self.looked = Some(SystemTime::now());
        self.looks_after = UPDATE_LOOK_EVERY;
        let (updates, server) = (updates.clone(), account.site.server.clone());
        let (host, mail) = (Arc::clone(&self.host), self.mail.clone());
        let later = put_off(&self.dir);
        // Asked for, it is shown at once and not a second time.
        let quiet = (self.live.as_ref()).is_some_and(|it| it.engine.model().is_not_disturbed());
        let asks = id.is_none() && !quiet;
        self.runtime.spawn(async move {
            let found = updates.look(&server).await;
            let newer = match &found {
                // The server's turn first: nothing this person can do yet.
                Ok(Some(found)) if !matches!(found.way, Way::ServerFirst(_)) => Some(Newer {
                    version: found.version.to_string(),
                    page: found.page.clone(),
                    file: match &found.way {
                        Way::Install(signed) => Some(NewerFile {
                            address: updates.phone_file(found.version),
                            size: signed.size(),
                            sha256: signed.sha256(),
                        }),
                        _ => None,
                    },
                    asks: asks && asks_now(found.version, later),
                }),
                _ => None,
            };
            if let Some(newer) = &newer
                && let Ok(event) = serde_json::to_vec(&Event::Update(newer.clone()))
            {
                host.event(&event);
            }
            if matches!(found, Err(UpdateError::NotYet(_))) {
                let _ = mail.send(Mail::UpdateSoon);
            }
            let Some(id) = id else {
                return;
            };
            let answer = match found {
                Ok(Some(found)) if newer.is_none() => Err(format!(
                    "Loomis {} is out. Your server has to be updated first.",
                    found.version
                )),
                Ok(_) => done(Looked {
                    running: updates.running().to_string(),
                    newer,
                }),
                Err(error) => Err(not_found(&error)),
            };
            let _ = mail.send(Mail::Answer(id, answer));
        });
    }

    fn handle(&mut self, mail: Mail) {
        match mail {
            Mail::Call(id, call) => {
                if let Some(answer) = self.call(id, *call) {
                    self.answer(id, answer);
                }
            }
            Mail::Answer(id, answer) => self.answer(id, answer),
            Mail::GitHub(github) => self.hub.api = Some(Arc::new(github)),
            Mail::Rest(id, rest) => {
                let answer = rest(self);
                self.answer(id, answer);
            }
            Mail::File(id, parcel, path) => {
                let answer = self.add_file(*parcel, &path);
                self.answer(id, answer);
            }
            Mail::Worded(id, answer) => {
                let answer = self.word(answer);
                self.answer(id, answer);
            }
            Mail::Uncopied(id, file, path) => {
                if let Some(answer) = self.show_whole(id, file, path) {
                    self.answer(id, answer);
                }
            }
            Mail::SoFar(id, percent) => self.so_far(id, percent),
            Mail::Uploaded(id, sent) => self.uploaded(id, sent),
            Mail::Updates(updates) => self.updates = Some(updates),
            Mail::UpdateSoon => self.looks_after = UPDATE_LOOK_SOON,
            Mail::Changed => {
                self.notices();
                self.run_hooks();
            }
            Mail::SignedIn(round, id, result) => {
                if round == self.round && self.signing_in.take().is_some() {
                    let answer = result.and_then(|signed| self.signed_in(*signed));
                    self.answer(id, answer);
                }
            }
            Mail::Token(round, token) => {
                if let Some(account) = self.account.as_mut().filter(|_| round == self.round) {
                    if let Some(live) = &self.live {
                        live.engine.set_token(token.clone());
                    }
                    account.access = token;
                    // With each one: a token replaced at once is refused the list.
                    self.load_workspaces(None);
                    self.tell_reach();
                }
            }
            Mail::Workspaces(round, workspaces, wanted) => {
                let reached = workspaces.is_some();
                let account = self.account.as_mut().filter(|_| round == self.round);
                if let (Some(account), Some(workspaces)) = (account, workspaces) {
                    account.workspaces = workspaces;
                }
                if let Some((id, to)) = wanted {
                    let answer = if reached {
                        self.switch(to)
                    } else {
                        Err("Loomis could not look for that workspace. Check your connection and try again.".into())
                    };
                    self.answer(id, answer);
                }
            }
            Mail::Told(round, reach, access, got) => {
                if round == self.round {
                    self.telling = false;
                    // A token replaced meanwhile is refused, and the new one came while this ran.
                    let replaced = self.account.as_ref().is_some_and(|a| a.access != access);
                    let newer = self.reach.as_ref() != Some(&reach) || (!got && replaced);
                    // One that failed may have arrived all the same.
                    self.told = got.then_some(reach);
                    if newer {
                        self.tell_reach();
                    }
                }
            }
            Mail::Ended(round) if round == self.round => {
                let waiting = self.live.as_ref().map_or(0, Live::waiting);
                let kept = kept(waiting);
                self.close(Some(format!("Your session ended. Sign in again.{kept}")));
            }
            Mail::Ended(_) => {}
        }
    }

    fn answer(&self, id: i64, answer: Answer) {
        let reply = match answer {
            Ok(done) => Reply {
                error: None,
                value: done.value,
                undo: done.undo,
            },
            Err(error) => Reply {
                error: Some(error),
                value: Value::Null,
                undo: false,
            },
        };
        if let Ok(bytes) = serde_json::to_vec(&reply) {
            self.host.reply(id, &bytes);
        }
    }

    // --- sessions

    fn site(&self, server: &str) -> Result<Arc<Site>, String> {
        let server = address(server);
        let auth = Auth::new(&server)
            .ok()
            .filter(|_| !server.contains(['@', '?', '#']))
            .ok_or("That is not a server Loomis can use. It must start with https://.")?;
        let tokens = TokenStore::new(&self.store, &format!("default@{server}"))
            .map_err(|e| e.to_string())?;
        Ok(Arc::new(Site {
            server,
            auth,
            tokens,
        }))
    }

    fn server_file(&self) -> PathBuf {
        self.dir.join("server")
    }

    fn server(&self) -> String {
        std::fs::read_to_string(self.server_file())
            .ok()
            .filter(|server| !server.is_empty())
            .unwrap_or_else(|| HOSTED_SERVER.into())
    }

    /// Opens the last session from the cache; its first refresh brings the connection.
    fn resume(&mut self) {
        let Some(last) = LastSession::load(&self.dir) else {
            return;
        };
        let Ok(site) = self.site(&self.server()) else {
            return;
        };
        let Ok(Some(refresh)) = site.tokens.load() else {
            return;
        };
        let here = WorkspaceChoice {
            id: last.workspace,
            name: last.workspace_name.clone(),
            mark: Mark::of(last.workspace, None, None),
            role: None,
            needs: None,
        };
        self.enter(site, last.user, String::new(), vec![here], (refresh, 0));
        if let Err(error) = self.open(last) {
            self.leave();
            self.reason = Some(error);
        }
    }

    fn signed_in(&mut self, signed: SignedIn) -> Answer {
        let SignedIn { site, tokens, me } = signed;
        let choices = choices(&me);
        let Some(workspace) = opening(&choices, self.before) else {
            self.revoke(site, tokens.access_token);
            return Err(
                "Your account is not in a workspace yet. Ask an admin to invite you.".into(),
            );
        };
        let last = LastSession {
            workspace: workspace.id,
            user: me.user,
            workspace_name: workspace.name.clone(),
            user_name: me.name.clone(),
        };
        // Without these the session still works now; the next start asks to sign in again.
        let kept = site.tokens.save(&tokens.refresh_token).is_ok()
            && last.save(&self.dir).is_ok()
            && std::fs::write(self.server_file(), &site.server).is_ok();
        let refresh = (tokens.refresh_token, tokens.access_expires_in);
        self.enter(site, me.user, tokens.access_token, choices, refresh);
        if let Err(error) = self.open(last) {
            self.close(None);
            return Err(error);
        }
        self.before = None;
        if !kept {
            self.notice(
                "Loomis could not remember this sign-in. You will sign in again next time.",
            );
        }
        Ok(DONE)
    }

    /// Takes up a sign-in and keeps its access token fresh.
    fn enter(
        &mut self,
        site: Arc<Site>,
        user: UserId,
        access: String,
        workspaces: Vec<WorkspaceChoice>,
        (refresh, expires_in): (String, u32),
    ) {
        self.round += 1;
        (self.told, self.telling) = (None, false);
        let (mail, round) = (self.mail.clone(), self.round);
        let wake = Arc::new(Notify::new());
        let (here, woken) = (Arc::clone(&site), Arc::clone(&wake));
        let refreshing = self.runtime.spawn(async move {
            let (fresh, mut tokens) = mpsc::unbounded_channel();
            let hand_on = async {
                while let Some(token) = tokens.recv().await {
                    let _ = mail.send(Mail::Token(round, token));
                }
            };
            tokio::select! {
                ended = keep_fresh(&here.auth, &here.tokens, refresh, expires_in, &fresh, &woken) => {
                    if ended == Ended::SignedOut {
                        let _ = mail.send(Mail::Ended(round));
                    }
                }
                () = hand_on => {}
            }
        });
        self.account = Some(Account {
            site,
            user,
            access,
            workspaces,
            wake,
            refreshing,
        });
    }

    /// Lets go of the sign-in, once nothing can save a token for it any more.
    fn leave(&mut self) -> Option<Account> {
        let mut account = self.account.take()?;
        self.round += 1;
        account.refreshing.abort();
        // Canceled is what it should be.
        let _ = self.runtime.block_on(&mut account.refreshing);
        Some(account)
    }

    /// Opens a workspace of the account from its cache, in place of the one that is open.
    fn open(&mut self, last: LastSession) -> Result<(), String> {
        let account = self.account.as_ref().ok_or(SIGN_IN)?;
        let site = &account.site;
        let cache = cache_path(&self.dir, &site.server, last.workspace, last.user);
        let config = Config {
            server: site.server.clone(),
            workspace: last.workspace,
            user: last.user,
            token: account.access.clone(),
        };
        let engine = Seal::of(&self.store, "default")
            .map_err(CacheError::from)
            .and_then(|seal| Cache::open(&cache)?.sealed(seal))
            .map_err(client::EngineError::from)
            .and_then(|store| Engine::start(config, store))
            .map_err(|e| format!("Loomis cannot open its local copy: {e}"))?;
        engine.set_here(whereabouts(self.away));
        let mut status = engine.watch();
        let (mail, wake) = (self.mail.clone(), Arc::clone(&account.wake));
        let watching = self.runtime.spawn(async move {
            let mut before = Connection::Connecting;
            loop {
                if let Ok(Err(_)) = tokio::time::timeout(TICK, status.changed()).await {
                    return;
                }
                let now = status.borrow_and_update().connection;
                if now == Connection::NeedsAuth && before != now {
                    wake.notify_one();
                }
                before = now;
                if mail.send(Mail::Changed).is_err() {
                    return;
                }
            }
        });
        self.live = Some(Live {
            engine,
            last,
            watching: watching.abort_handle(),
            chat: None,
            decisions: false,
            insights: Vec::new(),
            asked: HashSet::new(),
            current: None,
            parcels: Parcels::open(Parcels::beside(&cache)),
            sending: None,
            texts: Texts::default(),
            showings: HashMap::new(),
            lookings: HashMap::new(),
            in_call: None,
        });
        self.reason = None;
        self.undo.clear();
        self.sent.clear();
        self.leave_hooks();
        self.follow();
        Ok(())
    }

    /// Reads again which workspaces this person is in, and opens the one that is `wanted`.
    fn load_workspaces(&self, wanted: Option<(i64, WorkspaceId)>) {
        let Some(account) = &self.account else {
            return;
        };
        let (site, access) = (Arc::clone(&account.site), account.access.clone());
        let (mail, round) = (self.mail.clone(), self.round);
        self.runtime.spawn(async move {
            // Offline, the switcher shows what it knew.
            let workspaces = site.auth.me(&access).await.ok().map(|me| choices(&me));
            let _ = mail.send(Mail::Workspaces(round, workspaces, wanted));
        });
    }

    /// Tells the server where to reach this app, unless it knows: one request at a time, so an
    /// older one cannot win. What did not get through is told again with the next access token, or
    /// when the app comes to the front.
    fn tell_reach(&mut self) {
        let (Some(account), Some(reach)) = (&self.account, &self.reach) else {
            return;
        };
        if self.telling || account.access.is_empty() || self.told.as_ref() == Some(reach) {
            return;
        }
        self.telling = true;
        let (site, access) = (Arc::clone(&account.site), account.access.clone());
        let (mail, round, reach) = (self.mail.clone(), self.round, reach.clone());
        self.runtime.spawn(async move {
            let token = match &reach {
                Reach::At(token) => Some(token.clone()),
                Reach::Nowhere => None,
            };
            let got = site.auth.push_device(&access, token).await.is_ok();
            let _ = mail.send(Mail::Told(round, reach, access, got));
        });
    }

    /// Ends a session on the server; offline it runs out there by itself.
    fn revoke(&self, site: Arc<Site>, access: String) {
        if !access.is_empty() {
            self.runtime
                .spawn(async move { site.auth.sign_out(&access).await });
        }
    }

    /// Ends the session on this phone. One the server ended gives a `reason` and leaves what the
    /// server never got, for the same person's next sign-in.
    fn close(&mut self, reason: Option<String>) {
        let github = self.forget_github();
        self.leave_hooks();
        let Some(account) = self.leave() else {
            return;
        };
        // Dropping it closes the cache, so the file can go.
        let open = self.live.take().map(|live| live.last.workspace);
        let ended = reason.is_some();
        self.before = open.filter(|_| ended);
        // A missing file is the goal; any other failure leaves only names behind.
        let _ = LastSession::remove(&self.dir);
        let site = &account.site;
        let mut forgotten = site.tokens.clear().is_ok() && github;
        let open = open.map(|space| cache_path(&self.dir, &site.server, space, account.user));
        // The list of workspaces may not have come yet, or may miss one they are out of by now.
        let mut caches = caches_of(&self.dir, account.user);
        caches.extend(open.clone().filter(|open| !caches.contains(open)));
        for cache in caches {
            // Signing out here does not speak for changes that wait in another workspace.
            let keep_unsent = ended || Some(&cache) != open.as_ref();
            forgotten &= forget(&site.tokens, Some(&cache), keep_unsent).is_ok();
            let files = Parcels::beside(&cache);
            if !keep_unsent && files.exists() {
                forgotten &= std::fs::remove_dir_all(files).is_ok();
            }
        }
        let shown = self.shown();
        forgotten &= !shown.exists() || std::fs::remove_dir_all(shown).is_ok();
        if !forgotten {
            self.notice("Loomis could not remove all of its files from this phone.");
        }
        if !ended {
            self.revoke(account.site, account.access);
        }
        self.reason = reason;
        self.undo.clear();
        self.screens.clear();
        self.sent.clear();
    }

    // --- what the app sees

    fn notice(&self, text: &str) {
        self.send(&Event::Notice { text: text.into() });
    }

    fn send(&self, event: &Event) {
        if let Ok(bytes) = serde_json::to_vec(event) {
            self.host.event(&bytes);
        }
    }

    /// Tells about changes the server refused, once for each reason.
    fn notices(&mut self) {
        let mut texts = Vec::new();
        if let Some(live) = &mut self.live {
            while let Ok(refused) = live.engine.rejections().try_recv() {
                let text = refusal(&refused);
                if !texts.contains(&text) {
                    texts.push(text);
                }
            }
            if live.engine.take_lost() {
                texts.push("Some changes from last time could not be read and were not sent.");
            }
            // Read as they come so they never pile up; the Inbox shows them.
            while live.engine.arrivals().try_recv().is_ok() {}
            while live.engine.rings().try_recv().is_ok() {}
        }
        for text in texts {
            self.notice(text);
        }
    }

    /// Sends the session and every watched screen that reads differently from what was sent.
    fn publish(&mut self) {
        // Asked before the rows are read: the answer may arrive in between.
        let mut wait = None;
        if let Some(live) = &mut self.live {
            let current = live.engine.watch().borrow().current;
            live.current = current.then(|| live.current.unwrap_or_else(Instant::now));
            wait = settles_in(live.current);
        }
        let settled = wait == Some(Duration::ZERO);
        let texts = self.live.as_mut().map(|live| mem::take(&mut live.texts));
        let texts = texts.unwrap_or_default().next();
        let showings = self.live.as_mut().map(|live| mem::take(&mut live.showings));
        let showings = showings.unwrap_or_default();
        let (events, texts, showings): (Vec<(Option<Screen>, Event)>, _, _) =
            if let (Some(live), Some(account)) = (&self.live, &self.account) {
                let model = live.engine.model();
                let mut view = View::new(&model);
                view.texts = texts;
                view.showings = showings;
                view.lookings.clone_from(&live.lookings);
                let session = Event::Session(session(live, account, &view));
                let screens = self.screens.iter();
                let screens = screens.map(|&screen| {
                    let mut event = view.screen(screen);
                    match &mut event {
                        Event::Chat(chat) => {
                            chat.going = live.parcels.to_chat(chat.chat.id, chat.thread);
                        }
                        Event::Task(task) => task.going = live.parcels.to_task(task.task.id),
                        Event::Documents(data) => {
                            data.going = live.parcels.among_documents(data.project.id);
                        }
                        _ => {}
                    }
                    (Some(screen), event)
                });
                let events = std::iter::once((None, session)).chain(screens).collect();
                (events, view.texts, view.showings)
            } else {
                let session = Session::SignedOut {
                    server: self.server(),
                    hosted: HOSTED_SERVER.into(),
                    reason: self.reason.clone(),
                };
                (vec![(None, Event::Session(session))], texts, showings)
            };
        if let Some(live) = &mut self.live {
            live.texts = texts;
            live.showings = showings;
        }
        let any = |of: fn(&Event) -> bool| events.iter().any(|(_, event)| of(event));
        let missing = !settled && any(|event| matches!(event, Event::Gone { .. }));
        let typing = any(|event| matches!(event, Event::Chat(chat) if !chat.typing.is_empty()));
        let stops = typing.then(|| Duration::from_millis(TYPING_MS.unsigned_abs()));
        self.look_again(wait.filter(|_| missing).or(stops));
        for (screen, event) in events {
            // A page opened from a notification can be here before its rows are.
            if matches!(event, Event::Gone { .. }) && !settled {
                continue;
            }
            let Ok(bytes) = serde_json::to_vec(&event) else {
                continue;
            };
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            let digest = hasher.finish();
            if self.sent.insert(screen, digest) != Some(digest) {
                self.host.event(&bytes);
            }
        }
    }

    /// Nothing arrives when someone stops typing or a page stays missing, so time decides.
    fn look_again(&mut self, after: Option<Duration>) {
        if let Some(waiting) = self.again.take() {
            waiting.abort();
        }
        if let Some(after) = after {
            let mail = self.mail.clone();
            let task = self.runtime.spawn(async move {
                tokio::time::sleep(after).await;
                let _ = mail.send(Mail::Changed);
            });
            self.again = Some(task.abort_handle());
        }
    }

    /// Keeps the open task's comments and the open chat loaded.
    fn follow(&mut self) {
        let task = self.screens.iter().rev().find_map(|screen| match screen {
            Screen::Task { id } => Some(*id),
            _ => None,
        });
        let chat = self.open_chat();
        let decisions = chat.is_none() && self.screens.contains(&Screen::Decisions);
        if let Some(live) = &mut self.live {
            live.engine.open_thread(task);
            if (live.chat, live.decisions) != (chat, decisions) {
                (live.chat, live.decisions) = (chat, decisions);
                live.asked.clear();
                let (channel, thread) = chat.unzip();
                if decisions {
                    live.engine.open_decisions();
                } else {
                    live.engine.open_chat(channel, thread.flatten());
                }
            }
        }
    }

    /// The chat on top, with the message whose answers it shows.
    fn open_chat(&self) -> Option<(ChannelId, Option<MessageId>)> {
        self.screens.iter().rev().find_map(|screen| match screen {
            Screen::Chat { channel, thread } => Some((*channel, *thread)),
            Screen::Channel { id } => Some((*id, None)),
            _ => None,
        })
    }

    /// Asks for what the screens show and nobody sends by itself: figures, the message above an open
    /// thread, and messages that others reply to.
    fn load(&mut self) {
        let Some(live) = &mut self.live else {
            return;
        };
        let wanted = insights(&self.screens, live);
        if live.insights != wanted {
            live.engine.open_insights(wanted.iter().copied());
            live.insights = wanted;
        }
        let online = live.engine.watch().borrow().connection == Connection::Online;
        if !online {
            live.asked.clear();
            return;
        }
        let missing = missing(live);
        if !missing.is_empty() {
            live.asked.extend(&missing);
            live.engine.load_messages(missing);
        }
    }

    // --- calls

    /// `None` when the answer comes later.
    fn call(&mut self, id: i64, call: Call) -> Option<Answer> {
        match call {
            Call::Providers { server } => self.providers(id, &server).err().map(Err),
            Call::SignIn { server, provider } => self.sign_in(id, &server, provider).err().map(Err),
            Call::CancelSignIn => {
                self.cancel_sign_in();
                Some(Ok(DONE))
            }
            Call::LookForUpdate => {
                self.look_for_update(Some(id));
                None
            }
            Call::PutOffUpdate { version } => {
                // Without the file the next start only asks sooner.
                if let Ok(version) = version.parse() {
                    keep_put_off(&self.dir, version).ok();
                }
                Some(Ok(DONE))
            }
            Call::SignOut => {
                self.close(None);
                Some(Ok(DONE))
            }
            Call::Away { away } => {
                self.away = away;
                if let Some(live) = &self.live {
                    live.engine.set_here(whereabouts(away));
                    if !away {
                        live.engine.retry();
                        self.tell_reach();
                    }
                }
                Some(Ok(DONE))
            }
            Call::Looks => Some(done(looks())),
            Call::SetStatus { status } => Some(self.set_status(status)),
            Call::Push { token } => {
                self.reach = Some(token.map_or(Reach::Nowhere, Reach::At));
                self.tell_reach();
                Some(Ok(DONE))
            }
            Call::Watch { screens } => {
                self.sent
                    .retain(|sent, _| sent.is_none_or(|sent| screens.contains(&sent)));
                self.screens = screens;
                self.follow();
                Some(Ok(DONE))
            }
            call @ (Call::SendFile { .. }
            | Call::AddFile { .. }
            | Call::RetryFile { .. }
            | Call::CancelFile { .. }
            | Call::ShowFile { .. }
            | Call::ReadFile { .. }
            | Call::AboutFile { .. }
            | Call::SaveFile { .. }) => self.of_files(id, call),
            call @ (Call::ShowDocuments { .. }
            | Call::PlacesFor { .. }
            | Call::MakeFolder { .. }
            | Call::EraseDocuments { .. }
            | Call::AddDocument { .. }
            | Call::SearchFiles { .. }) => self.of_documents(id, call),
            call @ (Call::Storage
            | Call::ListFiles { .. }
            | Call::StorageRules
            | Call::SetStorageRules { .. }
            | Call::EmptyFileTrash) => self.of_storage(id, call),
            // Joined on the page of an invitation, this phone has not heard of it yet.
            Call::SwitchWorkspace { id: to } if self.unknown(to) => {
                self.load_workspaces(Some((id, to)));
                None
            }
            Call::Email { choices } => self.email(id, choices).err().map(Err),
            call @ (Call::Ring { .. }
            | Call::CallPeople { .. }
            | Call::StopRing { .. }
            | Call::AnswerRing { .. }
            | Call::DeclineElsewhere { .. }) => self.ring(id, call).err().map(Err),
            Call::JoinCall { channel } => self.join_call(id, channel).err().map(Err),
            Call::Show { channel, show, on } => self.show(id, channel, show, on).err().map(Err),
            Call::ModerateCall {
                channel,
                user,
                action,
            } => self.moderate(id, channel, user, action).err().map(Err),
            Call::Picture { id: picture } => self.find_picture(id, picture).err().map(Err),
            call @ (Call::SetPicture { .. } | Call::RemovePicture | Call::SetLook { .. }) => {
                self.dress(id, call).err().map(Err)
            }
            Call::InviteLink => self.invite_link(id, None).err().map(Err),
            Call::ChangeInviteLink { change } => self.invite_link(id, Some(change)).err().map(Err),
            Call::Extra(call) => self.extra(id, call),
            Call::Setup(call) => self.of_setup(id, call),
            Call::Triage(call) => Some(self.triage(call)),
            Call::Schedule(call) => Some(self.schedule(call)),
            Call::GitHub(call) => self.github(id, call),
            other => Some(self.act(other)),
        }
    }

    fn find_picture(&self, id: i64, picture: PictureId) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        self.await_answer(id, engine.picture_file(picture), |place| match place {
            Ok(place) => done(place),
            Err(_) => Err(NO_ANSWER.into()),
        });
        Ok(())
    }

    /// Changes this person's picture, or what stands for the workspace. The change comes back to
    /// every screen through sync.
    fn dress(&self, id: i64, call: Call) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine.ask(async move |auth, token, workspace| match call {
            Call::SetPicture {
                workspace: ours,
                path,
            } => {
                let bytes = tokio::fs::read(path).await?;
                if ours {
                    auth.set_workspace_picture(&token, workspace, bytes).await
                } else {
                    auth.set_my_picture(&token, bytes).await
                }
            }
            Call::SetLook { look } => auth.set_workspace_look(&token, workspace, look).await,
            _ => auth.remove_my_picture(&token).await,
        });
        self.await_answer(id, asked, |got| {
            let error = match got {
                Ok(()) => return Ok(DONE),
                Err(AuthError::Server(403)) => "Only owners and admins change this.",
                Err(AuthError::Server(404 | 405)) => {
                    "Your Loomis server is too old for pictures. Ask for an update."
                }
                Err(AuthError::Server(400 | 413 | 415 | 422) | AuthError::Io(_)) => {
                    "This picture cannot be used. Try another one."
                }
                Err(_) => "You\u{2019}re offline. Nothing was changed.",
            };
            Err(error.into())
        });
        Ok(())
    }

    fn invite_link(&self, id: i64, change: Option<InviteLinkChange>) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine.ask(async move |auth, token, workspace| match change {
            Some(change) => auth.change_invite_link(&token, workspace, change).await,
            None => auth.invite_link(&token, workspace).await,
        });
        self.await_answer(id, asked, move |got| match got {
            Ok(link) => done(link),
            Err(AuthError::Server(403)) => Err("Your role can\u{2019}t invite people.".into()),
            Err(AuthError::Server(_)) if change.is_some() => {
                Err("The invite link was not changed.".into())
            }
            Err(_) if change.is_some() => {
                Err("You\u{2019}re offline. The invite link was not changed.".into())
            }
            Err(_) => Err("The invite link did not load.".into()),
        });
        Ok(())
    }

    fn providers(&self, id: i64, server: &str) -> Result<(), String> {
        let site = self.site(server)?;
        let mail = self.mail.clone();
        self.runtime.spawn(async move {
            let answer = match site.auth.providers().await {
                Ok(providers) => done(providers),
                Err(_) => Err(format!(
                    "No answer from {}. Check the address and your connection.",
                    site.server
                )),
            };
            let _ = mail.send(Mail::Answer(id, answer));
        });
        Ok(())
    }

    /// Rings people, stops that, or answers a ring; the server's word is awaited beside this
    /// thread.
    fn ring(&self, id: i64, call: Call) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        match call {
            Call::Ring { channel, users } => {
                let names = first_names(engine, &users);
                self.reply(id, engine.ring(channel, users), move |refused| {
                    done(not_rung(&names, refused))
                });
            }
            Call::CallPeople { name, users } => {
                let name = call_name(&engine.model(), &name, &users)?;
                let names = first_names(engine, &users);
                let (channel, asked) = engine.call_people(name, users);
                self.reply(id, asked, move |refused| {
                    let refused = not_rung(&names, refused);
                    done(Called { channel, refused })
                });
            }
            Call::StopRing { channel, user } => {
                self.reply(id, engine.stop_ringing(channel, user), |()| Ok(DONE));
            }
            Call::AnswerRing {
                channel,
                accept,
                said,
            } => self.reply(id, engine.answer_ring(channel, accept, said), |()| Ok(DONE)),
            Call::DeclineElsewhere { workspace, channel } => {
                let asked = engine.decline_elsewhere(workspace, channel);
                self.reply(id, asked, |()| Ok(DONE));
            }
            _ => {}
        }
        Ok(())
    }

    fn reply<T: Send + 'static>(
        &self,
        id: i64,
        asked: Asked<T>,
        answer: impl FnOnce(T) -> Answer + Send + 'static,
    ) {
        self.await_answer(id, asked, |got| match got {
            Ok(got) => answer(got),
            Err(AuthError::Server(404)) => Err("That call is over.".into()),
            Err(AuthError::Server(503)) => Err("This server has no calls.".into()),
            Err(AuthError::Server(_)) => Err("You cannot call there.".into()),
            Err(_) => Err(format!("That did not work: {NO_ANSWER}.")),
        });
    }

    fn await_answer<T: Send + 'static>(
        &self,
        id: i64,
        asked: Asked<T>,
        answer: impl FnOnce(Result<T, AuthError>) -> Answer + Send + 'static,
    ) {
        let mail = self.mail.clone();
        self.runtime.spawn(async move {
            let got = asked.await.unwrap_or(Err(AuthError::Timeout));
            let _ = mail.send(Mail::Answer(id, answer(got)));
        });
    }

    fn join_call(&self, id: i64, channel: ChannelId) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine.ask(async move |auth, token, workspace| {
            auth.join_voice(&token, JoinVoice { workspace, channel })
                .await
        });
        self.await_answer(id, asked, |got| {
            done(match got {
                Ok(pass) => Door::Open(pass),
                Err(AuthError::Server(403 | 404)) => Door::NoAccess,
                Err(AuthError::Server(409)) => Door::Full,
                Err(AuthError::Server(401)) => Door::Offline,
                Err(AuthError::Server(_)) => Door::Off,
                Err(_) => Door::Offline,
            })
        });
        Ok(())
    }

    fn show(&self, id: i64, channel: ChannelId, show: Show, on: bool) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine.ask(async move |auth, token, workspace| {
            let ask = ShowInCall {
                workspace,
                channel,
                show,
                on,
            };
            auth.show_in_call(&token, ask).await
        });
        self.await_answer(id, asked, move |got| match got {
            Ok(()) => Ok(DONE),
            Err(error) => Err(not_shown(show, &error).into()),
        });
        Ok(())
    }

    /// Says it to the server, and puts this person into an open channel whose call they joined.
    fn in_call(&mut self, channel: Option<ChannelId>, muted: bool, sound_off: bool) -> Answer {
        let live = self.live.as_mut().ok_or(SIGN_IN)?;
        let mut ops = Vec::new();
        if live.in_call != channel {
            live.in_call = channel;
            live.engine.set_voice(channel);
            ops.extend(channel.and_then(|channel| belong(&live.engine, channel)));
        }
        if channel.is_some() {
            live.engine.set_call_state(muted, sound_off);
        }
        self.mutate(ops)?;
        Ok(DONE)
    }

    fn moderate(
        &self,
        id: i64,
        channel: ChannelId,
        user: UserId,
        action: CallAction,
    ) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let asked = engine.ask(async move |auth, token, workspace| {
            let ask = ModerateCall {
                workspace,
                channel,
                user,
                action,
            };
            auth.moderate_call(&token, ask).await
        });
        self.await_answer(id, asked, |got| {
            let error = match got {
                Ok(()) => return Ok(DONE),
                Err(AuthError::Server(403)) => "You may not do that to them.",
                Err(AuthError::Server(404)) => "They are not in the call any more.",
                Err(AuthError::Server(409)) => "That call is full.",
                Err(AuthError::Server(401)) => "You\u{2019}re offline. Nothing was changed.",
                Err(AuthError::Server(_)) => "Calls do not work right now.",
                Err(_) => "You\u{2019}re offline. Nothing was changed.",
            };
            Err(error.into())
        });
        Ok(())
    }

    fn set_status(&self, status: OwnStatus) -> Answer {
        let live = self.live.as_ref().ok_or(SIGN_IN)?;
        let chosen = ChosenStatus::from(status).checked(client::now_ms());
        let chosen = chosen.map_err(|e| format!("Your status was not changed: {e}."))?;
        if !live.engine.model().keeps_status() {
            return Err("Your Loomis server is too old for statuses. Ask for an update.".into());
        }
        live.engine.set_status(chosen);
        Ok(DONE)
    }

    /// One after the other: each request holds every choice, and the last one stays.
    fn email(&mut self, id: i64, choices: Option<EmailChoices>) -> Result<(), String> {
        let account = self.account.as_ref().ok_or(SIGN_IN)?;
        let workspace = self.live.as_ref().ok_or(SIGN_IN)?.last.workspace;
        let (site, access) = (Arc::clone(&account.site), account.access.clone());
        let (mail, wake) = (self.mail.clone(), Arc::clone(&account.wake));
        let before = self.choosing.take();
        self.choosing = Some(self.runtime.spawn(async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            let got = match choices {
                Some(choices) => {
                    let saved = site.auth.choose_email(&access, workspace, choices).await;
                    saved.map(|()| choices)
                }
                None => site.auth.email_choices(&access, workspace).await,
            };
            let what = if choices.is_some() {
                "were not changed"
            } else {
                "did not load"
            };
            let answer = match got {
                Ok(choices) => done(choices),
                Err(error) => {
                    if matches!(error, AuthError::Server(401)) {
                        wake.notify_one();
                    }
                    Err(no_choices(what, &error))
                }
            };
            let _ = mail.send(Mail::Answer(id, answer));
        }));
        Ok(())
    }

    fn cancel_sign_in(&mut self) {
        if let Some((waiting, task)) = self.signing_in.take() {
            task.abort();
            self.answer(waiting, Err(CANCELED.into()));
        }
    }

    fn sign_in(&mut self, id: i64, server: &str, provider: Provider) -> Result<(), String> {
        if self.account.is_some() {
            return Err("You are signed in already.".into());
        }
        // Whoever asks again gave up on the one before: its page may be closed.
        self.cancel_sign_in();
        let site = self.site(server)?;
        self.round += 1;
        let (mail, round) = (self.mail.clone(), self.round);
        let (host, device) = (Arc::clone(&self.host), self.device.clone());
        let task = self.runtime.spawn(async move {
            let open = |url: &str| {
                if host.browse(url) {
                    Ok(())
                } else {
                    Err(std::io::Error::other("no browser opened"))
                }
            };
            let sheet = match provider {
                Provider::Google => ask_google(&site.auth, &host).await,
                Provider::Microsoft | Provider::GitHub => Ok((GoogleSheet::Unavailable, None)),
            };
            let signed = match sheet {
                Ok((GoogleSheet::Statement(id_token), Some(made))) => {
                    let signed = site.auth.sign_in_with_statement(id_token, made, &device);
                    signed.await
                }
                Ok((GoogleSheet::Unavailable | GoogleSheet::Statement(_), _)) => {
                    site.auth.sign_in(provider, &device, open).await
                }
                Ok((GoogleSheet::Closed, _)) => {
                    let _ = mail.send(Mail::SignedIn(round, id, Err(CANCELED.into())));
                    return;
                }
                Err(error) => Err(error),
            };
            let result = match signed {
                Ok((tokens, me)) => Ok(Box::new(SignedIn { site, tokens, me })),
                Err(error) => Err(sign_in_error(&error)),
            };
            let _ = mail.send(Mail::SignedIn(round, id, result));
        });
        self.signing_in = Some((id, task.abort_handle()));
        Ok(())
    }

    /// Answers with the new milestone, if the plan is one.
    fn make_plan(&mut self, ops: Vec<Op>) -> Answer {
        let made = ops.iter().find_map(|op| match op {
            Op::CreateMilestone { id, .. } => Some(id.as_uuid()),
            Op::CreateCycle { id, .. } => Some(id.as_uuid()),
            _ => None,
        });
        let Done { undo, .. } = self.edit(ops)?;
        Ok(Done {
            undo,
            ..done(made)?
        })
    }

    /// The calls that need an open workspace.
    fn act(&mut self, call: Call) -> Answer {
        let live = self.live.as_ref().ok_or(SIGN_IN)?;
        match call {
            Call::Retry => {
                live.engine.retry();
                Ok(DONE)
            }
            Call::SwitchWorkspace { id } => self.switch(id),
            Call::Search { query } => {
                let model = live.engine.model();
                done(View::new(&model).search(&query))
            }
            Call::CheckAddresses { text } => {
                let model = live.engine.model();
                done(View::new(&model).addressed(&text))
            }
            Call::ShareReport { of } => {
                let model = live.engine.model();
                done(View::new(&model).shared(of)?)
            }
            Call::FindTask { key } => match live.engine.model().issue_by_key(&key) {
                None if live.settled() => Err("That task is no longer here.".into()),
                found => done(found),
            },
            Call::LoadOlderComments { task } => {
                live.engine.load_older(task);
                Ok(DONE)
            }
            Call::ReadTask { task } => {
                let model = live.engine.model();
                if model.history(task).is_none() {
                    return Ok(DONE);
                }
                let ids = model.unread_about(task);
                drop(model);
                self.act(Call::ReadInbox { ids, read: true })
            }
            Call::ReadChat { channel, thread } => {
                let ops = read_chat(&live.engine, channel, thread);
                self.edit(ops)
            }
            Call::InCall {
                channel,
                muted,
                sound_off,
            } => self.in_call(channel, muted, sound_off),
            Call::CloseRing { channel, user } => {
                live.engine.close_ring(channel, user);
                Ok(DONE)
            }
            Call::ReactMessage { id, emoji, on } => self.react(id, &emoji, on),
            Call::Undo => {
                let step = self.undo.last().ok_or("Nothing to undo.")?.clone();
                self.mutate(step)?;
                self.undo.pop();
                Ok(DONE)
            }
            Call::TiesFor { task, tie, query } => done(ties(&live.engine, task, tie, &query)),
            Call::LeaveChannel { channel } => {
                let user = live.engine.model().me();
                let on = false;
                self.mutate(vec![Op::SetChannelMember { channel, user, on }])?;
                Ok(DONE)
            }
            Call::ShowAs { project, showing } => {
                let live = self.live.as_mut().ok_or(SIGN_IN)?;
                live.showings.insert(project, showing);
                Ok(DONE)
            }
            call @ (Call::LoadOlderMessages { .. }
            | Call::Typing { .. }
            | Call::FindMessage { .. }
            | Call::WhoReacted { .. }
            | Call::Emoji { .. }
            | Call::FindEmoji { .. }
            | Call::OftenUsed
            | Call::UsedEmoji { .. }
            | Call::Draft { .. }
            | Call::SaveDraft { .. }) => in_chat(&live.engine, call),
            other => self.make(other),
        }
    }

    /// The calls that write. Those that make something answer with its id.
    fn make(&mut self, call: Call) -> Answer {
        let live = self.live.as_ref().ok_or(SIGN_IN)?;
        match call {
            Call::OpenDirect { user } => {
                let (id, ops) = open_direct(&live.engine, user)?;
                self.mutate(ops)?;
                done(id)
            }
            Call::CreateChannel {
                name,
                private,
                members,
                voice,
                client,
                topic,
            } => {
                let kind = match (client, private) {
                    (true, _) => ChannelKind::Client,
                    (false, true) => ChannelKind::Private,
                    (false, false) => ChannelKind::Public,
                };
                let words = (&*name, &*topic);
                let (id, op) = create_channel(&live.engine, words, kind, members, voice)?;
                let Done { undo, .. } = self.edit(vec![op])?;
                Ok(Done { undo, ..done(id)? })
            }
            Call::TaskFromMessage { id, project } => {
                let (task, ops) = task_from_message(&live.engine, id, project)?;
                self.mutate(ops)?;
                done(task)
            }
            call @ Call::CreateTask { .. } => {
                let (id, ops) = create_task(&live.engine, call)?;
                self.mutate(ops)?;
                done(id)
            }
            Call::CreateProject { name, key, color } => {
                let (id, op) = create_project(&live.engine, &name, key, color)?;
                self.mutate(vec![op])?;
                done(id)
            }
            call @ Call::SaveView { .. } => {
                let (id, op) = save_view(&live.engine, call)?;
                self.mutate(vec![op])?;
                done(id)
            }
            call @ Call::SaveRole { .. } => {
                let (id, op) = save_role(&live.engine.model(), call)?;
                let Done { undo, .. } = self.edit(vec![op])?;
                Ok(Done { undo, ..done(id)? })
            }
            call @ Call::MakeLabel { .. } => {
                let (id, op) = make_label(&live.engine, call)?;
                self.mutate(vec![op])?;
                done(id)
            }
            call @ (Call::MakePlan { .. } | Call::MakeSprint { .. }) => {
                let ops = ops(&live.engine, call)?;
                self.make_plan(ops)
            }
            call @ (Call::EditTasks { .. } | Call::MoveTasks { .. }) => {
                let ops = ops(&live.engine, call)?;
                let changed = ops.len();
                let Done { undo, .. } = self.edit(ops)?;
                Ok(Done {
                    undo,
                    ..done(changed)?
                })
            }
            other => {
                let ops = ops(&live.engine, other)?;
                self.edit(ops)
            }
        }
    }

    fn react(&mut self, id: MessageId, emoji: &str, on: bool) -> Answer {
        let live = self.live.as_ref().ok_or(SIGN_IN)?;
        let call = Call::ReactMessage {
            id,
            emoji: emoji.to_owned(),
            on,
        };
        let ops = ops(&live.engine, call)?;
        if on {
            live.engine.used_emoji(emoji);
        }
        self.edit(ops)
    }

    /// Someone is signed in, and it is none of the workspaces they were in when last asked.
    fn unknown(&self, to: WorkspaceId) -> bool {
        let account = self.account.as_ref();
        account.is_some_and(|account| account.workspaces.iter().all(|space| space.id != to))
    }

    fn switch(&mut self, to: WorkspaceId) -> Answer {
        let (live, account) = self
            .live
            .as_ref()
            .zip(self.account.as_ref())
            .ok_or(SIGN_IN)?;
        let choice = account.workspaces.iter().find(|space| space.id == to);
        let choice = choice.ok_or("You are not in that workspace.")?.clone();
        if live.last.workspace == to {
            return Ok(DONE);
        }
        let left = live.last.workspace_name.clone();
        let waiting = live.waiting();
        let last = LastSession {
            workspace: to,
            workspace_name: choice.name,
            ..live.last.clone()
        };
        // Failing, it leaves the open workspace as it is.
        self.open(last.clone())?;
        // Not saved, the next start opens the workspace before this one.
        let _ = last.save(&self.dir);
        match waiting {
            0 => {}
            1 => self.notice(&format!(
                "1 change in {left} goes out when you open it again."
            )),
            n => self.notice(&format!(
                "{n} changes in {left} go out when you open it again."
            )),
        }
        Ok(DONE)
    }

    /// Sends `ops` as one step that `Undo` takes back.
    fn edit(&mut self, ops: Vec<Op>) -> Answer {
        if ops.is_empty() {
            return Ok(DONE);
        }
        let live = self.live.as_ref().ok_or(SIGN_IN)?;
        // Read before applying: the inverse puts back what the rows show now.
        let mut undo: Vec<Op> = {
            let model = live.engine.model();
            ops.iter()
                .filter_map(|op| model.inverse(op).or_else(|| back(&model, op)))
                .collect()
        };
        self.mutate(ops)?;
        undo.reverse();
        let undoable = !undo.is_empty();
        if undoable {
            if self.undo.len() == UNDO_STEPS {
                self.undo.remove(0);
            }
            self.undo.push(undo);
        }
        Ok(Done {
            value: Value::Null,
            undo: undoable,
        })
    }

    fn mutate(&self, ops: Vec<Op>) -> Result<(), String> {
        let live = self.live.as_ref().ok_or(SIGN_IN)?;
        if live.engine.model().waiting() + ops.len() > OUTBOX_MAX {
            return Err("Too many changes are waiting for the server. Reconnect first.".into());
        }
        for op in ops {
            live.engine
                .mutate(op)
                .map_err(|e| format!("That could not be saved: {e}."))?;
        }
        Ok(())
    }
}

/// In a pocket a person is away, and gone once the app has been there for a while (ADR 0015).
const fn whereabouts(away: bool) -> Here {
    if away { Here::IN_POCKET } else { Here::ACTIVE }
}

fn looks() -> Vec<LookShape> {
    (0..WORKSPACE_LOOKS)
        .filter_map(workspace_look)
        .map(|look| LookShape {
            from: look.ground.0,
            to: look.ground.1,
            back: look.back,
            front: look.front,
        })
        .collect()
}

fn session(live: &Live, account: &Account, view: &View) -> Session {
    let inbox = view.inbox();
    // A mention counts with its chat.
    let new = inbox.items.iter().filter(|item| !item.read);
    let elsewhere = new.filter(|item| item.message.is_none()).count();
    let status = *live.engine.watch().borrow();
    let model = view.model;
    let row = model.workspace();
    let name = row.map(|row| row.name.clone());
    let picture = row.and_then(|row| row.picture);
    let quick = QUICK_STATUS.map(|(text, minutes)| QuickText {
        text: text.to_owned(),
        minutes,
    });
    let spaces = account.workspaces.iter();
    let roles: Vec<_> = spaces.filter_map(|space| space.role).collect();
    Session::SignedIn {
        server: account.site.server.clone(),
        workspace: live.engine.workspace(),
        workspace_name: name.unwrap_or_else(|| live.last.workspace_name.clone()),
        mark: Mark::of(
            live.engine.workspace(),
            picture,
            row.and_then(|row| row.look),
        ),
        dresses: model
            .actor(None)
            .is_some_and(|actor| can_run_workspace(&actor)),
        offers: view.offers(&roles),
        emoji: emoji::own_emoji(model),
        adds_emoji: emoji::adds_emoji(model),
        me: Box::new(view.person(model.me()).unwrap_or(Person {
            id: live.last.user,
            name: live.last.user_name.clone(),
            slot: 0,
            picture: None,
            presence: model.presence(model.me()),
        })),
        status: model.chosen_status().into(),
        status_texts: Box::new(StatusTexts {
            longest: STATUS_TEXT_MAX,
            quick: quick.into(),
        }),
        workspaces: open_spaces(live, account, status),
        link: match (status.connection, status.trouble) {
            (Connection::Online, _) => Link::Online,
            (_, Some(Trouble::TooOld)) => Link::TooOld,
            (_, Some(Trouble::Removed)) => Link::Removed,
            (_, Some(Trouble::Needs(Needs::SecondStep))) => Link::SecondStep,
            (_, Some(Trouble::Needs(_))) => Link::SignIn,
            (Connection::Offline, _) => Link::Offline,
            (Connection::Connecting | Connection::NeedsAuth, _) => Link::Connecting,
        },
        loaded: model.member(model.me()).is_some(),
        waiting: model.waiting() + live.parcels.len(),
        unread: inbox.unread,
        chats: view.unread_chats().len() + elsewhere,
        approvals: view.sent_weeks().len(),
        sees_money: view.currency().is_some(),
        sets_rates: view.sets_rates(),
    }
}

/// The workspaces of the account. Of the open one the engine knows best what it needs.
fn open_spaces(live: &Live, account: &Account, status: Status) -> Vec<WorkspaceChoice> {
    let needs = match status.trouble {
        Some(Trouble::Needs(needs)) => Some(needs),
        _ => None,
    };
    let mut spaces = account.workspaces.clone();
    let known = needs.is_some() || status.connection == Connection::Online;
    let open = (spaces.iter_mut()).find(|space| known && space.id == live.engine.workspace());
    if let Some(open) = open {
        open.needs = needs.map(|needs| needs.said().to_owned());
    }
    spaces
}

/// What the open chat names and nobody sent yet: the message above its thread, and those that
/// others reply to. Each is asked for once.
fn missing(live: &Live) -> Vec<MessageId> {
    let Some((channel, thread)) = live.chat else {
        return Vec::new();
    };
    let model = live.engine.model();
    let root = thread.filter(|root| model.message(*root).is_none());
    let shown = match thread {
        Some(root) => model.thread(root),
        None => model.messages(channel),
    };
    // The newest are on screen first.
    let unknown = shown.into_iter().rev().filter_map(|row| {
        let unknown = matches!(model.replied(row), client::Replied::Unknown);
        row.reply_to.filter(|_| unknown)
    });
    let mut seen = HashSet::new();
    root.into_iter()
        .chain(unknown)
        .filter(|id| !live.asked.contains(id) && seen.insert(*id))
        .take(ASK_MAX)
        .collect()
}

/// The reports `screens` read: all of them on Reports, a project's own on its page.
fn insights(screens: &[Screen], live: &Live) -> Vec<InsightsOf> {
    if screens.contains(&Screen::Reports) {
        let model = live.engine.model();
        let mut projects: Vec<_> = model.projects().filter(|row| !row.archived).collect();
        projects.sort_by_key(|row| row.id);
        let projects = projects.into_iter().map(|row| InsightsOf::Project(row.id));
        return std::iter::once(InsightsOf::Workspace)
            .chain(projects)
            .collect();
    }
    let mut wanted = Vec::new();
    for screen in screens {
        let of = match screen {
            Screen::Project { id, facts: true }
            | Screen::Sprints { id, .. }
            | Screen::Budget { id }
            | Screen::Insights {
                project: Some(id), ..
            } => InsightsOf::Project(*id),
            Screen::Insights { project: None, .. } => InsightsOf::Workspace,
            _ => continue,
        };
        if !wanted.contains(&of) {
            wanted.push(of);
        }
    }
    wanted
}

/// How long the parts of a catch-up may be apart.
const SETTLES: Duration = Duration::from_secs(2);

/// How long until what is still missing does not exist; `None` while not up to date.
fn settles_in(current: Option<Instant>) -> Option<Duration> {
    current.map(|since| SETTLES.saturating_sub(since.elapsed()))
}

const NO_ANSWER: &str = "the server could not be reached";

fn first_names(engine: &Engine, users: &[UserId]) -> HashMap<UserId, String> {
    let model = engine.model();
    let known = users.iter().filter_map(|&user| model.member(user));
    known
        .map(|member| (member.user, first_name(&member.name).to_owned()))
        .collect()
}

fn not_rung(names: &HashMap<UserId, String>, refused: Vec<protocol::NotRung>) -> Vec<NotRung> {
    let one = |no: protocol::NotRung| {
        let name = names.get(&no.user).map_or("They", String::as_str);
        let why = match no.why {
            WhyNotRung::TooOften { .. } => {
                format!("You called {name} a few times. Try again in some minutes.")
            }
            WhyNotRung::NotInChannel => format!("{name} is not in this channel."),
            WhyNotRung::InThisCall => format!("{name} is already here."),
            WhyNotRung::Unknown => format!("{name} was not called."),
        };
        NotRung {
            user: no.user,
            here: no.why == WhyNotRung::InThisCall,
            why,
        }
    };
    refused.into_iter().map(one).collect()
}

fn no_choices(what: &str, error: &AuthError) -> String {
    let why = match error {
        AuthError::Server(401) => "your sign-in had to be renewed. Try again",
        AuthError::Server(404) => "this server is older than the app and needs an update",
        _ => NO_ANSWER,
    };
    format!("Your email choices {what}: {why}.")
}

/// The workspace a sign-in opens: the one a session ended in, or else the first.
fn opening(spaces: &[WorkspaceChoice], before: Option<WorkspaceId>) -> Option<&WorkspaceChoice> {
    let again = spaces.iter().find(|space| Some(space.id) == before);
    again.or_else(|| spaces.first())
}

fn choices(me: &Me) -> Vec<WorkspaceChoice> {
    me.workspaces.iter().map(choice).collect()
}

fn choice(space: &MyWorkspace) -> WorkspaceChoice {
    WorkspaceChoice {
        id: space.id,
        name: space.name.clone(),
        mark: Mark::of(space.id, space.picture, space.look),
        role: Some(space.role),
        needs: space.needs.map(|needs| needs.said().to_owned()),
    }
}

/// Shows Google's account sheet, if both the server and this phone can.
async fn ask_google(
    auth: &Auth,
    host: &Arc<dyn Host>,
) -> Result<(GoogleSheet, Option<Made>), AuthError> {
    let Some(Sheet {
        client_id,
        nonce,
        made,
    }) = auth.google_sheet().await?
    else {
        return Ok((GoogleSheet::Unavailable, None));
    };
    let host = Arc::clone(host);
    // It waits for the person, so not on a thread the rest needs.
    let shown = tokio::task::spawn_blocking(move || host.google_sheet(&client_id, &nonce));
    Ok((shown.await.unwrap_or(GoogleSheet::Unavailable), Some(made)))
}

fn sign_in_error(error: &AuthError) -> String {
    match error {
        AuthError::Server(403) => {
            "This account is not in Loomis yet. If you were sent a mail, open the link in it, then \
             sign in again."
                .into()
        }
        AuthError::Server(503) => "Sign-in is not set up on this server yet.".into(),
        AuthError::Timeout => "Sign-in timed out. Try again.".into(),
        other => format!("Sign-in did not work: {other}."),
    }
}

/// What becomes of changes the server does not have while nobody is signed in.
fn kept(waiting: usize) -> String {
    match waiting {
        0 => String::new(),
        1 => " 1 change is kept on this phone and goes out then.".into(),
        n => format!(" {n} changes are kept on this phone and go out then."),
    }
}

fn refusal(refused: &Rejection) -> &'static str {
    match (&refused.op, refused.code) {
        (Op::SetEntryRules { .. } | Op::SetSecurity { .. }, RejectCode::Conflict) => {
            return "You or an owner could not get in any more. The rule stays as it was.";
        }
        (Op::SetEntryRules { .. }, RejectCode::Invalid) => {
            return "The server does not take that rule. It stays as it was.";
        }
        (Op::ResetSecondStep { .. }, RejectCode::Forbidden) => {
            return "Their second step stays: they need it in another workspace too, or you may \
                    not reset it.";
        }
        _ => {}
    }
    match refused.code {
        RejectCode::Forbidden => "You're not allowed to do that here. The change was undone.",
        RejectCode::NotFound => "That item no longer exists. The change was undone.",
        RejectCode::Conflict => "That already exists. The change was undone.",
        RejectCode::VersionTooOld => {
            "This version of Loomis is too old. Update it to keep editing."
        }
        RejectCode::Invalid | RejectCode::Unknown => {
            "The server could not accept that change. It was undone."
        }
    }
}

/// Why a look for a newer version came to nothing.
fn not_found(error: &UpdateError) -> String {
    match error {
        UpdateError::NotYet(version) => {
            format!("Loomis {version} is out, but not for phones yet. Try again in an hour.")
        }
        UpdateError::Signature(version) => format!(
            "Loomis {version} is out, but it is not signed with a key this Loomis knows. Nothing was installed."
        ),
        _ => "Loomis could not look. Check your connection and try again.".into(),
    }
}

#[cfg(test)]
mod tests;

/// What a chat asks for that changes nothing for others.
fn in_chat(engine: &Engine, call: Call) -> Answer {
    match call {
        Call::LoadOlderMessages { channel, thread } => {
            engine.load_older_messages(&match thread {
                Some(root) => MessageScope::Thread { root },
                None => MessageScope::Channel { channel },
            });
            Ok(DONE)
        }
        Call::Typing { channel, thread } => {
            engine.typing(channel, thread);
            Ok(DONE)
        }
        Call::FindMessage { id } => {
            let model = engine.model();
            let found = model.message(id).filter(|row| !row.deleted);
            if let Some((row, channel)) =
                found.and_then(|row| Some((row, model.channel(row.channel)?)))
            {
                return done(View::new(&model).place(channel, row.thread, id));
            }
            if model.is_absent(id) || model.message(id).is_some() {
                return Err("That message is no longer here, or not for you.".into());
            }
            drop(model);
            engine.load_messages(vec![id]);
            Ok(DONE)
        }
        Call::WhoReacted { id } => {
            let model = engine.model();
            let row = model.message(id).ok_or(GONE)?;
            done(View::new(&model).reacted(row))
        }
        Call::Emoji { tone } => {
            if let Some(tone) = tone {
                engine.set_tone(tone.into());
            }
            done(EmojiBook::of(engine))
        }
        Call::FindEmoji { query } => {
            let tone = engine.tone();
            let mut found = emoji::found_emoji(&engine.model(), &query);
            let usual = client::emoji::search(&query, EMOJI_FOUND);
            found.extend(usual.iter().map(|one| Emoji::of(one, tone)));
            done(found)
        }
        Call::OftenUsed => done(engine.often_used()),
        Call::UsedEmoji { emoji } => {
            engine.used_emoji(&emoji);
            Ok(DONE)
        }
        Call::Draft { channel, thread } => done(draft(engine, channel, thread)),
        Call::SaveDraft {
            channel,
            thread,
            draft,
        } => {
            save_draft(engine, channel, thread, &draft);
            Ok(DONE)
        }
        _ => Err(UNEXPECTED.into()),
    }
}
