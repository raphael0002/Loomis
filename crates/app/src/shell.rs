//! The window's top level: the sign-in screen or the workspace. Owns the session: silent start
//! from the cache, token refresh, sign-out.
use crate::ui::Clickable as _;
use std::{path::PathBuf, sync::Arc, time::Duration};

use crate::scale::px;
use client::{
    Auth, AuthError, Cache, CacheError, Config, Ended, Engine, EngineError, HOSTED_SERVER,
    LastSession, Leaving, Prefs, Seal, TokenStore, address, cache_path, keep_fresh, prefs_path,
};
use gpui_kit::{
    Animation, AnimationExt as _, App, Div, Entity, FocusHandle, FontWeight, Role, SharedString,
    Subscription, Task, TimedTransformation, Transformation, Window,
    component::{
        Sizable as _,
        button::ButtonVariants as _,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
    relative, transparent_black,
};
use protocol::{ClosedWorkspace, MyWorkspace};
use protocol::{Me, Provider, Tokens};
use tokio::{
    runtime::Handle,
    sync::{Notify, mpsc},
    task::AbortHandle,
};

mod film;
mod showcase;

use crate::{
    front,
    icons::Icon,
    links, motion,
    paths::save_server,
    theme,
    ui::{self, tokens},
    views::{Dismiss, FocusNext, FocusPrevious, ToggleTheme, Workspace, WorkspaceEvent, moment},
};

/// Everything the session needs that outlives one sign-in.
pub(crate) struct Profile {
    pub(crate) name: String,
    pub(crate) store: Arc<keyring_core::CredentialStore>,
    pub(crate) server: String,
    pub(crate) dir: PathBuf,
    pub(crate) auth: Auth,
    pub(crate) tokens: TokenStore,
    /// This device's GitHub sign-in, for listing and hooking repos; never sent to the server.
    pub(crate) github: TokenStore,
    pub(crate) runtime: Handle,
}

impl Profile {
    /// The profile `name` on `server`; an `Err` is shown to the user as is.
    pub(crate) fn new(
        name: String,
        dir: PathBuf,
        server: &str,
        store: Arc<keyring_core::CredentialStore>,
        runtime: Handle,
    ) -> Result<Self, String> {
        let auth = Auth::new(server)
            .ok()
            .filter(|_| !server.contains(['@', '?', '#']))
            .ok_or_else(|| {
                format!(
                    "\"{server}\" is not a server Loomis can use. It must start with https://, \
                     or http:// on this computer."
                )
            })?;
        let entry = |key: &str| {
            TokenStore::new(&store, key).map_err(|error| {
                format!("Loomis could not reach the place this computer keeps sign-ins: {error}")
            })
        };
        Ok(Self {
            tokens: entry(&format!("{name}@{server}"))?,
            github: entry(&format!("github:{name}@{server}"))?,
            server: server.to_owned(),
            name,
            store,
            dir,
            auth,
            runtime,
        })
    }
}

/// What a start reads from the disk, which takes the longest and needs no window.
pub(crate) struct Loaded {
    unfinished: Option<Leaving>,
    signed_in: Option<(LastSession, String)>,
    started: Option<Result<(Engine, Prefs), EngineError>>,
}

impl Loaded {
    pub(crate) fn of(profile: &Profile) -> Self {
        let unfinished = Leaving::load(&profile.dir);
        let refresh = profile.tokens.load().ok().flatten();
        let refresh = refresh.filter(|_| unfinished.is_none());
        let signed_in = LastSession::load(&profile.dir).zip(refresh);
        // The cache shows at once; the engine connects once the refresh brings a token.
        let start = |(last, _): &(LastSession, _)| start(profile, last, String::new());
        Self {
            unfinished,
            started: signed_in.as_ref().map(start),
            signed_in,
        }
    }
}

/// The engine of `last`'s workspace, on its cache, and its settings on this computer.
fn start(
    profile: &Profile,
    last: &LastSession,
    access: String,
) -> Result<(Engine, Prefs), EngineError> {
    let cache = cache_of(profile, last);
    let seal = Seal::of(&profile.store, &profile.name).map_err(CacheError::from)?;
    let store = Cache::open(&cache)?.sealed(seal)?;
    let prefs = Prefs::open(&prefs_path(&cache))?;
    let config = Config {
        server: profile.server.clone(),
        workspace: last.workspace,
        user: last.user,
        token: access,
    };
    Ok((Engine::start(config, store)?, prefs))
}

fn cache_of(profile: &Profile, last: &LastSession) -> PathBuf {
    cache_path(&profile.dir, &profile.server, last.workspace, last.user)
}

enum Screen {
    SignIn {
        /// The sign-in the browser has, while one is under way.
        attempt: Option<Attempt>,
        error: Option<SharedString>,
    },
    Ready {
        workspace: Entity<Workspace>,
        cache: PathBuf,
        _events: Subscription,
    },
}

/// A sign-in under way. Dropping it gives the sign-in up: it stops listening for the browser.
struct Attempt {
    signing_in: AbortHandle,
    _bridge: Task<()>,
}

impl Drop for Attempt {
    fn drop(&mut self) {
        self.signing_in.abort();
    }
}

/// The refresh loop of one sign-in. Dropping it stops the loop, so a signed-out session can
/// never write a refresh token back.
struct Session {
    refresh: AbortHandle,
    wake: Arc<Notify>,
    _bridge: Task<()>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.refresh.abort();
    }
}

/// The server address while it is being changed on the sign-in screen.
struct ServerField {
    input: Entity<InputState>,
    save: FocusHandle,
    cancel: FocusHandle,
    error: Option<String>,
    _events: Subscription,
}

pub(crate) struct Shell {
    profile: Arc<Profile>,
    server: Option<ServerField>,
    screen: Screen,
    /// The latest access token, for sign-out.
    access: Option<String>,
    /// The first provider's button; `other` is the second's. `Provider` has two kinds, so two
    /// buttons cover every server.
    sign_in: FocusHandle,
    other: FocusHandle,
    /// Gives up the sign-in under way.
    back: FocusHandle,
    /// What the server signs in with, default first; Google until the server says.
    providers: Vec<Provider>,
    /// The provider of the sign-in in progress.
    chosen: Provider,
    session: Option<Session>,
    /// Erases what a sign-out leaves behind.
    leaving: Option<Task<()>>,
    /// The workspace opened last in this run.
    last: Option<LastSession>,
    /// The film beside the sign-in form.
    film: film::Reel,
    _front: Subscription,
}

const LEFT_BEHIND: &str = "Loomis could not remove all of its files from this computer. Close the \
     programs that have one of them open. Loomis tries again when it starts.";
const SAVE_FAILED: &str =
    "Loomis could not remember this sign-in on this computer. You will sign in again next time.";

impl Shell {
    #[cfg(test)]
    pub(crate) fn new(profile: Profile, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let loaded = Loaded::of(&profile);
        Self::with(profile, loaded, window, cx)
    }

    pub(crate) fn with(
        profile: Profile,
        loaded: Loaded,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut shell = Self {
            profile: Arc::new(profile),
            server: None,
            screen: Screen::SignIn {
                attempt: None,
                error: None,
            },
            access: None,
            sign_in: cx.focus_handle().tab_stop(true),
            other: cx.focus_handle().tab_stop(true),
            back: cx.focus_handle().tab_stop(true),
            providers: vec![Provider::Google],
            chosen: Provider::Google,
            session: None,
            leaving: None,
            last: None,
            film: film::Reel::default(),
            // The film holds still while another window is in front.
            _front: cx.observe_window_activation(window, |_, _, cx| cx.notify()),
        };
        if let Some(leaving) = loaded.unfinished {
            shell.leave(leaving, cx);
        }
        if let Some(((last, refresh), started)) = loaded.signed_in.zip(loaded.started) {
            if shell.show(&last, started, window, cx) {
                shell.start_refresh(refresh, 0, window, cx);
            } else {
                shell.load_providers(window, cx);
            }
        } else {
            shell.sign_in.focus(window, cx);
            shell.load_providers(window, cx);
        }
        shell
    }

    /// Follows each `loomis://` link left in the profile's folder `dir`, for as long as the window
    /// is open.
    pub(crate) fn watch_links(dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let mut waits = false;
            loop {
                cx.background_executor().timer(links::EVERY).await;
                let dir = dir.clone();
                let look = cx
                    .background_executor()
                    .spawn(async move { links::take(&dir) });
                let left = look.await;
                if left.is_none() && !waits {
                    continue;
                }
                let followed = this.update_in(cx, |this, window, cx| {
                    if left.is_some() {
                        front::bring(window, cx);
                    }
                    if let Some(links::Left::Page(link)) = left {
                        let link = Some(link);
                        cx.set_global(links::Waiting { link, looks: 0 });
                    }
                    // Before a sign-in it waits for the workspace to open.
                    if let Screen::Ready { workspace, .. } = &this.screen {
                        workspace.update(cx, |workspace, cx| workspace.look_for_link(window, cx));
                    }
                    cx.try_global::<links::Waiting>()
                        .is_some_and(|waiting| waiting.link.is_some())
                });
                let Ok(still) = followed else {
                    return;
                };
                waits = still;
            }
        })
        .detach();
    }

    /// Shows the workspace from its cache; false (with the reason on screen) when it cannot.
    fn open(
        &mut self,
        last: &LastSession,
        access: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut started = start(&self.profile, last, access);
        if let (Screen::Ready { workspace, .. }, Ok((_, prefs))) = (&self.screen, &mut started)
            && let Err(error) = prefs.follow(workspace.read(cx).prefs())
        {
            started = Err(error.into());
        }
        self.show(last, started, window, cx)
    }

    fn show(
        &mut self,
        last: &LastSession,
        started: Result<(Engine, Prefs), EngineError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (engine, prefs) = match started {
            Ok(started) => started,
            Err(error) => {
                self.screen = Screen::SignIn {
                    attempt: None,
                    error: Some(format!("Cannot open the local cache: {error}").into()),
                };
                self.sign_in.focus(window, cx);
                return false;
            }
        };
        let (workspace_name, user_name) = (last.workspace_name.clone(), last.user_name.clone());
        let workspace = cx.new(|cx| {
            Workspace::new(
                engine,
                prefs,
                workspace_name.into(),
                user_name.into(),
                window,
                cx,
            )
        });
        let profile = self.profile.clone();
        workspace.update(cx, |workspace, cx| {
            let server = profile.server.clone();
            workspace.attach_github(profile, window, cx);
            workspace.follow_updates(server, window, cx);
        });
        let events = cx.subscribe_in(
            &workspace,
            window,
            |this, _, event, window, cx| match event {
                WorkspaceEvent::SignOut => this.sign_out(None, window, cx),
                WorkspaceEvent::SignInAgain(needs) => {
                    let reason = match this.unsent(cx) {
                        Some(unsent) => format!("{} {unsent}", needs.said()),
                        None => needs.said().to_owned(),
                    };
                    this.sign_out(Some(reason.into()), window, cx);
                }
                WorkspaceEvent::Open(to) => this.switch(to, window, cx),
                WorkspaceEvent::NeedsAuth => {
                    if let Some(session) = &this.session {
                        session.wake.notify_one();
                    }
                }
            },
        );
        self.screen = Screen::Ready {
            workspace,
            cache: cache_of(&self.profile, last),
            _events: events,
        };
        self.last = Some(last.clone());
        cx.notify();
        true
    }

    /// Shows another of this person's workspaces in place of the open one.
    fn switch(&mut self, to: &MyWorkspace, window: &mut Window, cx: &mut Context<Self>) {
        let (Screen::Ready { workspace: old, .. }, Some(from)) = (&self.screen, &self.last) else {
            return;
        };
        let old = old.read(cx);
        let (left, waiting) = (old.title().clone(), old.engine().model().waiting());
        let mut known = old.workspaces().to_vec();
        if known.iter().all(|space| space.id != to.id) {
            known.push(to.clone());
        }
        let last = LastSession {
            workspace: to.id,
            user: from.user,
            workspace_name: to.name.clone(),
            user_name: from.user_name.clone(),
        };
        let access = self.access.clone().unwrap_or_default();
        if !self.open(&last, access, window, cx) {
            return;
        }
        // Without it the next start opens the workspace that was left.
        let _ = last.save(&self.profile.dir);
        if let Screen::Ready { workspace, .. } = &self.screen {
            workspace.update(cx, |workspace, cx| {
                workspace.know_workspaces(known, cx);
                if waiting > 0 {
                    let text = match waiting {
                        1 => format!("1 change in {left} goes out when you open it again."),
                        n => format!("{n} changes in {left} go out when you open it again."),
                    };
                    workspace.show_toast(text, cx);
                }
            });
        }
    }

    /// Refreshes in the background and hands each new access token to the engine.
    fn start_refresh(
        &mut self,
        refresh: String,
        expires_in: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (fresh, mut tokens) = mpsc::unbounded_channel();
        let wake = Arc::new(Notify::new());
        let profile = Arc::clone(&self.profile);
        let woken = Arc::clone(&wake);
        let refreshing = self.profile.runtime.spawn(async move {
            let (auth, store) = (&profile.auth, &profile.tokens);
            keep_fresh(auth, store, refresh, expires_in, &fresh, &woken).await
        });
        let abort = refreshing.abort_handle();
        let bridge = cx.spawn_in(window, async move |this, cx| {
            while let Some(token) = tokens.recv().await {
                let handed = this.update(cx, |this, cx| {
                    if let Screen::Ready { workspace, .. } = &this.screen {
                        workspace.read(cx).engine().set_token(token.clone());
                    }
                    this.access = Some(token);
                });
                if handed.is_err() {
                    return;
                }
            }
            if let Ok(Ended::SignedOut) = refreshing.await {
                // The window may be closing; then there is nobody to tell.
                let _ = this.update_in(cx, |this, window, cx| {
                    let reason = match this.unsent(cx) {
                        Some(unsent) => format!("Your session ended. {unsent}"),
                        None => "Your session ended. Sign in again.".to_owned(),
                    };
                    this.sign_out(Some(reason.into()), window, cx);
                });
            }
        });
        self.session = Some(Session {
            refresh: abort,
            wake,
            _bridge: bridge,
        });
    }

    fn edit_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = self.profile.server.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(address));
        let events = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.use_server(window, cx);
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.server = Some(ServerField {
            input,
            save: cx.focus_handle().tab_stop(true),
            cancel: cx.focus_handle().tab_stop(true),
            error: None,
            _events: events,
        });
        cx.notify();
    }

    /// Moves the sign-in screen to the typed server and remembers it for this profile. Sign-ins
    /// and caches are kept per server, so nothing of the old one shows up under the new one.
    fn use_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = &mut self.server else {
            return;
        };
        let server = address(&field.input.read(cx).value());
        let old = &self.profile;
        let moved = Profile::new(
            old.name.clone(),
            old.dir.clone(),
            &server,
            Arc::clone(&old.store),
            old.runtime.clone(),
        );
        let profile = match moved {
            Ok(profile) => profile,
            Err(error) => {
                field.error = Some(error);
                cx.notify();
                return;
            }
        };
        if server != old.server {
            // It names a workspace on the old server. A missing file is the goal.
            let _ = LastSession::remove(&old.dir);
        }
        let unsaved = save_server(&profile.dir, &server)
            .err()
            .map(|error| format!("Loomis will forget this address when it closes: {error}").into());
        self.profile = Arc::new(profile);
        self.server = None;
        self.providers = vec![Provider::Google];
        self.show_sign_in(unsaved, window, cx);
    }

    /// Asks the server which providers it has; an older or unreachable server keeps the list, and
    /// an unreachable one is named.
    fn load_providers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let profile = Arc::clone(&self.profile);
        let asked = Arc::clone(&profile);
        let asking = self
            .profile
            .runtime
            .spawn(async move { profile.auth.providers().await });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = asking.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                // The address may have changed meanwhile.
                if !Arc::ptr_eq(&asked, &this.profile) {
                    return;
                }
                match (answer, &mut this.screen) {
                    (Ok(providers), _) if !providers.is_empty() => this.providers = providers,
                    (
                        Err(AuthError::Http(cause)),
                        Screen::SignIn {
                            attempt: None,
                            error,
                        },
                    ) if error.is_none() => {
                        *error = Some(no_answer(&asked.server, cause.is_decode()));
                    }
                    _ => return,
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_sign_in(&mut self, provider: Provider, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.screen, Screen::SignIn { attempt: None, .. }) {
            return;
        }
        self.chosen = provider;
        // Closed, so the address cannot change under this sign-in.
        self.server = None;
        let profile = Arc::clone(&self.profile);
        let signing_in = self.profile.runtime.spawn(async move {
            let device = device_name();
            profile.auth.sign_in(provider, &device, open_browser).await
        });
        let abort = signing_in.abort_handle();
        let bridge = cx.spawn_in(window, async move |this, cx| {
            let result = match signing_in.await {
                Ok(result) => result.map_err(|error| sign_in_error(&error)),
                Err(_) => Err("Sign-in stopped unexpectedly. Try again.".into()),
            };
            // The window may have closed meanwhile.
            let _ = this.update_in(cx, |this, window, cx| this.signed_in(result, window, cx));
        });
        self.screen = Screen::SignIn {
            attempt: Some(Attempt {
                signing_in: abort,
                _bridge: bridge,
            }),
            error: None,
        };
        self.back.focus(window, cx);
        cx.notify();
    }

    fn signed_in(
        &mut self,
        result: Result<(Tokens, Me), SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (tokens, me) = match result {
            Ok(signed) => signed,
            Err(error) => return self.show_sign_in(Some(error), window, cx),
        };
        // Back to where a session that ended was.
        let before = self.last.take().map(|last| last.workspace);
        let mut mine = me.workspaces.iter();
        let again = mine.find(|space| Some(space.id) == before);
        // One that asks for more than this sign-in only if there is no other.
        let open = || me.workspaces.iter().find(|space| space.needs.is_none());
        let Some(workspace) = again.or_else(open).or_else(|| me.workspaces.first()) else {
            self.revoke(tokens.access_token);
            return self.show_sign_in(Some(no_place(&me.closed)), window, cx);
        };
        front::bring(window, cx);
        self.leaving = None;
        if let Some(leaving) = Leaving::load(&self.profile.dir) {
            // What is held up even now belongs to no cache; the next sign-out takes it along.
            let _ = leaving.finish(&self.profile.tokens, &self.profile.github);
            leaving.give_up();
        }
        // The GitHub sign-in here may be that of the person before.
        if LastSession::load(&self.profile.dir).is_none_or(|before| before.user != me.user) {
            let _ = self.profile.github.clear();
        }
        let last = LastSession {
            workspace: workspace.id,
            user: me.user,
            workspace_name: workspace.name.clone(),
            user_name: me.name.clone(),
        };
        // Without these the session still works now; the next start asks to sign in again.
        let saved = self.profile.tokens.save(&tokens.refresh_token).is_ok()
            && last.save(&self.profile.dir).is_ok();
        self.access = Some(tokens.access_token.clone());
        if !self.open(&last, tokens.access_token, window, cx) {
            return;
        }
        self.start_refresh(tokens.refresh_token, tokens.access_expires_in, window, cx);
        if let (false, Screen::Ready { workspace, .. }) = (saved, &self.screen) {
            workspace.update(cx, |workspace, cx| workspace.show_toast(SAVE_FAILED, cx));
        }
    }

    /// What becomes of the changes that the server has not got, when there are any.
    fn unsent(&self, cx: &App) -> Option<String> {
        let Screen::Ready { workspace, .. } = &self.screen else {
            return None;
        };
        match workspace.read(cx).engine().model().waiting() {
            0 => None,
            1 => Some(
                "1 change is kept on this computer and goes out when you sign in again.".to_owned(),
            ),
            n => Some(format!(
                "{n} changes are kept on this computer and go out when you sign in again."
            )),
        }
    }

    /// Ends the server session; best effort, it also ends when its refresh token expires.
    fn revoke(&self, access: String) {
        let profile = Arc::clone(&self.profile);
        self.profile
            .runtime
            .spawn(async move { profile.auth.sign_out(&access).await });
    }

    fn show_sign_in(
        &mut self,
        error: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        front::reappear(window);
        self.screen = Screen::SignIn {
            attempt: None,
            error,
        };
        self.sign_in.focus(window, cx);
        self.load_providers(window, cx);
        cx.notify();
    }

    /// Sign-out: nothing of it stays on this computer. A session the server ended, which gives a
    /// `reason`, leaves the changes the server never got, for the same person's next sign-in.
    fn sign_out(
        &mut self,
        reason: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session = None;
        let ended = reason.is_some();
        if let Some(access) = self.access.take() {
            self.revoke(access);
        }
        let cache = match std::mem::replace(
            &mut self.screen,
            Screen::SignIn {
                attempt: None,
                error: None,
            },
        ) {
            Screen::Ready { cache, .. } => Some(cache),
            Screen::SignIn { .. } => None,
        };
        // A missing file is the goal; any other failure leaves only names behind, no data.
        let _ = LastSession::remove(&self.profile.dir);
        if let (Some(cache), Some(last)) = (cache, &self.last) {
            let leaving = Leaving::new(&self.profile.dir, last.user, &cache, ended);
            self.leave(leaving, cx);
        } else {
            let _ = self.profile.tokens.clear();
        }
        self.show_sign_in(reason, window, cx);
    }

    /// Erases what `leaving` names. The engine closes the cache when the workspace view is
    /// released, so it is tried until then; a file that another program holds is told about.
    fn leave(&mut self, leaving: Leaving, cx: &mut Context<Self>) {
        let profile = Arc::clone(&self.profile);
        self.leaving = Some(cx.spawn(async move |this, cx| {
            for _ in 0..40 {
                if leaving.finish(&profile.tokens, &profile.github).is_ok() {
                    return;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
            let _ = this.update(cx, |this, cx| {
                if let Screen::SignIn { error, .. } = &mut this.screen {
                    *error = Some(match error.take() {
                        Some(reason) => format!("{reason} {LEFT_BEHIND}").into(),
                        None => LEFT_BEHIND.into(),
                    });
                    cx.notify();
                }
            });
        }));
    }
}

/// Why there is no workspace to open, given those this person was shut out of.
fn no_place(closed: &[ClosedWorkspace]) -> SharedString {
    let Some(first) = closed.first() else {
        return "Your account is not in a workspace yet. Ask an admin to invite you.".into();
    };
    let how = if first.banned { "banned" } else { "suspended" };
    let mut why = format!("You are {how} from {}", first.name);
    if let Some(until) = first.until_ms {
        why.extend([" until ", &moment(until)]);
    }
    why.push('.');
    if !first.reason.is_empty() {
        why.extend([" \u{201c}", &first.reason, "\u{201d}"]);
    }
    why.into()
}

fn no_answer(server: &str, answered: bool) -> SharedString {
    if answered {
        return format!("{server} is not a Loomis server. Change the address below.").into();
    }
    format!(
        "No answer from {server}. Check that the server is running, or change the address below."
    )
    .into()
}

fn sign_in_error(error: &AuthError) -> SharedString {
    match error {
        AuthError::Server(403) => {
            "This account is not in Loomis yet. If you were sent a mail, open the link in it, then \
             sign in again."
                .into()
        }
        AuthError::Server(503) => "Sign-in is not set up on this server yet.".into(),
        AuthError::Timeout => "Sign-in timed out. Try again.".into(),
        other => other.to_string().into(),
    }
}

/// True for the only URLs Loomis opens in the browser: HTTPS, or plain HTTP on this machine.
/// No user info (`user@host` hides the real host) and no spaces or control characters.
pub(crate) fn browsable(url: &str) -> bool {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    // Browsers end the authority at `\` too, so it ends here as well.
    let authority = |rest: &str| {
        rest.split(['/', '?', '#', '\\'])
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    if let Some(rest) = url.strip_prefix("https://") {
        let host = authority(rest);
        return !host.is_empty() && !host.contains('@');
    }
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let host = authority(rest);
    let port = host
        .strip_prefix("127.0.0.1")
        .or_else(|| host.strip_prefix("[::1]"));
    match port {
        Some("") => true,
        Some(port) => port.strip_prefix(':').is_some_and(|digits| {
            (1..=5).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
        }),
        None => false,
    }
}

/// What the device list calls this computer.
fn device_name() -> String {
    std::env::var("COMPUTERNAME")
        .unwrap_or_else(|_| if crate::keys::MAC { "Mac" } else { "Desktop" }.into())
}

/// The program of Windows that hands an address to the browser. By its name alone, one of that
/// name beside Loomis would be started.
#[cfg(windows)]
fn rundll32() -> PathBuf {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(windows).join(r"System32\rundll32.exe")
}

/// Opens `url` in the default browser.
pub(crate) fn open_browser(url: &str) -> std::io::Result<()> {
    if !browsable(url) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing to open a sign-in address that is not HTTPS",
        ));
    }
    #[cfg(windows)]
    let mut command = {
        let mut command = std::process::Command::new(rundll32());
        command.args(["url.dll,FileProtocolHandler", url]);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg(url);
        command
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(url);
        command
    };
    command.spawn().map(drop)
}

impl Shell {
    fn provider_button(
        provider: Provider,
        focus: &FocusHandle,
        page: &tokens::PageColors,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (id, icon, size) = match provider {
            Provider::Google => ("sign-in-google", Icon::Google, 17.),
            Provider::Microsoft => ("sign-in-microsoft", Icon::Microsoft, 16.),
            Provider::GitHub => ("sign-in-github", Icon::Github, 16.),
        };
        let label = SharedString::from(format!("Continue with {}", provider_name(provider)));
        let (hov, edge) = (page.hov, page.b4);
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::Button)
            .aria_label(label.clone())
            .track_focus(focus)
            .w_full()
            .h(px(44.))
            .rounded(px(10.))
            .border_1()
            .border_color(page.b2)
            .bg(page.card)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .font_weight(FontWeight::MEDIUM)
            .clickable()
            .hover(move |button| button.bg(hov).border_color(edge))
            .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.start_sign_in(provider, window, cx);
            }))
            .child(ui::icon(icon, size, page.tx))
            .child(label)
    }

    /// Which server signing in goes to, and the way to change it.
    fn server_line(&self, cx: &mut Context<Self>) -> Div {
        let p = theme::palette(cx);
        let line = div().flex().text_size(px(12.5));
        let Some(field) = &self.server else {
            let server = SharedString::from(format!("Server: {}", self.profile.server));
            return line
                .items_center()
                .gap(px(8.))
                .text_color(p.text_muted)
                .child(
                    div()
                        .id("server")
                        .role(Role::Label)
                        .aria_label(server.clone())
                        .min_w_0()
                        .truncate()
                        .child(server),
                )
                .child(
                    ui::text_button("change-server", "Change")
                        .debug_selector(|| "change-server".to_owned())
                        .accessibility_label("Change server")
                        .ghost()
                        .text_color(p.text)
                        .small()
                        .flex_none()
                        .on_click(cx.listener(|this, _, window, cx| this.edit_server(window, cx))),
                );
        };
        let hosted = (self.profile.server != HOSTED_SERVER).then(|| {
            ui::text_button("hosted-server", "Use the hosted server")
                .debug_selector(|| "hosted-server".to_owned())
                .ghost()
                .text_color(p.text)
                .small()
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(field) = &this.server {
                        field.input.update(cx, |input, cx| {
                            input.set_value(HOSTED_SERVER, window, cx);
                            input.focus(window, cx);
                        });
                    }
                }))
        });
        line.flex_col()
            .gap(px(10.))
            .child(ui::field(
                "Server address",
                Input::new(&field.input).aria_label("Server address"),
                &p,
            ))
            .when_some(field.error.clone(), |line, error| {
                line.child(ui::field_error("server-error", error, &p))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .children(hosted)
                    .child(div().flex_1())
                    .child(ui::cancel_button("cancel-server", &field.cancel))
                    .child(
                        ui::main_button("save-server", "Save", &field.save).on_click(
                            cx.listener(|this, _, window, cx| this.use_server(window, cx)),
                        ),
                    ),
            )
    }

    /// The first step: a button per provider, any error above them, and the server.
    fn start_step(&self, error: Option<SharedString>, cx: &mut Context<Self>) -> Div {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let error = error.map(|error| {
            div()
                .id("sign-in-error")
                .role(Role::Alert)
                .aria_label(error.clone())
                .px(px(12.))
                .py(px(10.))
                .rounded(px(10.))
                .bg(p.bad_bg)
                .text_size(px(13.))
                .text_color(p.bad)
                .child(error)
        });
        let buttons: Vec<_> = self
            .providers
            .iter()
            .zip([&self.sign_in, &self.other])
            .map(|(&provider, focus)| Self::provider_button(provider, focus, &page, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(heading(
                "Sign in to your workspace",
                "Use your company account. Your browser opens to finish signing in securely.",
                &page,
            ))
            .children(error)
            .child(div().flex().flex_col().gap(px(10.)).children(buttons))
            .child(self.server_line(cx))
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(relative(1.55))
                    .text_color(page.mu2)
                    .child("New to Loomis? Ask your workspace admin for an invite."),
            )
    }

    /// The second step: the browser has the sign-in, which can be given up for another
    /// (`SignIn.dc.html:100-112`).
    fn waiting_step(&self, cx: &mut Context<Self>) -> Div {
        let page = tokens::page(theme::palette(cx).mode);
        let name = provider_name(self.chosen);
        let waiting = SharedString::from(format!("Waiting for {name}…"));
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(heading(
                "Finish in your browser",
                format!(
                    "We opened {name} in your default browser. Approve the sign-in there and \
                     this window continues automatically."
                ),
                &page,
            ))
            .child(
                div()
                    .id("sign-in-waiting")
                    .role(Role::Status)
                    .aria_label(waiting.clone())
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(16.))
                    .py(px(14.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(page.b1)
                    .bg(page.card)
                    .text_color(page.tx2)
                    .child(
                        ui::icon(Icon::Spinner, 18., page.acc).with_timed_transformation(
                            TimedTransformation::rotation(SPIN, Transformation::default())
                                .with_max_fps(60.),
                        ),
                    )
                    .child(waiting),
            )
            .child(
                div().flex().child(
                    div()
                        .id("sign-in-back")
                        .debug_selector(|| "sign-in-back".to_owned())
                        .role(Role::Button)
                        .aria_label("Use a different method")
                        .track_focus(&self.back)
                        .rounded(px(4.))
                        .border_1()
                        .border_color(transparent_black())
                        .text_color(page.tx3)
                        .clickable()
                        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.show_sign_in(None, window, cx)),
                        )
                        .child("← Use a different method"),
                ),
            )
    }

    /// What the film may do now: nothing where the panel wraps under the form.
    fn play(&self, window: &Window, cx: &Context<Self>) -> film::Play {
        if cx.reduce_motion() || !beside(window) {
            film::Play::Still
        } else if !window.is_window_active() {
            film::Play::Held
        } else if self.server.is_some() {
            film::Play::Rest
        } else {
            film::Play::Run
        }
    }

    /// The left half: the mark over the step the sign-in is at.
    fn form(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let step = match &self.screen {
            Screen::SignIn {
                attempt: None,
                error,
            } => self.start_step(error.clone(), cx),
            _ => self.waiting_step(cx),
        };
        div()
            .w_full()
            .max_w(px(380.))
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(theme::logo(px(44.)))
            .child(step)
            .with_animation(
                "sign-in-form",
                Animation::new(ARRIVE).with_easing(motion::ease_standard),
                |form, t| form.opacity(t).relative().top(px(8. * (1. - t))),
            )
    }
}

/// Whether the form (480 px) and the panel (440 px and its margin) fit side by side.
fn beside(window: &Window) -> bool {
    crate::scale::design(window.viewport_size().width) >= 936.
}

pub(crate) fn provider_name(provider: Provider) -> &'static str {
    match provider {
        Provider::Google => "Google",
        Provider::Microsoft => "Microsoft",
        Provider::GitHub => "GitHub",
    }
}

/// A step's title and what to do.
fn heading(title: &'static str, text: impl Into<SharedString>, page: &tokens::PageColors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .id("title")
                .role(Role::Heading)
                .aria_label(title)
                .text_size(px(26.))
                .line_height(relative(1.3))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .line_height(relative(1.55))
                .text_color(page.tx3)
                .child(text.into()),
        )
}

/// The form arriving (`.in`) and one turn of the spinner (`SignIn.dc.html:26-27`).
const ARRIVE: Duration = Duration::from_millis(500);
const SPIN: Duration = Duration::from_millis(900);

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The scale follows the monitor the window is on and the chosen zoom.
        if crate::scale::apply(window, cx) {
            window.refresh();
        }
        if let Screen::Ready { workspace, .. } = &self.screen {
            return workspace.clone().into_any_element();
        }
        crate::spots::redraw();
        let p = theme::palette(cx);
        let film = self.film.frame(self.play(window, cx), window, cx);
        // The form and the panel share a wide window; in a narrow one the panel wraps under it.
        let body = div()
            .min_h(window.viewport_size().height - px(crate::chrome::HEIGHT))
            .flex()
            .flex_wrap()
            .child(
                div()
                    .flex_grow(1.)
                    .flex_shrink(1.)
                    .flex_basis(px(480.))
                    .px(px(24.))
                    .py(px(48.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().child(self.form(cx))),
            )
            .child(showcase::panel(&p, film, beside(window)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.surface)
            .text_color(p.text)
            .text_size(px(13.5))
            // Geist's own line, which the design's `normal` is; GPUI's default is 1.618.
            .line_height(relative(1.3))
            .font_family(theme::FONT)
            .key_context("SignIn")
            .on_action(|_: &ToggleTheme, window, cx| theme::wave::toggle(window, cx))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                if this.server.take().is_some() {
                    this.sign_in.focus(window, cx);
                    cx.notify();
                }
            }))
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .child(crate::chrome::plain(window, &p))
            .child(
                div()
                    .id("sign-in")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .children(theme::wave::front(window, cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
