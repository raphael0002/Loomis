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
    AnyElement, ClipboardItem, FocusHandle, FontWeight, Role, SharedString, Window,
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
use crate::{shell, theme, ui};
use gpui_kit::component::button::ButtonVariants as _;

pub(super) struct Screen {
    /// The screen itself, focused while it has no rows, so its keys still work.
    focus: FocusHandle,
    rows: HashMap<RepoId, FocusHandle>,
    /// Which activity shows: pull requests, commits or branches, and their tabs.
    tab: activity::Tab,
    tabs: [FocusHandle; 3],
    links: HashMap<GitLinkId, FocusHandle>,
}

/// The webhook events Loomis reads, as GitHub's form names them.
const EVENTS: &str = "Branch or tag creation, Branch or tag deletion, Pull requests, Pushes";

pub(super) fn actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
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
        format!(
            "Webhook for {name}: on GitHub open the repo's Settings, then Webhooks, then Add \
             webhook.\nPayload URL: {url}\nContent type: application/json\nSecret: {secret}\n\
             Events: {EVENTS}\n"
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
    ) -> Option<(u64, Setup)> {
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
        self.edit(vec![op], cx).map(|step| (step, setup))
    }

    /// Connects the typed repo and puts its webhook setup on the clipboard, with Undo.
    pub(super) fn typed_repo(&mut self, project: ProjectId, text: &str, cx: &mut Context<Self>) {
        let Some(name) = repo_name(text).map(str::to_owned) else {
            return self.show_toast(
                "That is not a repo. Type it as owner/name, such as acme/website.",
                cx,
            );
        };
        if let Some((step, setup)) = self.connect_named(project, &name, cx) {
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
            self.show_undo(
                format!("Disconnected {name}. Delete its webhook on GitHub too."),
                step,
                cx,
            );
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

/// One thing GitHub links to an issue, as the panel lists it.
pub(super) struct Line {
    id: GitLinkId,
    kind: GitKind,
    title: String,
    /// "#7, merged", "deleted", "a1b2c3d".
    detail: String,
    url: String,
    state: GitState,
}

/// The issue's GitHub links; `None` when the project has no repo and nothing links here.
pub(super) fn section(model: &client::Model, issue: &IssueRow) -> Option<Vec<Line>> {
    let links = model.git_links(issue.id);
    if links.is_empty() && model.repos(issue.project).is_empty() {
        return None;
    }
    Some(
        links
            .into_iter()
            .map(|link| {
                let state = match (link.kind, link.state) {
                    (_, GitState::Merged) => "merged",
                    (GitKind::Branch, GitState::Closed) => "deleted",
                    (_, GitState::Closed) => "closed",
                    (_, GitState::Draft) => "draft",
                    (GitKind::Commit, _) => "",
                    (_, GitState::Open | GitState::Unknown) => "open",
                };
                let detail = match link.kind {
                    GitKind::Pull => format!("#{}, {state}", link.external),
                    GitKind::Commit | GitKind::Unknown => link.external.chars().take(7).collect(),
                    GitKind::Branch => state.to_owned(),
                };
                Line {
                    id: link.id,
                    kind: link.kind,
                    title: link.title.clone(),
                    detail,
                    url: link.url.clone(),
                    state: link.state,
                }
            })
            .collect(),
    )
}

fn kind_name(kind: GitKind) -> (&'static str, IconName) {
    match kind {
        GitKind::Pull => ("Pull request", IconName::GitPullRequest),
        GitKind::Branch => ("Branch", IconName::GitBranch),
        GitKind::Commit | GitKind::Unknown => ("Commit", IconName::GitCommitHorizontal),
    }
}

/// The issue's links, each a link that opens it on GitHub; `focus` keeps their Tab stops.
pub(super) fn render_section(
    lines: Vec<Line>,
    focus: &mut HashMap<Uuid, FocusHandle>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let empty = lines.is_empty();
    let rows: Vec<AnyElement> = lines
        .into_iter()
        .map(|line| {
            let handle = focus
                .entry(line.id.as_uuid())
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            let (kind, icon) = kind_name(line.kind);
            let label = format!("{kind} {}, {}", line.title, line.detail);
            let tint = match line.state {
                GitState::Merged => p.accent_text,
                GitState::Open | GitState::Draft | GitState::Unknown => p.text,
                GitState::Closed => p.text_faint,
            };
            let url = line.url;
            control(
                SharedString::from(format!("git-{}", line.id)),
                Role::Link,
                label,
                &handle,
                p,
            )
            .h(px(28.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .on_click(move |_, _, cx| {
                if shell::browsable(&url) {
                    cx.open_url(&url);
                }
            })
            .child(svg().path(icon.path()).size(px(14.)).text_color(tint))
            .child(div().flex_1().truncate().child(line.title))
            .child(div().text_color(p.text_muted).child(line.detail))
            .into_any_element()
        })
        .collect();
    let hint = if empty {
        "Name the issue's key in a branch, pull request or commit to link it here. Shift+B copies \
         a branch name."
    } else {
        "Shift+B copies a branch name."
    };
    div()
        .id("git-links")
        .role(Role::List)
        .aria_label("GitHub")
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_color(p.text_muted).child("GitHub"))
        .children(rows)
        .child(
            div()
                .text_color(p.text_faint)
                .text_size(px(12.))
                .child(hint),
        )
        .into_any_element()
}

/// One connected repo as the screen lists it.
struct Repo {
    id: RepoId,
    name: String,
    /// "3 links".
    links: String,
}

/// The GitHub screen in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.github.as_ref()?;
    let p = theme::palette(cx);
    let project = this.selected?;
    let may = this.may_connect(project);
    let (key, repos) = {
        let model = this.engine.model();
        let key = model.project(project)?.key.clone();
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
        (key, repos)
    };
    let activity = activity::render(this, project, &p, cx);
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
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .rounded(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .overflow_y_scroll()
            .child(header(&key, may, &p))
            .children(activity)
            .children(account)
            .child(section_title("Connected to this project"))
            .child(repo_list(rows, may, &p))
            .child(how_it_works(&key, &p))
            .into_any_element(),
    )
}

fn section_title(text: &'static str) -> impl IntoElement {
    div().pt_2().font_weight(FontWeight::MEDIUM).child(text)
}

fn header(key: &str, may: bool, p: &theme::Palette) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .id("github-title")
                .role(Role::Heading)
                .aria_label("GitHub")
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("GitHub"),
        )
        .child(div().text_color(p.text_muted).child(key.to_owned()))
        .child(div().flex_1())
        .when(may, |row| {
            row.child(
                ui::Button::new("repo-connect")
                    .debug_selector(|| "repo-connect".to_owned())
                    .label("Connect repository")
                    .primary()
                    .tooltip("Connect repository, N")
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(ConnectRepository), cx);
                    }),
            )
        })
}

fn repo_list(rows: Vec<AnyElement>, may: bool, p: &theme::Palette) -> impl IntoElement {
    let empty = rows.is_empty();
    div()
        .id("repos")
        .role(Role::List)
        .aria_label(format!("Repos, {}", rows.len()))
        .flex()
        .flex_col()
        .gap_0p5()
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
                    .px_2()
                    .text_color(p.text_muted)
                    .child(text),
            )
        })
}

fn how_it_works(key: &str, p: &theme::Palette) -> impl IntoElement {
    let text = format!(
        "Name an issue such as {key}-12 in a branch, pull request or commit and it links to the \
         issue. A new branch moves the issue to In progress, an open pull request to In review, \
         and a merge into the default branch that says \"fixes {key}-12\" to Done. A pull \
         request closed unmerged puts the issue back."
    );
    div()
        .id("github-help")
        .role(Role::Label)
        .aria_label(text.clone())
        .text_color(p.text_muted)
        .text_size(px(13.))
        .child(text)
}

/// One connected repo: its name, how many links it holds, and Disconnect for those who may.
fn repo_row(repo: Repo, focus: &FocusHandle, may: bool, p: &theme::Palette) -> AnyElement {
    let label = format!("{}, {}", repo.name, repo.links);
    control(
        SharedString::from(format!("repo-{}", repo.id)),
        Role::ListItem,
        label,
        focus,
        p,
    )
    .h(px(32.))
    .px_2()
    .flex()
    .items_center()
    .gap_2()
    .child(
        svg()
            .path(IconName::GitBranch.path())
            .size(px(14.))
            .text_color(p.text_muted),
    )
    .child(div().flex_1().truncate().child(repo.name))
    .child(div().text_color(p.text_muted).child(repo.links))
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
