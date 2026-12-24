//! Reports (G then R): hours, cost and budgets across every project this person sees
//! (`Reports.dc.html`). Money shows for finance members only. A project's row opens in place:
//! its people, its burn against the budget, and the way to its Time & budget. D sets its dates.
use std::f32::consts::FRAC_PI_2;

use crate::scale::px;
use crate::theme::wave::zone;
use domain::{Currency, Money, Portfolio, ProjectId, Spend, grouped, nearest_percent, portfolio};
use gpui_kit::{
    AnyElement, BoxShadow, ClickEvent, Div, FocusHandle, FontWeight, MouseDownEvent, Rgba, Role,
    ScrollHandle, SharedString, Stateful, Transformation, Window, canvas, div, prelude::*, radians,
    relative, transparent_black,
};
use protocol::BudgetKind;

use super::{
    OpenReports, Workspace,
    budget::hours_text,
    conversation::initials,
    home::BudgetUsed,
    menu::{self, Menu},
    planning::today,
    project_header::avatar_slots,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    motion, theme,
    ui::{self, tokens},
};

mod burn;
mod open;

use open::Open;

/// What the donut shares out (`Reports.dc.html:271`); Cost is for finance members.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Measure {
    Hours,
    Cost,
}

const MEASURES: [(Measure, &str, &str); 2] = [
    (Measure::Hours, "Hours", "reports-tab-hours"),
    (Measure::Cost, "Cost", "reports-tab-cost"),
];

/// What the Projects table is ordered by (`Reports.dc.html:241`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Name,
    Hours,
    Cost,
    Used,
}

const HEADS: [(Sort, &str, &str); 4] = [
    (Sort::Name, "Project", "reports-sort-project"),
    (Sort::Hours, "Hours", "reports-sort-hours"),
    (Sort::Cost, "Cost", "reports-sort-cost"),
    (Sort::Used, "Budget used", "reports-sort-used"),
];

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
    /// One legend row per project, by name.
    legend: Vec<FocusHandle>,
    heads: [FocusHandle; 4],
    tabs: [FocusHandle; 2],
    export: FocusHandle,
    /// Export's menu.
    menu: Menu<()>,
    measure: Measure,
    /// The key, and whether it runs high to low.
    sort: (Sort, bool),
    /// The project whose slice of the donut is under the pointer, by its place in the table's
    /// name order.
    seg: Option<usize>,
}

/// One project as the page shows it.
struct Line {
    project: ProjectId,
    name: String,
    colour: String,
    minutes: i64,
    /// Cost in minor units, for finance members.
    cost: Option<i64>,
    /// Budget used: money's when this person sees it and it is set, else hours'.
    percent: Option<u32>,
    over: bool,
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
                legend: Vec::new(),
                heads: [(); 4].map(|()| cx.focus_handle().tab_stop(true)),
                export: cx.focus_handle().tab_stop(true),
                tabs: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
                menu: Menu::new(),
                measure: Measure::Hours,
                sort: (Sort::Hours, true),
                seg: None,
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
        self.engine.open_insights(None);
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
                percent: s.budget_percent(),
                over: total.over.contains(&at),
            })
            .collect();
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

    /// True if Export's menu was open; focus goes back to its button.
    pub(super) fn close_reports_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(screen) = &mut self.reports else {
            return false;
        };
        if screen.menu.close().is_none() {
            return false;
        }
        screen.export.focus(window, cx);
        cx.notify();
        true
    }

    fn press_export(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_reports_menu(window, cx) {
            return;
        }
        if let Some(screen) = &mut self.reports
            && screen.menu.just_closed(event).is_none()
        {
            screen.menu.open((), 1, 0, window, cx);
            cx.notify();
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
                (key, key != Sort::Name)
            };
            cx.notify();
        }
    }

    fn hover_slice(&mut self, at: usize, inside: bool, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.reports {
            let seg = if inside {
                Some(at)
            } else {
                screen.seg.filter(|seg| *seg != at)
            };
            if seg != screen.seg {
                screen.seg = seg;
                cx.notify();
            }
        }
    }

    /// The first four active members by join order, for the team pill, and how many more there are.
    fn team(&self) -> (Vec<(String, Option<usize>)>, usize) {
        let model = self.engine.model();
        let slots = avatar_slots(&model);
        let mut team: Vec<(String, Option<usize>)> = model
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
    let report = this.report();
    let team = this.team();
    let open = this.open_report(today());
    let workspace = this.title.clone();
    let screen = this.reports.as_mut()?;
    for handles in [&mut screen.opens, &mut screen.legend] {
        handles.resize_with(report.lines.len(), || cx.focus_handle().tab_stop(true));
    }
    if report.currency.is_none() {
        screen.measure = Measure::Hours;
    }
    let screen = this.reports.as_ref()?;
    // A legend row under the keyboard picks its slice as the pointer does.
    let seg = screen
        .seg
        .or_else(|| screen.legend.iter().position(|row| row.is_focused(window)));
    let header = zone("reports-header", &p, |p| {
        header(workspace, &team, &report, &tokens::page(p.mode), p)
    });
    let toolbar = zone("reports-toolbar", &p, |p| toolbar(&report, screen, p, cx));
    let table = zone("reports-table", &p, |p| table(&report, open, screen, p, cx));
    let donut = zone("reports-donut", &p, |p| {
        donut(&report, screen.measure, (seg, &screen.legend), p, cx)
    });
    // `.g2`: 1.9 to 1, one column once the page is under 900 px.
    let columns = div()
        .flex()
        .flex_wrap()
        .items_start()
        .gap(px(16.))
        .child(
            div()
                .flex_grow(1.9)
                .flex_basis(relative(0.))
                .min_w(px(528.))
                .child(motion::rise_over("reports-table-in", table, 50, 300)),
        )
        .child(
            div()
                .flex_grow(1.)
                .flex_basis(relative(0.))
                .min_w(px(300.))
                .child(motion::rise_over("reports-donut-in", donut, 80, 300)),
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
                        zone("reports-totals", &p, |p| totals(&report, p)),
                        0,
                        300,
                    ))
                    .child(toolbar)
                    .child(columns),
            )
            .into_any_element(),
    )
}

/// Workspace › Reports, the title with what it covers, and the team (`Reports.dc.html:95-101`).
fn header(
    workspace: SharedString,
    (team, more): &(Vec<(String, Option<usize>)>, usize),
    report: &Report,
    page: &tokens::PageColors,
    p: &theme::Palette,
) -> Div {
    let faces = team.iter().enumerate().map(|(at, (name, slot))| {
        initials(name, *slot, 24., 9.1, p)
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

/// Hours and Cost for finance members, and Export (`Reports.dc.html:107-115`).
fn toolbar(
    report: &Report,
    screen: &Screen,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let tabs = report.currency.map(|_| {
        segmented::track("reports-measure", "Measure", Size::Large, p.mode).children(
            MEASURES
                .iter()
                .zip(&screen.tabs)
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
    let open = screen.menu.is_open(());
    let export = ui::primary("export-report", "Export", &screen.export, p)
        .aria_expanded(open)
        .on_click(cx.listener(Workspace::press_export))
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
    let walk: menu::Step = |this, forward, window, cx| {
        if let Some(screen) = &this.reports {
            screen.menu.step(forward, window, cx);
        }
    };
    let panel = menu::panel("Export", 230., page, walk, cx)
        .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
            if let Some(screen) = &mut this.reports {
                screen.menu.pressed_outside(event.position);
            }
            this.close_reports_menu(window, cx);
        }))
        .child(csv);
    menu::under(36., menu::Side::Right, panel)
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
fn totals(report: &Report, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let total = &report.total;
    // The parts fill 98%, leaving room for the gaps between them.
    let parts = |value: &dyn Fn(&Line) -> i64, whole: i64| -> Vec<(f32, Rgba)> {
        report
            .lines
            .iter()
            .map(|line| {
                let share = ui::share(value(line), whole) * 0.98;
                (share, theme::hex(&line.colour, page.acc))
            })
            .collect()
    };
    let cost = report.currency.map(|currency| {
        let detail = if report.unrated > 0 {
            format!("{} without a rate", hours_text(report.unrated.into()))
        } else {
            "At member rates".to_owned()
        };
        ui::stat(
            "Cost to date",
            Money::new(total.cost, currency).short(),
            (detail, page.mu),
            ui::meter(&parts(&|line| line.cost.unwrap_or(0), total.cost), p),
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
        .child(ui::stat(
            "Hours logged",
            hours(total.minutes),
            (projects(report.lines.len()), page.mu),
            ui::meter(&parts(&|line| line.minutes, total.minutes), p),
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

/// A cell of `key`'s column: the design's shares of the table's width (36, 13, 14 and 24) over
/// the columns this person sees; Project takes what is left.
fn cell(key: Sort, money: bool) -> Div {
    let shown = if money { 87. } else { 73. };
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
        Sort::Cost => 14.,
        Sort::Used => 24.,
    };
    div()
        .w(relative(share / shown))
        .flex_none()
        .pl(px(10.))
        .pr(px(if key == Sort::Used { 16. } else { 10. }))
        .flex()
        .items_center()
        .justify_end()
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
        .cursor_pointer()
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
    screen: &Screen,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let money = report.currency.is_some();
    let columns: Vec<Div> = HEADS
        .iter()
        .zip(&screen.heads)
        .filter(|((key, _, _), _)| money || *key != Sort::Cost)
        .map(|(each, focus)| cell(each.0, money).child(head(*each, (screen.sort, focus), p, cx)))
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
        rows.push(table_row(rank, line, report.currency, state, p, cx).into_any_element());
        if let Some(under) = under {
            let colour = theme::hex(&line.colour, page.acc);
            let [dates, budget] = &screen.foot;
            let under = open::render(under, (dates, budget), (colour, money), p, cx);
            rows.push(under.into_any_element());
        }
    }
    card("report-table", "Projects", &page)
        .overflow_hidden()
        .text_size(px(13.))
        .font_features(theme::tabular())
        .child(div().pt(px(13.)).px(px(16.)).pb(px(6.)).child(card_head(
            "Projects",
            Some("Open a project to see who worked on it"),
            &page,
        )))
        .child(div().h(px(38.)).flex().items_center().children(columns))
        .child(
            div()
                .id("report-rows")
                .role(Role::List)
                .aria_label("Projects")
                .children(rows),
        )
        .child(footer(report, &page))
}

/// Total hours, cost and budget used (`Reports.dc.html:133`).
fn footer(report: &Report, page: &tokens::PageColors) -> Div {
    let money = report.currency.is_some();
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
        .child(cell(Sort::Name, money).child("Total"))
        .child(cell(Sort::Hours, money).child(hours(report.total.minutes)))
        .children(cost.map(|cost| cell(Sort::Cost, money).child(cost)))
        .child(cell(Sort::Used, money).child(used))
}

/// One project: tile and name, hours, cost, and budget used as a bar and a percent; the whole
/// row opens it in place (`Reports.dc.html:132`).
fn table_row(
    rank: usize,
    line: &Line,
    currency: Option<Currency>,
    (focus, open): (&FocusHandle, bool),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let money = currency.is_some();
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
        .cursor_pointer()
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
            cell(Sort::Name, money)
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
        .child(cell(Sort::Hours, money).child(hours(line.minutes)))
        .children(line.cost.zip(currency).map(|(cost, currency)| {
            cell(Sort::Cost, money).child(Money::new(cost, currency).short())
        }))
        .child(used_cell(line, money, colour, p))
        .child(button)
}

/// Budget used: a 5 px bar in the project's colour, red past all of it, and the percent.
fn used_cell(line: &Line, money: bool, colour: Rgba, p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    let (fill, ink) = if line.percent.is_some_and(|n| n > 100) {
        (tokens::MARK_LATE, page.bad_fg)
    } else {
        (colour, page.tx2)
    };
    let share = line.percent.map_or(0., |n| ui::share(n.into(), 100));
    let percent = line
        .percent
        .map_or_else(|| "\u{2014}".to_owned(), |n| format!("{n}%"));
    cell(Sort::Used, money)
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

/// `2.5` of the ring's `2π × 48` units between slices (`Reports.dc.html:271, 285`).
const GAP: f32 = 2.5 / (std::f32::consts::TAU * 48.);

/// The donut's slices: share, colour and whether it is the picked one, painted with a gap after
/// each when there is more than one; a bare `track` when there is nothing to share
/// (`Reports.dc.html:135, 285`).
fn donut_ring(slices: Vec<(f32, Rgba, bool)>, track: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let centre = bounds.center();
            // The design's 120-unit view box is drawn 186 px wide.
            let band = |width: f32| ui::Band {
                radius: 74.4,
                width: width * 1.55,
                round: false,
            };
            if slices.is_empty() {
                ui::arc(centre, band(14.), (0., 1.), track, window);
            }
            let picked = slices.iter().any(|(_, _, on)| *on);
            let gap = if slices.len() > 1 { GAP } else { 0. };
            let mut from = 0.;
            for (share, colour, on) in &slices {
                let to = (from + share - gap).max(from);
                let (width, colour) = match (picked, *on) {
                    (true, true) => (17., *colour),
                    (true, false) => (14., colour.opacity(0.3)),
                    (false, _) => (14., *colour),
                };
                if to > from {
                    ui::arc(centre, band(width), (from, to), colour, window);
                }
                from += share;
            }
        },
    )
    .absolute()
    .size_full()
}

/// One legend row: swatch, name, share and amount; pointing at it or focusing it picks its slice
/// (`Reports.dc.html:136`).
fn legend_row(
    at: usize,
    line: &Line,
    (percent, amount): (u32, String),
    focus: &FocusHandle,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let hov = page.hov;
    div()
        .id(SharedString::from(format!("reports-legend-{at}")))
        .debug_selector(move || format!("reports-legend-{at}"))
        .role(Role::Image)
        .aria_label(SharedString::from(format!(
            "{}, {percent}%, {amount}",
            line.name
        )))
        .track_focus(focus)
        .h(px(32.))
        .px(px(7.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|style| style.border_color(tokens::FOCUS_RING))
        .hover(move |row| row.bg(hov))
        .flex()
        .items_center()
        .gap(px(9.))
        .text_size(px(13.))
        .text_color(page.tx)
        .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
            this.hover_slice(at, *inside, cx);
        }))
        .child(
            div()
                .size(px(9.))
                .flex_none()
                .rounded(px(3.))
                .bg(theme::hex(&line.colour, page.acc)),
        )
        .child(div().flex_1().min_w_0().truncate().child(line.name.clone()))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(format!("{percent}%")),
        )
        .child(
            div()
                .min_w(px(56.))
                .flex()
                .justify_end()
                .font_weight(FontWeight::MEDIUM)
                .child(amount),
        )
}

/// Each project's share of the hours, or of the cost on the Cost tab, as a ring with the total or
/// the picked project inside, over a legend (`Reports.dc.html:134-136`).
fn donut(
    report: &Report,
    measure: Measure,
    (seg, focus): (Option<usize>, &[FocusHandle]),
    p: &theme::Palette,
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
    let slices: Vec<(f32, Rgba, bool)> = report
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| value(line) > 0)
        .map(|(at, line)| {
            let colour = theme::hex(&line.colour, page.acc);
            (ui::share(value(line), total), colour, seg == Some(at))
        })
        .collect();
    let (middle, under) = seg.and_then(|at| report.lines.get(at)).map_or_else(
        || (text(total), "Total".to_owned()),
        |line| (text(value(line)), line.name.clone()),
    );
    let label = if total == 0 {
        format!("{title}, nothing logged yet")
    } else {
        format!("{title}, {} in total", text(total))
    };
    let rows: Vec<Stateful<Div>> = report
        .lines
        .iter()
        .zip(focus)
        .enumerate()
        .map(|(at, (line, focus))| {
            let amount = value(line);
            let share = nearest_percent(amount, total);
            legend_row(at, line, (share, text(amount)), focus, &page, cx)
        })
        .collect();
    card("report-share", label, &page)
        .pt(px(13.))
        .pr(px(10.))
        .pb(px(12.))
        .pl(px(16.))
        .gap(px(16.))
        .font_features(theme::tabular())
        .child(card_head(title, None, &page))
        .child(
            div()
                .relative()
                .self_center()
                .size(px(186.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(1.))
                .child(donut_ring(slices, page.track))
                .child(
                    div()
                        .text_size(px(23.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child(middle),
                )
                .child(
                    div()
                        .max_w(px(130.))
                        .truncate()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(under),
                ),
        )
        .child(div().flex().flex_col().ml(px(-6.)).children(rows))
}
