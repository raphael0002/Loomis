//! The Development part of a task: what GitHub links to it, with linking by hand (search, or a
//! pasted address), a new branch made with the person's own GitHub sign-in, and unlinking.
use std::collections::HashMap;

use client::GitHubPull;
use domain::{GitLinkId, GitPlace, IssueId, ProjectId, RepoId, branch_name, git_address};
use gpui_kit::{
    AnyElement, ClipboardItem, Div, ElementId, FocusHandle, FontWeight, Role, SharedString,
    Stateful, Window,
    component::{button::Button, tooltip::Tooltip},
    div,
    prelude::*,
    svg,
};
use protocol::{GitChecks, GitKind, GitState, IssueRow, Op};
use uuid::Uuid;

use super::{
    super::{
        Workspace,
        confirm::{self, Question},
        panel::Aim,
        picker::{Choice, Picker, Typed, Value},
        planning,
        sidebar::control,
    },
    Line, activity, kind_icon,
};
use crate::{
    icons::Icon,
    keys::hint,
    scale::px,
    shell, spots, theme,
    ui::{self, tokens},
};

const PASTE: &str = "Paste the GitHub address of a pull request, branch or commit.";

/// Something on GitHub that a task can be linked to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Found {
    repo: RepoId,
    kind: GitKind,
    /// The branch name, pull request number or commit hash.
    external: String,
    title: String,
    state: GitState,
}

impl Found {
    fn pull(repo: RepoId, pull: GitHubPull) -> Self {
        Self {
            repo,
            kind: GitKind::Pull,
            external: pull.number.to_string(),
            state: if pull.merged() {
                GitState::Merged
            } else if pull.closed() {
                GitState::Closed
            } else if pull.draft {
                GitState::Draft
            } else {
                GitState::Open
            },
            title: pull.title,
        }
    }

    const fn branch(repo: RepoId, name: String, title: String) -> Self {
        Self {
            repo,
            kind: GitKind::Branch,
            external: name,
            title,
            state: GitState::Open,
        }
    }

    /// "#48 Add login", "web-12-add-login" or "a1b2c3d".
    fn name(&self) -> String {
        match self.kind {
            GitKind::Pull if self.title.is_empty() => format!("#{}", self.external),
            GitKind::Pull => format!("#{} {}", self.external, self.title),
            GitKind::Branch => self.external.clone(),
            GitKind::Commit | GitKind::Unknown => self.external.chars().take(7).collect(),
        }
    }

    const fn detail(&self) -> &'static str {
        match (self.kind, self.state) {
            (GitKind::Pull, GitState::Merged) => "Merged",
            (GitKind::Pull, GitState::Closed) => "Closed",
            (GitKind::Pull, GitState::Draft) => "Draft",
            (GitKind::Pull, GitState::Open | GitState::Unknown) => "Open",
            _ => "Branch",
        }
    }
}

/// Names what a pasted address would link.
fn offer(text: &str) -> Option<String> {
    let (repo, place) = git_address(text)?;
    Some(match place {
        GitPlace::Pull(number) => format!("Link pull request #{number} of {repo}"),
        GitPlace::Branch(name) => format!("Link the branch {name} of {repo}"),
        GitPlace::Commit(id) => format!("Link commit {} of {repo}", &id[..7]),
    })
}

/// How the checks of a pull request went: the words, the mark and its colour.
pub(in crate::views) fn checks_look(
    checks: Option<GitChecks>,
    page: &tokens::PageColors,
) -> Option<(&'static str, Icon, gpui_kit::Rgba)> {
    match checks? {
        GitChecks::Passed => Some(("Checks passed", Icon::Check, page.ok_fg)),
        GitChecks::Failed => Some(("Checks failed", Icon::Close, page.bad_fg)),
        GitChecks::Running => Some(("Checks running", Icon::Clock, page.warn_fg)),
        GitChecks::Unknown => None,
    }
}

/// The pull requests of a task, as its card and its row in a list sum them up.
#[derive(Clone, Copy)]
pub(in crate::views) struct Pulls {
    count: usize,
    /// Where the one that changed last stands.
    state: GitState,
    /// The worst of the checks of those that are still open.
    checks: Option<GitChecks>,
}

impl Pulls {
    /// `None` when the task has none.
    pub(in crate::views) fn of(model: &client::Model, issue: IssueId) -> Option<Self> {
        let links = model.git_links(issue);
        let pulls = || links.iter().filter(|link| link.kind == GitKind::Pull);
        let open = || {
            let open = |state| matches!(state, GitState::Open | GitState::Draft);
            pulls().filter(move |link| open(link.state))
        };
        let state = pulls().next()?.state;
        let ranked = [GitChecks::Failed, GitChecks::Running, GitChecks::Passed];
        Some(Self {
            count: pulls().count(),
            state,
            checks: ranked
                .into_iter()
                .find(|checks| open().any(|link| link.checks == Some(*checks))),
        })
    }

    /// "Pull request open, checks failed", "2 pull requests, the latest merged".
    fn words(self) -> String {
        let state = match self.state {
            GitState::Merged => "merged",
            GitState::Closed => "closed",
            GitState::Draft => "draft",
            GitState::Open | GitState::Unknown => "open",
        };
        let mut words = match self.count {
            1 => format!("Pull request {state}"),
            count => format!("{count} pull requests, the latest {state}"),
        };
        match self.checks {
            Some(GitChecks::Failed) => words.push_str(", checks failed"),
            Some(GitChecks::Running) => words.push_str(", checks running"),
            Some(GitChecks::Passed) => words.push_str(", checks passed"),
            Some(GitChecks::Unknown) | None => {}
        }
        words
    }

    /// The small mark: the state by its colour, how many, and how the checks went.
    pub(in crate::views) fn mark(
        self,
        id: impl Into<ElementId>,
        page: &tokens::PageColors,
    ) -> Stateful<Div> {
        let ink = match self.state {
            GitState::Merged => page.info_fg,
            GitState::Closed => page.bad_fg,
            GitState::Draft => page.mu,
            GitState::Open | GitState::Unknown => page.ok_fg,
        };
        let words = SharedString::from(self.words());
        div()
            .id(id)
            .role(Role::Label)
            .aria_label(words.clone())
            .tooltip(move |window, cx| Tooltip::new(words.clone()).build(window, cx))
            .flex_none()
            .h(px(22.))
            .px(px(6.))
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(7.))
            .border_1()
            .border_color(page.b1)
            .text_size(px(11.5))
            .font_features(theme::tabular())
            .text_color(page.tx3)
            .child(ui::icon(Icon::PullRequest, 12., ink))
            .when(self.count > 1, |mark| mark.child(self.count.to_string()))
            .children(checks_look(self.checks, page).map(|(_, icon, ink)| ui::icon(icon, 11., ink)))
    }
}

impl Workspace {
    /// The branch name for a task, and the task's key.
    pub(super) fn branch_of(&self, issue: IssueId) -> Option<(String, String)> {
        let model = self.engine.model();
        let row = model.issue(issue)?;
        let key = &model.project(row.project)?.key;
        let name = branch_name(key, row.number, &row.title);
        Some((name, format!("{key}-{}", row.number)))
    }

    /// The connected repos of a task's project, by name.
    fn repos_of(&self, issue: IssueId) -> Vec<(RepoId, String)> {
        let model = self.engine.model();
        let Some(row) = model.issue(issue) else {
            return Vec::new();
        };
        let repos = model.repos(row.project).into_iter();
        repos
            .map(|repo| (repo.id, repo.full_name.clone()))
            .collect()
    }

    fn github_signed_in(&self) -> bool {
        (self.github_connect.as_ref()).is_some_and(super::Connect::signed_in)
    }

    /// Opens the picker that links a pull request, branch or commit to the task: what is on
    /// GitHub, once it is loaded, and at any time a pasted address.
    fn open_link_git(&mut self, issue: IssueId, window: &mut Window, cx: &mut Context<Self>) {
        let repos = self.repos_of(issue);
        let loading = self.github_signed_in();
        self.show_picker(Aim::LinkGit(issue), window, cx, |window, cx| {
            Picker::new("Link from GitHub", Vec::new(), None, window, cx).typed(Typed {
                offer: std::rc::Rc::new(offer),
                hint: if loading {
                    "Loading from GitHub…"
                } else {
                    PASTE
                },
            })
        });
        let Some(view) = self.picker.as_ref().map(|open| open.view.clone()) else {
            return;
        };
        let many = repos.len() > 1;
        let names: HashMap<RepoId, String> = repos.iter().cloned().collect();
        self.ask_github(
            |api, token| async move {
                let mut found = Vec::new();
                for (id, name) in repos {
                    let pulls = api.pulls(&token, &name).await?;
                    found.extend(pulls.into_iter().map(|pull| Found::pull(id, pull)));
                    let branches = api.branches(&token, &name).await?;
                    let branch = |name: String| Found::branch(id, name.clone(), name);
                    found.extend(branches.into_iter().map(branch));
                }
                Ok(found)
            },
            move |this, found, cx| {
                let shown = this.picker.as_ref().is_some_and(|open| open.view == view);
                let Some(connect) = this.github_connect.as_mut().filter(|_| shown) else {
                    return;
                };
                let (found, said) = match found {
                    Ok(found) => (found, None),
                    Err(said) => (Vec::new(), Some(said)),
                };
                let choices = (0..).zip(&found).map(|(at, one)| Choice {
                    label: match names.get(&one.repo).filter(|_| many) {
                        Some(repo) => format!("{} · {repo}", one.name()).into(),
                        None => one.name().into(),
                    },
                    value: Value::Git(at),
                    icon: None,
                    detail: Some(one.detail()),
                });
                let choices = choices.collect();
                connect.found = found;
                view.update(cx, |picker, cx| picker.fill(choices, PASTE, cx));
                if let Some(said) = said {
                    this.show_toast(said, cx);
                }
            },
            cx,
        );
    }

    /// Links what was picked from the list.
    pub(in crate::views) fn git_picked(
        &mut self,
        issue: IssueId,
        value: Value,
        cx: &mut Context<Self>,
    ) {
        let Value::Git(at) = value else {
            return;
        };
        let connect = self.github_connect.as_ref();
        if let Some(found) = connect.and_then(|connect| connect.found.get(usize::from(at))) {
            self.link_found(issue, &found.clone(), cx);
        }
    }

    /// Links what a pasted address is of, with its title when GitHub says it.
    pub(in crate::views) fn typed_git(
        &mut self,
        issue: IssueId,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let Some((name, place)) = git_address(text) else {
            return;
        };
        let repos = self.repos_of(issue).into_iter();
        let Some((repo, name)) = repos
            .into_iter()
            .find(|(_, connected)| connected.eq_ignore_ascii_case(name))
        else {
            let said = format!("{name} is not connected to this project. Connect it on GitHub.");
            return self.show_toast(said, cx);
        };
        let plain = |kind, external: &str| Found {
            repo,
            kind,
            external: external.to_owned(),
            title: String::new(),
            state: GitState::Open,
        };
        let found = match place {
            GitPlace::Branch(branch) => plain(GitKind::Branch, branch),
            GitPlace::Commit(id) => plain(GitKind::Commit, id),
            GitPlace::Pull(number) => plain(GitKind::Pull, number),
        };
        let number = found.external.parse().ok();
        let Some(number) = number.filter(|_| found.kind == GitKind::Pull) else {
            return self.link_found(issue, &found, cx);
        };
        if !self.github_signed_in() {
            return self.link_found(issue, &found, cx);
        }
        self.ask_github(
            move |api, token| async move { api.pull(&token, &name, number).await },
            move |this, pull, cx| {
                // Its number is enough: GitHub's next delivery brings the title.
                let found = pull.map_or(found, |pull| Found::pull(repo, pull));
                this.link_found(issue, &found, cx);
            },
            cx,
        );
    }

    fn link_found(&mut self, issue: IssueId, found: &Found, cx: &mut Context<Self>) {
        let place = (found.repo, found.kind, found.external.as_str());
        let op = (self.engine.model()).link_git(issue, place, &found.title, found.state);
        let Some(op) = op else {
            return self.show_toast(format!("{} is linked already.", found.name()), cx);
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("Linked {}.", found.name()), step, cx);
        }
    }

    /// Makes a branch for the task: in the project's repo, or the one that is picked of many.
    fn open_new_branch(&mut self, issue: IssueId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.github_signed_in() {
            self.open_github(window, cx);
            self.show_git_tab(activity::Tab::Settings, cx);
            return self.show_toast("Connect GitHub here first, then make the branch.", cx);
        }
        let mut repos = self.repos_of(issue);
        if repos.len() == 1 {
            let (repo, _) = repos.remove(0);
            return self.make_branch(issue, repo, cx);
        }
        let choices = repos.into_iter().map(|(id, name)| Choice {
            label: name.into(),
            value: Value::Repo(id),
            icon: None,
            detail: None,
        });
        let choices = choices.collect();
        self.show_picker(Aim::NewBranch(issue), window, cx, |window, cx| {
            Picker::new("Make the branch in", choices, None, window, cx)
        });
    }

    pub(in crate::views) fn make_branch(
        &mut self,
        issue: IssueId,
        repo: RepoId,
        cx: &mut Context<Self>,
    ) {
        let repos = self.repos_of(issue).into_iter();
        let Some((_, full)) = repos.into_iter().find(|(id, _)| *id == repo) else {
            return self.show_toast("Somebody disconnected that repository.", cx);
        };
        let Some((name, _)) = self.branch_of(issue) else {
            return;
        };
        self.show_toast(format!("Making {name}…"), cx);
        let (at, branch) = (full.clone(), name.clone());
        self.ask_github(
            move |api, token| async move { api.make_branch(&token, &at, &branch).await },
            move |this, made, cx| {
                let said = match made {
                    Ok(true) => format!("Made {name} in {full}. Its name is copied."),
                    Ok(false) => format!("{full} had {name} already. Its name is copied."),
                    Err(said) => return this.show_toast(said, cx),
                };
                cx.write_to_clipboard(ClipboardItem::new_string(name.clone()));
                let place = (repo, GitKind::Branch, name.as_str());
                let op = (this.engine.model()).link_git(issue, place, &name, GitState::Open);
                // None when GitHub's own delivery linked it first.
                if op.is_none_or(|op| this.mutate(op, cx)) {
                    this.show_toast(said, cx);
                }
            },
            cx,
        );
    }

    fn ask_unlink(id: GitLinkId, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: format!("Unlink “{title}”?"),
            text: "It stays on GitHub. Loomis does not link it to this task by itself again."
                .to_owned(),
            verb: "Unlink",
            icon: Icon::Github,
        };
        let said = format!("Unlinked {title}.");
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let op = Op::ArchiveGitLink { id, archived: true };
            if let Some(step) = this.edit(vec![op], cx) {
                this.show_undo(said, step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }
}

/// What the Development part shows.
pub(in crate::views) struct Development {
    issue: IssueId,
    /// "WEB-12", which a branch names to link itself.
    key: String,
    project: ProjectId,
    lines: Vec<Line>,
    /// Whether the project has a connected repo.
    connected: bool,
    /// Whether the person may connect one.
    may_connect: bool,
}

impl Development {
    pub(in crate::views) fn of(this: &Workspace, issue: &IssueRow) -> Self {
        let model = this.engine.model();
        Self {
            issue: issue.id,
            key: planning::issue_key(&model, issue),
            project: issue.project,
            lines: super::section(&model, issue),
            connected: !model.repos(issue.project).is_empty(),
            may_connect: this.may_connect(issue.project),
        }
    }

    pub(in crate::views) fn render(
        self,
        focus: &mut HashMap<Uuid, FocusHandle>,
        p: &theme::Palette,
        cx: &mut Context<Workspace>,
    ) -> AnyElement {
        let page = tokens::page(p.mode);
        let issue = self.issue;
        let empty = self.lines.is_empty();
        let cards: Vec<AnyElement> = (self.lines.into_iter())
            .map(|line| {
                let mut held = |id: Uuid| {
                    let handle = focus.entry(id);
                    let handle = handle.or_insert_with(|| cx.focus_handle().tab_stop(true));
                    handle.clone()
                };
                let id = line.id.as_uuid();
                // The same row's second button: a key of its own, made from the row's.
                let (card, unlink) = (held(id), held(Uuid::from_u128(!id.as_u128())));
                link_card(line, &card, &unlink, p, cx)
            })
            .collect();
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(page.tx)
                    .child("Development"),
            )
            .when(self.connected, |head| {
                head.child(
                    small("git-branch", "Make a branch", p).on_click(cx.listener(
                        move |this, event, window, cx| {
                            spots::click(event);
                            this.open_new_branch(issue, window, cx);
                        },
                    )),
                )
                .child(small("git-link", "Link", p).on_click(cx.listener(
                    move |this, event, window, cx| {
                        spots::click(event);
                        this.open_link_git(issue, window, cx);
                    },
                )))
            });
        let project = self.project;
        let connect = (!self.connected && self.may_connect).then(|| {
            small("git-connect", "Connect a repository", p).on_click(cx.listener(
                move |this, _, window, cx| {
                    if this.selected == Some(project) {
                        this.open_connect(window, cx);
                    }
                },
            ))
        });
        let said = if self.connected {
            let key = self.key;
            format!(
                "Nothing here yet. A branch or pull request with {key} in its name links itself."
            )
        } else {
            "Connect a GitHub repository to see the branches and pull requests of this task."
                .to_owned()
        };
        div()
            .id("git-links")
            .role(Role::List)
            .aria_label("Development")
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(head)
            .children(cards)
            .when(empty, |section| {
                section.child(
                    div()
                        .p(px(12.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.))
                        .border_1()
                        .border_dashed()
                        .border_color(page.b2)
                        .rounded(px(12.))
                        .text_size(px(13.))
                        .text_color(page.mu)
                        .child(div().flex_1().min_w(px(180.)).child(said))
                        .children(connect)
                        .child(
                            small("copy-branch", "Copy branch name", p)
                                .on_click(cx.listener(|this, _, _, cx| this.copy_branch(cx))),
                        ),
                )
            })
            .into_any_element()
    }
}

fn small(id: &'static str, label: &'static str, p: &theme::Palette) -> Button {
    let name = match id {
        "copy-branch" => hint("Copy branch name, Shift+B"),
        _ => label,
    };
    ui::sheet_button(id, name, false, p)
        .h(px(28.))
        .px(px(10.))
        .rounded(px(8.))
        .text_size(px(12.5))
        .child(spots::spot(None))
        .child(ui::words(label))
}

/// A mark and its words, in their colour.
fn checks_line((words, icon, ink): (&'static str, Icon, gpui_kit::Rgba)) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .text_color(ink)
        .child(ui::icon(icon, 12., ink))
        .child(words)
}

/// A link as the design's card: its icon on a green tile, title, state and checks, and Unlink.
fn link_card(
    line: Line,
    focus: &FocusHandle,
    unlink: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let (kind, icon) = kind_icon(line.kind);
    let (ground, ink) = if line.state == GitState::Closed {
        (page.seg, page.mu)
    } else {
        (page.ok_bg, page.ok_fg)
    };
    let checks = checks_look(line.checks, &page);
    let mut label = format!("{kind} {}, {}", line.title, line.meta);
    if let Some((words, ..)) = &checks {
        label = format!("{label}, {words}");
    }
    let (edge, lift) = (page.b4, ui::hovered(p));
    let (id, url, title) = (line.id, line.url, line.title.clone());
    let words = div()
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
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.))
                .text_color(page.mu)
                .child(line.meta)
                .children(checks.map(checks_line)),
        );
    let open = control(
        SharedString::from(format!("git-{id}")),
        Role::Link,
        label,
        focus,
        p,
    )
    .flex_1()
    .min_w_0()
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
            .bg(ground)
            .flex()
            .items_center()
            .justify_center()
            .child(svg().path(icon.path()).size(px(15.)).text_color(ink)),
    )
    .child(words)
    .child(ui::icon(Icon::Outward, 14., page.mu));
    let hov = page.hov;
    let away = control(
        SharedString::from(format!("git-unlink-{id}")),
        Role::Button,
        format!("Unlink {title}"),
        unlink,
        p,
    )
    .debug_selector(move || format!("git-unlink-{id}"))
    .flex_none()
    .size(px(28.))
    .rounded(px(8.))
    .flex()
    .items_center()
    .justify_center()
    .hover(move |button| button.bg(hov))
    .on_click(cx.listener(move |_, _, window, cx| Workspace::ask_unlink(id, &title, window, cx)))
    .child(ui::icon(Icon::Close, 10., page.mu));
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .child(open)
        .child(away)
        .into_any_element()
}
