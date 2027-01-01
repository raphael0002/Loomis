//! Insights (Ctrl+Shift+I): how work moves through every project, or the picked one
//! (`Insights.dc.html`).
//! A strip of measures, each with its trend and its weekly chart, over the last 4 or 8 weeks;
//! what is worth a look; then its tasks by status and how long each took, and where the time
//! goes. D sets the project's dates. The server works the figures out and `domain` the weekly measures; this
//! file lays them out.
use crate::ui::Clickable as _;

use crate::scale::px;
use client::{
    Insights as Loaded, InsightsOf,
    insights::{
        Finding, Measure, Metric, Stage, Stages, WEEKS, measures, tasks_text, week_starts,
        weekly_rows,
    },
};
use domain::{
    Action, Day, ProjectId, Target, axis_top, can, days_tenths, parse_dates, percentile,
    weekly_flow,
};
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, FocusHandle, FontWeight, MouseDownEvent, Rgba, Role,
    ScrollHandle, SharedString, Stateful, Window, div, prelude::*,
};
use protocol::{Op, Report};

use super::{
    OpenInsights, SetProjectDates, Workspace,
    menu::{self, Menu},
    panel::Aim,
    picker::{Picker, Typed, span::Span},
    planning::{date_text, day_text, today},
};
use crate::{
    components::charts::{
        THIN,
        area::{self, Area, Look, Step},
        card::{card, card_head, row},
        donut, legend, trend,
    },
    icons::Icon,
    motion, theme,
    ui::{self, tokens},
};

pub(super) use client::insights::{days_text, tenths_text};

mod charts;
mod looks;
pub(super) mod split;
mod stages;

/// The picker's first row: every project this person reads.
const ALL: &str = "All projects";

fn scope(project: Option<ProjectId>) -> InsightsOf {
    project.map_or(InsightsOf::Workspace, InsightsOf::Project)
}

/// A project the picker offers: its id, name and colour.
type Pick = (ProjectId, String, String);

/// A measure as ids name it.
fn key(metric: Metric) -> &'static str {
    match metric {
        Metric::Finished => "finished",
        Metric::TimeToFinish => "time",
        Metric::InProgress => "wip",
    }
}

/// A toolbar menu, by the place of its button.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Project,
    Period,
    Export,
}

impl Kind {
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
    pub(super) focus: FocusHandle,
    pub(super) scroll: ScrollHandle,
    /// `None` for every project.
    project: Option<ProjectId>,
    /// 4 or 8.
    weeks: u16,
    metric: Metric,
    /// Kept until the page opens again.
    dismissed: looks::Dismissed,
    /// Whose longest tasks are listed.
    stage: Stage,
    menu: Menu<Kind>,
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

/// What the page draws from the report.
struct Ready {
    measures: Vec<Measure>,
    /// Finished, in progress or review, and to do in each shown week.
    flow: Vec<[u32; 3]>,
    /// Tasks finished in the shown weeks: the day, and the hours from start to done.
    done: Vec<(Day, u32)>,
    stages: Stages,
    people: Vec<stages::Person>,
    split: split::Split,
    findings: Vec<Finding>,
}

impl Ready {
    /// `manages`: this person manages the picked project, so its people show.
    fn new(
        (project, report): (Option<ProjectId>, &Report),
        weeks: u16,
        manages: bool,
        model: &client::Model,
    ) -> Self {
        let measures = measures(report, weeks);
        let stages = client::insights::stages(report, model);
        let flow: Vec<_> = report.flow.iter().map(|d| (d.day, d.counts)).collect();
        let since = report.today.plus(1 - 7 * i32::from(weeks));
        Self {
            findings: client::insights::findings(project, stages.working, &measures, model),
            split: split::split(project, manages, report, model),
            measures,
            flow: weekly_flow(&flow, &report.throughput, report.today, weeks),
            done: report
                .cycle
                .iter()
                .filter(|task| (since..=report.today).contains(&task.completed))
                .map(|task| (task.completed, task.hours))
                .collect(),
            stages,
            people: stages::people(project, model),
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

impl Workspace {
    /// What the open screen covers.
    pub(super) fn insights_of(&self) -> Option<InsightsOf> {
        self.insights.as_ref().map(|screen| scope(screen.project))
    }

    /// The reports the open page draws from.
    fn insights_wanted(&self) -> Vec<InsightsOf> {
        if let Some(scope) = self.insights_of() {
            return vec![scope];
        }
        if self.sprints.is_some() || self.backlog.is_some() || self.budget.is_some() {
            return self.selected.map(InsightsOf::Project).into_iter().collect();
        }
        if self.reports.is_none() && self.home().is_none() {
            return Vec::new();
        }
        let model = self.engine.model();
        let mut projects: Vec<_> = model
            .projects()
            .filter(|p| !p.archived)
            .map(|p| p.id)
            .collect();
        projects.sort_unstable();
        let projects = projects.into_iter().map(InsightsOf::Project);
        std::iter::once(InsightsOf::Workspace)
            .chain(projects)
            .collect()
    }

    /// Keeps those reports loaded and no others.
    pub(super) fn follow_insights(&mut self) {
        let wanted = self.insights_wanted();
        if wanted == self.watched {
            return;
        }
        self.watched.clone_from(&wanted);
        self.engine.open_insights(wanted);
    }

    pub(super) fn open_insights(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast(self.no_project_yet(), cx);
        }
        self.close_people(window, cx);
        self.close_work(window, cx);
        self.close_inbox(window, cx);
        self.close_budget(window, cx);
        self.close_subscriptions(window, cx);
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        self.close_github(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_milestones(window, cx);
        self.close_triage(window, cx);
        self.close_timeline(window, cx);
        if self.insights.is_none() {
            self.close_picker(window, cx);
            self.insights = Some(Screen {
                focus: cx.focus_handle(),
                scroll: ScrollHandle::new(),
                project: None,
                weeks: WEEKS,
                metric: Metric::Finished,
                dismissed: looks::Dismissed::new(),
                stage: Stage::Review,
                menu: Menu::new(),
                buttons: [(); 3].map(|()| cx.focus_handle().tab_stop(true)),
                tiles: [(); 3].map(|()| cx.focus_handle().tab_stop(true)),
            });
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
        let Some(kind) = screen.menu.close() else {
            return false;
        };
        screen.buttons[kind.at()].focus(window, cx);
        cx.notify();
        true
    }

    /// A toolbar button: opens its menu, or closes it, unless this same press already closed one.
    fn press_insights_button(
        &mut self,
        kind: Kind,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = match kind {
            // "All projects" comes first.
            Kind::Project => self.insights_projects().len() + 1,
            Kind::Period => 2,
            Kind::Export => 1,
        };
        let Some(screen) = &mut self.insights else {
            return;
        };
        if screen.menu.just_closed(event) == Some(kind) {
            return;
        }
        if screen.menu.is_open(kind) {
            self.close_insights_menu(window, cx);
            return;
        }
        screen.menu.open(kind, count, 0, window, cx);
        cx.notify();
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
        }
        cx.notify();
    }

    fn pick_insights_weeks(&mut self, weeks: u16, window: &mut Window, cx: &mut Context<Self>) {
        self.close_insights_menu(window, cx);
        if let Some(screen) = &mut self.insights {
            screen.weeks = weeks;
        }
        cx.notify();
    }

    fn pick_metric(&mut self, metric: Metric, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.insights {
            screen.metric = metric;
            cx.notify();
        }
    }

    /// Writes the shown weeks of every measure as CSV, or says why not.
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
            let rows = weekly_rows(report, weeks);
            (key, rows)
        };
        Self::save_export(
            &format!("insights-{key}-{weeks}-weeks"),
            vec![("csv", client::report::insights_csv(&rows).into_bytes())],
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

    pub(super) fn open_dates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = if let Some(screen) = &self.insights {
            screen.project
        } else if let Some(screen) = &self.reports {
            screen.open
        } else {
            self.selected
        };
        let Some(project) = project else {
            return self.show_toast("Pick one project here to set its dates.", cx);
        };
        if !self.may_set_dates(project) {
            return self.show_toast("Only admins and the project lead set its dates.", cx);
        }
        let (key, now) = self
            .engine
            .model()
            .project(project)
            .map_or_else(Default::default, |p| (p.key.clone(), (p.start, p.target)));
        // The target may be any day from the start on.
        let span = Span::new(["Start", "Target"], now, std::rc::Rc::new(|_, _| None)).open();
        self.show_picker(Aim::Dates(project), window, cx, |window, cx| {
            Picker::new(format!("Dates for {key}"), Vec::new(), None, window, cx)
                .typed(Typed {
                    offer: std::rc::Rc::new(offer_dates),
                    hint: "Or type them, such as today to Mar 31.",
                })
                .spanned(span, cx)
        });
    }

    pub(super) fn typed_dates(&mut self, project: ProjectId, text: &str, cx: &mut Context<Self>) {
        let today = today();
        let Ok(dates) = parse_dates(text, today) else {
            return self.show_toast(
                "Those are not dates. Type them as today to Mar 31, with the target last.",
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
        let manages = project.is_some_and(|project| self.may_set_dates(project));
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
        board.ready = Some(Ready::new((project, report), screen.weeks, manages, &model));
        Some(board)
    }
}

pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let p = theme::palette(cx);
    let board = this.insights_board()?;
    let width = this.page_width(window);
    let workspace = this.title.clone();
    let screen = this.insights.as_ref()?;
    let focus = screen.focus.clone();
    let scroll = screen.scroll.clone();
    let (weeks, metric, project) = (screen.weeks, screen.metric, screen.project);
    let names = (workspace, board.name.as_deref());
    let head = header(screen, names, &board.projects, &p, cx);
    let mut column = div()
        .pt(px(22.))
        .px(px(28.))
        .pb(px(40.))
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(head);
    if let Some(mut ready) = board.ready {
        let findings = std::mem::take(&mut ready.findings);
        let shown = ready.measures.iter().find(|m| m.metric == metric);
        let starts = week_starts(board.today);
        let shown_weeks = (&starts[usize::from(WEEKS - weeks)..], board.today);
        column = column
            .child(motion::rise_over(
                "insights-strip-in",
                strip(
                    &ready.measures,
                    metric,
                    (&screen.tiles, width <= THIN),
                    &p,
                    cx,
                ),
                0,
                motion::RISE,
            ))
            .children(shown.map(|m| {
                let weekly = weekly_card(m, shown_weeks, width <= THIN, &p, window, cx);
                let looks = looks::looks_card(findings, (project, &screen.dismissed), &p, cx);
                let cells = [
                    motion::rise_over("insights-weekly-in", weekly, 0, motion::RISE)
                        .into_any_element(),
                    motion::rise_over("insights-looks-in", looks, 40, motion::RISE)
                        .into_any_element(),
                ];
                row([1.9, 1.], width, cells)
            }))
            .when(project.is_some(), |column| {
                let flow = charts::flow_card(&ready.flow, shown_weeks, &p, window, cx);
                let finish = charts::finish_card(&ready.done, shown_weeks, &p, window, cx);
                let cells = [
                    motion::rise_over("insights-flow-in", flow, 0, motion::RISE).into_any_element(),
                    motion::rise_over("insights-finish-in", finish, 40, motion::RISE)
                        .into_any_element(),
                ];
                column.child(row([1., 1.], width, cells))
            });
        let place = (project, width, screen.stage);
        column = column.child(where_row(&ready, place, &p, window, cx));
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
                .text_color(tokens::page(p.mode).mu)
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
            .track_scroll(&scroll)
            .child(column)
            .into_any_element(),
    )
}

/// Where tasks spend their time, who has how much in progress, and where the logged time went.
fn where_row(
    ready: &Ready,
    (project, width, stage): (Option<ProjectId>, f32, Stage),
    p: &theme::Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let hours: Vec<u32> = ready.done.iter().map(|(_, hours)| *hours).collect();
    let median = percentile(&hours, 50).map(days_tenths);
    let stages = stages::stages_card(&ready.stages, stage, median, p, cx);
    let people = stages::people_card(&ready.people, project.is_some(), p);
    let split = split::split_card(&ready.split, (project, donut::Look::Beside), p, window, cx);
    let cells = [
        motion::rise_over("insights-stages-in", stages, 70, motion::RISE).into_any_element(),
        motion::rise_over("insights-people-in", people, 100, motion::RISE).into_any_element(),
        motion::rise_over("insights-split-in", split, 130, motion::RISE).into_any_element(),
    ];
    row([1., 1., 1.], width, cells)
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
    screen: &Screen,
    (workspace, name): (SharedString, Option<&str>),
    projects: &[Pick],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let mut button = |kind: Kind, id: &'static str, icon: Icon, label: String| {
        let open = screen.menu.is_open(kind);
        div()
            .relative()
            .child(
                ui::outlined(id, "", &screen.buttons[kind.at()], p)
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
                wrap.child(menu_panel(kind, screen, projects, p, cx))
            })
    };
    let picker = button(
        Kind::Project,
        "insights-project",
        Icon::Lines,
        name.unwrap_or(ALL).to_owned(),
    );
    let period = button(
        Kind::Period,
        "insights-period",
        Icon::Calendar,
        format!("Last {} weeks", screen.weeks),
    );
    let export = button(
        Kind::Export,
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
    menu::row(
        ("insights-menu-item", at),
        move || format!("insights-menu-{at}"),
        label.clone(),
        focus,
        page,
    )
    .children(dot.map(|dot| div().size(px(8.)).rounded_full().bg(dot)))
    .child(div().flex_1().child(label))
    .child(menu::tick(chosen, page))
}

/// A toolbar menu under its button (`Insights.dc.html:155-161`).
fn menu_panel(
    kind: Kind,
    screen: &Screen,
    projects: &[Pick],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let rows = screen.menu.rows();
    let (title, width) = match kind {
        Kind::Project => ("Show", 210.),
        Kind::Period => ("Period", 170.),
        Kind::Export => ("Export", 220.),
    };
    let items: Vec<Stateful<Div>> =
        match kind {
            Kind::Project => std::iter::once((None, ALL.to_owned(), page.tx))
                .chain(projects.iter().map(|(id, name, colour)| {
                    (Some(*id), name.clone(), theme::hex(colour, page.acc))
                }))
                .enumerate()
                .map(|(at, (id, name, dot))| {
                    menu_item(
                        (at, rows.get(at)),
                        name,
                        (Some(dot), id == screen.project),
                        &page,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick_insights_project(id, window, cx);
                    }))
                })
                .collect(),
            Kind::Period => [4_u16, 8]
                .into_iter()
                .enumerate()
                .map(|(at, n)| {
                    menu_item(
                        (at, rows.get(at)),
                        format!("Last {n} weeks"),
                        (None, n == screen.weeks),
                        &page,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick_insights_weeks(n, window, cx);
                    }))
                })
                .collect(),
            Kind::Export => vec![
                menu_item((0, rows.first()), "CSV".to_owned(), (None, false), &page)
                    .on_click(cx.listener(|this, _, window, cx| this.export_insights(window, cx))),
            ],
        };
    let walk: menu::Step = |this, forward, window, cx| {
        if let Some(screen) = &this.insights {
            screen.menu.step(forward, window, cx);
        }
    };
    let panel = menu::surface("insights-menu", title, width, &page, walk, cx)
        .bg(page.card)
        .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
            if let Some(screen) = &mut this.insights {
                screen.menu.pressed_outside(event.position);
            }
            this.close_insights_menu(window, cx);
        }))
        .child(menu::title(title, &page))
        .children(items);
    menu::under(36., menu::Side::Right, panel)
}

/// A measure's value with its trend beside it.
fn tile_value(value: String, spark: Option<AnyElement>, page: &tokens::PageColors) -> Div {
    div()
        .flex()
        .items_end()
        .justify_between()
        .gap(px(10.))
        .h(px(26.))
        .child(
            div()
                .flex_none()
                .max_w_full()
                .truncate()
                .text_size(px(20.))
                .line_height(px(26.))
                .font_weight(FontWeight::SEMIBOLD)
                .font_features(theme::tabular())
                .text_color(page.tx)
                .child(value),
        )
        .children(spark.map(|spark| {
            // Taller than its row on purpose: it reaches into the tile's padding.
            div()
                .flex_basis(px(112.))
                .flex_shrink(1.)
                .min_w(px(40.))
                .h(px(34.))
                .mb(px(-8.))
                .child(spark)
        }))
}

/// The measures as tabs, the picked one raised with an accent edge; one under the other on a
/// `thin` page (`Insights.dc.html:107-111`).
fn strip(
    measures: &[Measure],
    metric: Metric,
    (focus, thin): (&[FocusHandle; 3], bool),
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
            let known: Vec<i64> = m.weekly.iter().flatten().map(|n| i64::from(*n)).collect();
            let ink = if on { page.acc } else { page.mu2 };
            let spark = trend::trend(format!("insights-spark-{}", key(kind)), &known, 34., ink);
            let (change, good) = m.change.clone().unwrap_or_default();
            let label = if change.is_empty() {
                format!("{}, {}", kind.name(), m.value)
            } else {
                format!("{}, {}, {change}", kind.name(), m.value)
            };
            div()
                .id(SharedString::from(format!("insights-tile-{}", key(kind))))
                .debug_selector(move || format!("insights-tile-{}", key(kind)))
                .role(Role::Tab)
                .aria_label(SharedString::from(label))
                .aria_selected(on)
                .track_focus(focus)
                .relative()
                .when(!thin, |tile| tile.flex_1().min_w_0())
                .pt(px(12.))
                .px(px(16.))
                .pb(px(14.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .clickable()
                .bg(if on { page.card } else { page.thead })
                .hover(move |tile| tile.bg(page.row_hov_card))
                .when(at > 0, |tile| {
                    let tile = tile.border_color(page.b1);
                    if thin {
                        tile.border_t_1()
                    } else {
                        tile.border_l_1()
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| this.pick_metric(kind, cx)))
                .when(on, |tile| {
                    tile.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h(px(2.))
                            .bg(page.acc),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(8.))
                        .h(px(17.))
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
                .child(tile_value(m.value.clone(), spark, &page))
        });
    div()
        .id("insights-measures")
        .role(Role::TabList)
        .aria_label("Pick a measure")
        .flex()
        .when(thin, Styled::flex_col)
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .overflow_hidden()
        .children(tiles)
        .children(ui::corners(14., page.b1, p.surface))
}

/// A week and its value.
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

/// The picked measure week by week, with its average or median dashed
/// (`Insights.dc.html:113-121`).
fn weekly_card(
    m: &Measure,
    (starts, today): (&[Day], Day),
    thin: bool,
    p: &theme::Palette,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (title, sub) = m.metric.chart();
    let weekly = &m.weekly[m.weekly.len() - starts.len()..];
    let known = weekly.iter().flatten().copied().max().unwrap_or(0);
    let top = axis_top(known.div_ceil(10).into());
    let scale = i64::try_from(top).unwrap_or(i64::MAX).saturating_mul(10);
    let point = |tenths: u32| {
        (
            ui::share(tenths.into(), scale),
            m.metric.value_text(Some(tenths)),
        )
    };
    let mut lines = vec![area::Line {
        name: m.metric.name().into(),
        ink: page.acc,
        points: weekly.iter().map(|n| n.map(point)).collect(),
        quiet: false,
    }];
    let mut names = vec![("Each week", page.acc, false)];
    if let Some((name, tenths)) = m.reference {
        let value = ui::share(tenths.into(), scale);
        lines.push(area::Line {
            name: name.into(),
            ink: page.mu2,
            points: vec![Some((value, tenths_text(tenths))); starts.len()],
            quiet: true,
        });
        names.push((name, page.mu2, true));
    }
    let chart = Area {
        id: "insights-weeks",
        label: format!("{title}, week by week"),
        play: format!("{}-{}", key(m.metric), starts.len()),
        plot: 224.,
        look: Look::Filled(34.),
        grid: area::grid(top, |n| n.to_string()),
        steps: starts
            .iter()
            .map(|day| {
                let day = date_text(*day, today);
                Step {
                    long: format!("Week of {day}"),
                    short: day,
                }
            })
            .collect(),
        lines,
        over: None,
        thin,
    };
    let now = m.metric.value_text(weekly.last().copied().flatten());
    card(
        "insights-weekly",
        format!("{} by week", m.metric.name()),
        &page,
    )
    .h_full()
    .child(card_head(
        (title, sub),
        week_value("This week".to_owned(), now, &page),
        &page,
    ))
    .child(chart.render(&page, window, cx))
    .child(legend(&names, &page))
}
