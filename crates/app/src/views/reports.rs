//! Reports (G then R): hours, cost and budgets across every project this person sees
//! (`Reports.dc.html`). Money shows for finance members only. A project's row opens in place:
//! its people, its burn against the budget, and the way to its Time & budget. D sets its dates.
use crate::ui::Clickable as _;
use std::{collections::HashSet, f32::consts::FRAC_PI_2};

use crate::scale::px;
use client::{Connection, Insights, InsightsOf};
use domain::{
    Currency, Day, Lasts, Money, Portfolio, ProjectId, Spend, burn_rate, grouped, lasts_until,
    nearest_percent, portfolio, weekly_totals,
};
use gpui_kit::{
    AnyElement, BoxShadow, ClickEvent, Div, FocusHandle, FontWeight, MouseDownEvent, Rgba, Role,
    ScrollHandle, SharedString, Stateful, Transformation, Window, div, prelude::*, radians,
    relative, transparent_black,
};
use protocol::BudgetKind;

use super::{
    OpenReports, Workspace,
    budget::hours_text,
    home::BudgetUsed,
    menu::{self, Menu},
    planning::{date_text, today},
    project_header::avatar_slots,
};
use crate::{
    components::{
        charts::{
            THIN,
            donut::{Donut, Look, Part},
            trend::trend,
        },
        segmented::{self, Size},
    },
    icons::Icon,
    motion, theme,
    ui::{self, tokens},
};

mod burn;
mod open;
pub(super) mod weeks;

use open::Open;

/// How far back the charts go.
const WEEKS: u8 = 8;

/// What the lines and the donut show (`Reports.dc.html:271`): Budget used for those who see
/// budgets, Cost for finance members. Budget used shares out the hours.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Measure {
    Used,
    Hours,
    Cost,
}

const MEASURES: [(Measure, &str, &str); 3] = [
    (Measure::Used, "Budget used", "reports-tab-used"),
    (Measure::Hours, "Hours", "reports-tab-hours"),
    (Measure::Cost, "Cost", "reports-tab-cost"),
];

/// What the Projects table is ordered by (`Reports.dc.html:241`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Name,
    Lasts,
    Hours,
    Cost,
    Used,
}

const HEADS: [(Sort, &str, &str); 5] = [
    (Sort::Name, "Project", "reports-sort-project"),
    (Sort::Lasts, "Lasts until", "reports-sort-lasts"),
    (Sort::Hours, "Hours", "reports-sort-hours"),
    (Sort::Cost, "Cost", "reports-sort-cost"),
    (Sort::Used, "Budget used", "reports-sort-used"),
];

/// The page's menus.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pop {
    Range,
    Export,
}

/// Which of the table's columns this person sees, on this width.
#[derive(Clone, Copy)]
struct Columns {
    cost: bool,
    lasts: bool,
}

pub(super) struct Screen {
    /// The screen itself, focused so its keys work.
    pub(super) focus: FocusHandle,
    pub(super) scroll: ScrollHandle,
    /// The project whose row is open.
    pub(super) open: Option<ProjectId>,
    /// The open row's Project dates and Time & budget.
    pub(super) foot: [FocusHandle; 2],
    /// One button per table row, in order.
    opens: Vec<FocusHandle>,
    heads: [FocusHandle; 5],
    tabs: [FocusHandle; 3],
    range: FocusHandle,
    export: FocusHandle,
    menu: Menu<Pop>,
    measure: Measure,
    /// How many weeks the lines go back.
    weeks: u8,
    /// The projects whose lines are off.
    hidden: HashSet<ProjectId>,
    /// The project whose chip is under the pointer.
    over: Option<ProjectId>,
    /// The key, and whether it runs high to low.
    sort: (Sort, bool),
}

/// The budget a project is measured against: money's when this person sees it and it is set,
/// else hours'.
#[derive(Clone, Copy)]
struct Budget {
    money: bool,
    /// Minor units or minutes.
    amount: i64,
}

/// A project's running totals at the end of each of the last eight weeks, oldest first.
struct Weekly {
    minutes: Vec<i64>,
    /// Minor units, for finance members.
    cost: Option<Vec<i64>>,
}

/// One project as the page shows it.
struct Line {
    project: ProjectId,
    name: String,
    colour: String,
    minutes: i64,
    /// Cost in minor units, for finance members.
    cost: Option<i64>,
    budget: Option<Budget>,
    /// Of that budget.
    percent: Option<u32>,
    over: bool,
    /// Once its report is in.
    weekly: Option<Weekly>,
    /// How long the budget lasts at the pace of the last four weeks.
    lasts: Option<Lasts>,
}

impl Line {
    fn label(&self, currency: Option<Currency>) -> String {
        let mut parts = vec![self.name.clone(), hours(self.minutes)];
        parts.extend(
            self.cost
                .zip(currency)
                .map(|(cost, currency)| Money::new(cost, currency).short()),
        );
        parts.push(
            self.percent
                .map_or_else(|| "no budget".to_owned(), |p| format!("{p}% of budget")),
        );
        parts.extend(match self.lasts {
            Some(Lasts::UsedUp) => Some("used up".to_owned()),
            Some(Lasts::Until(day)) => Some(format!("lasts until {}", date_text(day, day))),
            Some(Lasts::Open) | None => None,
        });
        parts.join(", ")
    }
}

struct Report {
    /// By name.
    lines: Vec<Line>,
    total: Portfolio,
    /// Set for finance members.
    currency: Option<Currency>,
    /// Logged minutes with no rate on their day, so left out of the cost.
    unrated: u32,
    /// Whether this user sees budgets.
    budgets: bool,
    /// Today, as the reports count it.
    today: Day,
    /// Why the weeks are not there, when none are.
    missing: Option<&'static str>,
}

/// "409 h": whole hours, to the nearest (`Reports.dc.html:202`).
pub(super) fn hours(minutes: i64) -> String {
    let whole = (minutes.max(0) + 30) / 60;
    format!("{} h", grouped(whole.unsigned_abs()))
}

/// `project`'s logged minutes, cost and budgets; money only with `currency`, which finance
/// members have.
pub(super) fn spend(
    model: &client::Model,
    project: ProjectId,
    currency: Option<Currency>,
) -> Spend {
    let amount = |kind| model.budget(project, kind).map(|b| b.amount);
    Spend {
        minutes: i64::try_from(model.logged_minutes(project)).unwrap_or(i64::MAX),
        hours_budget: amount(BudgetKind::Hours),
        cost: currency
            .and(model.project_cost(project))
            .map_or(0, |c| c.cost_minor),
        money_budget: currency.and(amount(BudgetKind::Money)),
    }
}

fn budget(spend: &Spend) -> Option<Budget> {
    let set = |amount: Option<i64>| amount.filter(|amount| *amount > 0);
    let of = |money| move |amount| Budget { money, amount };
    let money = set(spend.money_budget).map(of(true));
    money.or_else(|| set(spend.hours_budget).map(of(false)))
}

fn weekly(model: &client::Model, project: ProjectId, currency: Option<Currency>) -> Option<Weekly> {
    let Insights::Ready(report) = model.insights(InsightsOf::Project(project)) else {
        return None;
    };
    let totals = |daily: &[(Day, i64)]| weekly_totals(daily, report.today, WEEKS.into());
    let money = report.money.as_ref().filter(|_| currency.is_some());
    Some(Weekly {
        minutes: totals(&report.hours.daily),
        cost: money.map(|money| totals(&money.cost.daily)),
    })
}

/// How long `project`'s budget lasts at the pace of the last four weeks.
fn lasts(model: &client::Model, project: ProjectId, spend: &Spend) -> Option<Lasts> {
    let budget = budget(spend)?;
    let Insights::Ready(report) = model.insights(InsightsOf::Project(project)) else {
        return None;
    };
    let (gone, daily) = if budget.money {
        (spend.cost, &report.money.as_ref()?.cost.daily)
    } else {
        (spend.minutes, &report.hours.daily)
    };
    let pace = burn_rate(daily, report.today);
    Some(lasts_until(budget.amount, gone, pace, report.today))
}

/// Opening Reports from anywhere.
pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &OpenReports, window, cx| this.open_reports(window, cx)))
}

impl Workspace {
    pub(super) fn open_reports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reports.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let screen = Screen {
                focus: cx.focus_handle(),
                scroll: ScrollHandle::new(),
                open: None,
                foot: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
                opens: Vec::new(),
                heads: [(); 5].map(|()| cx.focus_handle().tab_stop(true)),
                export: cx.focus_handle().tab_stop(true),
                range: cx.focus_handle().tab_stop(true),
                tabs: [(); 3].map(|()| cx.focus_handle().tab_stop(true)),
                menu: Menu::new(),
                measure: Measure::Used,
                weeks: WEEKS,
                hidden: HashSet::new(),
                over: None,
                sort: (Sort::Hours, true),
            };
            screen.focus.focus(window, cx);
            self.reports = Some(screen);
        }
        cx.notify();
    }

    /// True if Reports was open; the issues come back.
    pub(super) fn close_reports(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.reports.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    fn report(&self) -> Report {
        let model = self.engine.model();
        let currency = model.currency().filter(|_| model.finance());
        let mut projects: Vec<_> = model.projects().filter(|p| !p.archived).collect();
        projects.sort_by(|a, b| a.name.cmp(&b.name).then(a.key.cmp(&b.key)));
        let spend: Vec<Spend> = projects
            .iter()
            .map(|project| spend(&model, project.id, currency))
            .collect();
        let total = portfolio(&spend);
        let lines = projects
            .iter()
            .zip(&spend)
            .enumerate()
            .map(|(at, (project, s))| Line {
                project: project.id,
                name: project.name.clone(),
                colour: project.color.clone(),
                minutes: s.minutes,
                cost: currency.map(|_| s.cost),
                budget: budget(s),
                percent: s.budget_percent(),
                over: total.over.contains(&at),
                weekly: weekly(&model, project.id, currency),
                lasts: lasts(&model, project.id, s),
            })
            .collect::<Vec<Line>>();
        let counted = projects.iter().find_map(|project| {
            match model.insights(InsightsOf::Project(project.id)) {
                Insights::Ready(report) => Some(report.today),
                _ => None,
            }
        });
        let online = self.engine.watch().borrow().connection == Connection::Online;
        let loading = projects.iter().any(|project| {
            matches!(
                model.insights(InsightsOf::Project(project.id)),
                Insights::Loading
            )
        });
        let missing = match (
            lines.iter().all(|line| line.weekly.is_none()),
            loading,
            online,
        ) {
            (false, ..) => None,
            _ if lines.is_empty() => Some("No project yet."),
            (_, true, true) => Some("Working out the weeks\u{2026}"),
            (_, true, false) => Some("The weeks come back when you are online."),
            (_, false, _) => Some("The weeks are for project members."),
        };
        let unrated = projects
            .iter()
            .filter_map(|project| currency.and(model.project_cost(project.id)))
            .map(|cost| cost.unrated_minutes)
            .fold(0_u32, u32::saturating_add);
        Report {
            lines,
            total,
            currency,
            unrated,
            budgets: model.budgets(),
            today: counted.unwrap_or_else(today),
            missing,
        }
    }

    /// Home's "Budget used": money spent against money budgets for finance members, else hours
    /// logged against hours budgets; `None` with no budget set.
    pub(super) fn budget_used(&self) -> Option<BudgetUsed> {
        let model = self.engine.model();
        let currency = model.currency().filter(|_| model.finance());
        let spend: Vec<Spend> = model
            .projects()
            .filter(|p| !p.archived)
            .map(|project| spend(&model, project.id, currency))
            .collect();
        drop(model);
        let total = portfolio(&spend);
        match currency {
            Some(currency) if total.money_budget > 0 => Some(BudgetUsed {
                spent: Money::new(total.budgeted_cost, currency).short(),
                percent: nearest_percent(total.budgeted_cost, total.money_budget),
                of: Money::new(total.money_budget, currency).short(),
                share: ui::share(total.budgeted_cost, total.money_budget),
            }),
            _ if total.hours_budget > 0 => Some(BudgetUsed {
                spent: hours_text(total.budgeted_minutes),
                percent: nearest_percent(total.budgeted_minutes, total.hours_budget),
                of: hours_text(total.hours_budget),
                share: ui::share(total.budgeted_minutes, total.hours_budget),
            }),
            _ => None,
        }
    }

    /// True if a menu was open; focus goes back to its button.
    pub(super) fn close_reports_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(screen) = &mut self.reports else {
            return false;
        };
        match screen.menu.close() {
            None => return false,
            Some(Pop::Range) => screen.range.focus(window, cx),
            Some(Pop::Export) => screen.export.focus(window, cx),
        }
        cx.notify();
        true
    }

    fn press_reports_menu(
        &mut self,
        pop: Pop,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = self.reports.as_ref().and_then(|screen| screen.menu.kind());
        if self.close_reports_menu(window, cx) && kind == Some(pop) {
            return;
        }
        if let Some(screen) = &mut self.reports
            && screen.menu.just_closed(event) != Some(pop)
        {
            let (count, at) = match pop {
                Pop::Range => (RANGES.len(), RANGES.iter().position(|n| *n == screen.weeks)),
                Pop::Export => (1, None),
            };
            screen.menu.open(pop, count, at.unwrap_or(0), window, cx);
            cx.notify();
        }
    }

    fn pick_range(&mut self, weeks: u8, window: &mut Window, cx: &mut Context<Self>) {
        self.close_reports_menu(window, cx);
        if let Some(screen) = &mut self.reports {
            screen.weeks = weeks;
        }
    }

    /// Writes hours per project as CSV, or says why not.
    fn export_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_reports_menu(window, cx);
        let rows: Vec<(String, i64, Option<u32>)> = self
            .report()
            .lines
            .into_iter()
            .map(|line| (line.name, line.minutes, line.percent))
            .collect();
        if rows.is_empty() {
            return self.show_toast("Nothing to export: there is no project yet.", cx);
        }
        Self::save_export(
            &format!("loomis-time-{}", super::planning::today()),
            vec![("csv", crate::export::time_csv(&rows).into_bytes())],
            cx,
        );
    }

    fn pick_measure(&mut self, measure: Measure, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.reports {
            screen.measure = measure;
            cx.notify();
        }
    }

    /// The open row's way on: the project's Time & budget.
    fn open_report_line(
        &mut self,
        project: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_reports(window, cx);
        self.select_project(project, window, cx);
        self.open_budget(window, cx);
    }

    /// The same key flips the order; a new one starts A to Z for names, high to low for
    /// figures (`Reports.dc.html:241`).
    fn sort_reports(&mut self, key: Sort, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.reports {
            screen.sort = if screen.sort.0 == key {
                (key, !screen.sort.1)
            } else {
                (key, !matches!(key, Sort::Name | Sort::Lasts))
            };
            cx.notify();
        }
    }

    /// The first four active members by join order, for the team pill, and how many more there are.
    fn team(&self) -> (Vec<(String, Option<ui::Face>)>, usize) {
        let model = self.engine.model();
        let slots = avatar_slots(&model);
        let mut team: Vec<(String, Option<ui::Face>)> = model
            .members()
            .filter(|m| m.status == domain::MembershipStatus::Active)
            .map(|m| (m.name.clone(), slots.get(&m.user).copied()))
            .collect();
        team.sort_by_key(|(_, slot)| (slot.is_none(), *slot));
        let more = team.len().saturating_sub(4);
        team.truncate(4);
        (team, more)
    }
}

/// The table's rows in `sort` order; ties keep name order.
fn sorted(lines: &[Line], (key, high_first): (Sort, bool)) -> Vec<usize> {
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|a, b| {
        let (a, b) = (&lines[*a], &lines[*b]);
        let by = match key {
            Sort::Name => a.name.cmp(&b.name),
            // A budget nobody can tell the end of comes after the ones that end.
            Sort::Lasts => a
                .lasts
                .unwrap_or(Lasts::Open)
                .cmp(&b.lasts.unwrap_or(Lasts::Open)),
            Sort::Hours => a.minutes.cmp(&b.minutes),
            Sort::Cost => a.cost.cmp(&b.cost),
            Sort::Used => a.percent.cmp(&b.percent),
        };
        if high_first { by.reverse() } else { by }
    });
    order
}

/// Reports in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.reports.as_ref()?;
    let p = theme::palette(cx);
    let mut report = this.report();
    // The most hours come first in the charts.
    report
        .lines
        .sort_by_key(|line| std::cmp::Reverse(line.minutes));
    let width = this.page_width(window);
    let team = this.team();
    let open = this.open_report(today());
    let workspace = this.title.clone();
    let screen = this.reports.as_mut()?;
    screen
        .opens
        .resize_with(report.lines.len(), || cx.focus_handle().tab_stop(true));
    if !shows(screen.measure, &report) {
        screen.measure = Measure::Hours;
    }
    let screen = this.reports.as_ref()?;
    let columns = Columns {
        cost: report.currency.is_some(),
        lasts: report.budgets && width > 720.,
    };
    let header = header(workspace, &team, &report, &tokens::page(p.mode), &p);
    let toolbar = toolbar(&report, screen, &p, cx);
    let weeks = weeks::render(&report, screen, width <= THIN, &p, window, cx);
    let table = table(&report, open, (screen, columns), &p, cx);
    let donut = donut(&report, screen.measure, &p, window, cx);
    // `.g2`: 1.9 to 1, one column once the page is under 900 px.
    let wide = width > 900.;
    let pair = div()
        .flex()
        .gap(px(16.))
        .map(|pair| {
            if wide {
                pair.items_start()
            } else {
                pair.flex_col()
            }
        })
        .child(
            div()
                .when(wide, |table| table.flex_grow(1.9).flex_basis(relative(0.)))
                .min_w_0()
                .child(motion::rise_over(
                    "reports-table-in",
                    table,
                    50,
                    motion::RISE,
                )),
        )
        .child(
            div()
                .when(wide, |donut| {
                    donut.flex_grow(1.).flex_basis(relative(0.)).min_w(px(300.))
                })
                .child(motion::rise_over(
                    "reports-donut-in",
                    donut,
                    80,
                    motion::RISE,
                )),
        );
    Some(
        div()
            .id("reports")
            .key_context("Reports")
            .track_focus(&screen.focus)
            .role(Role::Region)
            .aria_label("Reports")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&screen.scroll)
            .child(
                div()
                    .pt(px(22.))
                    .px(px(28.))
                    .pb(px(40.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .child(header)
                    .child(motion::rise_over(
                        "reports-totals-in",
                        totals(&report, width > THIN, &p),
                        0,
                        motion::RISE,
                    ))
                    .child(toolbar)
                    .child(motion::rise_over(
                        "reports-weeks-in",
                        weeks,
                        0,
                        motion::RISE,
                    ))
                    .child(pair),
            )
            .into_any_element(),
    )
}

/// Workspace › Reports, the title with what it covers, and the team (`Reports.dc.html:95-101`).
fn header(
    workspace: SharedString,
    (team, more): &(Vec<(String, Option<ui::Face>)>, usize),
    report: &Report,
    page: &tokens::PageColors,
    p: &theme::Palette,
) -> Div {
    let faces = team.iter().enumerate().map(|(at, (name, slot))| {
        ui::avatar_plain(name, *slot, 24., p)
            .shadow(vec![
                BoxShadow::new(px(0.), px(0.), page.seg.into()).spread_radius(px(2.)),
            ])
            .when(at > 0, |face| face.ml(px(-3.)))
    });
    let mut names: Vec<String> = team.iter().map(|(name, _)| name.clone()).collect();
    if *more > 0 {
        names.push(format!("{more} more"));
    }
    let what = if report.currency.is_some() {
        "Hours and money"
    } else {
        "Hours"
    };
    let title = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(10.))
        .gap_y(px(8.))
        .child(
            div()
                .id("reports-title")
                .role(Role::Heading)
                .aria_label("Reports")
                .text_size(px(24.))
                .line_height(px(30.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child("Reports"),
        )
        .child(
            div()
                .text_size(px(13.))
                .text_color(page.mu)
                .child(format!("{what} across {}", projects(report.lines.len()))),
        );
    let pill = (!team.is_empty()).then(|| {
        div()
            .id("reports-team")
            .role(Role::Group)
            .aria_label(SharedString::from(format!("Team, {}", names.join(", "))))
            .h(px(34.))
            .pl(px(5.))
            .pr(px(9.))
            .rounded_full()
            .bg(page.seg)
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex().children(faces))
            .when(*more > 0, |pill| {
                pill.child(
                    div()
                        .text_size(px(12.5))
                        .text_color(page.tx3)
                        .child(format!("+{more}")),
                )
            })
    });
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
                .child(ui::breadcrumb(
                    "reports-crumbs",
                    [workspace],
                    "Reports",
                    page,
                ))
                .child(title),
        )
        .children(pill)
}

fn projects(count: usize) -> String {
    if count == 1 {
        "1 project".to_owned()
    } else {
        format!("{count} projects")
    }
}

const RANGES: [u8; 2] = [WEEKS, 4];

/// Whether this person sees `measure` at all.
const fn shows(measure: Measure, report: &Report) -> bool {
    match measure {
        Measure::Used => report.budgets,
        Measure::Hours => true,
        Measure::Cost => report.currency.is_some(),
    }
}

/// The measures, how far back, and Export (`Reports.dc.html:107-115`).
fn toolbar(
    report: &Report,
    screen: &Screen,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let tabs = (report.budgets || report.currency.is_some()).then(|| {
        segmented::track("reports-measure", "Measure", Size::Large, p.mode).children(
            MEASURES
                .iter()
                .zip(&screen.tabs)
                .filter(|((measure, ..), _)| shows(*measure, report))
                .map(|(&(measure, name, id), focus)| {
                    segmented::tab(
                        id.into(),
                        name,
                        screen.measure == measure,
                        focus,
                        Size::Large,
                        p.mode,
                    )
                    .px(px(12.))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_measure(measure, cx)))
                    .child(name)
                }),
        )
    });
    let ranged = screen.menu.is_open(Pop::Range);
    let range = ui::outlined("reports-range", "How far back", &screen.range, p)
        .aria_expanded(ranged)
        .on_click(cx.listener(|this, event, window, cx| {
            this.press_reports_menu(Pop::Range, event, window, cx);
        }))
        .child(ui::icon(Icon::Calendar, 15., page.tx))
        .child(ui::words(format!("Last {} weeks", screen.weeks)))
        .child(
            div()
                .opacity(0.6)
                .child(ui::icon(Icon::ChevronDown, 12., page.tx)),
        );
    let open = screen.menu.is_open(Pop::Export);
    let export = ui::primary("export-report", "Export", &screen.export, p)
        .aria_expanded(open)
        .on_click(cx.listener(|this, event, window, cx| {
            this.press_reports_menu(Pop::Export, event, window, cx);
        }))
        .child(ui::icon(Icon::ExportMain, 14., page.onpri))
        .child(ui::words("Export"))
        .child(
            div()
                .opacity(0.7)
                .child(ui::icon(Icon::ChevronDown, 12., page.onpri)),
        );
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .children(tabs)
        .child(div().flex_1())
        .child(
            div()
                .relative()
                .child(range)
                .when(ranged, |wrap| wrap.child(range_menu(screen, &page, cx))),
        )
        .child(
            div()
                .relative()
                .child(export)
                .when(open, |wrap| wrap.child(export_menu(screen, &page, cx))),
        )
}

/// CSV, for a spreadsheet (`Reports.dc.html:273`).
fn export_menu(screen: &Screen, page: &tokens::PageColors, cx: &mut Context<Workspace>) -> Div {
    let csv = menu::item(
        "reports-export-csv",
        screen.menu.rows().first(),
        menu::Text {
            name: "CSV".to_owned(),
            sub: Some("Rows for a spreadsheet".to_owned()),
            mark: menu::Mark::Icon(Icon::Csv),
            ..menu::Text::default()
        },
        false,
        page,
    )
    .on_click(cx.listener(|this, _, window, cx| this.export_report(window, cx)));
    menu::under(
        36.,
        menu::Side::Right,
        pop_panel("Export", page, cx).child(csv),
    )
}

/// The last eight weeks, or the last four.
fn range_menu(screen: &Screen, page: &tokens::PageColors, cx: &mut Context<Workspace>) -> Div {
    let rows = RANGES.into_iter().enumerate().map(|(at, weeks)| {
        let text = menu::Text {
            name: format!("Last {weeks} weeks"),
            ..menu::Text::default()
        };
        let id = format!("reports-range-{weeks}");
        menu::item(
            id,
            screen.menu.rows().get(at),
            text,
            screen.weeks == weeks,
            page,
        )
        .on_click(cx.listener(move |this, _, window, cx| this.pick_range(weeks, window, cx)))
    });
    let rows: Vec<_> = rows.collect();
    let panel = pop_panel("How far back", page, cx).children(rows);
    menu::under(36., menu::Side::Right, panel)
}

fn pop_panel(
    title: &'static str,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let walk: menu::Step = |this, forward, window, cx| {
        if let Some(screen) = &this.reports {
            screen.menu.step(forward, window, cx);
        }
    };
    menu::panel(title, 230., page, walk, cx).on_mouse_down_out(cx.listener(
        |this, event: &MouseDownEvent, window, cx| {
            if let Some(screen) = &mut this.reports {
                screen.menu.pressed_outside(event.position);
            }
            this.close_reports_menu(window, cx);
        },
    ))
}

/// Percent of all budgets used and what they come to: money's for finance members when any is
/// set, else hours'; `None` with no budget.
fn overall(report: &Report) -> Option<(u32, f32, String)> {
    let total = &report.total;
    let (spent, budget, of) = match report.currency {
        Some(currency) if total.money_budget > 0 => (
            total.budgeted_cost,
            total.money_budget,
            Money::new(total.money_budget, currency).short(),
        ),
        _ if total.hours_budget > 0 => (
            total.budgeted_minutes,
            total.hours_budget,
            hours(total.hours_budget),
        ),
        _ => return None,
    };
    Some((nearest_percent(spent, budget), ui::share(spent, budget), of))
}

/// Hours, cost (finance members), budget used and how many projects are past a budget
/// (`Reports.dc.html:102-106, 274`).
fn totals(report: &Report, sparks: bool, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let total = &report.total;
    // Every project's running total added up, week by week.
    let sums = |of: &dyn Fn(&Weekly) -> Option<&Vec<i64>>| -> Vec<i64> {
        let known: Vec<_> = report
            .lines
            .iter()
            .filter_map(|line| of(line.weekly.as_ref()?))
            .collect();
        let count = known.iter().map(|weeks| weeks.len()).max().unwrap_or(0);
        (0..count)
            .map(|at| known.iter().filter_map(|weeks| weeks.get(at)).sum())
            .collect()
    };
    let spark =
        |id: &str, weeks: &[i64], ink| trend(id.to_owned(), weeks, 34., ink).filter(|_| sparks);
    let logged = sums(&|weekly| Some(&weekly.minutes));
    let logged: Vec<i64> = logged.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let cost = report.currency.map(|currency| {
        let detail = if report.unrated > 0 {
            format!("{} without a rate", hours_text(report.unrated.into()))
        } else {
            "At member rates".to_owned()
        };
        let weeks = sums(&|weekly| weekly.cost.as_ref());
        ui::stat_trend(
            "Cost to date",
            Money::new(total.cost, currency).short(),
            (detail, page.mu),
            spark("reports-spark-cost", &weeks, tokens::money_series(p.mode)),
            p,
        )
    });
    let (used, share, of) = overall(report).map_or_else(
        || {
            let set = "Set one in Time & budget".to_owned();
            ("None set".to_owned(), 0., set)
        },
        |(percent, share, of)| (format!("{percent}%"), share, format!("of {of}")),
    );
    let over: Vec<&str> = report
        .lines
        .iter()
        .filter(|line| line.over)
        .map(|line| line.name.as_str())
        .collect();
    let over_detail = if over.is_empty() {
        ("None".to_owned(), page.ok_fg)
    } else {
        (over.join(", "), page.bad_fg)
    };
    let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    let over_share = ui::share(count(over.len()), count(report.lines.len()));
    ui::strip("report-figures", p)
        .role(Role::Group)
        .aria_label("Totals")
        .child(ui::stat_trend(
            "Hours logged",
            hours(total.minutes),
            (projects(report.lines.len()), page.mu),
            spark("reports-spark-hours", &logged, page.acc),
            p,
        ))
        .children(cost)
        .when(report.budgets, |strip| {
            strip
                .child(ui::stat(
                    "Budget used",
                    used,
                    (of, page.mu),
                    ui::meter(&[(share, page.tx2)], p),
                    p,
                ))
                .child(ui::stat(
                    "Over budget",
                    projects(over.len()),
                    over_detail,
                    ui::meter(&[(over_share, tokens::MARK_LATE)], p),
                    p,
                ))
        })
}

/// `border: 1px solid b1; border-radius: 14px; background: card`.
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
        .flex()
        .flex_col()
}

/// A card's 15 px title, with a line under it.
fn card_head(title: &'static str, sub: Option<&'static str>, page: &tokens::PageColors) -> Div {
    div()
        .min_h(px(30.))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(title),
        )
        .children(sub.map(|sub| div().text_size(px(12.5)).text_color(page.mu).child(sub)))
}

/// A cell of `key`'s column: the design's shares of the table's width (35, 14, 13, 14 and 24)
/// over the columns this person sees; Project takes what is left.
fn cell(key: Sort, columns: Columns) -> Div {
    let shown = 72. + if columns.cost { 14. } else { 0. } + if columns.lasts { 14. } else { 0. };
    let share = match key {
        Sort::Name => {
            return div()
                .flex_1()
                .min_w_0()
                .pl(px(16.))
                .pr(px(10.))
                .flex()
                .items_center();
        }
        Sort::Hours => 13.,
        Sort::Lasts | Sort::Cost => 14.,
        Sort::Used => 24.,
    };
    div()
        .w(relative(share / shown))
        .flex_none()
        .pl(px(10.))
        .pr(px(if key == Sort::Used { 16. } else { 10. }))
        .flex()
        .items_center()
        .when(key != Sort::Lasts, Styled::justify_end)
}

/// A sortable header: its name, and an arrow when it orders the table (`Reports.dc.html:131`).
fn head(
    (key, name, id): (Sort, &'static str, &'static str),
    (sort, focus): ((Sort, bool), &FocusHandle),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let on = sort.0 == key;
    let (state, arrow) = match (on, sort.1) {
        (false, _) => ("not sorted", Icon::ToBacklog),
        (true, true) => ("sorted high to low", Icon::ToBacklog),
        (true, false) => ("sorted low to high", Icon::ToSprint),
    };
    let ink = if on { page.tx } else { page.mu };
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(SharedString::from(format!("{name}, {state}")))
        .track_focus(focus)
        .clickable()
        .h(px(26.))
        .rounded(px(6.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .gap(px(5.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .hover(move |head| head.text_color(page.tx))
        .focus_visible(|style| style.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| this.sort_reports(key, cx)))
        .child(name)
        .child(
            div()
                .opacity(if on { 1. } else { 0. })
                .child(ui::icon(arrow, 11., ink)),
        )
}

/// Project, Hours, Cost (finance) and Budget used, over a total row (`Reports.dc.html:130-133`).
fn table(
    report: &Report,
    mut open: Option<Open>,
    (screen, columns): (&Screen, Columns),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let heads: Vec<Div> = HEADS
        .iter()
        .zip(&screen.heads)
        .filter(|((key, _, _), _)| match key {
            Sort::Cost => columns.cost,
            Sort::Lasts => columns.lasts,
            _ => true,
        })
        .map(|(each, focus)| cell(each.0, columns).child(head(*each, (screen.sort, focus), p, cx)))
        .collect();
    let mut rows = Vec::with_capacity(report.lines.len());
    for (rank, (at, focus)) in sorted(&report.lines, screen.sort)
        .into_iter()
        .zip(&screen.opens)
        .enumerate()
    {
        let line = &report.lines[at];
        let under = open.take_if(|open| open.project == line.project);
        let state = (focus, under.is_some());
        let shown = (report.currency, columns);
        rows.push(table_row(rank, line, shown, state, p, cx).into_any_element());
        if let Some(under) = under {
            let colour = theme::hex(&line.colour, page.acc);
            let [dates, budget] = &screen.foot;
            let under = open::render(under, (dates, budget), (colour, columns), p, cx);
            rows.push(under.into_any_element());
        }
    }
    card("report-table", "Projects", &page)
        .overflow_hidden()
        .text_size(px(13.))
        .font_features(theme::tabular())
        .child(div().pt(px(13.)).px(px(16.)).pb(px(6.)).child(card_head(
            "Projects",
            Some(if columns.lasts {
                "Lasts until is based on the last 4 weeks of spending"
            } else {
                "Open a project to see who worked on it"
            }),
            &page,
        )))
        .child(
            // Narrower than its columns, the table scrolls sideways on its own.
            div()
                .id("report-scroll")
                .w_full()
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .child(
                    div()
                        .min_w(px(460.))
                        .flex()
                        .flex_col()
                        .child(div().h(px(38.)).flex().items_center().children(heads))
                        .child(
                            div()
                                .id("report-rows")
                                .role(Role::List)
                                .aria_label("Projects")
                                .children(rows),
                        )
                        .child(footer(report, columns, &page)),
                ),
        )
}

/// Total hours, cost and budget used (`Reports.dc.html:133`).
fn footer(report: &Report, columns: Columns, page: &tokens::PageColors) -> Div {
    let cost = report
        .currency
        .map(|currency| Money::new(report.total.cost, currency).short());
    let used = overall(report).map_or_else(String::new, |(percent, _, _)| format!("{percent}%"));
    div()
        .h(px(46.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .items_center()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .child(cell(Sort::Name, columns).child("Total"))
        .when(columns.lasts, |foot| foot.child(cell(Sort::Lasts, columns)))
        .child(cell(Sort::Hours, columns).child(hours(report.total.minutes)))
        .children(cost.map(|cost| cell(Sort::Cost, columns).child(cost)))
        .child(cell(Sort::Used, columns).child(used))
}

/// One project: tile and name, hours, cost, and budget used as a bar and a percent; the whole
/// row opens it in place (`Reports.dc.html:132`).
fn table_row(
    rank: usize,
    line: &Line,
    (currency, columns): (Option<Currency>, Columns),
    (focus, open): (&FocusHandle, bool),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let project = line.project;
    let colour = theme::hex(&line.colour, page.acc);
    let tint = colour.opacity(match p.mode {
        theme::Mode::Light => 0.102,
        theme::Mode::Dark => 0.149,
    });
    let button = div()
        .id(SharedString::from(format!("report-open-{rank}")))
        .debug_selector(move || format!("report-row-{rank}"))
        .role(Role::Button)
        .aria_label(SharedString::from(line.name.clone()))
        .aria_expanded(open)
        .track_focus(focus)
        .absolute()
        .inset_0()
        .rounded(px(8.))
        .border_2()
        .border_color(transparent_black())
        .clickable()
        .focus_visible(|style| style.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_report(project, cx)));
    let turn = if open { FRAC_PI_2 } else { 0. };
    let chevron = ui::icon(Icon::Chevron, 13., page.mu)
        .with_transformation(Transformation::rotate(radians(turn)));
    let tile = div()
        .flex_none()
        .size(px(30.))
        .rounded(px(9.))
        .bg(tint)
        .flex()
        .items_center()
        .justify_center()
        .child(div().size(px(8.)).rounded_full().bg(colour));
    div()
        .id(SharedString::from(format!("report-line-{rank}")))
        .role(Role::ListItem)
        .aria_label(SharedString::from(line.label(currency)))
        .relative()
        .h(px(46.))
        .border_t_1()
        .border_color(page.line)
        .hover(move |row| row.bg(page.row_hov_card))
        .flex()
        .items_center()
        .text_color(page.tx)
        .child(
            cell(Sort::Name, columns)
                .gap(px(10.))
                .child(chevron)
                .child(tile)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(line.name.clone()),
                ),
        )
        .when(columns.lasts, |row| {
            row.child(lasts_cell(line, columns, today(), &page))
        })
        .child(cell(Sort::Hours, columns).child(hours(line.minutes)))
        .children(line.cost.zip(currency).map(|(cost, currency)| {
            cell(Sort::Cost, columns).child(Money::new(cost, currency).short())
        }))
        .child(used_cell(line, columns, p))
        .child(button)
}

/// Budget used: a 5 px bar in the project's colour, red past all of it, and the percent.
fn used_cell(line: &Line, columns: Columns, p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    let (fill, ink) = if line.percent.is_some_and(|n| n > 100) {
        (tokens::MARK_LATE, page.bad_fg)
    } else {
        (ink(line, p), page.tx2)
    };
    let share = line.percent.map_or(0., |n| ui::share(n.into(), 100));
    let percent = line
        .percent
        .map_or_else(|| "\u{2014}".to_owned(), |n| format!("{n}%"));
    cell(Sort::Used, columns)
        .gap(px(10.))
        .child(
            div()
                .flex_1()
                .max_w(px(110.))
                .child(ui::meter(&[(share, fill)], p)),
        )
        .child(
            div()
                .w(px(44.))
                .flex_none()
                .flex()
                .justify_end()
                .text_color(ink)
                .child(percent),
        )
}

/// Each project's share of the hours, or of the cost on the Cost tab
/// (`Reports.dc.html:171-180`).
fn donut(
    report: &Report,
    measure: Measure,
    p: &theme::Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let cost = report.currency.filter(|_| measure == Measure::Cost);
    let value = |line: &Line| match cost {
        Some(_) => line.cost.unwrap_or(0),
        None => line.minutes,
    };
    let text = |amount: i64| match cost {
        Some(currency) => Money::new(amount, currency).short(),
        None => hours(amount),
    };
    let (title, total) = match cost {
        Some(_) => ("Share of cost", report.total.cost),
        None => ("Share of hours", report.total.minutes),
    };
    let label = if total == 0 {
        format!("{title}, nothing logged yet")
    } else {
        format!("{title}, {} in total", text(total))
    };
    let ring = Donut {
        id: "reports-share",
        label: title.to_owned(),
        play: title.to_owned(),
        parts: report
            .lines
            .iter()
            .map(|line| Part {
                name: line.name.clone().into(),
                ink: ink(line, p),
                amount: value(line),
                text: text(value(line)),
            })
            .collect(),
        total: (text(total), "Total"),
        look: Look::Over,
    };
    card("report-share", label, &page)
        .pt(px(13.))
        .pr(px(10.))
        .pb(px(12.))
        .pl(px(10.))
        .gap(px(16.))
        .font_features(theme::tabular())
        .child(card_head(title, None, &page).pl(px(6.)))
        .child(ring.render(&page, window, cx))
}

/// A project's colour as a chart draws it.
fn ink(line: &Line, p: &theme::Palette) -> Rgba {
    tokens::series(theme::hex(&line.colour, tokens::page(p.mode).acc), p.mode)
}

/// "Jan 4", "Used up", or a dash when nobody can tell: a warning under four weeks, late under one.
fn lasts_cell(line: &Line, columns: Columns, today: Day, page: &tokens::PageColors) -> Div {
    let (text, ink) = match line.lasts {
        Some(Lasts::UsedUp) => ("Used up".to_owned(), page.bad_fg),
        Some(Lasts::Until(day)) => {
            let left = day.days() - today.days();
            let ink = match left {
                ..7 => page.bad_fg,
                7..28 => page.warn_fg,
                _ => page.tx3,
            };
            // Within a year the month and day say enough.
            let day = date_text(day, if left < 365 { day } else { today });
            (day, ink)
        }
        Some(Lasts::Open) | None => ("\u{2014}".to_owned(), page.mu),
    };
    cell(Sort::Lasts, columns).text_color(ink).child(text)
}
