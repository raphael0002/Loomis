//! Home, the Dashboard (`design/v3/source/Dashboard.dc.html`): the week's figures, Up next,
//! Waiting on you, the team's trend, my hours and the projects. `mine.rs` owns the screen and its focus.
pub(super) mod hours;
mod trend;
mod waiting;

use std::{cmp::Ordering, collections::HashMap};

use crate::scale::px;
use crate::theme::wave::zone;
use domain::{
    Day, FocusRange, HomeCounts, IssueId, Money, ProjectId, Standing, WEEK_TARGET_MINUTES,
    WeekHours, WorkflowStateId, home_counts, logged_text, nearest_percent, next_milestone,
    standing, timesheet, week_hours, weekly_sums,
};
use gpui_kit::{
    AnyElement, BoxShadow, Div, Entity, FocusHandle, Focusable, FontWeight, Rgba, Role,
    SharedString, Stateful, Subscription, Window,
    component::{
        input::{Input, InputEvent, InputState},
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    relative, transparent_black,
};

use super::{
    OpenReports, Workspace,
    budget::hours_text,
    mine::{
        Kind, Target,
        task::{Fit, Subs, lines, mine, subs_of},
    },
    planning::{self, date_text, today},
    project_header::{self, avatar_slots},
    reports,
    sprints::kit::Person,
    team,
};
use crate::{
    components::{
        charts::{THIN, trend as sparks},
        segmented::{self, Size},
    },
    icons::Icon,
    motion, theme, ui,
    ui::tokens,
};

/// Budget used across projects, as the strip's third cell shows it.
pub(super) struct BudgetUsed {
    /// "$45,510", or hours when the money stays hidden.
    pub(super) spent: String,
    pub(super) percent: u32,
    /// "$78,000".
    pub(super) of: String,
    pub(super) share: f32,
}

/// Up next's tabs, in order: the range, its name and its selector's end.
const RANGES: [(FocusRange, &str, &str); 3] = [
    (FocusRange::Today, "Today", "today"),
    (FocusRange::Week, "This week", "week"),
    (FocusRange::Overdue, "Overdue", "overdue"),
];

/// What Home keeps while it is open.
pub(super) struct Home {
    /// The Up next tab, and the three tab stops.
    range: FocusRange,
    tabs: [FocusHandle; 3],
    /// What the team's trend shows, and its three tab stops.
    measure: trend::Measure,
    measures: [FocusHandle; 3],
    /// Up next's field, "Add a task for today".
    add: Entity<InputState>,
    /// The reply being written in Waiting on you.
    reply: Option<waiting::Reply>,
    /// The status each task had when last listed open: one finished meanwhile stays listed, and
    /// can go back to it.
    listed: HashMap<IssueId, WorkflowStateId>,
    _events: Subscription,
}

/// One row of Projects.
struct ProjectLine {
    id: ProjectId,
    name: String,
    /// The project's colour, as stored.
    colour: String,
    standing: Option<Standing>,
    budget: Option<u32>,
    /// Whether this user sees budgets.
    budgets: bool,
    /// "$17,400 of $25,000", or hours when the money stays hidden.
    spent: Option<String>,
    /// Tasks finished in each of the last eight weeks, once its report is in.
    finished: Option<Vec<u32>>,
    /// Its first members, each with their name and role in words.
    team: Vec<(Person, SharedString)>,
    /// "Beta · Dec 18", "No upcoming dates" or "No dates set".
    next: String,
}

impl ProjectLine {
    /// "Website, Over budget, 150% of budget, No dates set".
    fn label(&self) -> String {
        let mut parts = vec![self.name.clone()];
        parts.extend(self.standing.map(|s| standing_text(s).to_owned()));
        if self.budgets {
            parts.push(
                self.budget
                    .map_or_else(|| "no budget".to_owned(), |p| format!("{p}% of budget")),
            );
        }
        let week = self.finished.as_ref().and_then(|weeks| weeks.last());
        parts.extend(week.map(|n| format!("{} finished this week", tasks_text(*n))));
        parts.push(self.next.clone());
        parts.join(", ")
    }
}

/// What Up next and the strip say of my tasks.
struct Tasks {
    /// Under the open tab, earliest due first.
    rows: Vec<IssueId>,
    /// Each shown open task's status now.
    open: Vec<(IssueId, WorkflowStateId)>,
    /// Open tasks under each tab, in [`RANGES`] order.
    tabs: [usize; 3],
    counts: HomeCounts,
}

/// The pill's words (`Dashboard.dc.html:200`).
fn standing_text(standing: Standing) -> &'static str {
    match standing {
        Standing::OnTrack => "On track",
        Standing::AtRisk => "At risk",
        Standing::OffTrack => "Off track",
        Standing::OverBudget => "Over budget",
    }
}

/// "Good evening, Ada" and "Saturday, December 12", on the clock `today()` reads; the first name
/// only (`Dashboard.dc.html:98-99`).
fn greeting(name: &str) -> (String, String) {
    let now = planning::now();
    let part = match now.hour() {
        0..12 => "Good morning",
        12..18 => "Good afternoon",
        _ => "Good evening",
    };
    let hello = match name.split_whitespace().next() {
        Some(first) => format!("{part}, {first}"),
        None => part.to_owned(),
    };
    (hello, now.strftime("%A, %B %-d").to_string())
}

/// How much of the page fits beside the sidebar.
pub(super) fn fit(this: &Workspace, window: &Window) -> Fit {
    let sidebar = if this.folded() { 68. } else { this.width };
    let page = crate::scale::design(window.viewport_size().width) - sidebar;
    Fit {
        wide: page > 900.,
        snug: page > 780.,
        full: page > 720.,
    }
}

/// A card's title, 15 px semibold.
fn title(text: &'static str, page: &tokens::PageColors) -> Div {
    div()
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .child(text)
}

/// What a card's title means, under it.
fn subtitle(text: impl Into<SharedString>, page: &tokens::PageColors) -> Div {
    div()
        .text_size(px(12.5))
        .line_height(px(17.))
        .text_color(page.mu)
        .child(text.into())
}

/// A card's top line: 13 14 `below` 16 around a 30 px row, the title first and the rest at its end.
fn head(below: f32) -> Div {
    div()
        .pt(px(13.))
        .pr(px(14.))
        .pb(px(below))
        .pl(px(16.))
        .min_h(px(43. + below))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_x(px(12.))
        .gap_y(px(8.))
}

/// One of the page's cards, read as `label`.
fn card(
    id: &'static str,
    label: impl Into<SharedString>,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(label)
        .min_w_0()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
}

/// What a card says with nothing to list (`Dashboard.dc.html:118, 134`).
pub(super) fn empty(
    id: &'static str,
    title: &'static str,
    text: &'static str,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(format!("{title}. {text}"))
        .py(px(44.))
        .px(px(20.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.))
        .text_center()
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(title),
        )
        .child(div().text_size(px(13.)).text_color(page.mu).child(text))
}

/// A card header's quiet button, "View reports" or "Open inbox".
fn quiet(id: &'static str, text: &'static str, page: &tokens::PageColors) -> Stateful<Div> {
    let hov = page.hov;
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(text)
        .tab_index(0)
        .flex_none()
        .h(px(30.))
        .px(px(9.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .hover(move |button| button.bg(hov))
        .flex()
        .items_center()
        .cursor_pointer()
        .text_size(px(13.))
        .text_color(page.tx3)
        .child(text)
}

/// A 28 px button in a card: `pri` when `main`, else outlined. The caller adds its text.
fn button(id: String, label: String, main: bool, page: &tokens::PageColors) -> Stateful<Div> {
    let selector = id.clone();
    let (hov, edge) = (page.hov, if main { page.pri } else { page.b2 });
    div()
        .id(SharedString::from(id))
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .flex_none()
        .h(px(28.))
        .px(px(if main { 9. } else { 10. }))
        .rounded(px(8.))
        .border_1()
        .border_color(edge)
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .flex()
        .items_center()
        .cursor_pointer()
        .whitespace_nowrap()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .map(|button| {
            if main {
                button
                    .bg(page.pri)
                    .text_color(page.onpri)
                    .hover(|button| button.opacity(0.88))
            } else {
                button
                    .bg(page.card)
                    .text_color(page.tx)
                    .hover(move |button| button.bg(hov))
            }
        })
}

/// A field's frame: `acc` with a soft 3 px glow while focused, else `resting`
/// (`.fw:focus-within`, `Dashboard.dc.html:44`).
pub(super) fn glow(
    field: Div,
    focused: bool,
    resting: impl Into<gpui_kit::Hsla>,
    page: &tokens::PageColors,
) -> Div {
    if focused {
        field.border_color(page.acc).shadow(vec![
            BoxShadow::new(px(0.), px(0.), tokens::FOCUS_RING.opacity(0.15).into())
                .spread_radius(px(3.)),
        ])
    } else {
        field.border_color(resting)
    }
}

/// Figures side by side in one frame.
pub(super) fn strip(
    id: &'static str,
    label: &'static str,
    figures: Vec<Stateful<Div>>,
    p: &theme::Palette,
) -> Stateful<Div> {
    ui::strip(id, p)
        .role(Role::Group)
        .aria_label(label)
        // Clipped boxes may shrink to nothing in the scrolling column; this one keeps its height.
        .flex_none()
        .children(figures)
}

/// "1 task", "3 tasks".
pub(super) fn tasks_text(n: u32) -> String {
    if n == 1 {
        "1 task".to_owned()
    } else {
        format!("{n} tasks")
    }
}

/// "2 overdue" in red, or "None overdue".
pub(super) fn overdue_note(overdue: u32, page: &tokens::PageColors) -> (String, Rgba) {
    if overdue == 0 {
        ("None overdue".to_owned(), page.mu)
    } else {
        (format!("{overdue} overdue"), page.bad_fg)
    }
}

/// The team's tasks this week against the week before, where the server tells them.
fn team_finished(trend: &trend::Trend, thin: bool, p: &theme::Palette) -> Option<Stateful<Div>> {
    let page = tokens::page(p.mode);
    let waits = |why: &str| ("\u{2013}".to_owned(), (why.to_owned(), page.mu), None);
    let (value, detail, spark) = match trend {
        trend::Trend::Hidden => return None,
        trend::Trend::Loading => waits("Loading"),
        trend::Trend::Offline => waits("Offline"),
        trend::Trend::Ready(team) => {
            let now = team.tasks.last().copied().unwrap_or(0);
            let was = team.tasks.iter().rev().nth(1).copied().unwrap_or(0);
            let detail = match now.cmp(&was) {
                Ordering::Greater => (format!("+{} on last week", now - was), page.ok_fg),
                Ordering::Less => (format!("\u{2212}{} on last week", was - now), page.mu),
                Ordering::Equal => ("Same as last week".to_owned(), page.mu),
            };
            let weeks: Vec<i64> = team.tasks.iter().map(|n| (*n).into()).collect();
            let spark = spark("home-spark-team", &weeks, tokens::MARK_DONE, thin);
            (tasks_text(now), detail, spark)
        }
    };
    Some(ui::stat_trend("Team finished", value, detail, spark, p))
}

/// A strip figure's small trend; a phone's width has no room for it.
fn spark(id: &str, weeks: &[i64], ink: Rgba, thin: bool) -> Option<AnyElement> {
    sparks::trend(id.to_owned(), weeks, 34., ink).filter(|_| !thin)
}

/// Hours, what is due, budget used when one is set, and what the team finished
/// (`Dashboard.dc.html:105-109, 323`).
fn figures(
    (hours, logged_weeks): (&WeekHours, &[i64]),
    counts: HomeCounts,
    budget: Option<BudgetUsed>,
    (trend, thin): (&trend::Trend, bool),
    p: &theme::Palette,
) -> Vec<Stateful<Div>> {
    let page = tokens::page(p.mode);
    let coming = counts.soon.saturating_sub(counts.overdue);
    let logged = format!(
        "{}% of {}h",
        nearest_percent(hours.total.into(), WEEK_TARGET_MINUTES.into()),
        WEEK_TARGET_MINUTES / 60
    );
    let late = ui::share(counts.overdue.into(), 6);
    let soon = ui::share(coming.into(), 6);
    let mut cells = vec![
        ui::stat_trend(
            "Logged this week",
            logged_text(hours.total),
            (logged, page.mu),
            spark("home-spark-logged", logged_weeks, page.acc, thin),
            p,
        ),
        ui::stat(
            "Due in the next 3 days",
            tasks_text(counts.soon),
            overdue_note(counts.overdue, &page),
            ui::meter(&[(late, tokens::MARK_LATE), (soon, tokens::MARK_DOING)], p),
            p,
        ),
    ];
    cells.extend(budget.map(|budget| {
        let detail = (format!("{}% of {}", budget.percent, budget.of), page.mu);
        if let Some(money) = trend.team().and_then(|team| team.money.as_ref()) {
            let ink = tokens::money_series(p.mode);
            let spark = spark("home-spark-budget", &money.weekly, ink, thin);
            ui::stat_trend("Budget used", budget.spent, detail, spark, p)
        } else {
            let track = ui::meter(&[(budget.share, page.tx2)], p);
            ui::stat("Budget used", budget.spent, detail, track, p)
        }
    }));
    cells.extend(team_finished(trend, thin, p));
    cells
}

/// The date over the greeting, then Log time and New task (`Dashboard.dc.html:98-104`).
fn header(name: &str, p: &theme::Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let (hello, date) = greeting(name);
    let hov = page.hov;
    let log = div()
        .id("home-log-time")
        .debug_selector(|| "home-log-time".to_owned())
        .role(Role::Button)
        .aria_label("Log time")
        .tab_index(0)
        .h(px(36.))
        .px(px(12.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .hover(move |button| button.bg(hov))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .flex()
        .items_center()
        .gap(px(7.))
        .cursor_pointer()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.tx)
        .on_click(cx.listener(|this, _, window, cx| this.open_timesheet(window, cx)))
        .child(ui::icon(Icon::Clock, 15., page.tx))
        .child("Log time");
    let new = div()
        .id("home-new-issue")
        .debug_selector(|| "home-new-issue".to_owned())
        .role(Role::Button)
        .aria_label("New task")
        .tab_index(0)
        .h(px(36.))
        .px(px(13.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.pri)
        .bg(page.pri)
        .hover(|button| button.opacity(0.88))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .flex()
        .items_center()
        .gap(px(7.))
        .cursor_pointer()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.onpri)
        .on_click(cx.listener(|this, _, window, cx| this.focus_add(window, cx)))
        .child(ui::icon(Icon::Plus, 14., page.onpri))
        .child("New task");
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap_x(px(16.))
        .gap_y(px(12.))
        .child(
            div()
                .flex_1()
                .min_w(px(240.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().text_size(px(13.)).text_color(page.tx2).child(date))
                .child(heading(hello, &page)),
        )
        .child(div().flex().gap(px(10.)).child(log).child(new))
}

/// The page's `h1`.
pub(super) fn heading(text: String, page: &tokens::PageColors) -> Stateful<Div> {
    div()
        .id("mine-title")
        .role(Role::Heading)
        .aria_label(text.clone())
        .text_size(px(24.))
        .line_height(px(30.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .child(text)
}

/// Up next's tabs with their counts.
fn tabs(
    home: &Home,
    counts: [usize; 3],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    segmented::track("focus-range", "Up next", Size::Large, p.mode).children(
        RANGES
            .into_iter()
            .zip(counts)
            .zip(&home.tabs)
            .map(|(((at, name, end), count), focus)| {
                segmented::tab(
                    SharedString::from(format!("focus-tab-{end}")),
                    format!("{name}, {count}"),
                    at == home.range,
                    focus,
                    Size::Large,
                    p.mode,
                )
                .h(px(28.))
                .px(px(12.))
                .gap(px(7.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(home) = this.home_mut() {
                        home.range = at;
                    }
                    cx.notify();
                }))
                .child(name)
                .child(
                    div()
                        .font_features(theme::tabular())
                        .font_weight(FontWeight::NORMAL)
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(count.to_string()),
                )
            }),
    )
}

/// The field under Up next's title; Add shows once something is typed.
fn add_row(
    add: &Entity<InputState>,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let state = add.read(cx);
    let focused = state.focus_handle(cx).is_focused(window);
    let typed = !state.value().trim().is_empty();
    div()
        .h(px(44.))
        .pr(px(14.))
        .pl(px(15.))
        .flex()
        .items_center()
        .gap(px(10.))
        .border_t_1()
        .map(|row| {
            // The bottom line is clear at rest; without focus it is simply not drawn.
            if focused {
                row.border_b_1()
            } else {
                row.pb(px(1.))
            }
        })
        .map(|row| glow(row, focused, page.line, &page))
        .child(ui::icon(Icon::PlusSmall, 16., page.mu))
        .child(
            div().flex_1().min_w_0().child(
                Input::new(add)
                    .aria_label("Add a task for today")
                    .appearance(false)
                    .p_0()
                    .text_size(px(13.5)),
            ),
        )
        .when(typed, |row| {
            row.child(
                button("home-add".to_owned(), "Add task".to_owned(), true, &page)
                    .on_click(cx.listener(|this, _, window, cx| this.add_today(window, cx)))
                    .child("Add"),
            )
        })
}

/// Up next: its tabs, the field, the rows, and the way to My tasks (`Dashboard.dc.html:112-119`).
fn up_next(
    (ids, counts, subs): (Vec<IssueId>, [usize; 3], Subs),
    home: &Home,
    fit: Fit,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (none, hov) = (ids.is_empty(), page.hov);
    card("home-focus", "Up next", &page)
        .child(
            head(12.)
                .child(title("Up next", &page))
                .child(tabs(home, counts, p, cx)),
        )
        .child(add_row(&home.add, p, window, cx))
        .child(
            div()
                .id("focus-list")
                .role(Role::List)
                .aria_label("Up next")
                .child(lines(ids, fit, false, subs, cx)),
        )
        .when(none, |card| {
            card.child(empty(
                "mine-empty",
                "All clear",
                "Nothing left in this list. Nice work.",
                &page,
            ))
        })
        .child(
            div()
                .id("home-all-tasks")
                .debug_selector(|| "home-all-tasks".to_owned())
                .role(Role::Button)
                .aria_label("See all my tasks")
                .tab_index(0)
                .h(px(40.))
                .rounded_b(px(13.))
                .border_1()
                .border_color(transparent_black())
                .focus_visible(|link| link.border_color(tokens::FOCUS_RING))
                .hover(move |link| link.bg(hov))
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(page.tx3)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_mine(Kind::MyIssues, window, cx);
                }))
                // The rule above, apart from the frame that turns into the focus ring.
                .child(
                    div()
                        .absolute()
                        .top(px(-1.))
                        .left(px(-1.))
                        .right(px(-1.))
                        .h(px(1.))
                        .bg(page.line),
                )
                .child("See all my tasks")
                .child(ui::icon(Icon::ArrowRight, 13., page.tx3)),
        )
}

/// The table's columns as shares of its width; the last three leave a narrow page
/// (`Dashboard.dc.html:168`).
const COLUMNS: [(&str, f32); 6] = [
    ("Project", 21.),
    ("Health", 12.),
    ("Budget", 21.),
    ("Finished a week", 15.),
    ("Team", 12.),
    ("Next milestone", 19.),
];

/// Column `at`, as wide as its share of those shown: 10 px at its sides, 16 at the table's, one of
/// them the row's own frame.
fn column(at: usize, fit: Fit) -> Div {
    let shown = if fit.full { COLUMNS.len() } else { 3 };
    let total: f32 = COLUMNS[..shown].iter().map(|(_, share)| share).sum();
    div()
        .w(relative(COLUMNS[at].1 / total))
        .flex_none()
        .min_w_0()
        .pl(px(if at == 0 { 15. } else { 10. }))
        .pr(px(if at + 1 == shown { 15. } else { 10. }))
        .flex()
        .items_center()
}

/// Projects: a row for every live project, with a way to Reports (`Dashboard.dc.html:121-125`).
fn projects_card(rows: Vec<AnyElement>, fit: Fit, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let shown = if fit.full { COLUMNS.len() } else { 3 };
    card("home-projects", "Projects", &page)
        .child(
            head(6.).child(title("Projects", &page)).child(
                quiet("home-view-reports", "View reports", &page)
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenReports), cx)),
            ),
        )
        .child(
            div()
                .h(px(38.))
                .px(px(1.))
                .flex()
                .items_center()
                .border_b_1()
                .border_color(page.line)
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.mu)
                .whitespace_nowrap()
                .children(
                    COLUMNS
                        .iter()
                        .enumerate()
                        .take(shown)
                        .map(|(at, (name, _))| {
                            column(at, fit)
                                .when(at == 5, Styled::justify_end)
                                .child(*name)
                        }),
                ),
        )
        .child(
            div()
                .id("home-project-rows")
                .role(Role::List)
                .aria_label("Projects")
                .children(rows),
        )
}

/// The Health cell's pill, a dot and its words.
fn pill(standing: Standing, page: &tokens::PageColors) -> Div {
    let (fill, ink) = match standing {
        Standing::OnTrack => (page.ok_bg, page.ok_fg),
        Standing::AtRisk => (page.warn_bg, page.warn_fg),
        Standing::OffTrack | Standing::OverBudget => (page.bad_bg, page.bad_fg),
    };
    div()
        .flex_none()
        .h(px(24.))
        .px(px(9.))
        .rounded_full()
        .bg(fill)
        .flex()
        .items_center()
        .gap(px(6.))
        .whitespace_nowrap()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .child(div().size(px(6.)).rounded_full().bg(ink))
        .child(standing_text(standing))
}

/// The Budget cell: the share used, and its percent with the amounts in a tooltip.
fn budget_cell(line: &ProjectLine, page: &tokens::PageColors) -> Option<Div> {
    let percent = line.budget?;
    let (fill, ink) = if percent > 100 {
        (tokens::MARK_LATE, page.bad_fg)
    } else if line.standing == Some(Standing::AtRisk) {
        (tokens::MARK_DOING, page.tx2)
    } else {
        (page.tx2, page.tx2)
    };
    let spent = line.spent.clone().unwrap_or_default();
    Some(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(40.))
                    .h(px(6.))
                    .rounded(px(3.))
                    .bg(page.track)
                    .child(
                        div()
                            .h_full()
                            .rounded(px(3.))
                            .bg(fill)
                            .w(relative(ui::share(percent.min(100).into(), 100))),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("home-budget-{}", line.id)))
                    .w(px(40.))
                    .flex_none()
                    .font_features(theme::tabular())
                    .text_size(px(12.5))
                    .text_color(ink)
                    .tooltip(move |window, cx| Tooltip::new(spent.clone()).build(window, cx))
                    .child(format!("{percent}%")),
            ),
    )
}

/// The Finished a week cell: eight weeks as a small line, then this week's.
fn finished_cell(line: &ProjectLine, p: &theme::Palette) -> Option<Div> {
    let weeks = line.finished.as_ref()?;
    let now = weeks.last()?;
    let ink = tokens::series(theme::hex(&line.colour, p.accent), p.mode);
    let values: Vec<i64> = weeks.iter().map(|n| (*n).into()).collect();
    let spark = sparks::trend(format!("home-spark-{}", line.id), &values, 26., ink);
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().w(px(76.)).h(px(26.)).children(spark))
            .child(
                div()
                    .font_features(theme::tabular())
                    .text_size(px(12.5))
                    .text_color(tokens::page(p.mode).tx2)
                    .child(now.to_string()),
            ),
    )
}

/// The Team cell. A press on a face opens the project's board with that person's tasks.
fn faces(line: &ProjectLine, p: &theme::Palette, cx: &mut Context<Workspace>) -> Div {
    let look = team::Look {
        size: 22.,
        text: 8.4,
        ring: tokens::page(p.mode).card,
    };
    let project = line.id;
    team::faces(
        &format!("home-face-{project}").into(),
        &line.team,
        &[],
        &look,
        |person, face| {
            let user = person.user;
            face.cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    // The row under it opens the project as it was left.
                    cx.stop_propagation();
                    this.show_team_person(project, user, window, cx);
                }))
        },
        p,
    )
}

/// One project: name, health, budget used, trend, team and next milestone. Enter or a click opens it.
fn project_row(
    line: &ProjectLine,
    focus: &FocusHandle,
    last: bool,
    fit: Fit,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let (target, rule) = (Target::Project(line.id), page.b4);
    let row = div()
        .id(SharedString::from(format!("mine-project-{}", line.id)))
        .role(Role::ListItem)
        .aria_label(line.label())
        .track_focus(focus)
        .size_full()
        .when(last, |row| row.rounded_b(px(13.)))
        // The clear frame turns into the focus ring.
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .hover(move |row| row.bg(page.row_hov_card))
        .flex()
        .cursor_pointer()
        .text_size(px(13.))
        .on_click(cx.listener(move |this, _, window, cx| this.open_line(target, window, cx)))
        .child(
            column(0, fit)
                .gap(px(9.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(
                    div()
                        .flex_none()
                        .size(px(8.))
                        .rounded_full()
                        .bg(tokens::series(theme::hex(&line.colour, p.accent), p.mode)),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("mine-project-name-{}", line.id)))
                        .min_w_0()
                        .truncate()
                        .hover(move |name| name.underline().text_decoration_color(rule))
                        .child(line.name.clone()),
                ),
        )
        .child(column(1, fit).children(line.standing.map(|standing| pill(standing, &page))))
        .child(column(2, fit).children(budget_cell(line, &page)))
        .when(fit.full, |row| {
            row.child(column(3, fit).children(finished_cell(line, p)))
                .child(column(4, fit).child(faces(line, p, cx)))
                .child(
                    column(5, fit).justify_end().text_color(page.tx3).child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(line.next.clone()),
                    ),
                )
        });
    div()
        .h(px(52.))
        .when(!last, |row| row.border_b_1().border_color(page.line))
        .child(row)
        .into_any_element()
}

impl Home {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let add = cx.new(|cx| InputState::new(window, cx).placeholder("Add a task for today"));
        let events = cx.subscribe_in(&add, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.add_today(window, cx),
            // Add comes and goes with the text, the frame's colour with focus.
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
        });
        Self {
            range: FocusRange::default(),
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            measure: trend::Measure::default(),
            measures: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            add,
            reply: None,
            listed: HashMap::new(),
            _events: events,
        }
    }
}

impl Workspace {
    pub(super) fn home(&self) -> Option<&Home> {
        self.mine.as_ref()?.home.as_ref()
    }

    pub(super) fn home_mut(&mut self) -> Option<&mut Home> {
        self.mine.as_mut()?.home.as_mut()
    }

    /// The status `id` had when Home last listed it open.
    pub(super) fn listed_as(&self, id: IssueId) -> Option<WorkflowStateId> {
        self.home()?.listed.get(&id).copied()
    }

    /// Esc on Home: an open reply goes first, then focus leaves the add field. False when
    /// neither was the case, so the page may close.
    pub(super) fn leave_home_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let adding = self
            .home()
            .is_some_and(|home| home.add.read(cx).focus_handle(cx).is_focused(window));
        let left = self.close_reply(cx) || adding;
        if left {
            self.focus_mine(window, cx);
        }
        left
    }

    /// New task: the caret goes to Up next's field, if there is a project to add to.
    fn focus_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.task_project().is_none() {
            return self.no_task_project(cx);
        }
        if let Some(add) = self.home().map(|home| home.add.clone()) {
            add.update(cx, |state, cx| state.focus(window, cx));
        }
    }

    /// Enter or Add: what was typed becomes a task of mine due today, and the field is ready for
    /// the next.
    fn add_today(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(add) = self.home().map(|home| home.add.clone()) else {
            return;
        };
        let Some(project) = self.task_project() else {
            return self.no_task_project(cx);
        };
        let typed = add.read(cx).value();
        if let Some(title) = self.add_task(&typed, project, Some(today()), cx) {
            add.update(cx, |state, cx| {
                state.set_value("", window, cx);
                state.focus(window, cx);
            });
            self.show_toast(format!("“{title}” added for today"), cx);
        }
    }

    /// My tasks under the open tab, and the figures over all of them.
    fn home_tasks(&self) -> Option<Tasks> {
        let home = self.home()?;
        let today = today();
        let model = self.engine.model();
        let all = mine(&model);
        let tabs = RANGES.map(|(range, ..)| {
            all.iter()
                .filter(|o| o.is_open() && range.holds(o.issue.due, today))
                .count()
        });
        let mut picked: Vec<_> = all
            .iter()
            .filter(|o| o.is_open() || home.listed.contains_key(&o.issue.id))
            .filter(|o| home.range.holds(o.issue.due, today))
            .collect();
        picked.sort_by_key(|o| (o.issue.due, &o.project.key, o.issue.number));
        let dues: Vec<_> = all
            .iter()
            .map(|o| (o.state.category, o.issue.due))
            .collect();
        Some(Tasks {
            rows: picked.iter().map(|o| o.issue.id).collect(),
            open: picked
                .iter()
                .filter(|o| o.is_open())
                .map(|o| (o.issue.id, o.state.id))
                .collect(),
            tabs,
            counts: home_counts(&dues, today),
        })
    }

    /// Each live project: its standing, budget used, members and next milestone.
    fn project_lines(&self) -> Vec<ProjectLine> {
        let model = self.engine.model();
        let slots = avatar_slots(&model);
        let currency = model.currency().filter(|_| model.finance());
        let today = today();
        let mut projects: Vec<_> = model.projects().filter(|p| !p.archived).collect();
        projects.sort_by(|a, b| a.name.cmp(&b.name).then(a.key.cmp(&b.key)));
        projects
            .into_iter()
            .map(|project| {
                let used = reports::spend(&model, project.id, currency);
                let budget = used.budget_percent();
                let spent = match (currency, used.money_budget, used.hours_budget) {
                    (Some(currency), Some(of), _) if of > 0 => Some(format!(
                        "{} of {}",
                        Money::new(used.cost, currency).short(),
                        Money::new(of, currency).short()
                    )),
                    (_, _, Some(of)) => Some(format!(
                        "{} of {}",
                        hours_text(used.minutes),
                        hours_text(of)
                    )),
                    _ => None,
                };
                let team = team::people(&model, &slots, project.id).into_iter();
                ProjectLine {
                    id: project.id,
                    name: project.name.clone(),
                    colour: project.color.clone(),
                    standing: standing(project_header::project_health(&model, project.id), budget),
                    budget,
                    budgets: model.budgets(),
                    spent,
                    finished: trend::finished(&model, project.id),
                    team: team.take(team::FACES).map(team::named).collect(),
                    next: next_text(&model, project.id, today),
                }
            })
            .collect()
    }

    /// Home's rows in the order J and K walk them: tasks, then projects.
    pub(super) fn home_order(&self) -> Vec<Target> {
        let tasks = self.home_tasks().map_or_else(Vec::new, |tasks| tasks.rows);
        order(&tasks, &self.project_lines())
    }

    /// My name, this week's hours, and the minutes of each of the last eight weeks.
    fn home_week(&self) -> (String, WeekHours, Vec<i64>) {
        let model = self.engine.model();
        let me = model
            .member(model.me())
            .map_or_else(String::new, |member| member.name.clone());
        let entries: Vec<(Day, u16, bool)> = model
            .my_entries()
            .map(|e| (e.day, e.minutes, e.billable))
            .collect();
        let week = week_hours(&entries, today());
        let days: Vec<(Day, u32)> = entries.iter().map(|e| (e.0, e.1.into())).collect();
        let weeks = weekly_sums(&days, week.monday.plus(6), trend::WEEKS);
        (me, week, weeks.into_iter().map(i64::from).collect())
    }

    /// My hours in the week from `monday`, by project, the one with the most first.
    pub(super) fn hours_by_project(&self, monday: Day, p: &theme::Palette) -> Vec<hours::Spent> {
        let model = self.engine.model();
        let entries: Vec<(ProjectId, Day, u16, bool)> = model
            .my_entries()
            .map(|e| (e.project, e.day, e.minutes, e.billable))
            .collect();
        let mut rows = timesheet(&entries, monday);
        rows.sort_by_key(|row| std::cmp::Reverse(row.total));
        rows.into_iter()
            .map(|row| {
                let project = model.project(row.key);
                hours::Spent {
                    name: project.map_or_else(
                        || SharedString::from("A project you left"),
                        |project| project.name.clone().into(),
                    ),
                    ink: project.map_or(tokens::page(p.mode).mu2, |project| {
                        tokens::series(theme::hex(&project.color, p.accent), p.mode)
                    }),
                    days: row.days,
                }
            })
            .collect()
    }
}

fn order(tasks: &[IssueId], projects: &[ProjectLine]) -> Vec<Target> {
    tasks
        .iter()
        .map(|id| Target::Issue(*id))
        .chain(projects.iter().map(|line| Target::Project(line.id)))
        .collect()
}

/// `project`'s next milestone, or that it has none coming.
fn next_text(model: &client::Model, project: ProjectId, today: Day) -> String {
    let milestones = model.milestones(project);
    let targets: Vec<Option<Day>> = milestones.iter().map(|m| m.target).collect();
    match next_milestone(&targets, today).and_then(|at| Some((milestones.get(at)?, targets[at]?))) {
        Some((milestone, day)) => {
            // The next one within a year needs no year.
            let near = (0..365).contains(&(day.days() - today.days()));
            let day = date_text(day, if near { day } else { today });
            format!("{} · {day}", milestone.name)
        }
        None if targets.iter().any(Option::is_some) => "No upcoming dates".to_owned(),
        None => "No dates set".to_owned(),
    }
}

/// Home's page inside the screen's region.
pub(super) fn render(
    this: &mut Workspace,
    p: &theme::Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let fit = fit(this, window);
    let tasks = this.home_tasks()?;
    let projects = this.project_lines();
    let (me, hours, weeks) = this.home_week();
    let narrow = this.page_width(window) <= THIN;
    let trend = this.team_trend();
    let spent = this.hours_by_project(hours.monday, p);
    let budget = this.budget_used();
    let replying = this.home()?.reply.as_ref().map(|reply| reply.to);
    let waiting = this.waiting(waiting::LISTED, replying);
    let slots = avatar_slots(&this.engine.model());
    let subs = subs_of(&this.engine.model());
    let said = this.mention_said(window, cx);

    let screen = this.mine.as_mut()?;
    screen.settle(&order(&tasks.rows, &projects), window, cx);
    let last = projects.len().saturating_sub(1);
    let project_rows: Vec<AnyElement> = projects
        .iter()
        .enumerate()
        .map(|(at, line)| {
            let focus = screen.row_focus(Target::Project(line.id), cx);
            project_row(line, &focus, at == last, fit, p, cx)
        })
        .collect();
    let scroll = screen.scroll.clone();
    let home = screen.home.as_mut()?;
    home.listed.extend(tasks.open);

    let strip = zone("home-week", p, |p| {
        let figures = figures((&hours, &weeks), tasks.counts, budget, (&trend, narrow), p);
        strip("home-week", "Your week", figures, p)
    });
    let next = zone("home-next", p, |p| {
        up_next((tasks.rows, tasks.tabs, subs), home, fit, p, window, cx)
    });
    let reply = home.reply.as_ref().map(|reply| (reply, said.as_ref()));
    let waiting = zone("home-waiting", p, |p| {
        waiting::render(waiting, &slots, reply, p, window, cx)
    });
    let team = (!matches!(trend, trend::Trend::Hidden)).then(|| {
        zone("home-trend", p, |p| {
            let picked = (home.measure, &home.measures);
            trend::render(&trend, picked, narrow, p, window, cx)
        })
    });
    let week = zone("home-hours", p, |p| {
        hours::render(&hours, &spent, p, window, cx)
    });
    let next = motion::rise_over("home-in-next", next, 0, 300);
    let waiting = motion::rise_over("home-in-waiting", waiting, 30, 300);
    // Side by side, the shorter of the two cards stretches to the other.
    let week = motion::rise_over("home-in-hours", week, 90, 300).map_element(Styled::h_full);
    let trends = match team {
        Some(team) => {
            let team =
                motion::rise_over("home-in-trend", team, 60, 300).map_element(Styled::h_full);
            pair(team, week, fit.wide)
        }
        None => div().child(week),
    };
    let projects = (!project_rows.is_empty()).then(|| {
        let card = zone("home-projects", p, |p| projects_card(project_rows, fit, p));
        motion::rise_over("home-in-projects", card, 120, 300)
    });
    Some(
        page_column("mine-page", fit)
            .track_scroll(&scroll)
            .child(zone("home-header", p, |p| header(&me, p, cx)))
            .child(motion::rise_over("home-in-strip", strip, 0, 300))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(pair(next, waiting, fit.wide).items_start())
                    .child(trends)
                    .children(projects),
            )
            .into_any_element(),
    )
}

/// Two cards beside each other, the first almost twice as wide, or one over the other (`.g2`).
pub(super) fn pair(main: impl IntoElement, side: impl IntoElement, wide: bool) -> Div {
    let both = div().w_full().flex().gap(px(16.));
    if !wide {
        return both
            .flex_col()
            .child(div().w_full().child(main))
            .child(div().w_full().child(side));
    }
    let part = |grow| {
        div()
            .min_w_0()
            .flex_grow(grow)
            .flex_shrink(1.)
            .flex_basis(px(0.))
    };
    both.child(part(1.9).child(main))
        .child(part(1.).min_w(px(300.)).child(side))
}

/// The scrolling column a page's cards stack in (`.pg`): 22 28 40, or 16 16 32 when narrow.
pub(super) fn page_column(id: &'static str, fit: Fit) -> Stateful<Div> {
    let (top, side, bottom) = if fit.full {
        (22., 28., 40.)
    } else {
        (16., 16., 32.)
    };
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .pt(px(top))
        .px(px(side))
        .pb(px(bottom))
        .flex()
        .flex_col()
        .gap(px(18.))
}
