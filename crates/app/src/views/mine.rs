//! Home (G then H) and My issues (G then M): this person's open issues across every project.
//! Home picks out what needs them now and shows how each project is coming along; My issues lists
//! everything open by status. J/K move, Enter opens the issue in its project, Esc closes.
pub(super) mod task;

use std::collections::{HashMap, HashSet};

use crate::scale::px;
use domain::{Day, IssueId, ProjectId, StatusCategory};
use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*,
};
use protocol::IssueRow;

use super::{
    CreateIssue, Dismiss, OpenHome, OpenMyIssues, Workspace,
    home::{self, Home},
    planning::{date_text, day_text, today},
    sidebar::control,
};
use crate::{icons::Icon, theme, ui, ui::tokens};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Home,
    MyIssues,
}

pub(super) struct Screen {
    kind: Kind,
    /// The screen itself, focused while it has no rows, so its keys still work.
    pub(super) focus: FocusHandle,
    new_issue: FocusHandle,
    rows: HashMap<Target, FocusHandle>,
    /// What Home alone keeps.
    pub(super) home: Option<Home>,
}

impl Screen {
    pub(super) fn kind(&self) -> Kind {
        self.kind
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Target {
    Issue(IssueId),
    Project(ProjectId),
}

/// One row as the screen shows it.
pub(super) struct Line {
    pub(super) target: Target,
    /// "WEB-3 Fix login", or a project's name.
    pub(super) title: String,
    /// "WEB-3" on issue rows.
    pub(super) key: Option<String>,
    /// The issue's title or the project's name, as drawn after the key.
    pub(super) text: String,
    /// The issue's project; `None` on project rows.
    pub(super) project: Option<String>,
    /// "overdue since Dec 9", "in progress", or "1 of 4 done"; may be empty.
    pub(super) detail: String,
    /// The project's colour, as stored.
    pub(super) colour: String,
    pub(super) overdue: bool,
}

impl Line {
    pub(super) fn label(&self) -> String {
        let mut parts = vec![self.title.as_str()];
        parts.extend(self.project.as_deref());
        parts.extend(Some(self.detail.as_str()).filter(|d| !d.is_empty()));
        parts.join(", ")
    }
}

struct Group {
    name: &'static str,
    lines: Vec<Line>,
}

/// What the open screen shows: its groups, and the text for when they hold no issues.
struct Shown {
    groups: Vec<Group>,
    empty: Option<&'static str>,
}

impl Shown {
    fn order(&self) -> Vec<Target> {
        self.groups
            .iter()
            .flat_map(|group| group.lines.iter().map(|line| line.target))
            .collect()
    }
}

/// Opening either screen from anywhere.
pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(
        cx.listener(|this, _: &OpenHome, window, cx| this.open_mine(Kind::Home, window, cx)),
    )
    .on_action(cx.listener(|this, _: &OpenMyIssues, window, cx| {
        this.open_mine(Kind::MyIssues, window, cx);
    }))
}

/// "due today", "due Dec 13", or "overdue since Dec 9".
fn due_text(due: Day, today: Day) -> String {
    if due < today {
        format!("overdue since {}", date_text(due, today))
    } else {
        format!("due {}", day_text(due, today))
    }
}

/// One of my open issues with what its row needs of its project.
struct MyIssue<'a> {
    category: StatusCategory,
    issue: &'a IssueRow,
    key: &'a str,
    name: &'a str,
    colour: &'a str,
}

/// The issues in `open` that `keep` picks, as rows saying `status` (else their due date):
/// earliest due first, undated last, then by project key and number.
fn group(
    name: &'static str,
    open: &[MyIssue],
    today: Day,
    keep: impl Fn(&MyIssue) -> bool,
    status: impl Fn(&MyIssue) -> Option<String>,
) -> Group {
    let mut picked: Vec<&MyIssue> = open.iter().filter(|o| keep(o)).collect();
    picked.sort_by_key(|o| (o.issue.due.is_none(), o.issue.due, o.key, o.issue.number));
    let lines = picked
        .into_iter()
        .map(|o| {
            let detail = status(o)
                .or_else(|| o.issue.due.map(|due| due_text(due, today)))
                .unwrap_or_default();
            Line {
                target: Target::Issue(o.issue.id),
                title: format!("{}-{} {}", o.key, o.issue.number, o.issue.title),
                key: Some(format!("{}-{}", o.key, o.issue.number)),
                text: o.issue.title.clone(),
                project: Some(o.name.to_owned()),
                detail,
                colour: o.colour.to_owned(),
                overdue: o.issue.due.is_some_and(|due| due < today),
            }
        })
        .collect();
    Group { name, lines }
}

impl Workspace {
    pub(super) fn open_mine(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        self.close_people(window, cx);
        self.close_inbox(window, cx);
        self.close_budget(window, cx);
        self.close_insights(window, cx);
        self.close_github(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_triage(window, cx);
        self.close_timeline(window, cx);
        if self.mine.as_ref().map(|screen| screen.kind) != Some(kind) {
            self.close_picker(window, cx);
            self.close_reply(cx);
            let home = (kind == Kind::Home).then(|| Home::new(window, cx));
            self.mine = Some(Screen {
                kind,
                focus: cx.focus_handle(),
                new_issue: cx.focus_handle().tab_stop(true),
                rows: HashMap::new(),
                home,
            });
        }
        // Pressed again while open, the focused row stays.
        if let Some(screen) = &self.mine
            && !screen.focus.contains_focused(window, cx)
        {
            screen.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// Whether `kind` is the open screen.
    pub(super) fn showing(&self, kind: Kind) -> bool {
        self.mine.as_ref().is_some_and(|screen| screen.kind == kind)
    }

    /// True if Home or My issues was open; the issues come back.
    pub(super) fn close_mine(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // A reply's thread goes with it.
        self.close_reply(cx);
        if self.mine.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// My issues' groups.
    fn mine_shown(&self) -> Shown {
        let today = today();
        let model = self.engine.model();
        let category: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
        let open: Vec<MyIssue> = model
            .mine()
            .filter_map(|issue| {
                let project = model.project(issue.project).filter(|p| !p.archived)?;
                Some(MyIssue {
                    category: *category.get(&issue.state)?,
                    issue,
                    key: &project.key,
                    name: &project.name,
                    colour: &project.color,
                })
            })
            .collect();
        let mut groups: Vec<Group> = [
            (StatusCategory::InProgress, "In progress"),
            (StatusCategory::Todo, "To do"),
            (StatusCategory::Backlog, "Backlog"),
        ]
        .into_iter()
        .map(|(wanted, name)| group(name, &open, today, |o| o.category == wanted, |_| None))
        .collect();
        groups.retain(|group| !group.lines.is_empty());
        let empty = groups.is_empty().then_some("Nothing is assigned to you.");
        Shown { groups, empty }
    }

    fn focused_line(&self, window: &Window) -> Option<Target> {
        self.mine
            .as_ref()?
            .rows
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
            .map(|(target, _)| *target)
    }

    /// J/K and ↑/↓ on Home or My issues, through every group in order.
    pub(super) fn step_mine(&mut self, rows: isize, window: &mut Window, cx: &mut Context<Self>) {
        let order = if self.showing(Kind::Home) {
            self.home_order()
        } else {
            self.mine_shown().order()
        };
        let at = self
            .focused_line(window)
            .and_then(|target| order.iter().position(|t| *t == target));
        let next = match at {
            Some(at) => at
                .saturating_add_signed(rows)
                .min(order.len().saturating_sub(1)),
            None => 0,
        };
        if let (Some(target), Some(screen)) = (order.get(next), &mut self.mine) {
            screen
                .rows
                .entry(*target)
                .or_insert_with(|| cx.focus_handle())
                .focus(window, cx);
        }
    }

    /// Enter or a click: an issue opens in its project with its panel; a project opens.
    pub(super) fn open_line(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (project, issue) = match target {
            Target::Issue(issue) => {
                let Some(project) = self.engine.model().issue(issue).map(|row| row.project) else {
                    return;
                };
                (project, Some(issue))
            }
            Target::Project(project) => (project, None),
        };
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        self.select_project(project, window, cx);
        if let Some(issue) = issue {
            self.open_panel(issue, window, cx);
        }
    }
}

impl Screen {
    /// Drops the focus handles of rows no longer shown, keeping the keys working if the focused
    /// row was one; returns the row that is the screen's one tab stop: the focused one, else the
    /// first.
    pub(super) fn settle(
        &mut self,
        order: &[Target],
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Option<Target> {
        let present: HashSet<Target> = order.iter().copied().collect();
        // A row that left (done, reassigned) takes its focus along; the screen keeps the keys.
        let lost = self
            .rows
            .iter()
            .any(|(target, focus)| !present.contains(target) && focus.is_focused(window));
        self.rows.retain(|target, _| present.contains(target));
        if lost {
            self.focus.focus(window, cx);
        }
        self.rows
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
            .map(|(target, _)| *target)
            .or_else(|| order.first().copied())
    }

    /// `target`'s row handle, the screen's one tab stop when it is `roving`.
    pub(super) fn row_focus(
        &mut self,
        target: Target,
        roving: Option<Target>,
        cx: &mut Context<Workspace>,
    ) -> FocusHandle {
        self.rows
            .entry(target)
            .or_insert_with(|| cx.focus_handle())
            .clone()
            .tab_stop(roving == Some(target))
    }
}

/// Home or My issues in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let p = theme::palette(cx);
    let (name, page) = match this.mine.as_ref()?.kind {
        Kind::Home => ("Home", home::render(this, &p, window, cx)?),
        Kind::MyIssues => ("My issues", my_issues(this, &p, window, cx)?),
    };
    let focus = this.mine.as_ref()?.focus.clone();
    let region = div()
        .id("mine")
        .key_context("Mine")
        .track_focus(&focus)
        .role(Role::Region)
        .aria_label(name)
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(tokens::page(p.mode).bg)
        .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
            if !this.leave_home_field(window, cx) {
                cx.propagate();
            }
        }));
    Some(task::row_actions(region, cx).child(page).into_any_element())
}

/// My issues' page inside the screen's region.
fn my_issues(
    this: &mut Workspace,
    p: &theme::Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let shown = this.mine_shown();
    let screen = this.mine.as_mut()?;
    let roving = screen.settle(&shown.order(), window, cx);
    let new_issue = screen.new_issue.clone();
    let list = card(None, p)
        .when_some(shown.empty, |card, text| card.child(empty_label(text, p)))
        .children(lists(shown.groups, screen, roving, true, p, cx));
    Some(
        div()
            .id("mine-page")
            .size_full()
            .overflow_y_scroll()
            .pt(px(20.))
            .px(px(28.))
            .pb(px(28.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(header("My issues".to_owned(), String::new(), &new_issue, p))
            .child(list)
            .into_any_element(),
    )
}

/// Each group as a list of focusable rows; `headed` shows its name and count above it.
fn lists(
    groups: Vec<Group>,
    screen: &mut Screen,
    roving: Option<Target>,
    headed: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    groups
        .into_iter()
        .map(|group| {
            let rows: Vec<AnyElement> = group
                .lines
                .into_iter()
                .map(|line| {
                    let focus = screen.row_focus(line.target, roving, cx);
                    row(line, &focus, p, cx)
                })
                .collect();
            group_list(group.name, headed, rows, p)
        })
        .collect()
}

/// A rounded card with an optional title, as the reference draws each Home section.
fn card(title: Option<&'static str>, p: &theme::Palette) -> Div {
    div()
        .rounded(px(12.))
        .border_1()
        .border_color(p.card_border)
        .bg(p.card)
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .when_some(title, |card, title| {
            card.child(
                div()
                    .pb(px(4.))
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
        })
}

fn empty_label(text: &'static str, p: &theme::Palette) -> Stateful<Div> {
    div()
        .id("mine-empty")
        .role(Role::Label)
        .aria_label(text)
        .px(px(8.))
        .text_color(p.text_muted)
        .child(text)
}

/// A titled group of rows, read as "Overdue, 2".
fn group_list(
    name: &'static str,
    headed: bool,
    rows: Vec<AnyElement>,
    p: &theme::Palette,
) -> AnyElement {
    let count = rows.len();
    div()
        .id(SharedString::from(format!("mine-{name}")))
        .role(Role::List)
        .aria_label(format!("{name}, {count}"))
        .flex()
        .flex_col()
        .gap(px(2.))
        .when(headed, |list| {
            list.child(
                div()
                    .px(px(8.))
                    .pt(px(6.))
                    .pb(px(4.))
                    .flex()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text_muted)
                    .child(name)
                    .child(div().text_color(p.text_faint).child(count.to_string())),
            )
        })
        .children(rows)
        .into_any_element()
}

/// The date over the greeting, the keys, and New issue.
fn header(title: String, subtitle: String, new_issue: &FocusHandle, p: &theme::Palette) -> Div {
    div()
        .flex()
        .items_end()
        .gap(px(16.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .when(!subtitle.is_empty(), |text| {
                    text.child(
                        div()
                            .text_size(px(12.5))
                            .text_color(p.text_muted)
                            .child(subtitle),
                    )
                })
                .child(
                    div()
                        .id("mine-title")
                        .role(Role::Heading)
                        .aria_label(title.clone())
                        .truncate()
                        .text_size(px(24.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                ),
        )
        .child(
            ui::primary("home-new-issue", "New issue", new_issue, p)
                .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateIssue), cx))
                .child(ui::icon(Icon::Plus, 14., p.on_primary))
                .child(ui::words("New issue")),
        )
}

fn row(
    line: Line,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let target = line.target;
    let id = match target {
        Target::Issue(id) => format!("mine-issue-{id}"),
        Target::Project(id) => format!("mine-project-{id}"),
    };
    let label = line.label();
    let detail_colour = if line.overdue { p.danger } else { p.text_muted };
    let colour = theme::hex(&line.colour, p.accent);
    control(SharedString::from(id), Role::ListItem, label, focus, p)
        .h(px(40.))
        .flex()
        .items_center()
        .gap(px(12.))
        .px(px(8.))
        .rounded(px(8.))
        // Enter on a focused row arrives here too, as a keyboard click.
        .on_click(cx.listener(move |this, _, window, cx| this.open_line(target, window, cx)))
        .map(|row| match line.key {
            Some(key) => row.child(
                div()
                    .min_w(px(64.))
                    .flex_none()
                    .font_family(theme::MONO)
                    .text_size(px(11.5))
                    .text_color(p.text_faint)
                    .child(key),
            ),
            None => row.child(div().size(px(8.)).flex_none().rounded_full().bg(colour)),
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .child(line.text),
        )
        .when_some(line.project, |row, project| {
            row.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.5))
                    .text_color(p.text_muted)
                    .child(div().size(px(7.)).rounded_full().bg(colour))
                    .child(project),
            )
        })
        .child(
            div()
                .flex_none()
                .min_w(px(120.))
                .flex()
                .justify_end()
                .text_size(px(12.5))
                .text_color(detail_colour)
                .child(line.detail),
        )
        .into_any_element()
}
