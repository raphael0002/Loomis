//! GitHub (Ctrl+Shift+G) for the open project: its open pull requests, branches and activity, and
//! in Settings the rules and the repos it is connected to, with N to connect one (its webhook
//! setup goes to the clipboard) and Shift+Delete to disconnect. The issue panel
//! lists the branches, pull requests and commits that name the issue; Shift+B copies a branch
//! name for it. GitHub does the linking: this file only shows it.
mod activity;
mod charts;
mod connect;

pub(in crate::views) use connect::Connect;

use crate::keys::hint;
use std::collections::HashMap;

use crate::scale::px;
use domain::{Action, GitLinkId, ProjectId, RepoId, Target, branch_name, can, repo_name};
use gpui_kit::{
    AnyElement, ClipboardItem, Div, Entity, FocusHandle, FontWeight, Role, SharedString, Stateful,
    Subscription, Window,
    assets::IconName,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
    svg,
};
use protocol::{GitKind, GitState, IssueRow, Op, Secret};
use uuid::Uuid;

use super::{
    ConnectRepository, CopyBranch, DisconnectRepository, OpenGithub, Workspace,
    confirm::{self, Question},
    panel::Aim,
    picker::{Picker, Typed},
    sidebar::control,
    sprints::{kit, lines::Walk, menu::Menus, rise},
};
use crate::{icons::Icon, shell, theme, ui, ui::tokens};

pub(super) struct Screen {
    /// The screen itself, focused while it has no rows, so its keys still work.
    pub(super) focus: FocusHandle,
    /// The connected repos in Settings.
    rows: HashMap<RepoId, FocusHandle>,
    tab: activity::Tab,
    tabs: [FocusHandle; 4],
    /// The rows of the other tabs, and the page's scroll.
    pub(super) walk: Walk<GitLinkId>,
    pub(super) menus: Menus,
    /// Narrows the pull requests to those whose title, number or task holds it.
    search: Entity<InputState>,
    query: String,
    /// The one repo whose pull requests show.
    repo: Option<RepoId>,
    filter: FocusHandle,
    /// The folded groups of pull requests: open and drafts.
    folded: [bool; 2],
    connect: FocusHandle,
    _search: Subscription,
}

/// The webhook events Loomis reads, as GitHub's form names them.
const EVENTS: &str = "Branch or tag creation, Branch or tag deletion, Pull requests, Pushes";

pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &OpenGithub, window, cx| this.open_github(window, cx)))
        .on_action(cx.listener(|this, _: &ConnectRepository, window, cx| {
            this.open_connect(window, cx);
        }))
        .on_action(cx.listener(|this, _: &DisconnectRepository, window, cx| {
            this.disconnect_repo(window, cx);
        }))
        .on_action(cx.listener(|this, _: &CopyBranch, _, cx| this.copy_branch(cx)))
}

fn offer_repo(query: &str) -> Option<String> {
    repo_name(query).map(|name| format!("Connect {name}"))
}

/// What a connected repo's webhook needs: where it posts and the secret it signs with.
struct Setup {
    name: String,
    url: String,
    secret: String,
}

impl Setup {
    /// The clipboard text that sets the webhook up by hand on GitHub.
    fn text(&self) -> String {
        let Self { name, url, secret } = self;
        let warning = if connect::local(url) {
            "GitHub cannot reach that address: it is this computer. Use the server's public one.\n"
        } else {
            ""
        };
        format!(
            "Webhook for {name}: on GitHub open the repo's Settings, then Webhooks, then Add \
             webhook.\nPayload URL: {url}\nContent type: application/json\nSecret: {secret}\n\
             Events: {EVENTS}\n{warning}"
        )
    }
}

impl Workspace {
    pub(super) fn open_github(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast(self.no_project_yet(), cx);
        }
        self.close_people(window, cx);
        self.close_work(window, cx);
        self.close_inbox(window, cx);
        self.close_budget(window, cx);
        self.close_insights(window, cx);
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        self.close_triage(window, cx);
        self.close_timeline(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_milestones(window, cx);
        if self.github.is_none() {
            self.close_picker(window, cx);
            let search =
                cx.new(|cx| InputState::new(window, cx).placeholder("Search pull requests"));
            let searched = cx.subscribe_in(&search, window, |this, search, event, _, cx| {
                if let InputEvent::Change = event
                    && let Some(screen) = &mut this.github
                {
                    screen.query = search.read(cx).value().trim().to_lowercase();
                    cx.notify();
                }
            });
            self.github = Some(Screen {
                focus: cx.focus_handle(),
                rows: HashMap::new(),
                tab: activity::Tab::default(),
                tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                walk: Walk::new(),
                menus: Menus::default(),
                search,
                query: String::new(),
                repo: None,
                filter: cx.focus_handle().tab_stop(true),
                folded: [false; 2],
                connect: cx.focus_handle().tab_stop(true),
                _search: searched,
            });
        }
        if let Some(screen) = &self.github
            && !screen.focus.contains_focused(window, cx)
        {
            screen.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// True if the screen was open; the issues come back.
    pub(super) fn close_github(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.github.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    fn show_git_tab(&mut self, tab: activity::Tab, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.github {
            screen.tab = tab;
        }
        cx.notify();
    }

    /// Whether this user may connect and disconnect `project`'s repos: its managers.
    pub(super) fn may_connect(&self, project: ProjectId) -> bool {
        let model = self.engine.model();
        let (Some(actor), Some(row)) = (model.actor(Some(project)), model.project(project)) else {
            return false;
        };
        let target = Target {
            visibility: row.visibility,
            assignee: None,
        };
        can(&actor, Action::ManageProject, &target)
    }

    fn open_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        if !self.may_connect(project) {
            return self.show_toast("Only project leads and admins connect repos.", cx);
        }
        self.open_github(window, cx);
        // Where the repo will show.
        self.show_git_tab(activity::Tab::Settings, cx);
        self.show_picker(Aim::Repo(project), window, cx, |window, cx| {
            Picker::new("Connect a GitHub repo", Vec::new(), None, window, cx).typed(Typed {
                offer: std::rc::Rc::new(offer_repo),
                hint: "Type the repo as owner/name, or paste its GitHub address.",
            })
        });
    }

    /// Connects `name` to `project` unless it is already: the undo step and what its webhook
    /// needs.
    fn connect_named(
        &mut self,
        project: ProjectId,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Option<(u64, RepoId, Setup)> {
        let connected = self
            .engine
            .model()
            .repos(project)
            .iter()
            .any(|repo| repo.full_name.eq_ignore_ascii_case(name));
        if connected {
            self.show_toast(format!("{name} is connected already."), cx);
            return None;
        }
        let Ok(secret) = client::random_secret() else {
            self.show_toast("Loomis could not make a webhook secret. Try again.", cx);
            return None;
        };
        let id = RepoId::from_uuid(Uuid::now_v7());
        let setup = Setup {
            name: name.to_owned(),
            url: self.engine.hook_url(id),
            secret: secret.clone(),
        };
        let op = Op::ConnectRepo {
            id,
            project,
            full_name: name.to_owned(),
            secret: Secret::new(secret),
        };
        self.edit(vec![op], cx).map(|step| (step, id, setup))
    }

    /// Connects the typed repo and puts its webhook setup on the clipboard, with Undo.
    pub(super) fn typed_repo(&mut self, project: ProjectId, text: &str, cx: &mut Context<Self>) {
        let Some(name) = repo_name(text).map(str::to_owned) else {
            return self.show_toast(
                "That is not a repo. Type it as owner/name, such as acme/website.",
                cx,
            );
        };
        if let Some((step, _, setup)) = self.connect_named(project, &name, cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(setup.text()));
            self.show_undo(
                format!("Connected {name}. Its webhook setup is on the clipboard for GitHub."),
                step,
                cx,
            );
        }
    }

    fn focused_repo(&self, window: &Window) -> Option<RepoId> {
        self.github
            .as_ref()?
            .rows
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
            .map(|(id, _)| *id)
    }

    fn shown_repos(&self) -> Vec<RepoId> {
        self.selected.map_or_else(Vec::new, |project| {
            let model = self.engine.model();
            model.repos(project).iter().map(|repo| repo.id).collect()
        })
    }

    /// J/K and the arrows between the open tab's rows.
    pub(super) fn step_github(&mut self, rows: isize, window: &mut Window, cx: &mut Context<Self>) {
        let settings = |screen: &Screen| screen.tab == activity::Tab::Settings;
        if self.github.as_ref().is_some_and(settings) {
            return self.step_repo(rows, window, cx);
        }
        let Some(project) = self.selected.filter(|_| !self.panel_shown()) else {
            return;
        };
        let order = activity::order(self, project);
        if let Some(screen) = &mut self.github {
            screen.walk.step(&order, rows, window, cx);
        }
    }

    fn step_repo(&mut self, rows: isize, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.shown_repos();
        let at = self
            .focused_repo(window)
            .and_then(|id| ids.iter().position(|r| *r == id));
        let next = match at {
            Some(at) => at
                .saturating_add_signed(rows)
                .min(ids.len().saturating_sub(1)),
            None => 0,
        };
        if let (Some(id), Some(screen)) = (ids.get(next), &mut self.github) {
            screen
                .rows
                .entry(*id)
                .or_insert_with(|| cx.focus_handle())
                .focus(window, cx);
        }
    }

    fn disconnect_repo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.focused_repo(window) else {
            return self.show_toast("Pick a repo first: J and K move through the list.", cx);
        };
        let Some((project, name)) = self
            .engine
            .model()
            .repo(id)
            .map(|repo| (repo.project, repo.full_name.clone()))
        else {
            return;
        };
        if !self.may_connect(project) {
            return self.show_toast("Only project leads and admins disconnect repos.", cx);
        }
        let question = Question {
            title: format!("Disconnect {name}?"),
            text: "New commits and pull requests no longer show in Loomis or move tasks. Those \
                   already here stay."
                .to_owned(),
            verb: "Disconnect",
            icon: Icon::Github,
        };
        let op = Op::ArchiveRepo { id, archived: true };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(step) = this.edit(vec![op], cx) {
                let signed_in = this
                    .github_connect
                    .as_ref()
                    .is_some_and(connect::Connect::signed_in);
                let text = if signed_in {
                    format!("Disconnected {name}. Loomis is switching off its webhook on GitHub.")
                } else {
                    format!("Disconnected {name}. Delete its webhook on GitHub too.")
                };
                this.show_undo(text, step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
        if let Some(screen) = &self.github {
            screen.focus.focus(window, cx);
        }
    }

    /// Ctrl+Shift+. or Shift+B: a branch name for the issue in hand, such as `web-12-fix-login`.
    fn copy_branch(&mut self, cx: &mut Context<Self>) {
        let Some(issue) = self.target() else {
            return;
        };
        let found = {
            let model = self.engine.model();
            model.issue(issue).and_then(|row| {
                let key = &model.project(row.project)?.key;
                Some((
                    branch_name(key, row.number, &row.title),
                    format!("{key}-{}", row.number),
                ))
            })
        };
        let Some((branch, key)) = found else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(branch.clone()));
        self.show_toast(
            format!("Copied {branch}. A branch named so links {key}."),
            cx,
        );
    }
}

/// One thing GitHub links to an issue, as the sheet's Development card shows it.
pub(super) struct Line {
    id: GitLinkId,
    kind: GitKind,
    /// "#48 Add OAuth PKCE flow", a branch name, a commit message.
    title: String,
    /// "Open", "Draft", "Merged" or "Closed"; "Branch · deleted"; "Commit a1b2c3d".
    meta: String,
    url: String,
    state: GitState,
}

impl Line {
    pub(super) const fn id(&self) -> GitLinkId {
        self.id
    }
}

/// The issue's GitHub links (`Main.dc.html:253`).
pub(super) fn section(model: &client::Model, issue: &IssueRow) -> Vec<Line> {
    model
        .git_links(issue.id)
        .into_iter()
        .map(|link| {
            let state = match link.state {
                GitState::Merged => "Merged",
                GitState::Closed => "Closed",
                GitState::Draft => "Draft",
                GitState::Open | GitState::Unknown => "Open",
            };
            let (title, meta) = match link.kind {
                GitKind::Pull => (
                    format!("#{} {}", link.external, link.title),
                    state.to_owned(),
                ),
                GitKind::Branch => {
                    let state = match link.state {
                        GitState::Closed => "deleted",
                        GitState::Merged => "merged",
                        GitState::Open | GitState::Draft | GitState::Unknown => "open",
                    };
                    (link.title.clone(), format!("Branch · {state}"))
                }
                GitKind::Commit | GitKind::Unknown => {
                    let sha: String = link.external.chars().take(7).collect();
                    (link.title.clone(), format!("Commit {sha}"))
                }
            };
            Line {
                id: link.id,
                kind: link.kind,
                title,
                meta,
                url: link.url.clone(),
                state: link.state,
            }
        })
        .collect()
}

fn kind_icon(kind: GitKind) -> (&'static str, IconName) {
    match kind {
        GitKind::Pull => ("Pull request", IconName::GitPullRequest),
        GitKind::Branch => ("Branch", IconName::GitBranch),
        GitKind::Commit | GitKind::Unknown => ("Commit", IconName::GitCommitHorizontal),
    }
}

/// Development: a card per link that opens it on GitHub, or, with none, the dashed note and the
/// button that copies a branch name for the issue (Shift+B; `Main.dc.html:251-260`).
pub(super) fn render_section(
    lines: Vec<Line>,
    focus: &mut HashMap<Uuid, FocusHandle>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let empty = lines.is_empty();
    let cards: Vec<AnyElement> = lines
        .into_iter()
        .map(|line| {
            let handle = focus
                .entry(line.id.as_uuid())
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            link_card(line, &handle, p)
        })
        .collect();
    div()
        .id("git-links")
        .role(Role::List)
        .aria_label("Development")
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child("Development"),
        )
        .children(cards)
        .when(empty, |section| {
            section.child(
                div()
                    .p(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .border_1()
                    .border_dashed()
                    .border_color(page.b2)
                    .rounded(px(12.))
                    .text_size(px(13.))
                    .text_color(page.mu)
                    .child(div().flex_1().child("No branch or pull request yet."))
                    .child(
                        ui::sheet_button(
                            "copy-branch",
                            hint("Copy branch name, Shift+B"),
                            false,
                            p,
                        )
                        .h(px(30.))
                        .px(px(10.))
                        .rounded(px(8.))
                        .text_size(px(12.5))
                        .child(ui::words("Copy branch name"))
                        .on_click(cx.listener(|this, _, _, cx| this.copy_branch(cx))),
                    ),
            )
        })
        .into_any_element()
}

/// A link as one row, its state in words and colour, for a narrow place.
pub(super) fn link_row(line: Line, focus: &FocusHandle, p: &theme::Palette) -> AnyElement {
    let page = tokens::page(p.mode);
    let (kind, icon) = kind_icon(line.kind);
    let ink = match (line.kind, line.state) {
        (GitKind::Commit | GitKind::Unknown, _) | (_, GitState::Draft) => page.mu,
        (_, GitState::Merged) => page.info_fg,
        (_, GitState::Closed) => page.bad_fg,
        (_, GitState::Open | GitState::Unknown) => page.ok_fg,
    };
    let (label, url) = (format!("{kind} {}, {}", line.title, line.meta), line.url);
    control(
        SharedString::from(format!("git-{}", line.id)),
        Role::Link,
        label,
        focus,
        p,
    )
    .min_h(px(32.))
    .px(px(7.))
    .flex()
    .items_center()
    .gap(px(8.))
    .text_size(px(13.))
    .on_click(move |_, _, cx| {
        if shell::browsable(&url) {
            cx.open_url(&url);
        }
    })
    .child(
        svg()
            .path(icon.path())
            .flex_none()
            .size(px(14.))
            .text_color(ink),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(page.tx)
            .child(line.title),
    )
    .child(
        div()
            .flex_none()
            .text_size(px(12.))
            .text_color(ink)
            .child(line.meta),
    )
    .into_any_element()
}

/// A link as the design's card: its icon on a green tile, title and state, and an arrow out.
fn link_card(line: Line, focus: &FocusHandle, p: &theme::Palette) -> AnyElement {
    let page = tokens::page(p.mode);
    let (kind, icon) = kind_icon(line.kind);
    let (tile, ink) = if line.state == GitState::Closed {
        (page.seg, page.mu)
    } else {
        (page.ok_bg, page.ok_fg)
    };
    let (edge, lift) = (page.b4, ui::hovered(p));
    let url = line.url;
    control(
        SharedString::from(format!("git-{}", line.id)),
        Role::Link,
        format!("{kind} {}, {}", line.title, line.meta),
        focus,
        p,
    )
    .p(px(12.))
    .flex()
    .items_center()
    .gap(px(12.))
    .rounded(px(12.))
    .border_color(page.b1)
    .text_color(page.tx)
    .hover(move |card| card.border_color(edge).shadow(lift.clone()))
    .on_click(move |_, _, cx| {
        if shell::browsable(&url) {
            cx.open_url(&url);
        }
    })
    .child(
        div()
            .flex_none()
            .size(px(30.))
            .rounded(px(9.))
            .bg(tile)
            .flex()
            .items_center()
            .justify_center()
            .child(svg().path(icon.path()).size(px(15.)).text_color(ink)),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(line.title),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(page.mu)
                    .child(line.meta),
            ),
    )
    .child(ui::icon(Icon::Outward, 14., page.mu))
    .into_any_element()
}

/// One connected repo as the screen lists it.
struct Repo {
    id: RepoId,
    name: String,
    /// "3 links".
    links: String,
    /// "Last delivery 5 min ago", "Last error: the secret does not match, 2 min ago".
    /// Each with whether it is wrong now.
    health: Vec<(String, bool)>,
}

/// The GitHub screen in place of the issues, when open (`GitHub.dc.html:94-119`).
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.github.as_ref()?;
    let p = theme::palette(cx);
    let project = this.selected?;
    let may = this.may_connect(project);
    let (key, name, repos) = {
        let model = this.engine.model();
        let row = model.project(project)?;
        let (key, name) = (row.key.clone(), row.name.clone());
        let repos: Vec<Repo> = model
            .repos(project)
            .into_iter()
            .map(|repo| {
                let count = model.repo_link_count(repo.id);
                Repo {
                    id: repo.id,
                    name: repo.full_name.clone(),
                    links: if count == 1 {
                        "1 link".to_owned()
                    } else {
                        format!("{count} links")
                    },
                    health: activity::health(repo, count),
                }
            })
            .collect();
        (key, name, repos)
    };
    let screen = this.github.as_mut()?;
    // A repo disconnected since keeps no focus and no longer narrows the list.
    let known = |id: &RepoId| repos.iter().any(|repo| repo.id == *id);
    screen.rows.retain(|id, _| known(id));
    screen.repo = screen.repo.filter(known);
    let header = header(
        [this.title.clone(), name.into()],
        repos.len(),
        &tokens::page(p.mode),
    );
    let connected = !repos.is_empty();
    let width = this.page_width(window);
    let lists = activity::render(this, project, may, window, &p, cx)?;
    let body = match lists.list {
        Some(list) => rise("git-list-in", list, 0).into_any_element(),
        None => settings(this, &key, repos, (may, window), cx)?.into_any_element(),
    };
    let screen = this.github.as_ref()?;
    let charts = (connected && screen.tab == activity::Tab::Pulls)
        .then(|| charts::render(&lists.seen, width, &p, window, cx));
    Some(
        div()
            .id("github")
            .key_context("Github")
            .track_focus(&screen.focus)
            .role(Role::Region)
            .aria_label("GitHub")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&screen.walk.scroll)
            .child(
                div()
                    .pt(px(22.))
                    .px(px(28.))
                    .pb(px(40.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .child(header)
                    .child(rise("git-summary-in", lists.strip, 0))
                    .child(lists.toolbar)
                    .child(body)
                    .children(charts),
            )
            .into_any_element(),
    )
}

/// Workspace › project › GitHub, and the title with Connected and the repo count.
fn header(crumbs: [SharedString; 2], repos: usize, page: &tokens::PageColors) -> Div {
    let count = match repos {
        1 => "1 repository".to_owned(),
        n => format!("{n} repositories"),
    };
    let connected = div()
        .id("github-connected")
        .role(Role::Label)
        .aria_label("Connected")
        .h(px(24.))
        .px(px(9.))
        .rounded_full()
        .bg(page.ok_bg)
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.ok_fg)
        .child(div().size(px(6.)).rounded_full().bg(page.ok_fg))
        .child("Connected");
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(ui::breadcrumb("github-crumbs", crumbs, "GitHub", page))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(10.))
                .gap_y(px(8.))
                .child(kit::title("github-title", "GitHub".to_owned(), page))
                .when(repos > 0, |row| row.child(connected))
                .child(div().text_size(px(13.)).text_color(page.mu).child(count)),
        )
}

/// Settings: the rules beside the repos, then this computer's GitHub account.
fn settings(
    this: &mut Workspace,
    key: &str,
    repos: Vec<Repo>,
    (may, window): (bool, &Window),
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let narrow = this.page_width(window) <= 900.;
    let account = connect::render(this, cx);
    let screen = this.github.as_mut()?;
    // One Tab stop for the list: the focused repo, else the first; J and K move inside it.
    let roving = screen
        .rows
        .iter()
        .find(|(_, focus)| focus.is_focused(window))
        .map(|(id, _)| *id)
        .or_else(|| repos.first().map(|repo| repo.id));
    let rows: Vec<AnyElement> = repos
        .into_iter()
        .enumerate()
        .map(|(at, repo)| {
            let focus = screen
                .rows
                .entry(repo.id)
                .or_insert_with(|| cx.focus_handle())
                .clone()
                .tab_stop(roving == Some(repo.id));
            repo_row(at, repo, &focus, may, &p)
        })
        .collect();
    let rules = automations(key, &page);
    let list = repo_list(rows, &screen.connect, may, &p);
    let grid = div().flex().gap(px(16.));
    let grid = if narrow {
        grid.flex_col()
            .child(rise("git-rules-in", rules, 0))
            .child(rise("git-repos-in", list, 40))
    } else {
        let part = |card: Stateful<Div>, share: f32| card.flex_grow(share).flex_basis(px(0.));
        grid.items_start()
            .child(rise("git-rules-in", part(rules, 1.9), 0))
            .child(rise("git-repos-in", part(list, 1.).min_w(px(300.)), 40))
    };
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(grid)
            .children(account.map(|account| {
                kit::card(&page)
                    .id("github-account-card")
                    .p(px(16.))
                    .child(account)
            })),
    )
}

/// The rules GitHub links follow. They are the same for every project, so they have no switch.
fn automations(key: &str, page: &tokens::PageColors) -> Stateful<Div> {
    let rules = [
        (
            "Start on a new branch",
            format!("A branch that names {key}-12 moves it to In progress"),
        ),
        (
            "Move to In review",
            "When a pull request opens for a task".to_owned(),
        ),
        (
            "Close tasks on merge",
            format!(
                "A merge into the default branch that says \u{201c}fixes {key}-12\u{201d} marks it Done"
            ),
        ),
        (
            "Back when closed",
            "A pull request closed unmerged puts its task back".to_owned(),
        ),
        (
            "Link commits",
            "Attach commits that mention a task ID".to_owned(),
        ),
    ];
    let sub = kit::sub(
        "github-rules-sub",
        "What happens on its own when code moves",
        page,
    );
    kit::card(page)
        .id("github-help")
        .role(Role::Group)
        .aria_label("Automations")
        .pt(px(13.))
        .px(px(16.))
        .pb(px(8.))
        .child(kit::card_head("Automations", Some(sub), page))
        .child(div().pt(px(6.)).children(rules.into_iter().enumerate().map(
            |(at, (name, text))| {
                div()
                    .min_h(px(62.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(2.))
                    .when(at > 0, |rule| rule.border_t_1().border_color(page.line))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(page.tx)
                            .child(name),
                    )
                    .child(div().text_size(px(12.5)).text_color(page.mu).child(text))
            },
        )))
}

/// The button that connects a repo, as N does.
fn connect_button(
    text: &'static str,
    height: f32,
    focus: &FocusHandle,
    p: &theme::Palette,
) -> ui::Button {
    ui::outlined("repo-connect", "Connect repository", focus, p)
        .h(px(height))
        .px(px(12.))
        .rounded(px(10.))
        .border_color(tokens::page(p.mode).b2)
        .tooltip("Connect repository, N")
        .on_click(|_, window, cx| window.dispatch_action(Box::new(ConnectRepository), cx))
        .child(ui::words(text))
}

fn repo_list(
    rows: Vec<AnyElement>,
    connect: &FocusHandle,
    may: bool,
    p: &theme::Palette,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let count = rows.len();
    let add = may.then(|| connect_button("Add", 30., connect, p));
    let none = (count == 0).then(|| {
        let text = if may {
            "No repo connected yet. Connect one and Loomis copies its webhook setup for you."
        } else {
            "No repo connected. Project leads and admins connect repos."
        };
        div()
            .id("repos-empty")
            .role(Role::Label)
            .aria_label(text)
            .py(px(8.))
            .text_size(px(12.5))
            .text_color(page.mu)
            .child(text)
    });
    kit::card(&page)
        .id("repos-card")
        .pt(px(13.))
        .px(px(16.))
        .pb(px(10.))
        .child(kit::card_head("Repositories", None, &page).children(add))
        .child(
            div()
                .id("repos")
                .role(Role::List)
                .aria_label(format!("Repos, {count}"))
                .pt(px(6.))
                .children(rows)
                .children(none),
        )
}

/// One connected repo: its name, how many links it holds and what its webhook last did, and
/// Disconnect for those who may.
fn repo_row(
    at: usize,
    repo: Repo,
    focus: &FocusHandle,
    may: bool,
    p: &theme::Palette,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let mut label = format!("{}, {}", repo.name, repo.links);
    for (line, _) in &repo.health {
        label.push_str(", ");
        label.push_str(line);
    }
    let health = repo.health.into_iter().map(|(line, wrong)| {
        let ink = if wrong { page.bad_fg } else { page.mu };
        div().text_size(px(12.5)).text_color(ink).child(line)
    });
    let row = control(
        SharedString::from(format!("repo-{}", repo.id)),
        Role::ListItem,
        label,
        focus,
        p,
    )
    .min_h(px(52.))
    .py(px(6.))
    .flex()
    .items_center()
    .gap(px(11.))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(
                div()
                    .truncate()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(page.tx)
                    .child(repo.name),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(page.mu)
                    .child(repo.links),
            )
            .children(health),
    )
    .when(may, |row| {
        let focus = focus.clone();
        row.child(
            ui::form_button("repo-disconnect", "Disconnect", false)
                .flex_none()
                .on_click(move |_, window, cx| {
                    // The row first, so the action knows which repo.
                    focus.focus(window, cx);
                    window.dispatch_action(Box::new(DisconnectRepository), cx);
                }),
        )
    });
    div()
        .when(at > 0, |wrap| wrap.border_t_1().border_color(page.line))
        .child(row)
        .into_any_element()
}
