//! Reports (G then R): hours, cost and budgets across every project this person sees
//! (`Reports.dc.html`). Money shows for finance members only. A project's Open button goes to
//! its Time & budget.
use crate::scale::px;
use domain::{Currency, Money, Portfolio, ProjectId, Spend, grouped, nearest_percent, portfolio};
use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, Rgba, Role, SharedString, Stateful, Window, canvas,
    component::tooltip::Tooltip, div, prelude::*, relative,
};
use protocol::BudgetKind;

use super::{
    OpenReports, Workspace, budget::hours_text, conversation::initials, home::BudgetUsed,
    project_header::avatar_slots,
};
use crate::{
    icons::Icon,
    motion, theme,
    ui::{self, tokens},
};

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
    focus: FocusHandle,
    /// One Open button per table row, in order.
    opens: Vec<FocusHandle>,
    heads: [FocusHandle; 4],
    export: FocusHandle,
    export_table: FocusHandle,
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
                opens: Vec::new(),
                heads: [(); 4].map(|()| cx.focus_handle().tab_stop(true)),
                export: cx.focus_handle().tab_stop(true),
                export_table: cx.focus_handle().tab_stop(true),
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

    /// Writes hours per project as CSV in Documents, or says why not.
    fn export_report(&mut self, cx: &mut Context<Self>) {
        let rows: Vec<(String, i64, Option<u32>)> = self
            .report()
            .lines
            .into_iter()
            .map(|line| (line.name, line.minutes, line.percent))
            .collect();
        if rows.is_empty() {
            return self.show_toast("Nothing to export: there is no project yet.", cx);
        }
        let folder = crate::paths::documents();
        let path = folder.join(format!("loomis-time-{}.csv", super::planning::today()));
        let written = std::fs::create_dir_all(&folder)
            .and_then(|()| std::fs::write(&path, crate::export::time_csv(&rows)));
        match written {
            Ok(()) => self.show_toast(format!("Exported to {}", path.display()), cx),
            Err(error) => self.show_toast(format!("Could not export: {error}"), cx),
        }
    }

    /// A row's Open: the project's Time & budget.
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

    /// The first four active members by join order, for the team pill.
    fn team(&self) -> Vec<(String, Option<usize>)> {
        let model = self.engine.model();
        let slots = avatar_slots(&model);
        let mut team: Vec<(String, Option<usize>)> = model
            .members()
            .filter(|m| m.status == domain::MembershipStatus::Active)
            .map(|m| (m.name.clone(), slots.get(&m.user).copied()))
            .collect();
        team.sort_by_key(|(_, slot)| (slot.is_none(), *slot));
        team.truncate(4);
        team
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
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.reports.as_ref()?;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let report = this.report();
    let team = this.team();
    let workspace = this.title.clone();
    let screen = this.reports.as_mut()?;
    while screen.opens.len() < report.lines.len() {
        screen.opens.push(cx.focus_handle().tab_stop(true));
    }
    screen.opens.truncate(report.lines.len());
    let (focus, opens, heads, export, export_table, sort, seg) = (
        screen.focus.clone(),
        screen.opens.clone(),
        screen.heads.clone(),
        screen.export.clone(),
        screen.export_table.clone(),
        screen.sort,
        screen.seg,
    );
    let header = header(workspace, &team, &export, &p, cx);
    let table = table(&report, (sort, &heads), &opens, &export_table, &p, cx);
    let donut = donut(&report, seg, &p, cx);
    Some(
        div()
            .id("reports")
            .key_context("Reports")
            .track_focus(&focus)
            .role(Role::Region)
            .aria_label("Reports")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .bg(page.bg)
            .child(
                div()
                    .pt(px(20.))
                    .px(px(24.))
                    .pb(px(28.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(header)
                    .child(motion::rise_in("reports-totals-in", totals(&report, &p), 0))
                    .child(
                        div()
                            .flex()
                            .items_stretch()
                            .gap(px(16.))
                            .child(
                                div()
                                    .flex_grow(2.1)
                                    .flex_basis(relative(0.))
                                    .min_w_0()
                                    .child(motion::rise_in("reports-table-in", table, 60)),
                            )
                            .child(
                                div()
                                    .flex_grow(1.)
                                    .flex_basis(relative(0.))
                                    .min_w(px(280.))
                                    .child(motion::rise_in("reports-donut-in", donut, 100)),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

/// Workspace › Reports and the title, the team, and Export report (`Reports.dc.html:35-45`).
fn header(
    workspace: SharedString,
    team: &[(String, Option<usize>)],
    export: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let faces = team.iter().enumerate().map(|(at, (name, slot))| {
        initials(name, *slot, 26., 10., p)
            .border_2()
            .border_color(page.seg)
            .when(at > 0, |face| face.ml(px(-8.)))
    });
    let names = team
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .min_w(px(260.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .id("reports-crumbs")
                        .role(Role::Navigation)
                        .aria_label("Breadcrumb")
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(13.))
                        .text_color(page.mu)
                        .child(workspace)
                        .child(ui::icon(Icon::Chevron, 12., page.mu))
                        .child(div().text_color(page.tx2).child("Reports")),
                )
                .child(
                    div()
                        .id("reports-title")
                        .role(Role::Heading)
                        .aria_label("Reports")
                        .text_size(px(24.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child("Reports"),
                ),
        )
        .when(!team.is_empty(), |row| {
            row.child(
                div()
                    .id("reports-team")
                    .role(Role::Group)
                    .aria_label(SharedString::from(format!("Team, {names}")))
                    .h(px(34.))
                    .px(px(4.))
                    .rounded_full()
                    .bg(page.seg)
                    .flex()
                    .items_center()
                    .children(faces),
            )
        })
        .child(
            ui::primary("export-report", "Export report", export, p)
                .px(px(14.))
                .on_click(cx.listener(|this, _, _, cx| this.export_report(cx)))
                .child(ui::icon(Icon::Download, 14., page.onpri))
                .child("Export report"),
        )
}

/// One totals cell: label, figure, and what it is of (`Reports.dc.html:48-51`).
fn total_cell(
    label: &'static str,
    value: String,
    sub: String,
    ink: Rgba,
    last: bool,
    p: &theme::Palette,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    div()
        .id(label)
        .role(Role::Group)
        .aria_label(SharedString::from(format!("{label}, {value}, {sub}")))
        .flex_1()
        .min_w(px(190.))
        .px(px(16.))
        .py(px(12.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .when(!last, |cell| cell.border_r_1().border_color(page.b1))
        .child(div().text_size(px(12.5)).text_color(page.mu).child(label))
        .child(
            div()
                .font_family(theme::MONO)
                .font_features(theme::tabular())
                .text_size(px(20.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .child(value),
        )
        .child(div().text_size(px(12.)).text_color(page.mu).child(sub))
}

/// Hours, cost (finance members), budget used and how many projects are past a budget.
fn totals(report: &Report, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let total = &report.total;
    let cost = report.currency.map(|currency| {
        let sub = if report.unrated > 0 {
            format!("{} without a rate", hours_text(report.unrated.into()))
        } else {
            "At member rates".to_owned()
        };
        (Money::new(total.cost, currency).short(), sub)
    });
    let (used, of) = match report.currency {
        Some(currency) if total.money_budget > 0 => (
            format!(
                "{}%",
                nearest_percent(total.budgeted_cost, total.money_budget)
            ),
            format!("of {}", Money::new(total.money_budget, currency).short()),
        ),
        _ if total.hours_budget > 0 => (
            format!(
                "{}%",
                nearest_percent(total.budgeted_minutes, total.hours_budget)
            ),
            format!("of {}", hours(total.hours_budget)),
        ),
        _ => ("None set".to_owned(), "Set one in Time & budget".to_owned()),
    };
    let over: Vec<&str> = report
        .lines
        .iter()
        .filter(|line| line.over)
        .map(|line| line.name.as_str())
        .collect();
    let over_ink = if over.is_empty() { page.tx } else { page.bad };
    let over_names = if over.is_empty() {
        "None".to_owned()
    } else {
        over.join(", ")
    };
    div()
        .id("report-figures")
        .role(Role::Group)
        .aria_label("Totals")
        .flex()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .child(total_cell(
            "Hours logged",
            hours(total.minutes),
            "Since projects started".to_owned(),
            page.tx,
            false,
            p,
        ))
        .children(cost.map(|(cost, sub)| total_cell("Cost to date", cost, sub, page.tx, false, p)))
        .child(total_cell("Budget used", used, of, page.tx, false, p))
        .child(total_cell(
            "Over budget",
            over.len().to_string(),
            over_names,
            over_ink,
            true,
            p,
        ))
}

/// `border: 1px solid b1; border-radius: 14px; background: card`.
fn card(id: &'static str, label: &'static str, page: &tokens::PageColors) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(label)
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
}

/// The Projects table's column widths (`Reports.dc.html:120-127`, measured).
const NO: f32 = 36.;
const HOURS: f32 = 104.;
const COST: f32 = 104.;
const USED: f32 = 139.;
const ACTION: f32 = 76.;

fn mono(text: impl Into<SharedString>, size: f32) -> Div {
    div()
        .font_family(theme::MONO)
        .font_features(theme::tabular())
        .text_size(px(size))
        .child(text.into())
}

/// A sortable header: its name and an arrow, full strength when it orders the table
/// (`Reports.dc.html:120-127`).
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
                .opacity(if on { 1. } else { 0.35 })
                .child(ui::icon(arrow, 11., ink)),
        )
}

/// No, Project, Hours, Cost (finance), Budget used and Open, over a total row
/// (`Reports.dc.html:110-152`).
fn table(
    report: &Report,
    (sort, heads): ((Sort, bool), &[FocusHandle; 4]),
    opens: &[FocusHandle],
    export: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let order = sorted(&report.lines, sort);
    let header = columns(report.currency.is_some(), (sort, heads), p, cx);
    let rows: Vec<Stateful<Div>> = order
        .iter()
        .enumerate()
        .map(|(rank, at)| {
            let line = &report.lines[*at];
            table_row(rank, line, report.currency, opens.get(rank), p, cx)
        })
        .collect();
    card("report-table", "Projects", &page)
        .min_w_0()
        .flex()
        .flex_col()
        .child(table_head(export, p, cx))
        .child(
            div()
                .px(px(10.))
                .pb(px(10.))
                .text_size(px(13.))
                .child(header)
                .child(
                    div()
                        .id("report-rows")
                        .role(Role::List)
                        .aria_label("Projects")
                        .children(rows),
                )
                .child(footer(report)),
        )
}

/// No, the sortable headers and Action on the header band (`Reports.dc.html:119-128`).
fn columns(
    money: bool,
    (sort, heads): ((Sort, bool), &[FocusHandle; 4]),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    div()
        .h(px(38.))
        .rounded(px(9.))
        .bg(page.thead)
        .flex()
        .items_center()
        .text_size(px(12.))
        .text_color(page.mu)
        .child(
            div()
                .w(px(NO))
                .pl(px(10.))
                .flex_none()
                .font_weight(FontWeight::BOLD)
                .child("No"),
        )
        .children(
            HEADS
                .iter()
                .zip(heads)
                .filter(|((key, _, _), _)| money || *key != Sort::Cost)
                .map(|(each, focus)| {
                    let cell = head(*each, (sort, focus), p, cx);
                    match each.0 {
                        Sort::Name => div().flex_1().min_w_0().child(cell),
                        Sort::Hours | Sort::Cost => div()
                            .w(px(HOURS))
                            .flex_none()
                            .pr(px(22.))
                            .flex()
                            .justify_end()
                            .child(cell),
                        Sort::Used => div().w(px(USED)).flex_none().pr(px(16.)).child(cell),
                    }
                }),
        )
        .child(
            div()
                .w(px(ACTION))
                .flex_none()
                .pr(px(10.))
                .flex()
                .justify_end()
                .font_weight(FontWeight::MEDIUM)
                .child("Action"),
        )
}

/// Total hours, cost and budget used (`Reports.dc.html:143-150`).
fn footer(report: &Report) -> Div {
    let total = &report.total;
    let cost = report
        .currency
        .map(|currency| Money::new(total.cost, currency).short());
    let used = match report.currency {
        Some(_) if total.money_budget > 0 => {
            Some(nearest_percent(total.budgeted_cost, total.money_budget))
        }
        _ if total.hours_budget > 0 => {
            Some(nearest_percent(total.budgeted_minutes, total.hours_budget))
        }
        _ => None,
    };
    div()
        .h(px(46.))
        .flex()
        .items_center()
        .font_weight(FontWeight::SEMIBOLD)
        .child(div().w(px(NO)).flex_none())
        .child(div().flex_1().child("Total"))
        .child(
            mono(hours(total.minutes), 13.)
                .w(px(HOURS))
                .flex_none()
                .pr(px(22.))
                .flex()
                .justify_end(),
        )
        .when_some(cost, |row, cost| {
            row.child(
                mono(cost, 13.)
                    .w(px(COST))
                    .flex_none()
                    .pr(px(22.))
                    .flex()
                    .justify_end(),
            )
        })
        .child(
            mono(used.map_or_else(String::new, |n| format!("{n}%")), 12.5)
                .w(px(USED))
                .flex_none()
                .pr(px(16.))
                .flex()
                .justify_end(),
        )
        .child(div().w(px(ACTION)).flex_none())
}

/// "Projects (i)" and the card's Export (`Reports.dc.html:111-117`).
fn table_head(export: &FocusHandle, p: &theme::Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(18.))
        .pt(px(16.))
        .pb(px(12.))
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child("Projects"),
        )
        .child(
            div()
                .id("reports-about")
                .tooltip(|window, cx| {
                    Tooltip::new("Hours and cost from every logged entry").build(window, cx)
                })
                .size(px(16.))
                .rounded_full()
                .border(px(1.5))
                .border_color(page.mu2)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.))
                .font_weight(FontWeight::BOLD)
                .text_color(page.mu2)
                .child("i"),
        )
        .child(div().flex_1())
        .child(
            ui::outlined("export-table", "Export", export, p)
                .h(px(32.))
                .px(px(11.))
                .gap(px(7.))
                .rounded(px(9.))
                .text_size(px(12.5))
                .border_color(page.b2)
                .on_click(cx.listener(|this, _, _, cx| this.export_report(cx)))
                .child(ui::icon(Icon::Download, 14., page.tx))
                .child("Export"),
        )
}

/// One project: rank, tile and name, hours, cost, budget used as a bar and a percent, and Open
/// (`Reports.dc.html:129-140`).
fn table_row(
    rank: usize,
    line: &Line,
    currency: Option<Currency>,
    open: Option<&FocusHandle>,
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
    let name = line.name.clone();
    let open = open.map(|focus| {
        ui::icon_button_sized(
            SharedString::from(format!("report-open-{rank}")),
            format!("Open {name}"),
            Icon::Eye,
            15.,
            p,
        )
        .debug_selector(move || format!("report-row-{rank}"))
        .track_focus(focus)
        .size(px(28.))
        .rounded(px(7.))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_report_line(project, window, cx);
        }))
    });
    div()
        .id(SharedString::from(format!("report-line-{rank}")))
        .role(Role::ListItem)
        .aria_label(SharedString::from(line.label(currency)))
        .h(px(48.))
        .border_b_1()
        .border_color(page.b1)
        .hover(move |row| row.bg(page.row_hov))
        .flex()
        .items_center()
        .child(
            mono((rank + 1).to_string(), 13.)
                .w(px(NO))
                .flex_none()
                .pl(px(10.))
                .text_color(page.mu),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(10.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(
                    div()
                        .flex_none()
                        .size(px(26.))
                        .rounded(px(8.))
                        .bg(tint)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(px(8.)).rounded_full().bg(colour)),
                )
                .child(div().min_w_0().truncate().child(line.name.clone())),
        )
        .child(
            mono(hours(line.minutes), 13.)
                .w(px(HOURS))
                .flex_none()
                .pr(px(22.))
                .flex()
                .justify_end()
                .text_color(page.tx),
        )
        .when_some(line.cost.zip(currency), |row, (cost, currency)| {
            row.child(
                mono(Money::new(cost, currency).short(), 13.)
                    .w(px(COST))
                    .flex_none()
                    .pr(px(22.))
                    .flex()
                    .justify_end()
                    .text_color(page.tx),
            )
        })
        .child(used_cell(line, colour, &page))
        .child(
            div()
                .w(px(ACTION))
                .flex_none()
                .pr(px(10.))
                .flex()
                .justify_end()
                .children(open),
        )
}

/// Budget used: a 6 px bar in the project's colour, red past all of it, and the percent
/// (`Reports.dc.html:135-137`).
fn used_cell(line: &Line, colour: Rgba, page: &tokens::PageColors) -> Div {
    let (fill, ink) = if line.percent.is_some_and(|n| n > 100) {
        (tokens::LOAD_OVER, page.bad)
    } else {
        (colour, page.tx2)
    };
    let share = line
        .percent
        .map_or(0., |n| ui::share(n.into(), 100).min(1.));
    div()
        .w(px(USED))
        .flex_none()
        .pr(px(16.))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .flex_1()
                .h(px(6.))
                .rounded(px(3.))
                .bg(page.track)
                .overflow_hidden()
                .child(div().h_full().w(relative(share)).rounded(px(3.)).bg(fill)),
        )
        .child(
            mono(
                line.percent
                    .map_or_else(|| "\u{2014}".to_owned(), |n| format!("{n}%")),
                12.5,
            )
            .w(px(40.))
            .flex()
            .justify_end()
            .text_color(ink),
        )
}

/// `2.2` of the ring's `2π × 46` units between slices (`Reports.dc.html:226`).
const GAP: f32 = 2.2 / (std::f32::consts::TAU * 46.);

/// The donut's slices: share, colour and whether it is the one under the pointer, painted
/// with a gap after each when there is more than one (`Reports.dc.html:224-233`).
fn donut_ring(slices: Vec<(f32, Rgba, bool)>, hovered: bool, track: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let centre = bounds.center();
            let band = |width: f32| ui::Band {
                radius: 80.5,
                width,
                round: false,
            };
            ui::arc(centre, band(26.25), (0., 1.), track, window);
            let gap = if slices.len() > 1 { GAP } else { 0. };
            let mut from = 0.;
            for (share, colour, on) in &slices {
                let to = (from + share - gap).max(from);
                let (width, colour) = match (hovered, *on) {
                    (true, true) => (31.5, *colour),
                    (true, false) => (26.25, colour.opacity(0.25)),
                    (false, _) => (26.25, *colour),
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

/// The legend in two columns, the hovered project on `seg` (`Reports.dc.html:166-171`).
fn legend(
    report: &Report,
    seg: Option<usize>,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Vec<Div> {
    let page = *page;
    let colour = |line: &Line| theme::hex(&line.colour, page.acc);
    let item = |at: usize, line: &Line, cx: &mut Context<Workspace>| {
        div()
            .id(SharedString::from(format!("reports-legend-{at}")))
            .h(px(30.))
            .px(px(8.))
            .rounded(px(8.))
            .when(seg == Some(at), |item| item.bg(page.seg))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.5))
            .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                this.hover_slice(at, *inside, cx);
            }))
            .child(
                div()
                    .size(px(9.))
                    .flex_none()
                    .rounded(px(3.))
                    .bg(colour(line)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(page.tx2)
                    .child(line.name.clone()),
            )
            .child(mono(hours(line.minutes), 11.5).text_color(page.mu))
            .flex_1()
            .min_w_0()
    };
    // Two columns, as `grid-template-columns: repeat(2, minmax(0, 1fr))`.
    report
        .lines
        .chunks(2)
        .enumerate()
        .map(|(pair, lines)| {
            let mut row = div().flex().gap(px(10.));
            for (at, line) in lines.iter().enumerate() {
                row = row.child(item(pair * 2 + at, line, cx));
            }
            if lines.len() == 1 {
                row = row.child(div().flex_1());
            }
            row
        })
        .collect()
}

/// Each project's share of logged hours as a ring, the total or the hovered project inside,
/// and a two-column legend (`Reports.dc.html:154-173`).
fn donut(
    report: &Report,
    seg: Option<usize>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let total = report.total.minutes;
    let colour = |line: &Line| theme::hex(&line.colour, page.acc);
    let slices: Vec<(f32, Rgba, bool)> = report
        .lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.minutes > 0)
        .map(|(at, line)| {
            (
                ui::share(line.minutes, total),
                colour(line),
                seg == Some(at),
            )
        })
        .collect();
    let shown = seg.and_then(|at| report.lines.get(at));
    let (value, label, dot) = shown.map_or_else(
        || (hours(total), "Total hours".to_owned(), page.acc),
        |line| {
            (
                hours(line.minutes),
                format!(
                    "{} \u{b7} {}%",
                    line.name,
                    nearest_percent(line.minutes, total)
                ),
                colour(line),
            )
        },
    );
    let value = value.trim_end_matches(" h").to_owned();
    let aria = if total == 0 {
        "Hours by project, nothing logged yet".to_owned()
    } else {
        format!("Hours by project, {} in total", hours(total))
    };
    let rows = legend(report, seg, &page, cx);
    card("hours-by-project", "Hours by project", &page)
        .aria_label(SharedString::from(aria))
        .min_w_0()
        .pt(px(16.))
        .px(px(18.))
        .pb(px(18.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            div()
                .h(px(30.))
                .flex()
                .items_center()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child("Hours by project"),
        )
        .child(
            div()
                .relative()
                .self_center()
                .size(px(210.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .child(donut_ring(slices, seg.is_some(), page.track))
                .child(
                    mono(value, 30.)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(div().size(px(7.)).rounded_full().bg(dot))
                        .child(label),
                ),
        )
        .child(div().flex().flex_col().gap(px(4.)).children(rows))
}
