//! The GitHub page's activity: every pull request, commit and branch that names one of the
//! project's issues, counted on top and listed by tab. A row opens on GitHub; its issue chip
//! opens the issue.
use crate::components::segmented::{self, Size};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::scale::px;
use domain::{Day, GitLinkId, IssueId, ProjectId};
use gpui_kit::{
    AnyElement, FocusHandle, FontWeight, Role, SharedString, assets::IconName, div, prelude::*, svg,
};
use protocol::{GitKind, GitState};

use super::super::{
    Workspace,
    planning::{date_text, today},
    sidebar::control,
};
use crate::{shell, theme, ui};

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

/// Counts on top, the tabs, then the chosen tab's rows.
pub(in crate::views) fn render(
    this: &mut Workspace,
    project: ProjectId,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let all = lines(this, project);
    let screen = this.github.as_mut()?;
    let tab = screen.tab;
    let count = |kind: GitKind| all.iter().filter(|line| line.kind == kind).count();
    let figures = figures_row(&all, p);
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
    Some(
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(figures)
            .child(tabs)
            .child(
                div()
                    .id("git-activity")
                    .role(Role::List)
                    .aria_label(tab.name())
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(rows)
                    .when(empty, |list| {
                        let text = match tab {
                            Tab::Pulls => "No pull request names an issue yet.",
                            Tab::Commits => "No commit names an issue yet.",
                            Tab::Branches => "No branch names an issue yet.",
                        };
                        list.child(
                            div()
                                .id("git-empty")
                                .role(Role::Label)
                                .aria_label(text)
                                .px_2()
                                .py_3()
                                .text_color(p.text_muted)
                                .child(text),
                        )
                    }),
            )
            .into_any_element(),
    )
}

/// Open and merged pull requests, commits and open branches, side by side.
fn figures_row(all: &[Line], p: &theme::Palette) -> AnyElement {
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
    let figures = [
        (
            "Open pull requests",
            pulls_in(GitState::Open) + pulls_in(GitState::Draft),
            p.status(domain::StatusCategory::Done),
        ),
        (
            "Merged pull requests",
            pulls_in(GitState::Merged),
            p.accent_text,
        ),
        ("Commits", commits, p.text),
        ("Open branches", open_branches, p.text),
    ];
    div()
        .flex()
        .gap_3()
        .children(
            figures
                .into_iter()
                .map(|(name, n, tint)| figure(name, n, tint, p)),
        )
        .into_any_element()
}

/// Pull requests, Commits and Branches as segments, each with its count.
fn tab_bar(
    tab: Tab,
    counts: [usize; 3],
    focus: [FocusHandle; 3],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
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
                    .text_size(px(11.))
                    .opacity(0.7)
                    .child(n.to_string()),
            )
            .into_any_element()
        })
        .collect();
    div()
        .flex()
        .child(segmented::track("git-tabs", "Activity", Size::Large, p.mode).children(tabs))
        .into_any_element()
}

/// The issue a link names, as a chip that opens it.
fn issue_chip(
    at: usize,
    key: String,
    issue: IssueId,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let selector = format!("git-issue-{at}");
    div()
        .id(SharedString::from(format!("git-issue-chip-{at}")))
        .debug_selector(move || selector.clone())
        .flex_none()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(5.))
        .border_1()
        .border_color(p.border)
        .font_family(theme::MONO)
        .text_size(px(11.5))
        .text_color(p.text_2)
        .cursor_pointer()
        .hover(|chip| chip.bg(p.hover))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.open_panel(issue, window, cx);
        }))
        .child(key)
        .into_any_element()
}

/// One count: the number over its name.
fn figure(name: &'static str, n: usize, tint: gpui_kit::Rgba, p: &theme::Palette) -> AnyElement {
    div()
        .id(name)
        .role(Role::Label)
        .aria_label(format!("{name}, {n}"))
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_0p5()
        .px_3()
        .py_2()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tint)
                .child(n.to_string()),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(p.text_muted)
                .truncate()
                .child(name),
        )
        .into_any_element()
}

fn line_row(
    at: usize,
    line: Line,
    now: i64,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let word = state_word(line.kind, line.state);
    let (icon, tint) = match (line.kind, line.state) {
        (GitKind::Pull, GitState::Merged) => (IconName::GitMerge, p.accent_text),
        (GitKind::Pull, GitState::Closed) => (IconName::GitPullRequestClosed, p.bad),
        (GitKind::Pull, GitState::Draft) => (IconName::GitPullRequestDraft, p.text_muted),
        (GitKind::Pull, _) => (
            IconName::GitPullRequest,
            p.status(domain::StatusCategory::Done),
        ),
        (GitKind::Branch, GitState::Closed) => (IconName::GitBranch, p.text_faint),
        (GitKind::Branch, _) => (IconName::GitBranch, p.text),
        (GitKind::Commit | GitKind::Unknown, _) => (IconName::GitCommitHorizontal, p.text_muted),
    };
    let mut label = line.title.clone();
    for part in [
        line.detail.as_str(),
        word.unwrap_or_default(),
        line.issue_key.as_str(),
    ] {
        if !part.is_empty() {
            label.push_str(", ");
            label.push_str(part);
        }
    }
    let url = line.url;
    let issue = line.issue;
    let row_selector = format!("git-row-{at}");
    control(
        SharedString::from(format!("git-line-{}", line.id)),
        Role::ListItem,
        label,
        focus,
        p,
    )
    .debug_selector(move || row_selector.clone())
    .h(px(40.))
    .px_2()
    .flex()
    .items_center()
    .gap_3()
    .on_click(move |_, _, cx| {
        if shell::browsable(&url) {
            cx.open_url(&url);
        }
    })
    .child(svg().path(icon.path()).size(px(16.)).text_color(tint))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .font_weight(FontWeight::MEDIUM)
            .child(line.title),
    )
    .when(!line.detail.is_empty(), |row| {
        row.child(
            div()
                .flex_none()
                .font_family(theme::MONO)
                .text_size(px(11.5))
                .text_color(p.text_muted)
                .child(line.detail),
        )
    })
    .when_some(word, |row, word| {
        row.child(ui::badge(word, tint.opacity(0.14), tint))
    })
    .when(!line.issue_key.is_empty(), |row| {
        row.child(issue_chip(at, line.issue_key, issue, p, cx))
    })
    .child(
        div()
            .flex_none()
            .w(px(64.))
            .text_right()
            .text_size(px(12.))
            .text_color(p.text_faint)
            .child(ago(line.updated_ms, now)),
    )
    .into_any_element()
}
