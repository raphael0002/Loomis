//! Home (G then H) and My issues (G then M): this person's open issues across every project.
//! Home picks out what needs them now and shows how each project is coming along; My issues lists
//! everything open by status. J/K move, Enter opens the issue in its project, Esc closes.
use std::collections::{HashMap, HashSet};

use crate::scale::px;
use domain::{
    Day, FocusRange, HomeCounts, IssueId, ProjectId, StatusCategory, WeekHours, WorkflowStateId,
    duration_text, home_counts, progress_percent, progress_step, week_hours,
};
use gpui_kit::{
    AnimationExt, AnyElement, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, Window,
    div, prelude::*,
};
use protocol::IssueRow;

use super::{
    CreateIssue, OpenHome, OpenMyIssues, Workspace, home,
    planning::{self, date_text, day_text, today},
    sidebar::control,
};
use crate::{icons::Icon, motion, theme, ui, ui::tokens};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Home,
    MyIssues,
}

pub(super) struct Screen {
    kind: Kind,
    /// The screen itself, focused while it has no rows, so its keys still work.
    focus: FocusHandle,
    new_issue: FocusHandle,
    /// Home's Timeline button.
    timeline: FocusHandle,
    /// Home's My focus tab, its three tab stops, and the issues closed from its boxes with the
    /// status each had, so they stay listed while closed and can reopen; kept while the screen is
    /// open.
    pub(super) range: FocusRange,
    pub(super) tabs: [FocusHandle; 3],
    pub(super) ticked: HashMap<IssueId, WorkflowStateId>,
    rows: HashMap<Target, FocusHandle>,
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
    /// Percent done, for project rows.
    pub(super) progress: Option<u8>,
    /// Home: closed from its box, shown struck through.
    pub(super) done: bool,
    /// Home: due today.
    pub(super) due_today: bool,
}

impl Line {
    pub(super) fn label(&self) -> String {
        let mut parts = vec![self.title.as_str()];
        parts.extend(self.project.as_deref());
        let detail = if self.done {
            "done"
        } else {
            self.detail.as_str()
        };
        parts.extend(Some(detail).filter(|d| !d.is_empty()));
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
    /// Home's project rows, in their own card after the rest.
    projects: Option<Group>,
    empty: Option<&'static str>,
    summary: Option<HomeCounts>,
    /// Projects my open issues sit in.
    spread: usize,
    /// Home: open issues under each My focus tab, in [`home::RANGES`] order.
    tabs: [usize; 3],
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

/// Not done or canceled.
fn is_open(category: StatusCategory) -> bool {
    !matches!(category, StatusCategory::Done | StatusCategory::Canceled)
}

/// What a focus row says at its end: "Overdue", "Today", "Tomorrow" or "Dec 18"
/// (`Dashboard.dc.html:185`).
fn due_label(due: Day, today: Day) -> String {
    if due < today {
        "Overdue".to_owned()
    } else if due == today {
        "Today".to_owned()
    } else if due == today.plus(1) {
        "Tomorrow".to_owned()
    } else {
        date_text(due, today)
    }
}

/// Home's My focus: my open issues under `range`, and those closed from their box here, earliest
/// due first.
fn focus_group(
    open: &[MyIssue],
    ticked: &HashMap<IssueId, WorkflowStateId>,
    range: FocusRange,
    today: Day,
) -> Group {
    let mut picked: Vec<(&MyIssue, Day)> = open
        .iter()
        .filter(|o| is_open(o.category) || ticked.contains_key(&o.issue.id))
        .filter(|o| range.holds(o.issue.due, today))
        .filter_map(|o| Some((o, o.issue.due?)))
        .collect();
    picked.sort_by_key(|(o, due)| (*due, o.key, o.issue.number));
    let lines = picked
        .into_iter()
        .map(|(o, due)| {
            let done = !is_open(o.category);
            Line {
                target: Target::Issue(o.issue.id),
                title: format!("{}-{} {}", o.key, o.issue.number, o.issue.title),
                key: Some(format!("{}-{}", o.key, o.issue.number)),
                text: o.issue.title.clone(),
                project: Some(o.name.to_owned()),
                detail: due_label(due, today),
                colour: o.colour.to_owned(),
                overdue: !done && due < today,
                progress: None,
                done,
                due_today: !done && due == today,
            }
        })
        .collect();
    Group {
        name: "My focus",
        lines,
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
                key: Some(format!("{}-{}", o.key, o.issue.number)),
                text: o.issue.title.clone(),
                project: Some(o.name.to_owned()),
                detail,
                colour: o.colour.to_owned(),
                overdue: o.issue.due.is_some_and(|due| due < today),
                done: false,
                due_today: false,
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

/// "Good evening, Ada" and "Saturday, December 12", on the clock `today()` reads.
fn greeting(name: &str) -> (String, String) {
    let now = planning::now();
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
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_triage(window, cx);
        self.close_timeline(window, cx);
        if self.mine.as_ref().map(|screen| screen.kind) != Some(kind) {
            self.close_picker(window, cx);
            self.mine = Some(Screen {
                kind,
                focus: cx.focus_handle(),
                new_issue: cx.focus_handle().tab_stop(true),
                timeline: cx.focus_handle().tab_stop(true),
                range: FocusRange::default(),
                tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                ticked: HashMap::new(),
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

    /// My name, this week's hours and the budget used, for Home's header and strip.
    fn home_inputs(&self) -> (String, WeekHours, Option<home::BudgetUsed>) {
        let model = self.engine.model();
        let me = model
            .actor(None)
            .and_then(|actor| model.member(actor.user).map(|m| m.name.clone()))
            .unwrap_or_default();
        let entries: Vec<(Day, u16, bool)> = model
            .my_entries()
            .map(|e| (e.day, e.minutes, e.billable))
            .collect();
        drop(model);
        (me, week_hours(&entries, today()), self.budget_used())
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
            Kind::Home => {
                let screen = self.mine.as_ref()?;
                vec![focus_group(&open, &screen.ticked, screen.range, today)]
            }
            Kind::MyIssues => [
                (StatusCategory::InProgress, "In progress"),
                (StatusCategory::Todo, "To do"),
                (StatusCategory::Backlog, "Backlog"),
            ]
            .into_iter()
            .map(|(wanted, name)| group(name, &open, today, |o| o.category == wanted, |_| None))
            .collect(),
        };
        let tabs = if kind == Kind::Home {
            home::RANGES.map(|(range, ..)| {
                open.iter()
                    .filter(|o| is_open(o.category) && range.holds(o.issue.due, today))
                    .count()
            })
        } else {
            [0; 3]
        };
        let spread = if kind == Kind::Home {
            open.iter()
                .map(|o| o.issue.project)
                .collect::<HashSet<_>>()
                .len()
        } else {
            0
        };
        let summary = (kind == Kind::Home).then(|| {
            let mine: Vec<_> = open.iter().map(|o| (o.category, o.issue.due)).collect();
            home_counts(&mine, today)
        });
        groups.retain(|group| !group.lines.is_empty());
        let empty = groups.is_empty().then_some(match kind {
            Kind::Home => "Nothing here. Nice work.",
            Kind::MyIssues => "Nothing is assigned to you.",
        });
        let projects = if kind == Kind::Home {
            self.project_progress()
        } else {
            None
        };
        Some(Shown {
            kind,
            groups,
            projects,
            empty,
            summary,
            spread,
            tabs,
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
                    key: None,
                    text: project.name.clone(),
                    project: None,
                    detail: format!("{done} of {total} done"),
                    colour: project.color.clone(),
                    overdue: false,
                    done: false,
                    due_today: false,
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
            .chain(&shown.projects)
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
    let inputs = (shown.kind == Kind::Home).then(|| this.home_inputs());
    let screen = this.mine.as_mut()?;
    let order: Vec<Target> = shown
        .groups
        .iter()
        .chain(&shown.projects)
        .flat_map(|group| group.lines.iter().map(|line| line.target))
        .collect();
    let roving = screen.settle(&order, window, cx);
    let screen_focus = screen.focus.clone();
    let new_issue = screen.new_issue.clone();
    let timeline = screen.timeline.clone();
    let Shown {
        kind,
        groups,
        projects,
        empty,
        summary,
        spread,
        tabs,
    } = shown;
    let focus = if kind == Kind::Home {
        let (range, tab_focus) = (screen.range, screen.tabs.clone());
        let rows: Vec<AnyElement> = groups
            .into_iter()
            .flat_map(|group| group.lines)
            .map(|line| {
                let focus = row_focus(screen, line.target, roving, cx);
                home::focus_row(line, &focus, &p, cx)
            })
            .collect();
        home::focus_card(rows, empty, range, tabs, &tab_focus, &p, cx).into_any_element()
    } else {
        card(None, &p)
            .when_some(empty, |card, text| card.child(empty_label(text, &p)))
            .children(lists(groups, screen, roving, true, &p, cx))
            .into_any_element()
    };
    let page = page(kind);
    let (name, page) = if let Some((me, week, budget)) = inputs {
        let (hello, date) = greeting(home::first_name(&me));
        let projects = projects.map(|group| {
            card(Some("Projects"), &p).children(lists(vec![group], screen, roving, false, &p, cx))
        });
        let page = page
            .child(home::header(hello, date, &timeline, &new_issue, &p))
            .children(summary.map(|counts| {
                home::strip(
                    home::Week {
                        hours: week,
                        counts,
                        projects: spread,
                        budget,
                    },
                    &p,
                )
            }))
            // `Dashboard.dc.html:71`: three tracks, 16 apart; My focus spans two.
            .child(
                div()
                    .grid()
                    .grid_cols(3)
                    .gap(px(16.))
                    .items_start()
                    .child(div().col_span(2).min_w_0().child(focus))
                    .child(hours_by_day(&week, &p)),
            )
            .children(projects);
        ("Home", page)
    } else {
        let page = page
            .child(header(
                "My issues".to_owned(),
                String::new(),
                &new_issue,
                &p,
            ))
            .child(focus);
        ("My issues", page)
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
            .map(|region| frame(region, kind, &p))
            .child(page)
            .into_any_element(),
    )
}

/// Home sits on `bg` with no frame (`Dashboard.dc.html:36`); My issues keeps its card.
fn frame(region: Stateful<Div>, kind: Kind, p: &theme::Palette) -> Stateful<Div> {
    match kind {
        Kind::Home => region.bg(tokens::page(p.mode).bg),
        Kind::MyIssues => region
            .rounded(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border),
    }
}

/// The scrolling column the screen's cards stack in; Home's is the Dashboard's `main`
/// (`Dashboard.dc.html:36`: 24 28 32, gap 20).
fn page(kind: Kind) -> Stateful<Div> {
    let page = div()
        .id("mine-page")
        .size_full()
        .overflow_y_scroll()
        .px(px(28.))
        .flex()
        .flex_col();
    match kind {
        Kind::Home => page.pt(px(24.)).pb(px(32.)).gap(px(20.)),
        Kind::MyIssues => page.pt(px(20.)).pb(px(28.)).gap(px(18.)),
    }
}

/// `target`'s row handle, the screen's one tab stop when it is `roving`.
fn row_focus(
    screen: &mut Screen,
    target: Target,
    roving: Option<Target>,
    cx: &mut Context<Workspace>,
) -> FocusHandle {
    screen
        .rows
        .entry(target)
        .or_insert_with(|| cx.focus_handle())
        .clone()
        .tab_stop(roving == Some(target))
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
                    let focus = row_focus(screen, line.target, roving, cx);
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

const DAYS: [(&str, &str); 7] = [
    ("Mon", "Monday"),
    ("Tue", "Tuesday"),
    ("Wed", "Wednesday"),
    ("Thu", "Thursday"),
    ("Fri", "Friday"),
    ("Sat", "Saturday"),
    ("Sun", "Sunday"),
];
/// The tallest bar; an 8 h day reaches it unless a longer one sets the scale.
const CHART: f32 = 120.;

/// One bar per day of this week, today's in the accent, and the billable share below.
fn hours_by_day(week: &WeekHours, p: &theme::Palette) -> Stateful<Div> {
    let top = week.days.iter().copied().max().unwrap_or(0).max(8 * 60);
    let bars = week
        .days
        .iter()
        .zip(DAYS)
        .enumerate()
        .map(|(at, (&minutes, (short, long)))| {
            let now = at == week.today;
            div()
                .id(("hours-bar", at))
                .role(Role::Image)
                .aria_label(format!("{long}, {}", duration_text(minutes)))
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .h(px(CHART))
                        .w_full()
                        .flex()
                        .flex_col()
                        .justify_end()
                        .items_center()
                        .child(
                            div()
                                .w(px(34.))
                                .rounded(px(6.))
                                .bg(if now { p.accent } else { p.border_heavy })
                                .with_animation(
                                    ("hours-bar-fill", at),
                                    gpui_kit::Animation::new(motion::GROW)
                                        .with_easing(motion::ease_standard),
                                    move |el, t| {
                                        el.h(px(CHART * ui::share(minutes.into(), top.into()) * t))
                                    },
                                ),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(if now { p.text } else { p.text_muted })
                        .when(now, |day| day.font_weight(FontWeight::SEMIBOLD))
                        .child(short),
                )
        });
    let billable = duration_text(week.billable);
    let percent = progress_percent(week.billable, week.total);
    div()
        .id("hours-by-day")
        .role(Role::Group)
        .aria_label("Hours by day")
        .w_full()
        .max_w(px(520.))
        .child(
            card(Some("Hours by day"), p)
                .child(div().pt(px(8.)).flex().gap(px(8.)).children(bars))
                .child(
                    div()
                        .id("billable")
                        .role(Role::Label)
                        .aria_label(format!("Billable, {billable}, {percent}%"))
                        .mt(px(8.))
                        .pt(px(12.))
                        .border_t_1()
                        .border_color(p.card_border)
                        .flex()
                        .justify_between()
                        .text_size(px(12.5))
                        .child(div().text_color(p.text_muted).child("Billable"))
                        .child(
                            div()
                                .font_family(theme::MONO)
                                .font_features(theme::tabular())
                                .child(format!("{billable} · {percent}%")),
                        ),
                ),
        )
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
                .child("New issue"),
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
        .when_some(line.progress, |row, percent| {
            row.child(div().w(px(160.)).flex_none().child(ui::meter(
                &[(f32::from(percent) / 100., colour)], p)))
            .child(
                div()
                    .w(px(40.))
                    .flex_none()
                    .font_family(theme::MONO)
                    .text_size(px(11.5))
                    .text_color(p.text_muted)
                    .child(format!("{percent}%")),
            )
        })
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
