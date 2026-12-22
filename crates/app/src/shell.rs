//! The window's top level: the sign-in screen or the workspace. Owns the session: silent start
//! from the cache, token refresh, sign-out.
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use crate::scale::px;
use client::{Auth, AuthError, Cache, Config, Engine, Prefs, TokenStore};
use domain::{UserId, WorkspaceId};
use gpui_kit::{
    Div, ElementId, Entity, FocusHandle, FontWeight, Role, SharedString, Subscription, Task,
    Window,
    component::{
        Disableable as _, Sizable as _,
        button::ButtonVariants as _,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
};
use protocol::{Me, Provider, Tokens};
use tokio::{
    runtime::Handle,
    sync::{Notify, mpsc},
    task::AbortHandle,
};
use uuid::Uuid;

mod showcase;

use crate::{
    icons::Icon,
    motion,
    paths::{cache_path, prefs_path, save_server},
    session::{Ended, forget, keep_fresh},
    theme, ui,
    views::{Dismiss, FocusNext, FocusPrevious, ToggleTheme, Workspace, WorkspaceEvent},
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
                format!("Loomis could not reach the Windows credential store: {error}")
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

/// A typed server address in full: https, or http for this computer, unless it says; no slash at
/// the end.
fn address(typed: &str) -> String {
    let typed = typed.trim().trim_end_matches('/');
    if typed.contains("://") {
        return typed.to_owned();
    }
    let local = ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| {
        typed
            .strip_prefix(host)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
    });
    format!("{}://{typed}", if local { "http" } else { "https" })
}

/// Who signed in last on this profile, so the next start opens the cache before the network.
pub(crate) struct LastSession {
    pub(crate) workspace: WorkspaceId,
    pub(crate) user: UserId,
    pub(crate) workspace_name: String,
    pub(crate) user_name: String,
}

impl LastSession {
    pub(crate) fn path(dir: &Path) -> PathBuf {
        dir.join("last")
    }

    fn load(dir: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(Self::path(dir)).ok()?;
        let mut lines = text.lines();
        Some(Self {
            workspace: WorkspaceId::from_uuid(lines.next()?.parse::<Uuid>().ok()?),
            user: UserId::from_uuid(lines.next()?.parse::<Uuid>().ok()?),
            workspace_name: lines.next()?.to_owned(),
            user_name: lines.next()?.to_owned(),
        })
    }

    pub(crate) fn save(&self, dir: &Path) -> std::io::Result<()> {
        let one_line = |s: &str| s.replace(['\r', '\n'], " ");
        std::fs::write(
            Self::path(dir),
            format!(
                "{}\n{}\n{}\n{}\n",
                self.workspace.as_uuid(),
                self.user.as_uuid(),
                one_line(&self.workspace_name),
                one_line(&self.user_name)
            ),
        )
    }
}

enum Screen {
    SignIn {
        busy: bool,
        error: Option<SharedString>,
    },
    Ready {
        workspace: Entity<Workspace>,
        cache: PathBuf,
        _events: Subscription,
    },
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
    /// What the server signs in with, default first; Google until the server says.
    providers: Vec<Provider>,
    /// The provider of the sign-in in progress.
    chosen: Provider,
    session: Option<Session>,
}

const SAVE_FAILED: &str =
    "Loomis could not remember this sign-in on this computer. You will sign in again next time.";

impl Shell {
    pub(crate) fn new(profile: Profile, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut shell = Self {
            profile: Arc::new(profile),
            server: None,
            screen: Screen::SignIn {
                busy: false,
                error: None,
            },
            access: None,
            sign_in: cx.focus_handle().tab_stop(true),
            other: cx.focus_handle().tab_stop(true),
            providers: vec![Provider::Google],
            chosen: Provider::Google,
            session: None,
        };
        #[cfg(feature = "demo")]
        if let Some(last) = demo_session() {
            shell.open(&last, String::new(), window, cx);
            return shell;
        }
        let refresh = shell.profile.tokens.load().ok().flatten();
        match (LastSession::load(&shell.profile.dir), refresh) {
            // Show the cache at once; the engine connects once the refresh brings a token.
            (Some(last), Some(refresh)) if shell.open(&last, String::new(), window, cx) => {
                shell.start_refresh(refresh, 0, window, cx);
            }
            _ => {
                shell.sign_in.focus(window, cx);
                shell.load_providers(window, cx);
            }
        }
        shell
    }

    /// Shows the workspace from its cache; false (with the reason on screen) when it cannot.
    fn open(
        &mut self,
        last: &LastSession,
        access: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let cache = cache_path(
            &self.profile.dir,
            &self.profile.server,
            last.workspace,
            last.user,
        );
        #[cfg(feature = "demo")]
        let store = Cache::open_seeded(&cache, last.user, include_str!("../assets/demo/seed.json"));
        #[cfg(not(feature = "demo"))]
        let store = Cache::open(&cache);
        let started = store
            .and_then(|store| Ok((store, Prefs::open(&prefs_path(&cache))?)))
            .map_err(client::EngineError::from)
            .and_then(|(store, prefs)| {
                let config = Config {
                    server: self.profile.server.clone(),
                    workspace: last.workspace,
                    user: last.user,
                    token: access,
                };
                Engine::start(config, store).map(|engine| (engine, prefs))
            });
        let (engine, prefs) = match started {
            Ok(started) => started,
            Err(error) => {
                self.screen = Screen::SignIn {
                    busy: false,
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
            workspace.attach_github(profile, window, cx);
        });
        let events = cx.subscribe_in(
            &workspace,
            window,
            |this, _, event, window, cx| match event {
                WorkspaceEvent::SignOut => this.sign_out(None, window, cx),
                WorkspaceEvent::NeedsAuth => {
                    if let Some(session) = &this.session {
                        session.wake.notify_one();
                    }
                }
            },
        );
        self.screen = Screen::Ready {
            workspace,
            cache,
            _events: events,
        };
        cx.notify();
        true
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
                    let waiting = match &this.screen {
                        Screen::Ready { workspace, .. } => {
                            workspace.read(cx).engine().model().waiting()
                        }
                        Screen::SignIn { .. } => 0,
                    };
                    let reason = match waiting {
                        0 => "Your session ended. Sign in again.".to_owned(),
                        1 => "Your session ended. Sign in again. 1 change had not reached the \
                              server and was discarded."
                            .to_owned(),
                        n => format!(
                            "Your session ended. Sign in again. {n} changes had not reached the \
                             server and were discarded."
                        ),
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
            let _ = std::fs::remove_file(LastSession::path(&old.dir));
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
                    (Err(AuthError::Http(cause)), Screen::SignIn { busy: false, error })
                        if error.is_none() =>
                    {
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
        if matches!(self.screen, Screen::SignIn { busy: true, .. }) {
            return;
        }
        self.chosen = provider;
        // Closed, so the address cannot change under this sign-in.
        self.server = None;
        self.screen = Screen::SignIn {
            busy: true,
            error: None,
        };
        cx.notify();
        let profile = Arc::clone(&self.profile);
        let signing_in = self.profile.runtime.spawn(async move {
            let device = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Desktop".into());
            let tokens = profile
                .auth
                .sign_in(provider, &device, open_browser)
                .await?;
            let me = profile.auth.me(&tokens.access_token).await?;
            Ok::<_, AuthError>((tokens, me))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = match signing_in.await {
                Ok(result) => result.map_err(|error| sign_in_error(&error)),
                Err(_) => Err("Sign-in stopped unexpectedly. Try again.".into()),
            };
            // The window may have closed meanwhile.
            let _ = this.update_in(cx, |this, window, cx| this.signed_in(result, window, cx));
        })
        .detach();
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
        // The workspace switcher is P3-M03; until then the first workspace opens.
        let Some(workspace) = me.workspaces.first() else {
            self.revoke(tokens.access_token);
            let reason = "Your account is not in a workspace yet. Ask an admin to invite you.";
            return self.show_sign_in(Some(reason.into()), window, cx);
        };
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
        self.screen = Screen::SignIn { busy: false, error };
        self.sign_in.focus(window, cx);
        self.load_providers(window, cx);
        cx.notify();
    }

    /// Sign-out, or a session the server ended: nothing of it stays on this computer.
    fn sign_out(
        &mut self,
        reason: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session = None;
        if let Some(access) = self.access.take() {
            self.revoke(access);
        }
        let cache = match std::mem::replace(
            &mut self.screen,
            Screen::SignIn {
                busy: false,
                error: None,
            },
        ) {
            Screen::Ready { cache, .. } => Some(cache),
            Screen::SignIn { .. } => None,
        };
        // A missing file is the goal; any other failure leaves only names behind, no data.
        let _ = std::fs::remove_file(LastSession::path(&self.profile.dir));
        let profile = Arc::clone(&self.profile);
        // The engine closes the cache when the workspace view is released; retry until then.
        cx.spawn(async move |_, cx| {
            for _ in 0..40 {
                if forget(&profile.tokens, cache.as_deref()).is_ok() {
                    return;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
        })
        .detach();
        self.show_sign_in(reason, window, cx);
    }
}

/// The sample session demo mode opens: the seed's first member in the sample workspace.
#[cfg(feature = "demo")]
fn demo_session() -> Option<LastSession> {
    let id = "0190f000-0000-7000-8000-000000000001";
    Some(LastSession {
        workspace: id.parse().ok()?,
        user: id.parse().ok()?,
        workspace_name: "Acme Studio".to_owned(),
        user_name: "Asha Gurung".to_owned(),
    })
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
        AuthError::Server(403) => "This account is not invited to Loomis yet.".into(),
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

/// Opens `url` in the default browser.
fn open_browser(url: &str) -> std::io::Result<()> {
    if !browsable(url) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing to open a sign-in address that is not HTTPS",
        ));
    }
    #[cfg(windows)]
    let mut command = {
        let mut command = std::process::Command::new("rundll32");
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
        &self,
        provider: Provider,
        focus: &FocusHandle,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = theme::palette(cx);
        let (id, name, icon) = match provider {
            Provider::Google => ("sign-in-google", "Google", Icon::Google),
            Provider::Microsoft => ("sign-in-microsoft", "Microsoft", Icon::Microsoft),
            Provider::GitHub => ("sign-in-github", "GitHub", Icon::Github),
        };
        let label: SharedString = if busy && provider == self.chosen {
            "Waiting for the browser…".into()
        } else {
            format!("Continue with {name}").into()
        };
        let (over, ring) = (p.hover, p.accent_text);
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
            .border_color(p.border_strong)
            .bg(p.control)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .text_size(px(14.))
            .font_weight(FontWeight::MEDIUM)
            .focus_visible(move |style| style.border_color(ring))
            .when(busy, |button| button.opacity(0.6))
            .relative()
            .when(!busy, |button| {
                button.cursor_pointer().child(motion::hover_bg(
                    (ElementId::from(id), "fill"),
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .rounded(px(10.)),
                    p.control,
                    over,
                ))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.start_sign_in(provider, window, cx);
            }))
            .child(ui::icon(icon, 16., p.text))
            .child(label)
    }

    /// Which server signing in goes to, and the way to change it.
    fn server_line(&self, busy: bool, cx: &mut Context<Self>) -> Div {
        let p = theme::palette(cx);
        let line = div().mt(px(16.)).flex().text_size(px(12.5));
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
                    ui::Button::new("change-server")
                        .debug_selector(|| "change-server".to_owned())
                        .label("Change")
                        .accessibility_label("Change server")
                        .ghost()
                        .small()
                        .flex_none()
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| this.edit_server(window, cx))),
                );
        };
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
                    .justify_end()
                    .gap(px(8.))
                    .child(ui::cancel_button("cancel-server", &field.cancel))
                    .child(
                        ui::main_button("save-server", "Save", &field.save).on_click(
                            cx.listener(|this, _, window, cx| this.use_server(window, cx)),
                        ),
                    ),
            )
    }

    /// The left half: the mark, what signing in does, a button per provider and any error.
    fn form(&self, busy: bool, error: Option<SharedString>, cx: &mut Context<Self>) -> Div {
        let p = theme::palette(cx);
        div()
            .w(px(380.))
            .flex()
            .flex_col()
            .child(theme::logo(px(44.), &p))
            .child(
                div()
                    .id("title")
                    .role(Role::Heading)
                    .aria_label("Sign in to your workspace")
                    .mt(px(32.))
                    .text_size(px(26.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Sign in to your workspace"),
            )
            .child(
                div()
                    .mt(px(10.))
                    .text_size(px(13.5))
                    .line_height(px(21.))
                    .text_color(p.text_muted)
                    .child(
                        "Use your company account. Your browser opens to finish signing in \
                         securely.",
                    ),
            )
            .child(
                div().mt(px(28.)).flex().flex_col().gap(px(10.)).children(
                    self.providers
                        .iter()
                        .zip([&self.sign_in, &self.other])
                        .map(|(&provider, focus)| self.provider_button(provider, focus, busy, cx)),
                ),
            )
            .when_some(error, |form, error| {
                form.child(
                    div()
                        .id("sign-in-error")
                        .role(Role::Alert)
                        .aria_label(error.clone())
                        .mt(px(16.))
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(8.))
                        .bg(p.bad_bg)
                        .text_size(px(13.))
                        .text_color(p.danger)
                        .child(error),
                )
            })
            .child(self.server_line(busy, cx))
            .child(
                div()
                    .mt(px(28.))
                    .text_size(px(12.5))
                    .line_height(px(19.))
                    .text_color(p.text_faint)
                    .child("New to Loomis? Ask your workspace admin for an invite."),
            )
    }
}

/// Wider than this, the sign-in screen shows the showcase beside the form.
const SHOWCASE_FROM: f32 = 960.;

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The scale follows the monitor the window is on and the chosen zoom.
        if crate::scale::apply(window, cx) {
            window.refresh();
        }
        let p = theme::palette(cx);
        let (busy, error) = match &self.screen {
            Screen::Ready { workspace, .. } => return workspace.clone().into_any_element(),
            Screen::SignIn { busy, error } => (*busy, error.clone()),
        };
        let wide = window.viewport_size().width >= px(SHOWCASE_FROM);
        let body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.form(busy, error, cx)),
            )
            .when(wide, |body| body.child(showcase::panel(&p)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.surface)
            .text_color(p.text)
            .text_size(px(13.))
            .font_family(theme::FONT)
            .key_context("SignIn")
            .on_action(|_: &ToggleTheme, window, cx| theme::toggle(window, cx))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                if this.server.take().is_some() {
                    this.sign_in.focus(window, cx);
                    cx.notify();
                }
            }))
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .child(crate::chrome::plain(window, &p))
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
