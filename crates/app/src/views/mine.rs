//! Home (G then H) and My issues (G then M): this person's open issues across every project.
//! Home picks out what needs them now and shows how each project is coming along; My issues lists
//! everything open by status. J/K move, Enter opens the issue in its project, Esc closes.
use std::{
    collections::{HashMap, HashSet},
    time::SystemTime,
};

use domain::{
    Day, IssueId, ProjectId, Section, StatusCategory, progress_percent, progress_step, section,
};
use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, Window, div,
    prelude::*, px, relative,
};
use protocol::IssueRow;

use super::{
    OpenHome, OpenMyIssues, Workspace,
    planning::{date_text, day_text, today},
    sidebar::control,
};
use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Home,
    MyIssues,
}

pub(super) struct Screen {
    kind: Kind,
    /// The screen itself, focused while it has no rows, so its keys still work.
    focus: FocusHandle,
    rows: HashMap<Target, FocusHandle>,
}

impl Screen {
    pub(super) fn kind(&self) -> Kind {
        self.kind
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Target {
    Issue(IssueId),
    Project(ProjectId),
}

/// One row as the screen shows it.
struct Line {
    target: Target,
    /// "WEB-3 Fix login", or a project's name.
    title: String,
    /// The issue's project; `None` on project rows.
    project: Option<String>,
    /// "overdue since Dec 9", "in progress", or "1 of 4 done"; may be empty.
    detail: String,
    /// The project's colour, as stored.
    colour: String,
    overdue: bool,
    /// Percent done, for project rows.
    progress: Option<u8>,
}

impl Line {
    fn label(&self) -> String {
        let mut parts = vec![self.title.as_str()];
        parts.extend(self.project.as_deref());
        parts.extend(Some(self.detail.as_str()).filter(|d| !d.is_empty()));
        let percent = self.progress.map(|percent| format!("{percent}%"));
        parts.extend(percent.as_deref());
        parts.join(", ")
    }
}

struct Group {
    name: &'static str,
    lines: Vec<Line>,
}

/// What the open screen shows: its groups, and the text for when they hold no issues.
struct Shown {
    kind: Kind,
    groups: Vec<Group>,
    empty: Option<&'static str>,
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

/// What a Home row says after its project: "overdue since Dec 9", "due today", "in progress".
fn home_status(category: StatusCategory, due: Option<Day>, today: Day) -> String {
    let due = due.map(|due| due_text(due, today));
    match (category == StatusCategory::InProgress, due) {
        (true, Some(due)) => format!("in progress, {due}"),
        (true, None) => "in progress".to_owned(),
        (false, due) => due.unwrap_or_default(),
    }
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
                project: Some(o.name.to_owned()),
                detail,
                colour: o.colour.to_owned(),
                overdue: o.issue.due.is_some_and(|due| due < today),
                progress: None,
            }
        })
        .collect();
    Group { name, lines }
}

/// "Good evening", with the name after it when there is one.
fn named(greeting: &str, name: &str) -> String {
    if name.is_empty() {
        greeting.to_owned()
    } else {
        format!("{greeting}, {name}")
    }
}

/// "Good evening, Ada" and "Saturday, December 12", on this computer's clock.
fn greeting(name: &str) -> (String, String) {
    let Ok(now) = jiff::ZonedDateTime::try_from(SystemTime::now()) else {
        return (named("Hello", name), String::new());
    };
    let part = match now.hour() {
        0..12 => "Good morning",
        12..18 => "Good afternoon",
        _ => "Good evening",
    };
    (named(part, name), now.strftime("%A, %B %-d").to_string())
}

impl Workspace {
    pub(super) fn open_mine(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        self.close_people(window, cx);
        self.close_inbox(window, cx);
        self.close_budget(window, cx);
        self.close_insights(window, cx);
        self.close_github(window, cx);
        if self.mine.as_ref().map(|screen| screen.kind) != Some(kind) {
            self.close_picker(window, cx);
            self.mine = Some(Screen {
                kind,
                focus: cx.focus_handle(),
                rows: HashMap::new(),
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
        if self.mine.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    fn mine_shown(&self) -> Option<Shown> {
        let kind = self.mine.as_ref()?.kind;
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
        let mut groups: Vec<Group> = match kind {
            Kind::Home => [
                (Section::Overdue, "Overdue"),
                (Section::DueThisWeek, "Due this week"),
                (Section::InProgress, "In progress"),
            ]
            .into_iter()
            .map(|(wanted, name)| {
                group(
                    name,
                    &open,
                    today,
                    |o| section(o.category, o.issue.due, today) == Some(wanted),
                    |o| Some(home_status(o.category, o.issue.due, today)),
                )
            })
            .collect(),
            Kind::MyIssues => [
                (StatusCategory::InProgress, "In progress"),
                (StatusCategory::Todo, "To do"),
                (StatusCategory::Backlog, "Backlog"),
            ]
            .into_iter()
            .map(|(wanted, name)| group(name, &open, today, |o| o.category == wanted, |_| None))
            .collect(),
        };
        groups.retain(|group| !group.lines.is_empty());
        let empty = groups.is_empty().then_some(match kind {
            Kind::Home => {
                "Nothing needs you right now. Issues assigned to you show here when they are \
                 overdue, due this week or in progress."
            }
            Kind::MyIssues => "Nothing is assigned to you. Press A on an issue to take it on.",
        });
        if kind == Kind::Home {
            groups.extend(self.project_progress());
        }
        Some(Shown {
            kind,
            groups,
            empty,
        })
    }

    /// Each live project with how much of its work is done, canceled issues aside.
    fn project_progress(&self) -> Option<Group> {
        let model = self.engine.model();
        let category: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
        let mut counts: HashMap<ProjectId, (u32, u32)> = HashMap::new();
        for issue in model.issues().filter(|issue| !issue.archived) {
            if let Some(category) = category.get(&issue.state) {
                let (done, total) = progress_step(*category);
                let count = counts.entry(issue.project).or_default();
                *count = (count.0 + done, count.1 + total);
            }
        }
        let mut projects: Vec<_> = model.projects().filter(|p| !p.archived).collect();
        projects.sort_by(|a, b| a.name.cmp(&b.name).then(a.key.cmp(&b.key)));
        let lines: Vec<Line> = projects
            .into_iter()
            .map(|project| {
                let (done, total) = counts.get(&project.id).copied().unwrap_or_default();
                Line {
                    target: Target::Project(project.id),
                    title: project.name.clone(),
                    project: None,
                    detail: format!("{done} of {total} done"),
                    colour: project.color.clone(),
                    overdue: false,
                    progress: Some(progress_percent(done, total)),
                }
            })
            .collect();
        (!lines.is_empty()).then_some(Group {
            name: "Project progress",
            lines,
        })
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
        let Some(shown) = self.mine_shown() else {
            return;
        };
        let order: Vec<Target> = shown
            .groups
            .iter()
            .flat_map(|group| group.lines.iter().map(|line| line.target))
            .collect();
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
    fn open_line(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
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
    fn settle(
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
}

/// Home or My issues in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let shown = this.mine_shown()?;
    let p = theme::palette(cx);
    let me = this
        .engine
        .model()
        .actor(None)
        .and_then(|actor| {
            this.engine
                .model()
                .member(actor.user)
                .map(|m| m.name.clone())
        })
        .unwrap_or_default();
    let screen = this.mine.as_mut()?;
    let order: Vec<Target> = shown
        .groups
        .iter()
        .flat_map(|group| group.lines.iter().map(|line| line.target))
        .collect();
    let roving = screen.settle(&order, window, cx);
    let screen_focus = screen.focus.clone();
    let groups: Vec<AnyElement> = shown
        .groups
        .into_iter()
        .map(|group| {
            let rows: Vec<AnyElement> = group
                .lines
                .into_iter()
                .map(|line| {
                    let focus = screen
                        .rows
                        .entry(line.target)
                        .or_insert_with(|| cx.focus_handle())
                        .clone()
                        .tab_stop(roving == Some(line.target));
                    row(line, &focus, &p, cx)
                })
                .collect();
            group_list(group.name, rows, &p)
        })
        .collect();
    let (name, title, subtitle) = match shown.kind {
        Kind::Home => {
            let (hello, date) = greeting(&me);
            ("Home", hello, date)
        }
        Kind::MyIssues => ("My issues", "My issues".to_owned(), String::new()),
    };
    Some(
        div()
            .id("mine")
            .key_context("Mine")
            .track_focus(&screen_focus)
            .role(Role::Region)
            .aria_label(name)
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
            .child(header(title, subtitle, &p))
            .child(
                div()
                    .id("mine-groups")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .when_some(shown.empty, |list, text| {
                        list.child(
                            div()
                                .id("mine-empty")
                                .role(Role::Label)
                                .aria_label(text)
                                .px_2()
                                .text_color(p.text_muted)
                                .child(text),
                        )
                    })
                    .children(groups),
            )
            .into_any_element(),
    )
}

/// A titled group of rows, read as "Overdue, 2".
fn group_list(name: &str, rows: Vec<AnyElement>, p: &theme::Palette) -> AnyElement {
    let count = rows.len();
    div()
        .id(SharedString::from(format!("mine-{name}")))
        .role(Role::List)
        .aria_label(format!("{name}, {count}"))
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .px_2()
                .pb_1()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_muted)
                .child(format!("{name}  {count}")),
        )
        .children(rows)
        .into_any_element()
}

fn header(title: String, subtitle: String, p: &theme::Palette) -> impl IntoElement {
    div()
        .flex()
        .items_baseline()
        .gap_2()
        .child(
            div()
                .id("mine-title")
                .role(Role::Heading)
                .aria_label(title.clone())
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(div().text_color(p.text_muted).child(subtitle))
        .child(div().flex_1())
        .child(
            div()
                .text_color(p.text_faint)
                .text_size(px(12.))
                .child("J/K move · Enter open · Esc close"),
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
        .flex()
        .items_center()
        .gap_3()
        .px_2()
        .py_1p5()
        // Enter on a focused row arrives here too, as a keyboard click.
        .on_click(cx.listener(move |this, _, window, cx| this.open_line(target, window, cx)))
        .child(
            div()
                .size(px(8.))
                .flex_none()
                .rounded_full()
                .bg(colour),
        )
        .child(div().flex_1().min_w_0().truncate().child(line.title))
        .when_some(line.progress, |row, percent| {
            row.child(
                div()
                    .w(px(160.))
                    .h(px(6.))
                    .flex_none()
                    .rounded(px(3.))
                    .bg(p.raised)
                    .child(
                        div()
                            .h_full()
                            .w(relative(f32::from(percent) / 100.))
                            .rounded(px(3.))
                            .bg(colour),
                    ),
            )
            .child(
                div()
                    .w(px(40.))
                    .flex_none()
                    .text_size(px(12.))
                    .font_features(theme::tabular())
                    .text_color(p.text_muted)
                    .child(format!("{percent}%")),
            )
        })
        .when_some(line.project, |row, project| {
            row.child(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(p.text_muted)
                    .child(project),
            )
        })
        .child(
            div()
                .flex_none()
                .min_w(px(120.))
                .text_size(px(12.))
                .text_color(detail_colour)
                .child(line.detail),
        )
        .into_any_element()
}
