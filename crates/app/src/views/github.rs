//! GitHub (Ctrl+Shift+G) for the open project: the repos it is connected to, with N to connect
//! one (its webhook setup goes to the clipboard) and Shift+Delete to disconnect. The issue panel
//! lists the branches, pull requests and commits that name the issue; Shift+B copies a branch
//! name for it. GitHub does the linking: this file only shows it.
mod activity;
mod connect;

pub(in crate::views) use connect::Connect;

use std::collections::HashMap;

use crate::scale::px;
use domain::{Action, GitLinkId, ProjectId, RepoId, Target, branch_name, can, repo_name};
use gpui_kit::{
    AnyElement, ClipboardItem, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, Window,
    assets::IconName, div, prelude::*, svg,
};
use protocol::{GitKind, GitState, IssueRow, Op, Secret};
use uuid::Uuid;

use super::{
    ConnectRepository, CopyBranch, DisconnectRepository, OpenGithub, Workspace,
    panel::Aim,
    picker::{Picker, Typed},
    sidebar::control,
};
use crate::{icons::Icon, motion, shell, theme, ui, ui::tokens};

pub(super) struct Screen {
    /// The screen itself, focused while it has no rows, so its keys still work.
    focus: FocusHandle,
    rows: HashMap<RepoId, FocusHandle>,
    /// Which activity shows: pull requests, commits or branches, and their tabs.
    tab: activity::Tab,
    tabs: [FocusHandle; 3],
    links: HashMap<GitLinkId, FocusHandle>,
    /// Connect repository in the header.
    connect: FocusHandle,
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
            return self.show_toast("Create a project first: press Ctrl+Shift+N.", cx);
        }
        self.close_people(window, cx);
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
        if self.github.is_none() {
            self.close_picker(window, cx);
            self.github = Some(Screen {
                focus: cx.focus_handle(),
                rows: HashMap::new(),
                tab: activity::Tab::default(),
                tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                links: HashMap::new(),
                connect: cx.focus_handle().tab_stop(true),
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

    /// Whether this user may connect and disconnect `project`'s repos: its managers.
    fn may_connect(&self, project: ProjectId) -> bool {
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

    /// J/K and the arrows between repos.
    pub(super) fn step_repo(&mut self, rows: isize, window: &mut Window, cx: &mut Context<Self>) {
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
        let op = Op::ArchiveRepo { id, archived: true };
        if let Some(step) = self.edit(vec![op], cx) {
            let signed_in = self
                .github_connect
                .as_ref()
                .is_some_and(connect::Connect::signed_in);
            let text = if signed_in {
                format!("Disconnected {name}. Loomis is switching off its webhook on GitHub.")
            } else {
                format!("Disconnected {name}. Delete its webhook on GitHub too.")
            };
            self.show_undo(text, step, cx);
        }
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
    closed: bool,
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
                closed: link.state == GitState::Closed,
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
                        ui::sheet_button("copy-branch", "Copy branch name, Shift+B", false, p)
                            .h(px(30.))
                            .px(px(10.))
                            .rounded(px(8.))
                            .text_size(px(12.5))
                            .child("Copy branch name")
                            .on_click(cx.listener(|this, _, _, cx| this.copy_branch(cx))),
                    ),
            )
        })
        .into_any_element()
}

/// A link as the design's card: its icon on a green tile, title and state, and an arrow out.
fn link_card(line: Line, focus: &FocusHandle, p: &theme::Palette) -> AnyElement {
    let page = tokens::page(p.mode);
    let (kind, icon) = kind_icon(line.kind);
    let (tile, ink) = if line.closed {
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
}

/// The GitHub screen in place of the issues, when open (`GitHub.dc.html:45-105`).
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.github.as_ref()?;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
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
                }
            })
            .collect();
        (key, name, repos)
    };
    let workspace = this.title.clone();
    let activity = activity::render(this, project, &p, cx)?;
    let account = connect::render(this, cx);
    let screen = this.github.as_mut()?;
    screen
        .rows
        .retain(|id, _| repos.iter().any(|repo| repo.id == *id));
    // One Tab stop for the list: the focused repo, else the first; J and K move inside it.
    let roving = screen
        .rows
        .iter()
        .find(|(_, focus)| focus.is_focused(window))
        .map(|(id, _)| *id)
        .or_else(|| repos.first().map(|repo| repo.id));
    let screen_focus = screen.focus.clone();
    let connect_focus = screen.connect.clone();
    let count = repos.len();
    let rows: Vec<AnyElement> = repos
        .into_iter()
        .map(|repo| {
            let focus = screen
                .rows
                .entry(repo.id)
                .or_insert_with(|| cx.focus_handle())
                .clone()
                .tab_stop(roving == Some(repo.id));
            repo_row(repo, &focus, may, &p)
        })
        .collect();
    let head = Head {
        crumbs: [workspace, name.into()],
        repos: count,
        may,
        connect: &connect_focus,
    };
    Some(
        div()
            .id("github")
            .key_context("Github")
            .track_focus(&screen_focus)
            .role(Role::Region)
            .aria_label("GitHub")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .bg(page.bg)
            .child(
                div()
                    .pt(px(22.))
                    .px(px(28.))
                    .pb(px(32.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .child(header(&head, &p))
                    .child(motion::rise_in("git-summary-in", activity.summary, 0))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(16.))
                            .child(div().flex_1().min_w_0().child(activity.body))
                            .child(aside(&key, rows, may, &page)),
                    )
                    .children(
                        account
                            .map(|account| aside_card("github-account-card", &page).child(account)),
                    ),
            )
            .into_any_element(),
    )
}

/// What the header shows.
struct Head<'a> {
    crumbs: [SharedString; 2],
    repos: usize,
    may: bool,
    connect: &'a FocusHandle,
}

/// Workspace › project › GitHub, the title with Connected and the repo count, and Connect
/// repository for those who may (`GitHub.dc.html:46-53`).
fn header(head: &Head<'_>, p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    let repos = match head.repos {
        1 => "1 repository".to_owned(),
        n => format!("{n} repositories"),
    };
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap_x(px(16.))
        .gap_y(px(12.))
        .child(
            div()
                .flex_1()
                .min_w(px(260.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(ui::breadcrumb(
                    "github-crumbs",
                    head.crumbs.clone(),
                    "GitHub",
                    &page,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .id("github-title")
                                .role(Role::Heading)
                                .aria_label("GitHub")
                                .text_size(px(24.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(page.tx)
                                .child("GitHub"),
                        )
                        .when(head.repos > 0, |row| {
                            row.child(
                                div()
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
                                    .child(div().size(px(6.)).rounded_full().bg(tokens::SYNC_OK))
                                    .child("Connected"),
                            )
                        })
                        .child(div().text_size(px(13.)).text_color(page.mu).child(repos)),
                ),
        )
        .when(head.may, |row| {
            row.child(
                ui::primary("repo-connect", "Connect repository", head.connect, p)
                    .tooltip("Connect repository, N")
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(ConnectRepository), cx);
                    })
                    .child(ui::icon(Icon::Plus, 15., page.onpri))
                    .child("Connect repository"),
            )
        })
}

/// An aside card: `border 1px b1, radius 14, card, padding 16` (`GitHub.dc.html:96`).
fn aside_card(id: &'static str, page: &tokens::PageColors) -> Stateful<Div> {
    div()
        .id(id)
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .p(px(16.))
        .flex()
        .flex_col()
}

fn card_title(text: &'static str, page: &tokens::PageColors) -> Div {
    div()
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .child(text)
}

/// The rules GitHub links follow (`GitHub.dc.html:96-99`), as text: they are fixed for every
/// project.
fn automations(key: &str, page: &tokens::PageColors) -> Stateful<Div> {
    let rules = [
        (
            "Start on a new branch",
            format!("A branch that names {key}-12 moves it to In progress"),
        ),
        (
            "Move to In review",
            "When a pull request opens, its task moves to In review".to_owned(),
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
    ];
    aside_card("github-help", page)
        .role(Role::Group)
        .aria_label("Automations")
        .gap(px(4.))
        .child(card_title("Automations", page).mb(px(8.)))
        .children(rules.into_iter().map(|(name, text)| {
            div()
                .py(px(8.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(page.tx)
                        .child(name),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(17.4))
                        .text_color(page.mu)
                        .child(text),
                )
        }))
}

fn repo_list(rows: Vec<AnyElement>, may: bool, page: &tokens::PageColors) -> Stateful<Div> {
    let empty = rows.is_empty();
    let count = rows.len();
    aside_card("repos-card", page)
        .gap(px(10.))
        .child(card_title("Repositories", page).mb(px(4.)))
        .child(
            div()
                .id("repos")
                .role(Role::List)
                .aria_label(format!("Repos, {count}"))
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(rows)
                .when(empty, |list| {
                    let text = if may {
                        "No repo connected yet. Connect one and Loomis copies its webhook setup for you."
                    } else {
                        "No repo connected. Project leads and admins connect repos."
                    };
                    list.child(
                        div()
                            .id("repos-empty")
                            .role(Role::Label)
                            .aria_label(text)
                            .text_size(px(12.5))
                            .text_color(page.mu)
                            .child(text),
                    )
                }),
        )
}

/// One connected repo: a book tile, its name and how many links it holds, and Disconnect for
/// those who may (`GitHub.dc.html:102`).
fn repo_row(repo: Repo, focus: &FocusHandle, may: bool, p: &theme::Palette) -> AnyElement {
    let page = tokens::page(p.mode);
    let label = format!("{}, {}", repo.name, repo.links);
    control(
        SharedString::from(format!("repo-{}", repo.id)),
        Role::ListItem,
        label,
        focus,
        p,
    )
    .flex()
    .items_center()
    .gap(px(10.))
    .rounded(px(8.))
    .child(
        div()
            .size(px(28.))
            .flex_none()
            .rounded(px(8.))
            .bg(page.seg)
            .flex()
            .items_center()
            .justify_center()
            .child(ui::icon(Icon::Repo, 14., page.tx2)),
    )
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
                    .font_family(theme::MONO)
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(page.tx)
                    .child(repo.name),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(page.mu)
                    .child(repo.links),
            ),
    )
    .when(may, |row| {
        let focus = focus.clone();
        row.child(
            ui::form_button("repo-disconnect", "Disconnect", false).on_click(
                move |_, window, cx| {
                    // The row first, so the action knows which repo.
                    focus.focus(window, cx);
                    window.dispatch_action(Box::new(DisconnectRepository), cx);
                },
            ),
        )
    })
    .into_any_element()
}

/// The 300 px column beside the activity: the linking rules over the repos
/// (`GitHub.dc.html:95-104`).
fn aside(key: &str, rows: Vec<AnyElement>, may: bool, page: &tokens::PageColors) -> Div {
    div()
        .w(px(300.))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(motion::rise_in("git-rules-in", automations(key, page), 60))
        .child(motion::rise_in(
            "git-repos-in",
            repo_list(rows, may, page),
            100,
        ))
}
