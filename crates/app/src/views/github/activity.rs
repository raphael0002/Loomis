//! The GitHub page's activity (`GitHub.dc.html:54-92`): every pull request, commit and branch
//! that names one of the project's issues, counted in the summary and listed by tab. Open takes
//! a pull request or commit to GitHub; its issue key opens the issue.
use crate::components::segmented::{self, Size};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::scale::px;
use domain::{Day, GitLinkId, IssueId, ProjectId};
use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, Rgba, Role, SharedString, Stateful, div, prelude::*,
};
use protocol::{GitKind, GitState};

use super::super::{
    Workspace,
    planning::{date_text, today},
};
use crate::{
    icons::Icon,
    motion, shell, theme,
    ui::{self, tokens},
};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::views) enum Tab {
    #[default]
    Pulls,
    Commits,
    Branches,
}

impl Tab {
    const ALL: [Self; 3] = [Self::Pulls, Self::Commits, Self::Branches];

    fn kind(self) -> GitKind {
        match self {
            Self::Pulls => GitKind::Pull,
            Self::Commits => GitKind::Commit,
            Self::Branches => GitKind::Branch,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Pulls => "pulls",
            Self::Commits => "commits",
            Self::Branches => "branches",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Pulls => "Pull requests",
            Self::Commits => "Commits",
            Self::Branches => "Branches",
        }
    }
}

/// One link as a row shows it.
struct Line {
    id: GitLinkId,
    kind: GitKind,
    title: String,
    /// "#7", "a1b2c3d", or nothing for a branch.
    detail: String,
    state: GitState,
    url: String,
    issue: IssueId,
    issue_key: String,
    updated_ms: i64,
}

impl Line {
    /// "Fix the login form, #7, open, WEB-1": title, number, state and issue.
    fn label(&self) -> String {
        let mut label = self.title.clone();
        for part in [
            self.detail.as_str(),
            state_word(self.kind, self.state).unwrap_or_default(),
            self.issue_key.as_str(),
        ] {
            if !part.is_empty() {
                label.push_str(", ");
                label.push_str(part);
            }
        }
        label
    }
}

/// The state as a word, or `None` for a commit, which has none.
fn state_word(kind: GitKind, state: GitState) -> Option<&'static str> {
    match (kind, state) {
        (GitKind::Commit | GitKind::Unknown, _) => None,
        (_, GitState::Merged) => Some("merged"),
        (GitKind::Branch, GitState::Closed) => Some("deleted"),
        (_, GitState::Closed) => Some("closed"),
        (_, GitState::Draft) => Some("draft"),
        (_, GitState::Open | GitState::Unknown) => Some("open"),
    }
}

/// A pull request's state in the design's pill colours (`GitHub.dc.html:123`): draft on `seg`,
/// open as information, merged as done, closed as bad.
fn state_look(state: GitState, page: &tokens::PageColors) -> (&'static str, Rgba, Rgba) {
    match state {
        GitState::Draft => ("Draft", page.seg, page.tx2),
        GitState::Merged => ("Merged", page.ok_bg, page.ok_fg),
        GitState::Closed => ("Closed", page.bad_bg, page.bad_fg),
        GitState::Open | GitState::Unknown => ("Open", page.info_bg, page.info_fg),
    }
}

/// "just now", "5m ago", "3h ago", "2d ago", else the date.
fn ago(ms: i64, now_ms: i64) -> String {
    let minutes = (now_ms - ms).max(0) / 60_000;
    match minutes {
        0 => "just now".to_owned(),
        1..60 => format!("{minutes}m ago"),
        60..1440 => format!("{}h ago", minutes / 60),
        1440..10_080 => format!("{}d ago", minutes / 1440),
        _ => date_text(Day::from_ms(ms), today()),
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

fn lines(this: &Workspace, project: ProjectId) -> Vec<Line> {
    let model = this.engine.model();
    let key = model
        .project(project)
        .map_or_else(String::new, |row| row.key.clone());
    model
        .git_activity(project)
        .into_iter()
        .map(|link| Line {
            id: link.id,
            kind: link.kind,
            title: link.title.clone(),
            detail: match link.kind {
                GitKind::Pull => format!("#{}", link.external),
                GitKind::Commit | GitKind::Unknown => link.external.chars().take(7).collect(),
                GitKind::Branch => String::new(),
            },
            state: link.state,
            url: link.url.clone(),
            issue: link.issue,
            issue_key: model
                .issue(link.issue)
                .map_or_else(String::new, |issue| format!("{key}-{}", issue.number)),
            updated_ms: link.updated_ms,
        })
        .collect()
}

/// The summary strip, and the tabs over the chosen tab's list.
pub(in crate::views) struct Activity {
    pub(in crate::views) summary: Stateful<Div>,
    pub(in crate::views) body: Div,
}

pub(in crate::views) fn render(
    this: &mut Workspace,
    project: ProjectId,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<Activity> {
    let all = lines(this, project);
    let screen = this.github.as_mut()?;
    let tab = screen.tab;
    let count = |kind: GitKind| all.iter().filter(|line| line.kind == kind).count();
    let summary = summary(&all, p);
    let counts = [
        count(GitKind::Pull),
        count(GitKind::Commit),
        count(GitKind::Branch),
    ];
    let mut shown: Vec<Line> = all
        .into_iter()
        .filter(|line| line.kind == tab.kind())
        .collect();
    // Open work first, then merged, then closed; newest first inside each.
    shown.sort_by_key(|line| {
        let rank = match line.state {
            GitState::Open | GitState::Draft | GitState::Unknown => 0,
            GitState::Merged => 1,
            GitState::Closed => 2,
        };
        (rank, std::cmp::Reverse(line.updated_ms))
    });
    let tabs = tab_bar(tab, counts, screen.tabs.clone(), p, cx);
    screen
        .links
        .retain(|id, _| shown.iter().any(|line| line.id == *id));
    let now = now_ms();
    let list = if tab == Tab::Branches {
        branch_table(shown, now, p, cx)
    } else {
        let empty = shown.is_empty();
        let rows: Vec<AnyElement> = shown
            .into_iter()
            .enumerate()
            .map(|(at, line)| {
                let focus = screen
                    .links
                    .entry(line.id)
                    .or_insert_with(|| cx.focus_handle().tab_stop(true))
                    .clone();
                line_row(at, line, now, &focus, p, cx)
            })
            .collect();
        list_card(tab, rows, empty, p)
    };
    Some(Activity {
        summary,
        body: div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(tabs)
            .child(motion::rise_in("git-list-in", list, 0)),
    })
}

/// `border: 1px solid b1; border-radius: 14px; background: card`, clipped.
fn card(id: &'static str, page: &tokens::PageColors) -> Stateful<Div> {
    div()
        .id(id)
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .overflow_hidden()
}

/// Open and merged pull requests, commits and open branches (`GitHub.dc.html:54-56`).
fn summary(all: &[Line], p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let pulls_in = |state: GitState| {
        all.iter()
            .filter(|line| line.kind == GitKind::Pull && line.state == state)
            .count()
    };
    let commits = all
        .iter()
        .filter(|line| line.kind == GitKind::Commit)
        .count();
    let open_branches = all
        .iter()
        .filter(|line| line.kind == GitKind::Branch && line.state != GitState::Closed)
        .count();
    let drafts = pulls_in(GitState::Draft);
    let open = pulls_in(GitState::Open) + drafts;
    div()
        .id("git-summary")
        .role(Role::Group)
        .aria_label("Summary")
        .flex()
        .flex_wrap()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .child(ui::total(
            "Open pull requests",
            open.to_string(),
            format!("{drafts} draft"),
            page.tx,
            false,
            p,
        ))
        .child(ui::total(
            "Merged pull requests",
            pulls_in(GitState::Merged).to_string(),
            "Since the repo was connected".to_owned(),
            page.tx,
            false,
            p,
        ))
        .child(ui::total(
            "Linked commits",
            commits.to_string(),
            "Since the repo was connected".to_owned(),
            page.tx,
            false,
            p,
        ))
        .child(ui::total(
            "Open branches",
            open_branches.to_string(),
            "Naming a task".to_owned(),
            page.tx,
            true,
            p,
        ))
}

/// Pull requests, Commits and Branches as segments, each with its count.
fn tab_bar(
    tab: Tab,
    counts: [usize; 3],
    focus: [FocusHandle; 3],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let tabs: Vec<AnyElement> = Tab::ALL
        .into_iter()
        .zip(focus)
        .zip(counts)
        .map(|((each, focus), n)| {
            segmented::tab(
                SharedString::from(format!("git-tab-{}", each.key())),
                format!("{}, {n}", each.name()),
                each == tab,
                &focus,
                Size::Large,
                p.mode,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(screen) = &mut this.github {
                    screen.tab = each;
                }
                cx.notify();
            }))
            .child(each.name())
            .child(
                div()
                    .font_family(theme::MONO)
                    .font_features(theme::tabular())
                    .text_size(px(11.))
                    .opacity(0.7)
                    .child(n.to_string()),
            )
            .into_any_element()
        })
        .collect();
    div()
        .flex()
        .child(segmented::track("git-tabs", "GitHub view", Size::Large, p.mode).children(tabs))
}

/// The issue a link names, in the accent, opening it (`GitHub.dc.html:71`).
fn issue_key(
    at: usize,
    key: String,
    issue: IssueId,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let selector = format!("git-issue-{at}");
    div()
        .id(SharedString::from(format!("git-issue-chip-{at}")))
        .debug_selector(move || selector.clone())
        .role(Role::Link)
        .aria_label(SharedString::from(format!("Open {key}")))
        .flex_none()
        .font_family(theme::MONO)
        .text_size(px(12.))
        .text_color(page.acc_tx)
        .cursor_pointer()
        .hover(Styled::underline)
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.open_panel(issue, window, cx);
        }))
        .child(key)
}

/// A list of pull requests or commits, or what is missing.
fn list_card(tab: Tab, rows: Vec<AnyElement>, empty: bool, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    card("git-activity", &page)
        .role(Role::List)
        .aria_label(tab.name())
        .children(rows)
        .when(empty, |list| list.child(empty_note(tab, &page)))
}

fn empty_note(tab: Tab, page: &tokens::PageColors) -> Stateful<Div> {
    let text = match tab {
        Tab::Pulls => "No pull request names an issue yet.",
        Tab::Commits => "No commit names an issue yet.",
        Tab::Branches => "No branch names an issue yet.",
    };
    div()
        .id("git-empty")
        .role(Role::Label)
        .aria_label(text)
        .px(px(16.))
        .py(px(14.))
        .text_size(px(13.))
        .text_color(page.mu)
        .child(text)
}

/// One pull request or commit: its tile, title and number, issue and age, state, and Open
/// (`GitHub.dc.html:66-77`).
fn line_row(
    at: usize,
    line: Line,
    now: i64,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let pull = line.kind == GitKind::Pull;
    let (icon, (_, fill, ink)) = if pull {
        (Icon::PullOpen, state_look(line.state, &page))
    } else {
        (Icon::Commit, ("", page.seg, page.tx2))
    };
    let label = line.label();
    let text = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child(line.title),
                )
                .when(!line.detail.is_empty(), |row| {
                    row.child(
                        div()
                            .flex_none()
                            .font_family(theme::MONO)
                            .text_size(px(12.))
                            .text_color(page.mu)
                            .child(line.detail),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(12.))
                .gap_y(px(6.))
                .text_size(px(12.))
                .text_color(page.mu)
                .when(!line.issue_key.is_empty(), |row| {
                    row.child(issue_key(at, line.issue_key, line.issue, p, cx))
                })
                .child(ago(line.updated_ms, now)),
        );
    let url = line.url;
    let row_selector = format!("git-row-{at}");
    let open = ui::outlined("git-open", "Open on GitHub", focus, p)
        .debug_selector(move || row_selector.clone())
        .h(px(32.))
        .px(px(12.))
        .text_size(px(12.5))
        .label("Open")
        .on_click(move |_, _, cx| {
            if shell::browsable(&url) {
                cx.open_url(&url);
            }
        });
    div()
        .id(SharedString::from(format!("git-line-{}", line.id)))
        .role(Role::ListItem)
        .aria_label(SharedString::from(label))
        .flex()
        .items_center()
        .gap(px(14.))
        .px(px(16.))
        .py(px(14.))
        .when(at > 0, |row| row.border_t_1().border_color(page.b1))
        .hover(move |row| row.bg(page.row_hov_card))
        .child(
            div()
                .size(px(30.))
                .flex_none()
                .rounded(px(9.))
                .bg(fill)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(icon, 15., ink)),
        )
        .child(text)
        .when(pull, |row| row.child(state_pill(line.state, &page)))
        .child(open)
        .into_any_element()
}

/// A pull request's state, right-aligned in a 132 px column (`GitHub.dc.html:74`).
fn state_pill(state: GitState, page: &tokens::PageColors) -> Div {
    let (word, fill, ink) = state_look(state, page);
    div().w(px(132.)).flex_none().flex().justify_end().child(
        div()
            .h(px(24.))
            .px(px(9.))
            .rounded_full()
            .bg(fill)
            .flex()
            .items_center()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink)
            .child(word),
    )
}

/// Branch, Task and Updated columns (`GitHub.dc.html:81-86`).
const TASK: f32 = 110.;
const UPDATED: f32 = 120.;

/// The branches as a table: name, the issue it names, and when it last changed.
fn branch_table(
    shown: Vec<Line>,
    now: i64,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let empty = shown.is_empty();
    let head = div()
        .h(px(40.))
        .flex()
        .items_center()
        .bg(page.thead)
        .border_b_1()
        .border_color(page.b1)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.mu)
        .child(div().flex_1().px(px(16.)).child("Branch"))
        .child(div().w(px(TASK)).flex_none().child("Task"))
        .child(
            div()
                .w(px(UPDATED))
                .flex_none()
                .pr(px(16.))
                .child("Updated"),
        );
    let rows: Vec<Stateful<Div>> = shown
        .into_iter()
        .enumerate()
        .map(|(at, line)| {
            let deleted = line.state == GitState::Closed;
            let label = if deleted {
                format!("{}, deleted, {}", line.title, line.issue_key)
            } else {
                format!("{}, {}", line.title, line.issue_key)
            };
            div()
                .id(SharedString::from(format!("git-line-{}", line.id)))
                .role(Role::ListItem)
                .aria_label(SharedString::from(label))
                .h(px(46.))
                .flex()
                .items_center()
                .border_b_1()
                .border_color(page.b1)
                .hover(move |row| row.bg(page.row_hov_card))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px(px(16.))
                        .truncate()
                        .font_family(theme::MONO)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if deleted { page.tx3 } else { page.tx })
                        .when(deleted, Styled::line_through)
                        .child(line.title),
                )
                .child(
                    div()
                        .w(px(TASK))
                        .flex_none()
                        .flex()
                        .when(!line.issue_key.is_empty(), |cell| {
                            cell.child(issue_key(at, line.issue_key, line.issue, p, cx))
                        }),
                )
                .child(
                    div()
                        .w(px(UPDATED))
                        .flex_none()
                        .pr(px(16.))
                        .text_size(px(13.))
                        .text_color(page.mu)
                        .child(ago(line.updated_ms, now)),
                )
        })
        .collect();
    card("git-activity", &page).child(head).child(
        div()
            .id("git-branches")
            .role(Role::List)
            .aria_label(Tab::Branches.name())
            .children(rows)
            .when(empty, |list| list.child(empty_note(Tab::Branches, &page))),
    )
}
