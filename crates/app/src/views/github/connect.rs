//! Connect with GitHub: sign in once on this device (GitHub's device flow: a code to enter on
//! github.com), then pick repos from a list and connect any of them to the open project. Loomis
//! adds the webhook itself once the server has the repo, and switches it off and on with
//! Disconnect and Undo; when GitHub refuses, the setup goes to the clipboard. The GitHub token
//! stays in this device's credential store.
use std::sync::Arc;

use crate::scale::px;
use client::{AuthError, Connection, Device, GitHub, GitHubError, GitHubRepo};
use domain::{ProjectId, RepoId};
use gpui_kit::{
    AnyElement, ClipboardItem, Div, Entity, FontWeight, Role, SharedString, Subscription, Task,
    Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
};
use protocol::Provider;
use tokio::task::{AbortHandle, JoinError};

use super::{
    super::{
        Workspace,
        confirm::{self, Question},
    },
    Setup,
    link::Found,
};
use crate::{icons::Icon, shell::Profile, theme, ui};
use gpui_kit::component::{Sizable as _, button::ButtonVariants as _};

/// Where this device's GitHub link stands.
enum Link {
    /// Not signed in to GitHub, or between steps.
    Idle,
    /// Asking GitHub for a code, or for the repos.
    Busy,
    /// Waiting for the person to enter the code on GitHub.
    Waiting(Device),
    /// Signed in, with the repos the token reaches.
    Ready(Vec<GitHubRepo>),
    /// Something went wrong; the message says what.
    Failed(String),
}

pub(in crate::views) struct Connect {
    profile: Arc<Profile>,
    api: Arc<GitHub>,
    token: Option<String>,
    link: Link,
    /// The step `link` waits for; a newer step replaces it.
    step: Task<()>,
    /// Stops asking GitHub whether the code was entered.
    waiting: Option<AbortHandle>,
    /// Webhook changes waiting for the server to answer their repo's connect or disconnect.
    hooks: Vec<HookJob>,
    /// One of them is at GitHub now. They go one at a time: an "off" that overtook its "on"
    /// would leave a connected repo silent.
    hooking: bool,
    search: Entity<InputState>,
    query: String,
    /// What the open picker of the GitHub page of a task offers to link.
    pub(super) found: Vec<Found>,
    _search: Subscription,
}

/// What a repo's webhook on GitHub needs once the server has the repo as `connected` says.
enum HookJob {
    /// Adds it; `step` undoes the connect.
    Add {
        repo: RepoId,
        setup: Setup,
        step: u64,
    },
    /// Switches it on or off.
    Switch { repo: RepoId, connected: bool },
}

impl Connect {
    /// Whether this device is signed in to GitHub.
    pub(super) const fn signed_in(&self) -> bool {
        self.token.is_some()
    }
}

impl HookJob {
    const fn repo(&self) -> RepoId {
        match self {
            Self::Add { repo, .. } | Self::Switch { repo, .. } => *repo,
        }
    }

    const fn connected(&self) -> bool {
        match self {
            Self::Add { .. } => true,
            Self::Switch { connected, .. } => *connected,
        }
    }
}

/// A task's result, or that Loomis stopped before it ended.
fn settled<T, E: std::fmt::Display>(joined: Result<Result<T, E>, JoinError>) -> Result<T, String> {
    joined
        .map_err(|_| "Loomis stopped.".to_owned())
        .and_then(|done| done.map_err(|error| error.to_string()))
}

/// Whether `url` names this machine, which GitHub cannot post to.
pub(super) fn local(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split('/').next().unwrap_or(rest);
    let host = host
        .rsplit_once(':')
        .filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit()))
        .map_or(host, |(name, _)| name);
    ["127.0.0.1", "localhost", "[::1]"]
        .iter()
        .any(|name| host.eq_ignore_ascii_case(name))
}

impl Workspace {
    /// The folder this profile keeps its files in.
    pub(in crate::views) fn profile_dir(&self) -> Option<&std::path::Path> {
        let connect = self.github_connect.as_ref()?;
        Some(&connect.profile.dir)
    }

    /// Called once the workspace opens: reads this device's GitHub sign-in, if any.
    pub(crate) fn attach_github(
        &mut self,
        profile: Arc<Profile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Ok(api) = GitHub::new() {
            self.attach_github_at(api, profile, window, cx);
        }
    }

    pub(in crate::views) fn attach_github_at(
        &mut self,
        api: GitHub,
        profile: Arc<Profile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let token = profile.github.load().ok().flatten();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search your repos"));
        let events = cx.subscribe_in(&search, window, |this, search, event, _, cx| {
            if let InputEvent::Change = event
                && let Some(connect) = &mut this.github_connect
            {
                connect.query = search.read(cx).value().trim().to_lowercase();
                cx.notify();
            }
        });
        let signed_in = token.is_some();
        self.github_connect = Some(Connect {
            profile,
            api: Arc::new(api),
            token,
            link: Link::Idle,
            step: Task::ready(()),
            waiting: None,
            hooks: Vec::new(),
            hooking: false,
            search,
            query: String::new(),
            found: Vec::new(),
            _search: events,
        });
        if signed_in {
            self.load_github_repos(cx);
        }
    }

    fn set_link(&mut self, link: Link, cx: &mut Context<Self>) {
        if let Some(connect) = &mut self.github_connect {
            connect.link = link;
        }
        cx.notify();
    }

    /// Runs `step` in place of the one before, whose answer no longer matters.
    fn set_step(&mut self, step: Task<()>) {
        if let Some(connect) = &mut self.github_connect {
            connect.step = step;
        }
    }

    /// GitHub refused the token: forgets it, so Try again signs in anew.
    fn github_signed_out(&mut self, cx: &mut Context<Self>) {
        let Some(connect) = self.github_connect.as_mut().filter(|c| c.signed_in()) else {
            return;
        };
        // A token that stays stored is refused again at the next start, and forgotten then.
        let _ = connect.profile.github.clear();
        connect.token = None;
        self.set_link(Link::Failed(GitHubError::SignedOut.to_string()), cx);
    }

    /// Asks GitHub with this person's own sign-in and hands the answer to `then`; nothing
    /// happens while they are not signed in.
    pub(super) fn ask_github<T, A>(
        &self,
        ask: impl FnOnce(Arc<GitHub>, String) -> A,
        then: impl FnOnce(&mut Self, Result<T, String>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) where
        T: Send + 'static,
        A: Future<Output = Result<T, GitHubError>> + Send + 'static,
    {
        let Some(connect) = &self.github_connect else {
            return;
        };
        let Some(token) = connect.token.clone() else {
            return;
        };
        let asked = (connect.profile.runtime).spawn(ask(connect.api.clone(), token));
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| {
                if matches!(answer, Ok(Err(GitHubError::SignedOut))) {
                    this.github_signed_out(cx);
                }
                then(this, settled(answer), cx);
            });
        })
        .detach();
    }

    /// Connect with GitHub: gets a code, puts it on the clipboard, opens GitHub to enter it, then
    /// waits for the approval and lists the repos.
    fn start_github_sign_in(&mut self, cx: &mut Context<Self>) {
        let Some(connect) = &self.github_connect else {
            return;
        };
        let (profile, api) = (connect.profile.clone(), connect.api.clone());
        self.set_link(Link::Busy, cx);
        let started = profile.runtime.spawn({
            let (profile, api) = (profile.clone(), api.clone());
            async move {
                let client_id = profile.auth.client_id(Provider::GitHub).await.map_err(
                    |error| match error {
                        AuthError::Http(_) => "Cannot reach the Loomis server.".to_owned(),
                        _ => "This Loomis server has no GitHub app set up.".to_owned(),
                    },
                )?;
                let device = api
                    .start(&client_id)
                    .await
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>((client_id, device))
            }
        });
        let step = cx.spawn(async move |this, cx| {
            let (client_id, device) = match settled(started.await) {
                Ok(started) => started,
                Err(said) => {
                    let _ = this.update(cx, |this, cx| this.set_link(Link::Failed(said), cx));
                    return;
                }
            };
            let waited = profile.runtime.spawn({
                let device = device.clone();
                async move { api.wait(&client_id, &device).await }
            });
            let _ = this.update(cx, |this, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(device.user_code.clone()));
                if crate::shell::browsable(&device.verification_uri) {
                    cx.open_url(&device.verification_uri);
                }
                if let Some(connect) = &mut this.github_connect {
                    connect.waiting = Some(waited.abort_handle());
                }
                this.set_link(Link::Waiting(device), cx);
            });
            let token = settled(waited.await);
            let _ = this.update(cx, |this, cx| match token {
                Ok(token) => {
                    if let Err(error) = profile.github.save(&token) {
                        this.show_toast(
                            format!("Loomis could not keep the GitHub sign-in: {error}"),
                            cx,
                        );
                    }
                    if let Some(connect) = &mut this.github_connect {
                        connect.token = Some(token);
                    }
                    this.show_toast("Connected to GitHub.", cx);
                    this.load_github_repos(cx);
                }
                Err(said) => this.set_link(Link::Failed(said), cx),
            });
        });
        self.set_step(step);
    }

    /// Gives up on the code being waited for.
    fn cancel_github_sign_in(&mut self, cx: &mut Context<Self>) {
        if let Some(waiting) = self.github_connect.as_mut().and_then(|c| c.waiting.take()) {
            waiting.abort();
        }
        self.set_step(Task::ready(()));
        self.set_link(Link::Idle, cx);
    }

    /// Loads every repo the GitHub token reaches.
    fn load_github_repos(&mut self, cx: &mut Context<Self>) {
        let Some(connect) = &self.github_connect else {
            return;
        };
        let Some(token) = connect.token.clone() else {
            return;
        };
        let api = connect.api.clone();
        let loading = connect
            .profile
            .runtime
            .spawn(async move { api.repos(&token).await });
        self.set_link(Link::Busy, cx);
        let step = cx.spawn(async move |this, cx| {
            let repos = loading.await;
            let _ = this.update(cx, |this, cx| match repos {
                Ok(Err(GitHubError::SignedOut)) => this.github_signed_out(cx),
                repos => match settled(repos) {
                    Ok(repos) => this.set_link(Link::Ready(repos), cx),
                    Err(said) => this.set_link(Link::Failed(said), cx),
                },
            });
        });
        self.set_step(step);
    }

    fn ask_sign_out_of_github(window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: "Disconnect GitHub on this computer?".to_owned(),
            text: "Repositories that are connected keep working. To connect another one you sign \
                   in to GitHub again."
                .to_owned(),
            verb: "Disconnect",
            icon: Icon::Github,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.sign_out_of_github(cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Forgets this device's GitHub sign-in. Connected repos stay connected.
    fn sign_out_of_github(&mut self, cx: &mut Context<Self>) {
        let Some(connect) = &mut self.github_connect else {
            return;
        };
        if let Err(error) = connect.profile.github.clear() {
            return self.show_toast(format!("Loomis could not forget the sign-in: {error}"), cx);
        }
        connect.token = None;
        connect.step = Task::ready(());
        self.set_link(Link::Idle, cx);
        self.show_toast(
            "Disconnected GitHub on this computer. Connected repos keep working.",
            cx,
        );
    }

    /// Connects a listed repo to the open project; its webhook follows once the server has it.
    fn connect_listed(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        if !self.may_connect(project) {
            return self.show_toast("Only project leads and admins connect repos.", cx);
        }
        if self.engine.watch().borrow().connection != Connection::Online {
            return self.show_toast("Loomis is offline. Connect repos once it is back.", cx);
        }
        if local(&self.engine.hook_url(RepoId::from_uuid(uuid::Uuid::nil()))) {
            return self.show_toast(
                "GitHub cannot reach this Loomis server, because it runs on this computer only. \
                 Put the server on a public address, then connect repos.",
                cx,
            );
        }
        self.connect_and_hook(project, name, cx);
    }

    fn connect_and_hook(&mut self, project: ProjectId, name: &str, cx: &mut Context<Self>) {
        let Some((step, repo, setup)) = self.connect_named(project, name, cx) else {
            return;
        };
        if let Some(connect) = &mut self.github_connect {
            connect.hooks.push(HookJob::Add { repo, setup, step });
        }
        self.run_hook_jobs(cx);
    }

    /// Keeps the repo's webhook on GitHub in step with a disconnect or its undo, if this device
    /// is signed in to GitHub.
    pub(in crate::views) fn switch_hook(&mut self, repo: RepoId, connected: bool) {
        if let Some(connect) = self.github_connect.as_mut().filter(|c| c.signed_in()) {
            connect.hooks.push(HookJob::Switch { repo, connected });
        }
    }

    /// Starts the next webhook change whose repo the server has answered for; one the server
    /// refused, or that was undone since, is dropped.
    pub(in crate::views) fn run_hook_jobs(&mut self, cx: &mut Context<Self>) {
        let Some(connect) = &mut self.github_connect else {
            return;
        };
        if connect.hooking || connect.hooks.is_empty() {
            return;
        }
        let next = {
            let model = self.engine.model();
            let answered = |job: &mut HookJob| model.repo_settled(job.repo());
            connect.hooks.extract_if(.., answered).find_map(|job| {
                let repo = model.repo(job.repo())?;
                (repo.archived != job.connected()).then(|| (job, repo.full_name.clone()))
            })
        };
        let Some((job, name)) = next else {
            return;
        };
        connect.hooking = true;
        match job {
            HookJob::Add { repo, setup, step } => self.add_hook(repo, setup, step, cx),
            HookJob::Switch { repo, connected } => self.run_switch(repo, name, connected, cx),
        }
    }

    /// A webhook change ended: forgets a token GitHub refused, then starts the next one.
    fn hook_done<T>(
        &mut self,
        done: &Result<Result<T, GitHubError>, JoinError>,
        cx: &mut Context<Self>,
    ) {
        if matches!(done, Ok(Err(GitHubError::SignedOut))) {
            self.github_signed_out(cx);
        }
        if let Some(connect) = &mut self.github_connect {
            connect.hooking = false;
        }
        self.run_hook_jobs(cx);
    }

    fn add_hook(&mut self, id: RepoId, setup: Setup, step: u64, cx: &mut Context<Self>) {
        let Some(connect) = &self.github_connect else {
            return;
        };
        let (api, token) = (connect.api.clone(), connect.token.clone());
        let (repo, url, secret) = (setup.name.clone(), setup.url.clone(), setup.secret.clone());
        let hooking = connect.profile.runtime.spawn(async move {
            let token = token.ok_or(GitHubError::SignedOut)?;
            api.add_hook(&token, &repo, &url, &secret).await
        });
        cx.spawn(async move |this, cx| {
            let hooked = hooking.await;
            let _ = this.update(cx, |this, cx| {
                this.hook_done(&hooked, cx);
                if this
                    .engine
                    .model()
                    .repo(id)
                    .is_none_or(|repo| repo.archived)
                {
                    return;
                }
                let name = &setup.name;
                let text = match settled(hooked) {
                    Ok(()) => format!("Connected {name} and added its webhook on GitHub."),
                    Err(said) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(setup.text()));
                        format!(
                            "Connected {name}, but its webhook is missing: {said} Its setup is on \
                             the clipboard."
                        )
                    }
                };
                this.show_undo(text, step, cx);
            });
        })
        .detach();
    }

    /// Asks the webhooks of this project's repos for what Loomis reads today, such as checks. One
    /// that this person cannot change stays as it is; it still sends what it always did.
    pub(super) fn renew_hooks(&self) {
        let (Some(connect), Some(project)) = (&self.github_connect, self.selected) else {
            return;
        };
        let Some(token) = connect.token.clone() else {
            return;
        };
        if !self.may_connect(project) {
            return;
        }
        let repos: Vec<_> = self
            .engine
            .model()
            .repos(project)
            .iter()
            .map(|repo| (repo.id, repo.full_name.clone()))
            .collect();
        let api = connect.api.clone();
        connect.profile.runtime.spawn(async move {
            for (id, name) in repos {
                let _ = api
                    .renew_hook(&token, &name, &format!("/github/{id}"))
                    .await;
            }
        });
    }

    fn run_switch(&mut self, repo: RepoId, name: String, on: bool, cx: &mut Context<Self>) {
        let Some(connect) = &self.github_connect else {
            return;
        };
        let (api, token) = (connect.api.clone(), connect.token.clone());
        let switching = connect.profile.runtime.spawn({
            let name = name.clone();
            async move {
                let token = token.ok_or(GitHubError::SignedOut)?;
                api.set_hook(&token, &name, &format!("/github/{repo}"), on)
                    .await
            }
        });
        cx.spawn(async move |this, cx| {
            let done = switching.await;
            let _ = this.update(cx, |this, cx| {
                this.hook_done(&done, cx);
                let text = match (settled(done), on) {
                    (Ok(true), _) | (Ok(false), false) => return,
                    (Ok(false), true) => format!(
                        "{name} has no webhook on GitHub. Disconnect it and connect it again."
                    ),
                    (Err(said), true) => {
                        format!("The webhook of {name} is still off. {said}")
                    }
                    (Err(said), false) => format!(
                        "The webhook of {name} is still on. {said} You can delete it in the \
                         repo's settings."
                    ),
                };
                this.show_toast(text, cx);
            });
        })
        .detach();
    }
}

/// The GitHub account part of the page: Connect with GitHub, the code to enter, or the list of
/// repos to connect.
pub(super) fn render(this: &Workspace, cx: &mut Context<Workspace>) -> Option<AnyElement> {
    let p = theme::palette(cx);
    let project = this.selected?;
    let connected: Vec<String> = this
        .engine
        .model()
        .repos(project)
        .iter()
        .map(|repo| repo.full_name.to_lowercase())
        .collect();
    let may = this.may_connect(project);
    let connect = this.github_connect.as_ref()?;
    let signed_in = connect.signed_in();
    let body = match &connect.link {
        Link::Idle if !signed_in => sign_in_card(&p, cx),
        Link::Idle | Link::Busy => busy_card(&p),
        Link::Waiting(device) => code_card(device, &p, cx),
        Link::Failed(said) => failed_card(said, &p, cx),
        Link::Ready(repos) => {
            let list = Listed {
                repos,
                connected: &connected,
                query: &connect.query,
                may,
            };
            repo_list(&list, &connect.search, &p, cx)
        }
    };
    Some(
        div()
            .id("github-account")
            .role(Role::Group)
            .aria_label("Your GitHub repositories")
            .flex()
            .flex_col()
            .gap_2()
            .child(account_head(signed_in, cx))
            .child(body)
            .into_any_element(),
    )
}

/// The section title, and Refresh and Disconnect GitHub once signed in.
fn account_head(signed_in: bool, cx: &mut Context<Workspace>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child("Your GitHub repositories"),
        )
        .child(div().flex_1())
        .when(signed_in, |head| {
            head.child(
                ui::text_button("github-refresh", "Refresh")
                    .debug_selector(|| "github-refresh".to_owned())
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.load_github_repos(cx))),
            )
            .child(
                ui::text_button("github-sign-out", "Disconnect GitHub")
                    .debug_selector(|| "github-sign-out".to_owned())
                    .ghost()
                    .small()
                    .on_click(cx.listener(|_, _, window, cx| {
                        Workspace::ask_sign_out_of_github(window, cx);
                    })),
            )
        })
}

fn card(p: &theme::Palette) -> Div {
    div()
        .flex()
        .items_center()
        .gap_4()
        .p_4()
        .rounded(px(10.))
        .border_1()
        .border_color(p.border)
        .bg(p.raised.opacity(0.4))
}

fn busy_card(p: &theme::Palette) -> AnyElement {
    let text = "Talking to GitHub…";
    card(p)
        .child(
            div()
                .id("github-busy")
                .role(Role::Status)
                .aria_label(text)
                .text_color(p.text_muted)
                .child(text),
        )
        .into_any_element()
}

fn sign_in_card(p: &theme::Palette, cx: &mut Context<Workspace>) -> AnyElement {
    card(p)
        .child(ui::icon(Icon::Github, 28., p.text))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child("Pick repos from a list"),
                )
                .child(div().text_size(px(12.5)).text_color(p.text_muted).child(
                    "Connect your GitHub account once on this computer; Loomis lists \
                             your repos and adds each webhook for you.",
                )),
        )
        .child(
            ui::text_button("github-connect", "Connect with GitHub")
                .debug_selector(|| "github-connect".to_owned())
                .primary()
                .flex_none()
                .on_click(cx.listener(|this, _, _, cx| this.start_github_sign_in(cx))),
        )
        .into_any_element()
}

fn code_card(device: &Device, p: &theme::Palette, cx: &mut Context<Workspace>) -> AnyElement {
    let (code, uri) = (device.user_code.clone(), device.verification_uri.clone());
    let copied = code.clone();
    card(p)
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(p.text_muted)
                        .child("Enter this code on GitHub; it is on your clipboard."),
                )
                .child(
                    div()
                        .id("github-code")
                        .role(Role::Label)
                        .aria_label(format!("Code {code}"))
                        .font_family(theme::MONO)
                        .text_size(px(24.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(code),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.text_faint)
                        .child("Waiting for GitHub…"),
                ),
        )
        .child(
            ui::text_button("github-cancel", "Cancel")
                .debug_selector(|| "github-cancel".to_owned())
                .ghost()
                .on_click(cx.listener(|this, _, _, cx| this.cancel_github_sign_in(cx))),
        )
        .child(
            ui::text_button("github-copy-code", "Copy code")
                .ghost()
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                }),
        )
        .child(
            ui::text_button("github-open", "Open GitHub")
                .primary()
                .on_click(move |_, _, cx| {
                    if crate::shell::browsable(&uri) {
                        cx.open_url(&uri);
                    }
                }),
        )
        .into_any_element()
}

fn failed_card(said: &str, p: &theme::Palette, cx: &mut Context<Workspace>) -> AnyElement {
    card(p)
        .child(
            div()
                .id("github-failed")
                .role(Role::Alert)
                .aria_label(said.to_owned())
                .flex_1()
                .text_color(p.bad)
                .child(said.to_owned()),
        )
        .child(
            ui::text_button("github-retry", "Try again")
                .debug_selector(|| "github-retry".to_owned())
                .outline()
                .on_click(cx.listener(|this, _, _, cx| {
                    let signed_in = this
                        .github_connect
                        .as_ref()
                        .is_some_and(|connect| connect.token.is_some());
                    if signed_in {
                        this.load_github_repos(cx);
                    } else {
                        this.start_github_sign_in(cx);
                    }
                })),
        )
        .into_any_element()
}

/// What the repo list shows.
struct Listed<'a> {
    repos: &'a [GitHubRepo],
    /// Repos connected to the open project, lowercase.
    connected: &'a [String],
    /// The search, lowercase.
    query: &'a str,
    /// Whether this person may connect repos to the project.
    may: bool,
}

/// The repos the token reaches, narrowed by the search, each with Connect or Connected.
fn repo_list(
    list: &Listed,
    search: &Entity<InputState>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let shown: Vec<&GitHubRepo> = list
        .repos
        .iter()
        .filter(|repo| list.query.is_empty() || repo.full_name.to_lowercase().contains(list.query))
        .take(50)
        .collect();
    let count = shown.len();
    let private = shown.iter().any(|repo| repo.private);
    let rows: Vec<AnyElement> = shown
        .into_iter()
        .enumerate()
        .map(|(at, repo)| repo_row(at, repo, list, p, cx))
        .collect();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .w(px(320.))
                .debug_selector(|| "github-search".to_owned())
                .child(Input::new(search).aria_label("Search your repos")),
        )
        .when(private, |list| {
            let text = "Everyone who can see this project sees the names of a private repo's \
                        branches, commits and pull requests.";
            list.child(
                div()
                    .id("private-repos")
                    .role(Role::Label)
                    .aria_label(text)
                    .text_size(px(12.))
                    .text_color(p.text_muted)
                    .child(text),
            )
        })
        .child(
            div()
                .id("github-repos")
                .role(Role::List)
                .aria_label(format!("GitHub repos, {count}"))
                .flex()
                .flex_col()
                .children(rows)
                .when(count == 0, |empty| {
                    empty.child(
                        div()
                            .px_3()
                            .py_2()
                            .text_color(p.text_muted)
                            .child("No repo matches."),
                    )
                }),
        )
        .into_any_element()
}

fn repo_row(
    at: usize,
    repo: &GitHubRepo,
    list: &Listed,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let name: SharedString = repo.full_name.clone().into();
    let linked = list.connected.contains(&repo.full_name.to_lowercase());
    let hover = p.hover;
    div()
        .id(("github-repo", at))
        .role(Role::ListItem)
        .aria_label(if linked {
            format!("{name}, connected")
        } else {
            name.to_string()
        })
        .h(px(44.))
        .px_3()
        .flex()
        .items_center()
        .gap_3()
        .rounded(px(8.))
        .hover(move |row| row.bg(hover))
        .child(ui::icon(
            if repo.private {
                Icon::Lock
            } else {
                Icon::Github
            },
            15.,
            p.text_muted,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.clone()),
                )
                .children(repo.description.clone().map(|text| {
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(p.text_muted)
                        .child(text)
                })),
        )
        .map(|row| {
            if linked {
                row.child(ui::badge("Connected", p.raised, p.text_muted))
            } else if list.may && !repo.admin() {
                row.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.text_muted)
                        .child("Needs a repo admin"),
                )
            } else if list.may {
                let selector = format!("github-connect-{name}");
                row.child(
                    ui::text_button(("github-connect-repo", at), "Connect")
                        .debug_selector(move || selector.clone())
                        .outline()
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.connect_listed(&name, cx);
                        })),
                )
            } else {
                row
            }
        })
        .into_any_element()
}

#[cfg(test)]
mod tests;
