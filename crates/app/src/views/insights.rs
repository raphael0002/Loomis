//! Insights (Ctrl+Shift+I): how work moves through every project, or the picked one
//! (`Insights.dc.html`).
//! A strip of measures, each with its weekly chart, over the last 4 or 8 weeks; then its
//! tasks by status and how long each took. The older burn and sprint charts follow until their new
//! homes work (UX-06 ID4). D sets the project's
//! dates. The server works the figures out and `domain` the weekly measures; this file lays
//! them out.
use std::cmp::Ordering;

use crate::scale::px;
use client::{Insights as Loaded, InsightsOf};
use domain::{
    Action, Currency, Day, Money, ProjectId, Target, can, change, days_tenths, median_between,
    parse_dates, percentile, weekly_flow, weekly_medians, weekly_samples,
};
use gpui_kit::{
    Anchor, AnyElement, BoxShadow, ClickEvent, Div, FocusHandle, FontWeight, MouseDownEvent,
    PathBuilder, Pixels, Point, Rgba, Role, SharedString, Stateful, Window, anchored, canvas,
    deferred, div, point, prelude::*, relative,
};
use protocol::{Op, ProjectRow, Report};

use super::{
    NextIssue, OpenInsights, PreviousIssue, SetProjectDates, Workspace,
    budget::hours_text,
    panel::Aim,
    picker::{Picker, Typed},
    planning::{date_text, day_text, today},
};
use crate::{
    icons::Icon,
    motion, theme,
    ui::{self, tokens},
};

mod burn;
mod charts;
mod cycles;
mod stages;

use burn::{
    Chart, Tile, burn_chart, chart_element, cost_tile, frac, hours_tile, member_list, tenths_text,
    tile_element,
};

/// The picker's first row: every project this person reads.
const ALL: &str = "All projects";

fn scope(project: Option<ProjectId>) -> InsightsOf {
    project.map_or(InsightsOf::Workspace, InsightsOf::Project)
}

/// A project the picker offers: its id, name and colour.
type Pick = (ProjectId, String, String);

/// The weeks every measure keeps, whatever the period shows (`Insights.dc.html:282`).
const WEEKS: u16 = 8;
/// The recent half of the weeks, compared with the half before it.
const HALF: usize = WEEKS as usize / 2;
/// The last week's place.
const LAST: usize = WEEKS as usize - 1;

/// A change as the tile says it, with whether it is good news: `words` name a rise and a fall,
/// `rise_good` says which is good. No change reads as such, and is fine.
fn trend(
    before: u32,
    now: u32,
    (rise, fall): (&str, &str),
    rise_good: bool,
) -> Option<(String, bool)> {
    change(before.into(), now.into()).map(|c| {
        if c.percent == 0 {
            ("No change".to_owned(), true)
        } else if c.up {
            (rise.replace("{}", &c.percent.to_string()), rise_good)
        } else {
            (fall.replace("{}", &c.percent.to_string()), !rise_good)
        }
    })
}

/// The measure a tile picks for the weekly chart.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Metric {
    Finished,
    TimeToFinish,
    InProgress,
}

impl Metric {
    fn name(self) -> &'static str {
        match self {
            Self::Finished => "Tasks finished",
            Self::TimeToFinish => "Time to finish",
            Self::InProgress => "Work in progress",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Finished => "finished",
            Self::TimeToFinish => "time",
            Self::InProgress => "wip",
        }
    }

    /// The weekly chart's title and what it counts (`Insights.dc.html:199`).
    fn chart(self) -> (&'static str, &'static str) {
        match self {
            Self::Finished => (
                "Tasks finished each week",
                "Tasks that reached Done that week",
            ),
            Self::TimeToFinish => (
                "Days from start to done",
                "Middle value of the tasks finished that week",
            ),
            Self::InProgress => (
                "Tasks open at the same time",
                "Counted at the end of each week",
            ),
        }
    }

    /// A weekly value, in tenths, as the chart says it.
    fn value_text(self, tenths: Option<u32>) -> String {
        let Some(tenths) = tenths else {
            return "None".to_owned();
        };
        match self {
            Self::TimeToFinish => days_text(tenths),
            Self::Finished | Self::InProgress => tasks_text(tenths / 10),
        }
    }
}

fn tasks_text(n: u32) -> String {
    if n == 1 {
        "1 task".to_owned()
    } else {
        format!("{n} tasks")
    }
}

fn days_text(tenths: u32) -> String {
    if tenths == 10 {
        "1 day".to_owned()
    } else {
        format!("{} days", tenths_text(tenths))
    }
}

/// The charts whose parts answer to the pointer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    /// A bar of the weekly chart, by its place among the shown weeks.
    Week,
    /// A week of the tasks by status.
    Flow,
    /// A finished task.
    Dot,
}

impl Part {
    /// The place under the pointer, if it is in this chart.
    fn at(self, hov: Option<(Self, usize)>) -> Option<usize> {
        hov.and_then(|(part, at)| (part == self).then_some(at))
    }
}

/// A toolbar menu, by the place of its button.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Project,
    Period,
    Export,
}

impl Menu {
    fn at(self) -> usize {
        match self {
            Self::Project => 0,
            Self::Period => 1,
            Self::Export => 2,
        }
    }
}

pub(super) struct Screen {
    /// The screen itself, focused so its keys work.
    focus: FocusHandle,
    /// `None` for every project.
    project: Option<ProjectId>,
    /// 4 or 8.
    weeks: u16,
    metric: Metric,
    /// What is under the pointer in a chart.
    hov: Option<(Part, usize)>,
    menu: Option<Menu>,
    /// The open menu's rows.
    rows: Vec<FocusHandle>,
    /// Where a press outside closed the menu, so the same press on its button doesn't reopen it.
    closed_at: Option<Point<Pixels>>,
    /// Project, period and Export.
    buttons: [FocusHandle; 3],
    tiles: [FocusHandle; 3],
}

pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &OpenInsights, window, cx| {
        this.open_insights(window, cx);
    }))
    .on_action(cx.listener(|this, _: &SetProjectDates, window, cx| {
        this.open_dates(window, cx);
    }))
}

fn offer_dates(query: &str) -> Option<String> {
    let today = today();
    let dates = parse_dates(query, today).ok()?;
    Some(match (dates.start, dates.target) {
        (Some(start), Some(target)) => {
            format!(
                "From {} to {}",
                day_text(start, today),
                day_text(target, today)
            )
        }
        (None, Some(target)) => format!("Due {}", day_text(target, today)),
        (Some(start), None) => format!("Starts {}, no target", day_text(start, today)),
        (None, None) => "Clear the dates".to_owned(),
    })
}

/// One measure: its tile and its eight weeks.
struct Measure {
    metric: Metric,
    value: String,
    /// The change against the weeks before, and whether it is good news.
    change: Option<(String, bool)>,
    /// Eight weeks, oldest first, in tenths.
    weekly: Vec<Option<u32>>,
    /// Over the shown weeks, as the dashed line says it ("Average 4.9"), and its tenths.
    reference: Option<(String, u32)>,
}

/// The older content under the measures, until its new homes work.
struct Older {
    /// When the project runs.
    dates: String,
    tiles: Vec<Tile>,
    charts: Vec<Chart>,
    members: Option<Vec<String>>,
    cycle: Option<(Vec<Tile>, Vec<Chart>)>,
}

/// What the page draws from the report.
struct Ready {
    measures: Vec<Measure>,
    /// Finished, in progress or review, and to do in each shown week.
    flow: Vec<[u32; 3]>,
    /// Tasks finished in the shown weeks: the day, and the hours from start to done.
    done: Vec<(Day, u32)>,
    stages: stages::Stages,
    people: Vec<stages::Person>,
    /// With one project picked.
    older: Option<Older>,
}

impl Ready {
    fn new(
        (project, report): (Option<ProjectId>, &Report),
        weeks: u16,
        model: &client::Model,
        older: Option<Older>,
    ) -> Self {
        let flow: Vec<_> = report.flow.iter().map(|d| (d.day, d.counts)).collect();
        let since = report.today.plus(1 - 7 * i32::from(weeks));
        Self {
            measures: measures(report, weeks),
            flow: weekly_flow(&flow, &report.throughput, report.today, weeks),
            done: report
                .cycle
                .iter()
                .filter(|task| (since..=report.today).contains(&task.completed))
                .map(|task| (task.completed, task.hours))
                .collect(),
            stages: stages::stages(report, model),
            people: stages::people(project, model),
            older,
        }
    }
}

/// Everything the screen reads from the model, taken in one go.
struct Board {
    /// The picked project's.
    name: Option<String>,
    projects: Vec<Pick>,
    today: Day,
    /// Set once the report is in.
    ready: Option<Ready>,
    loading: bool,
}

/// The first day of each of the eight weeks, the last ending `today`.
fn week_starts(today: Day) -> Vec<Day> {
    (0..i32::from(WEEKS))
        .map(|w| today.plus(1 - 7 * (i32::from(WEEKS) - w)))
        .collect()
}

/// Tasks finished each week, in tenths, eight weeks ending today.
fn finished(report: &Report, weeks: u16) -> Measure {
    let recent = &report.throughput[report.throughput.len().saturating_sub(usize::from(WEEKS))..];
    let mut weekly: Vec<Option<u32>> = vec![Some(0); usize::from(WEEKS) - recent.len()];
    weekly.extend(recent.iter().map(|n| Some(n * 10)));
    let sum = |range: std::ops::Range<usize>| -> u32 { weekly[range].iter().flatten().sum() };
    let (before, now) = (sum(0..HALF), sum(HALF..LAST + 1));
    let shown_mean = sum(usize::from(WEEKS - weeks)..LAST + 1) / u32::from(weeks.max(1));
    Measure {
        metric: Metric::Finished,
        value: format!("{} a week", tenths_text(now / u32::from(WEEKS / 2))),
        change: trend(before, now, ("Up {}%", "Down {}%"), true),
        weekly,
        reference: Some((format!("Average {}", tenths_text(shown_mean)), shown_mean)),
    }
}

/// The middle time to finish each week, in tenths of a day; the halves and the shown span take
/// the middle of their own tasks, never an average of weekly medians.
fn time_to_finish(report: &Report, weeks: u16) -> Measure {
    let today = report.today;
    let points: Vec<(Day, u32)> = report
        .cycle
        .iter()
        .map(|p| (p.completed, p.hours))
        .collect();
    let weekly: Vec<Option<u32>> = weekly_medians(&points, today, WEEKS)
        .into_iter()
        .map(|h| h.map(days_tenths))
        .collect();
    let span = |from: Day, to: Day| median_between(&points, from, to);
    let half_days = 7 * i32::from(WEEKS / 2);
    let split = today.plus(1 - half_days);
    Measure {
        metric: Metric::TimeToFinish,
        value: weekly[LAST].map_or_else(|| "None yet".to_owned(), days_text),
        change: span(split.plus(-half_days), split.plus(-1))
            .zip(span(split, today))
            .and_then(|(before, now)| trend(before, now, ("{}% slower", "{}% faster"), false)),
        weekly,
        reference: span(today.plus(1 - 7 * i32::from(weeks)), today).map(|h| {
            let tenths = days_tenths(h);
            (format!("Median {}", tenths_text(tenths)), tenths)
        }),
    }
}

/// Tasks in progress at the end of each week, in tenths.
fn in_progress(report: &Report, weeks: u16) -> Measure {
    let started: Vec<(Day, u32)> = report.flow.iter().map(|d| (d.day, d.counts[2])).collect();
    let weekly: Vec<Option<u32>> = weekly_samples(&started, report.today, WEEKS)
        .into_iter()
        .map(|n| n.map(|n| n * 10))
        .collect();
    let count = |at: usize| weekly[at].map_or(0, |n| n / 10);
    let (now, before) = (count(LAST), count(LAST - 1));
    let shown: Vec<u32> = weekly[usize::from(WEEKS - weeks)..]
        .iter()
        .flatten()
        .copied()
        .collect();
    let mean = u32::try_from(shown.len())
        .ok()
        .filter(|n| *n > 0)
        .map(|n| shown.iter().sum::<u32>() / n);
    Measure {
        metric: Metric::InProgress,
        value: tasks_text(now),
        change: Some(match now.cmp(&before) {
            Ordering::Equal => ("Same as last week".to_owned(), true),
            Ordering::Less => (format!("{} fewer", before - now), true),
            Ordering::Greater => (format!("{} more", now - before), false),
        }),
        weekly,
        reference: mean.map(|m| (format!("Average {}", tenths_text(m)), m)),
    }
}

/// The three measures from the report, over the shown `weeks` (`Insights.dc.html:282-284`).
fn measures(report: &Report, weeks: u16) -> Vec<Measure> {
    vec![
        finished(report, weeks),
        time_to_finish(report, weeks),
        in_progress(report, weeks),
    ]
}

impl Workspace {
    /// What the open screen covers.
    pub(super) fn insights_of(&self) -> Option<InsightsOf> {
        self.insights.as_ref().map(|screen| scope(screen.project))
    }

    /// Keeps the report of `project`, or of all of them, loaded; the demo reads its own.
    fn watch_insights(&mut self, project: Option<ProjectId>, cx: &mut Context<Self>) {
        let scope = scope(project);
        #[cfg(not(feature = "demo"))]
        self.engine.open_insights(Some(scope));
        #[cfg(feature = "demo")]
        if let Err(error) = self
            .engine
            .open_seeded_insights(scope, include_str!("../../assets/demo/insights.json"))
        {
            self.show_toast(error.to_string(), cx);
        }
        #[cfg(not(feature = "demo"))]
        let _ = cx;
    }

    pub(super) fn open_insights(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast("Create a project first: press Ctrl+Shift+N.", cx);
        }
        self.close_people(window, cx);
        self.close_inbox(window, cx);
        self.close_budget(window, cx);
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        self.close_github(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_triage(window, cx);
        self.close_timeline(window, cx);
        if self.insights.is_none() {
            self.close_picker(window, cx);
            self.insights = Some(Screen {
                focus: cx.focus_handle(),
                project: None,
                weeks: WEEKS,
                metric: Metric::Finished,
                hov: None,
                menu: None,
                rows: Vec::new(),
                closed_at: None,
                buttons: [(); 3].map(|()| cx.focus_handle().tab_stop(true)),
                tiles: [(); 3].map(|()| cx.focus_handle().tab_stop(true)),
            });
            self.watch_insights(None, cx);
        }
        if let Some(screen) = &self.insights {
            screen.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// True if the screen was open; the issues come back and the report is dropped.
    pub(super) fn close_insights(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.insights.take().is_none() {
            return false;
        }
        self.engine.open_insights(None);
        self.focus.focus(window, cx);
        true
    }

    /// True if a toolbar menu was open; focus goes back to its button.
    pub(super) fn close_insights_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(screen) = &mut self.insights else {
            return false;
        };
        let Some(menu) = screen.menu.take() else {
            return false;
        };
        screen.rows.clear();
        screen.buttons[menu.at()].focus(window, cx);
        cx.notify();
        true
    }

    fn toggle_insights_menu(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        if self.insights.as_ref().is_some_and(|s| s.menu == Some(menu)) {
            self.close_insights_menu(window, cx);
            return;
        }
        let count = match menu {
            // "All projects" comes first.
            Menu::Project => self.insights_projects().len() + 1,
            Menu::Period => 2,
            Menu::Export => 1,
        };
        let Some(screen) = &mut self.insights else {
            return;
        };
        screen.menu = Some(menu);
        screen.closed_at = None;
        screen.rows = (0..count).map(|_| cx.focus_handle()).collect();
        if let Some(first) = screen.rows.first() {
            first.focus(window, cx);
        }
        cx.notify();
    }

    /// A toolbar button: opens its menu, or closes it, unless this same press already closed it.
    fn press_insights_button(
        &mut self,
        menu: Menu,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let closed = self.insights.as_mut().and_then(|s| s.closed_at.take());
        if let ClickEvent::Mouse(click) = event
            && closed == Some(click.down.position)
        {
            return;
        }
        self.toggle_insights_menu(menu, window, cx);
    }

    /// Down and Up walk the open menu's rows, round the ends.
    fn step_insights_menu(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(screen) = &self.insights else {
            return;
        };
        let count = screen.rows.len();
        if count == 0 {
            return;
        }
        let next = match screen.rows.iter().position(|row| row.is_focused(window)) {
            None => 0,
            Some(at) if forward => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
        };
        screen.rows[next].focus(window, cx);
    }

    /// The projects the picker offers: every open one this person reads, by name.
    fn insights_projects(&self) -> Vec<Pick> {
        let model = self.engine.model();
        let mut projects: Vec<_> = model
            .projects()
            .filter(|p| !p.archived)
            .map(|p| (p.id, p.name.clone(), p.color.clone()))
            .collect();
        projects.sort_by(|a, b| a.1.cmp(&b.1));
        projects
    }

    pub(super) fn pick_insights_project(
        &mut self,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_insights_menu(window, cx);
        if let Some(screen) = &mut self.insights
            && screen.project != project
        {
            screen.project = project;
            screen.hov = None;
            self.watch_insights(project, cx);
        }
        cx.notify();
    }

    fn pick_insights_weeks(&mut self, weeks: u16, window: &mut Window, cx: &mut Context<Self>) {
        self.close_insights_menu(window, cx);
        if let Some(screen) = &mut self.insights {
            screen.weeks = weeks;
            screen.hov = None;
        }
        cx.notify();
    }

    fn pick_metric(&mut self, metric: Metric, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.insights {
            screen.metric = metric;
            screen.hov = None;
            cx.notify();
        }
    }

    fn hover_chart(&mut self, part: Part, at: usize, inside: bool, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.insights {
            let hov = if inside {
                Some((part, at))
            } else {
                screen.hov.filter(|hov| *hov != (part, at))
            };
            if hov != screen.hov {
                screen.hov = hov;
                cx.notify();
            }
        }
    }

    /// Writes the shown weeks of every measure as CSV in Documents, or says why not.
    fn export_insights(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_insights_menu(window, cx);
        let Some(screen) = &self.insights else {
            return;
        };
        let (project, weeks) = (screen.project, screen.weeks);
        let (key, rows) = {
            let model = self.engine.model();
            let key = project
                .and_then(|id| model.project(id))
                .map_or_else(|| "all".to_owned(), |p| p.key.to_lowercase());
            let Loaded::Ready(report) = model.insights(scope(project)) else {
                drop(model);
                return self.show_toast("The figures are still on their way.", cx);
            };
            let all = measures(report, weeks);
            let starts = week_starts(report.today);
            let rows = (usize::from(WEEKS - weeks)..usize::from(WEEKS))
                .map(|w| {
                    let cell = |m: &Measure| m.weekly[w].map_or_else(String::new, tenths_text);
                    [
                        starts[w].to_string(),
                        cell(&all[0]),
                        cell(&all[1]),
                        cell(&all[2]),
                    ]
                })
                .collect::<Vec<_>>();
            (key, rows)
        };
        Self::save_export(
            format!("insights-{key}-{weeks}-weeks"),
            vec![("csv", crate::export::insights_csv(&rows).into_bytes())],
            cx,
        );
    }

    pub(super) fn may_set_dates(&self, project: ProjectId) -> bool {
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

    fn open_dates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = match self.insights_of() {
            Some(InsightsOf::Workspace) => {
                return self.show_toast("Pick one project here to set its dates.", cx);
            }
            Some(InsightsOf::Project(project)) => Some(project),
            None => self.selected,
        };
        let Some(project) = project else {
            return;
        };
        if !self.may_set_dates(project) {
            return self.show_toast("Only admins and the project lead set its dates.", cx);
        }
        let key = self
            .engine
            .model()
            .project(project)
            .map_or_else(String::new, |p| p.key.clone());
        self.show_picker(Aim::Dates(project), window, cx, |window, cx| {
            Picker::new(format!("Dates for {key}"), Vec::new(), None, window, cx).typed(Typed {
                offer: std::rc::Rc::new(offer_dates),
                hint: "Type a start and a target such as today to 2027-03-31, to 2027-03-31 for \
                       a target only, today to for a start only, or clear.",
            })
        });
    }

    pub(super) fn typed_dates(&mut self, project: ProjectId, text: &str, cx: &mut Context<Self>) {
        let today = today();
        let Ok(dates) = parse_dates(text, today) else {
            return self.show_toast(
                "Those are not dates. Type them as today to 2027-03-31, with the target last.",
                cx,
            );
        };
        let (key, current) = self
            .engine
            .model()
            .project(project)
            .map_or_else(Default::default, |p| (p.key.clone(), (p.start, p.target)));
        let toast = match (dates.start, dates.target) {
            (Some(start), Some(target)) => format!(
                "{key} runs from {} to {}.",
                day_text(start, today),
                day_text(target, today)
            ),
            (None, Some(target)) => format!("{key} is due {}.", day_text(target, today)),
            (Some(start), None) => format!("{key} starts {}.", day_text(start, today)),
            (None, None) => format!("{key} has no dates now."),
        };
        if current == (dates.start, dates.target) {
            return self.show_toast(format!("{key} has those dates already."), cx);
        }
        let op = Op::SetProjectDates {
            project,
            start: dates.start,
            target: dates.target,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(toast, step, cx);
        }
    }

    fn insights_board(&self) -> Option<Board> {
        let screen = self.insights.as_ref()?;
        let project = screen.project;
        let projects = self.insights_projects();
        let model = self.engine.model();
        let row = match project {
            Some(id) => Some(model.project(id)?),
            None => None,
        };
        let mut board = Board {
            name: row.map(|row| row.name.clone()),
            projects,
            today: today(),
            ready: None,
            loading: false,
        };
        let report = match model.insights(scope(project)) {
            Loaded::Ready(report) => report,
            Loaded::Loading => {
                board.loading = true;
                return Some(board);
            }
            Loaded::Hidden => return Some(board),
        };
        board.today = report.today;
        board.ready = Some(Ready::new(
            (project, report),
            screen.weeks,
            &model,
            row.map(|row| older(report, row, &model)),
        ));
        Some(board)
    }
}

/// The burn and sprint charts of one project, until their new homes work (UX-06 ID4).
fn older(report: &Report, row: &ProjectRow, model: &client::Model) -> Older {
    let today = today();
    let dates = match (row.start, row.target) {
        (Some(start), Some(target)) => format!(
            "Runs {} to {}",
            day_text(start, today),
            day_text(target, today)
        ),
        (None, Some(target)) => format!("Due {}", day_text(target, today)),
        (Some(start), None) => format!("Starts {}", day_text(start, today)),
        (None, None) => "No dates".to_owned(),
    };
    let members = report.by_member.as_ref().map(|members| {
        members
            .iter()
            .map(|(user, minutes)| {
                let name = model.member(*user).map_or("Someone", |m| m.name.as_str());
                let minutes = i64::try_from(*minutes).unwrap_or(i64::MAX);
                format!("{name}, {}", hours_text(minutes))
            })
            .collect()
    });
    let currency = report
        .money
        .as_ref()
        .and_then(|m| m.currency.parse::<Currency>().ok());
    let mut tiles = vec![hours_tile(report)];
    let mut charts = vec![burn_chart(
        ("hours-burn", "Hours burn"),
        &report.hours,
        (row.start, row.target),
        report.today,
        &hours_text,
        (
            "No time logged yet. Log some on an issue with Shift+T.",
            "Set an hours budget with Ctrl+Shift+B to plan against it.",
        ),
    )];
    if let (Some(money), Some(currency)) = (&report.money, currency) {
        let text = move |minor| Money::new(minor, currency).to_string();
        tiles.push(cost_tile(&money.cost, money.burn_rate, &text));
        charts.push(burn_chart(
            ("cost-burn", "Cost burn"),
            &money.cost,
            (row.start, row.target),
            report.today,
            &text,
            (
                "No cost yet: it follows logged time at the rates on Time & budget.",
                "Set a money budget with Ctrl+Shift+B to plan against it.",
            ),
        ));
    }
    let cycle_tiles = cycles::tiles(report.cycles.as_ref(), report.today);
    let cycle = if report.cycles.is_some() {
        Some((
            cycle_tiles,
            cycles::charts(report.cycles.as_ref(), report.today),
        ))
    } else {
        tiles.extend(cycle_tiles);
        None
    };
    Older {
        dates,
        tiles,
        charts,
        members,
        cycle,
    }
}

pub(super) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let board = this.insights_board()?;
    let workspace = this.title.clone();
    let may_dates = this
        .insights_of()
        .and_then(InsightsOf::project)
        .is_some_and(|project| this.may_set_dates(project));
    let screen = this.insights.as_ref()?;
    let focus = screen.focus.clone();
    let (weeks, metric, hov, menu, project) = (
        screen.weeks,
        screen.metric,
        screen.hov,
        screen.menu,
        screen.project,
    );
    let (buttons, tiles, rows) = (
        screen.buttons.clone(),
        screen.tiles.clone(),
        screen.rows.clone(),
    );
    let head = header(
        (workspace, board.name.as_deref()),
        (project, weeks, menu),
        (&buttons, &rows, &board.projects),
        &p,
        cx,
    );
    let mut column = div()
        .pt(px(22.))
        .px(px(28.))
        .pb(px(40.))
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(head);
    if let Some(ready) = board.ready {
        let shown = ready.measures.iter().find(|m| m.metric == metric);
        let starts = week_starts(board.today);
        let shown_weeks = (&starts[usize::from(WEEKS - weeks)..], board.today);
        column = column
            .child(motion::rise_in(
                "insights-strip-in",
                strip(&ready.measures, metric, &tiles, &p, cx),
                0,
            ))
            .children(shown.map(|m| {
                motion::rise_in(
                    "insights-weekly-in",
                    weekly_card(m, (weeks, Part::Week.at(hov)), board.today, &p, cx),
                    0,
                )
            }))
            .when(project.is_some(), |column| {
                column.child(flow_row(&ready, shown_weeks, hov, &p, cx))
            })
            .child(stages_row(&ready, project.is_some(), &p))
            .children(ready.older.map(|older| older_block(older, may_dates, &p)));
    } else {
        let text = if board.loading {
            "Working out the figures…"
        } else {
            "Insights are for project members."
        };
        column = column.child(
            div()
                .id("insights-state")
                .role(Role::Label)
                .aria_label(text)
                .text_size(px(13.))
                .text_color(page.mu)
                .child(text),
        );
    }
    Some(
        div()
            .id("insights")
            .key_context("Insights")
            .track_focus(&focus)
            .role(Role::Region)
            .aria_label("Insights")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .overflow_y_scroll()
            .bg(page.bg)
            .child(column)
            .into_any_element(),
    )
}

/// Workspace › Insights over the title and what it covers.
fn title_block(workspace: SharedString, name: Option<&str>, page: &tokens::PageColors) -> Div {
    let scope = format!(
        "How work moves through {}",
        name.unwrap_or(workspace.as_ref())
    );
    div()
        .flex_1()
        .min_w(px(240.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(ui::breadcrumb(
            "insights-crumbs",
            [workspace],
            "Insights",
            page,
        ))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(10.))
                .gap_y(px(8.))
                .child(
                    div()
                        .id("insights-title")
                        .role(Role::Heading)
                        .aria_label("Insights")
                        .text_size(px(24.))
                        .line_height(px(30.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child("Insights"),
                )
                .child(div().text_size(px(13.)).text_color(page.mu).child(scope)),
        )
}

/// Workspace › Insights, the title with what it covers, and the project, period and Export
/// buttons (`Insights.dc.html:100-106`).
fn header(
    (workspace, name): (SharedString, Option<&str>),
    (project, weeks, menu): (Option<ProjectId>, u16, Option<Menu>),
    (buttons, rows, projects): (&[FocusHandle; 3], &[FocusHandle], &[Pick]),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let mut button = |kind: Menu, id: &'static str, icon: Icon, label: String| {
        let open = menu == Some(kind);
        div()
            .relative()
            .child(
                ui::outlined(id, "", &buttons[kind.at()], p)
                    .accessibility_label(label.clone())
                    .px(px(12.))
                    .rounded(px(10.))
                    .gap(px(7.))
                    .border_color(page.b2)
                    .aria_expanded(open)
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        this.press_insights_button(kind, event, window, cx);
                    }))
                    .child(ui::icon(icon, 15., page.tx))
                    .child(ui::words(label))
                    .child(
                        div()
                            .opacity(0.6)
                            .child(ui::icon(Icon::ChevronDown, 12., page.tx)),
                    ),
            )
            .when(open, |wrap| {
                wrap.child(menu_panel(kind, (project, weeks), rows, projects, p, cx))
            })
    };
    let picker = button(
        Menu::Project,
        "insights-project",
        Icon::Lines,
        name.unwrap_or(ALL).to_owned(),
    );
    let period = button(
        Menu::Period,
        "insights-period",
        Icon::Calendar,
        format!("Last {weeks} weeks"),
    );
    let export = button(
        Menu::Export,
        "insights-export",
        Icon::Export,
        "Export".to_owned(),
    );
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap_x(px(16.))
        .gap_y(px(12.))
        .child(title_block(workspace, name, &page))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .child(picker)
                .child(period)
                .child(export),
        )
}

/// One row of a toolbar menu, a tick on the chosen one.
fn menu_item(
    (at, focus): (usize, Option<&FocusHandle>),
    label: String,
    (dot, chosen): (Option<Rgba>, bool),
    page: &tokens::PageColors,
) -> Stateful<Div> {
    div()
        .id(("insights-menu-item", at))
        .debug_selector(move || format!("insights-menu-{at}"))
        .role(Role::MenuItem)
        .aria_label(SharedString::from(label.clone()))
        .when_some(focus, InteractiveElement::track_focus)
        .w_full()
        .min_h(px(34.))
        .flex()
        .items_center()
        .gap(px(9.))
        .px(px(9.))
        .py(px(4.))
        .rounded(px(8.))
        .text_size(px(13.))
        .text_color(page.tx)
        .cursor_pointer()
        .hover(|row| row.bg(page.hov))
        .focus(|row| row.bg(page.hov))
        .children(dot.map(|dot| div().size(px(8.)).rounded_full().bg(dot)))
        .child(div().flex_1().child(label))
        .child(div().opacity(if chosen { 1. } else { 0. }).child(ui::icon(
            Icon::Check,
            14.,
            page.tx,
        )))
}

/// A toolbar menu under its button (`Insights.dc.html:155-161`).
fn menu_panel(
    kind: Menu,
    (project, weeks): (Option<ProjectId>, u16),
    rows: &[FocusHandle],
    projects: &[Pick],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let page = tokens::page(p.mode);
    let (title, width) = match kind {
        Menu::Project => ("Show", 210.),
        Menu::Period => ("Period", 170.),
        Menu::Export => ("Export", 220.),
    };
    let items: Vec<Stateful<Div>> =
        match kind {
            Menu::Project => std::iter::once((None, ALL.to_owned(), page.tx))
                .chain(projects.iter().map(|(id, name, colour)| {
                    (Some(*id), name.clone(), theme::hex(colour, page.acc))
                }))
                .enumerate()
                .map(|(at, (id, name, dot))| {
                    menu_item((at, rows.get(at)), name, (Some(dot), id == project), &page).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.pick_insights_project(id, window, cx);
                        }),
                    )
                })
                .collect(),
            Menu::Period => [4_u16, 8]
                .into_iter()
                .enumerate()
                .map(|(at, n)| {
                    menu_item(
                        (at, rows.get(at)),
                        format!("Last {n} weeks"),
                        (None, n == weeks),
                        &page,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick_insights_weeks(n, window, cx);
                    }))
                })
                .collect(),
            Menu::Export => vec![
                menu_item((0, rows.first()), "CSV".to_owned(), (None, false), &page)
                    .on_click(cx.listener(|this, _, window, cx| this.export_insights(window, cx))),
            ],
        };
    let panel = div()
        .id("insights-menu")
        .role(Role::Menu)
        .aria_label(title)
        .occlude()
        .w(px(width))
        .p(px(5.))
        .rounded(px(12.))
        .bg(page.card)
        .border_1()
        .border_color(page.b2)
        .shadow(vec![
            BoxShadow::new(px(0.), px(16.), page.pop_sh.into()).blur_radius(px(40.)),
        ])
        .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
            if let Some(screen) = &mut this.insights {
                screen.closed_at = Some(event.position);
            }
            this.close_insights_menu(window, cx);
        }))
        .on_action(cx.listener(|this, _: &NextIssue, window, cx| {
            this.step_insights_menu(true, window, cx);
        }))
        .on_action(cx.listener(|this, _: &PreviousIssue, window, cx| {
            this.step_insights_menu(false, window, cx);
        }))
        .child(
            div()
                .px(px(9.))
                .pt(px(6.))
                .pb(px(5.))
                .text_size(px(12.))
                .text_color(page.mu)
                .child(title),
        )
        .children(items);
    // The button is 36 px; the menu sits 6 px under it.
    div().absolute().right_0().top(px(42.)).child(deferred(
        anchored()
            .anchor(Anchor::TopRight)
            .snap_to_window_with_margin(px(8.))
            .child(panel),
    ))
}

/// The measures as tabs, the picked one raised with an accent edge (`Insights.dc.html:107-111`).
fn strip(
    measures: &[Measure],
    metric: Metric,
    focus: &[FocusHandle; 3],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let tiles = measures
        .iter()
        .zip(focus)
        .enumerate()
        .map(|(at, (m, focus))| {
            let on = m.metric == metric;
            let kind = m.metric;
            let top = m.weekly.iter().flatten().copied().max().unwrap_or(0).max(1);
            let last = m.weekly.last().copied().flatten().unwrap_or(0);
            let meter = frac(i64::from(last) * 100, i64::from(top) * 114);
            let (change, good) = m.change.clone().unwrap_or_default();
            let label = if change.is_empty() {
                format!("{}, {}", kind.name(), m.value)
            } else {
                format!("{}, {}, {change}", kind.name(), m.value)
            };
            div()
                .id(SharedString::from(format!("insights-tile-{}", kind.key())))
                .debug_selector(move || format!("insights-tile-{}", kind.key()))
                .role(Role::Tab)
                .aria_label(SharedString::from(label))
                .aria_selected(on)
                .track_focus(focus)
                .relative()
                .flex_1()
                .min_w_0()
                .pt(px(13.))
                .px(px(16.))
                .pb(px(15.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .cursor_pointer()
                .bg(if on { page.card } else { page.thead })
                .hover(move |tile| tile.bg(page.row_hov_card))
                .when(at > 0, |tile| tile.border_l_1().border_color(page.b1))
                .on_click(cx.listener(move |this, _, _, cx| this.pick_metric(kind, cx)))
                .when(on, |tile| {
                    tile.child(
                        // The strip's rounded corners cut the line short at either end.
                        div()
                            .absolute()
                            .top_0()
                            .left(px(if at == 0 { 7. } else { 0. }))
                            .right(px(if at + 1 == measures.len() { 7. } else { 0. }))
                            .h(px(2.))
                            .bg(page.acc),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(12.5))
                                .text_color(page.mu)
                                .child(kind.name()),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_features(theme::tabular())
                                .text_color(if good { page.ok_fg } else { page.warn_fg })
                                .child(change),
                        ),
                )
                .child(
                    div()
                        .text_size(px(20.))
                        .line_height(px(26.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .font_features(theme::tabular())
                        .text_color(page.tx)
                        .child(m.value.clone()),
                )
                .child(meter_bar(meter, on, &page))
        });
    div()
        .id("insights-measures")
        .role(Role::TabList)
        .aria_label("Pick a measure")
        .flex()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .overflow_hidden()
        .children(tiles)
}

/// The meter under a measure: this week against the top of its scale.
fn meter_bar(fraction: f32, on: bool, page: &tokens::PageColors) -> Div {
    div()
        .h(px(5.))
        .rounded(px(3.))
        .bg(page.track)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .rounded(px(3.))
                .w(relative(fraction))
                .bg(if on { page.acc } else { page.b4 }),
        )
}

/// Bars rise to this height at the top of the scale (`Insights.dc.html:292`).
const BAR_MAX: f32 = 203.;
/// The week label and its gap under the bars.
const UNDER: f32 = 23.;

/// A dashed level line across its box.
fn dashed(colour: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let mut dash = PathBuilder::stroke(px(1.5)).dash_array(&[px(4.), px(3.)]);
            let y = bounds.origin.y + bounds.size.height / 2.;
            dash.move_to(point(bounds.origin.x, y));
            dash.line_to(point(bounds.origin.x + bounds.size.width, y));
            if let Ok(path) = dash.build() {
                window.paint_path(path, colour);
            }
        },
    )
    .size_full()
}

/// The dashed average or median across the bars, its label above its left end.
fn reference_line(text: String, bottom: f32, page: &tokens::PageColors) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(bottom))
        .h(px(1.5))
        .child(dashed(page.mu2))
        .child(
            div()
                .absolute()
                .left_0()
                .bottom(px(4.))
                .px(px(6.))
                .rounded(px(5.))
                .bg(page.card)
                .text_size(px(11.5))
                .line_height(px(17.))
                .text_color(page.mu)
                .child(text),
        )
}

/// Two cards side by side, or one under the other on a narrow page.
fn pair(left: impl IntoElement, right: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap(px(16.))
        .child(half_page().child(left))
        .child(half_page().child(right))
}

/// The tasks by status, and how long each finished one took.
fn flow_row(
    ready: &Ready,
    weeks: (&[Day], Day),
    hov: Option<(Part, usize)>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    pair(
        motion::rise_in(
            "insights-flow-in",
            charts::flow_card(&ready.flow, weeks, Part::Flow.at(hov), p, cx),
            0,
        ),
        motion::rise_in(
            "insights-finish-in",
            charts::finish_card(&ready.done, weeks, Part::Dot.at(hov), p, cx),
            40,
        ),
    )
}

/// Where the time went between start and done, and who has work in progress; `one` project or all.
fn stages_row(ready: &Ready, one: bool, p: &theme::Palette) -> Div {
    let hours: Vec<u32> = ready.done.iter().map(|(_, hours)| *hours).collect();
    let median = percentile(&hours, 50).map(days_tenths);
    pair(
        motion::rise_in(
            "insights-stages-in",
            stages::stages_card(&ready.stages, median, p),
            70,
        ),
        motion::rise_in(
            "insights-people-in",
            stages::people_card(&ready.people, one, p),
            100,
        ),
    )
}

/// One of two charts side by side, as tall as the other; a grid of one, so its card fills it.
fn half_page() -> Div {
    div()
        .flex_1()
        .min_w(px(charts::HALF_PAGE))
        .grid()
        .grid_cols(1)
}

/// A chart's card.
fn card(
    id: &'static str,
    label: impl Into<SharedString>,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Group)
        .aria_label(label)
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .pt(px(13.))
        .px(px(16.))
        .pb(px(14.))
        .flex()
        .flex_col()
        .gap(px(14.))
}

/// A chart's title and what it counts, and at the right what its pointer or latest week says.
fn card_head(
    (title, sub): (&'static str, impl Into<SharedString>),
    right: Div,
    page: &tokens::PageColors,
) -> Div {
    div()
        .min_h(px(30.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(12.))
        .gap_y(px(8.))
        .child(
            div()
                .flex_1()
                .min_w(px(140.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child(sub.into()),
                ),
        )
        .child(right)
}

/// The hovered or latest week and its value.
fn week_value(label: String, value: String, page: &tokens::PageColors) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap(px(8.))
        .child(div().text_size(px(12.5)).text_color(page.mu).child(label))
        .child(
            div()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .font_features(theme::tabular())
                .text_color(page.tx)
                .child(value),
        )
}

/// The picked measure week by week, the last four in the accent, with its dashed reference
/// (`Insights.dc.html:113-118`).
fn weekly_card(
    m: &Measure,
    (weeks, hov): (u16, Option<usize>),
    today: Day,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (title, sub) = m.metric.chart();
    let skip = usize::from(WEEKS - weeks);
    let starts = week_starts(today);
    let top = i64::from(m.weekly.iter().flatten().copied().max().unwrap_or(0).max(1)) * 114;
    let height = |tenths: u32| frac(i64::from(tenths) * 100, top) * BAR_MAX;
    let shown = hov.unwrap_or(usize::from(weeks) - 1);
    let head_label = if hov.is_some() {
        format!("Week of {}", date_text(starts[skip + shown], today))
    } else {
        "This week".to_owned()
    };
    let head_value = m.metric.value_text(m.weekly[skip + shown]);
    let bars = (skip..usize::from(WEEKS)).enumerate().map(|(at, w)| {
        let value = m.weekly[w];
        let label = date_text(starts[w], today);
        let dim = hov.is_some_and(|h| h != at);
        div()
            .id(("insights-week", at))
            .role(Role::Image)
            .aria_label(SharedString::from(format!(
                "Week of {label}, {}",
                m.metric.value_text(value)
            )))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_end()
            .gap(px(9.))
            .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                this.hover_chart(Part::Week, at, *inside, cx);
            }))
            .child(
                div()
                    .w_full()
                    .h(px(height(value.unwrap_or(0)).max(3.)))
                    .rounded_t(px(8.))
                    .rounded_b(px(4.))
                    .bg(if w >= 4 { page.acc } else { page.b4 })
                    .opacity(if dim { 0.5 } else { 1. }),
            )
            .child(
                div()
                    .h(px(14.))
                    .text_size(px(11.5))
                    .text_color(if at == shown { page.tx } else { page.mu })
                    .child(label),
            )
    });
    let reference = m
        .reference
        .clone()
        .map(|(text, tenths)| reference_line(text, height(tenths) + UNDER, &page));
    let legend = div()
        .flex()
        .flex_wrap()
        .gap_x(px(16.))
        .gap_y(px(6.))
        .text_size(px(12.))
        .text_color(page.mu)
        .child(swatch(page.acc, "Last 4 weeks"))
        .when(weeks == WEEKS, |row| {
            row.child(swatch(page.b4, "The 4 weeks before"))
        });
    card(
        "insights-weekly",
        format!("{} by week", m.metric.name()),
        &page,
    )
    .child(card_head(
        (title, sub),
        week_value(head_label, head_value, &page),
        &page,
    ))
    .child(
        div()
            .relative()
            .h(px(226.))
            .flex()
            .items_end()
            .gap(px(10.))
            .children(bars)
            .children(reference),
    )
    .child(legend)
}

fn swatch(colour: Rgba, text: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(div().size(px(9.)).rounded(px(3.)).bg(colour))
        .child(text)
}

/// The older charts, until their new homes work (UX-06 ID4), with the project's dates.
fn older_block(older: Older, may_dates: bool, p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child("Budget and flow"),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child(older.dates),
                )
                .child(div().flex_1())
                .when(may_dates, |row| {
                    row.child(ui::action_button(
                        "set-dates",
                        "Project dates",
                        "D",
                        SetProjectDates,
                    ))
                }),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(12.))
                .children(older.tiles.iter().map(|tile| tile_element(tile, p))),
        );
    if let Some((tiles, charts)) = older.cycle {
        block = block.child(cycles::band(&tiles, charts, p));
    }
    block
        .child(
            div().flex().flex_wrap().gap(px(12.)).children(
                older
                    .charts
                    .into_iter()
                    .map(|chart| chart_element(chart, p)),
            ),
        )
        .children(older.members.map(|members| member_list(members, p)))
}
