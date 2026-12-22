//! Reports (G then R): hours, cost and budgets across every project this person sees. Money
//! shows for finance members only. A project row opens its Time & budget.
use crate::scale::px;
use domain::{Currency, Money, Portfolio, ProjectId, Spend, burn, nearest_percent, portfolio};
use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, Rgba, Role, SharedString, Stateful, Window, canvas,
    div, prelude::*,
};
use protocol::BudgetKind;

use super::{OpenReports, Workspace, budget::hours_text, home::BudgetUsed, sidebar::control};
use crate::{icons::Icon, theme, ui};

pub(super) struct Screen {
    /// The screen itself, focused so its keys work.
    focus: FocusHandle,
    /// One per table row, in order.
    rows: Vec<FocusHandle>,
}

/// One project as the table shows it.
struct Line {
    project: ProjectId,
    name: String,
    colour: String,
    minutes: i64,
    /// "150.00 USD", for finance members.
    cost: Option<String>,
    /// Budget used: money's when this person sees it and it is set, else hours'.
    percent: Option<u32>,
}

impl Line {
    fn label(&self) -> String {
        let mut parts = vec![self.name.clone(), hours_text(self.minutes)];
        parts.extend(self.cost.clone());
        parts.push(
            self.percent
                .map_or_else(|| "no budget".to_owned(), |p| format!("{p}% of budget")),
        );
        parts.join(", ")
    }
}

struct Report {
    lines: Vec<Line>,
    total: Portfolio,
    /// Set for finance members.
    currency: Option<Currency>,
    /// Logged minutes with no rate on their day, so left out of the cost.
    unrated: u32,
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
                rows: Vec::new(),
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
        let lines = projects
            .iter()
            .zip(&spend)
            .map(|(project, s)| Line {
                project: project.id,
                name: project.name.clone(),
                colour: project.color.clone(),
                minutes: s.minutes,
                cost: currency.map(|c| Money::new(s.cost, c).to_string()),
                percent: s.used_percent(),
            })
            .collect();
        let unrated = projects
            .iter()
            .filter_map(|project| currency.and(model.project_cost(project.id)))
            .map(|cost| cost.unrated_minutes)
            .fold(0_u32, u32::saturating_add);
        Report {
            lines,
            total: portfolio(&spend),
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

    /// A row's click or Enter: the project's Time & budget.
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
}

/// Reports in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.reports.as_ref()?;
    let p = theme::palette(cx);
    let report = this.report();
    let workspace = this.title.clone();
    let screen = this.reports.as_mut()?;
    while screen.rows.len() < report.lines.len() {
        screen.rows.push(cx.focus_handle().tab_stop(true));
    }
    screen.rows.truncate(report.lines.len());
    let rows = screen.rows.clone();
    let focus = screen.focus.clone();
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
            .rounded(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .child(
                div()
                    .id("reports-page")
                    .size_full()
                    .overflow_y_scroll()
                    .px(px(28.))
                    .pt(px(20.))
                    .pb(px(28.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .child(header(workspace, &p, cx))
                    .child(figures(&report, &p))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_start()
                            .gap(px(18.))
                            .child(table(&report, &rows, &p, cx))
                            .child(donut(&report, &p)),
                    ),
            )
            .into_any_element(),
    )
}

/// The breadcrumb and title, with Export report on the right.
fn header(workspace: SharedString, p: &theme::Palette, cx: &mut Context<Workspace>) -> Div {
    let export = ui::Button::new("export-report")
        .debug_selector(|| "export-report".to_owned())
        .label("Export report")
        .outline()
        .tooltip("Hours per project as CSV, in Documents")
        .on_click(cx.listener(|this, _, _, cx| this.export_report(cx)));
    div()
        .flex()
        .items_end()
        .justify_between()
        .child(title(workspace, p))
        .child(export)
}

/// Workspace › Reports, and the title.
fn title(workspace: SharedString, p: &theme::Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(13.))
                .text_color(p.text_muted)
                .child(workspace)
                .child(ui::icon(Icon::Chevron, 12., p.text_faint))
                .child(div().text_color(p.text).child("Reports")),
        )
        .child(
            div()
                .id("reports-title")
                .role(Role::Heading)
                .aria_label("Reports")
                .text_size(px(24.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Reports"),
        )
}

/// Hours, cost (finance members), budget used and how many projects are past a budget.
fn figures(report: &Report, p: &theme::Palette) -> Stateful<Div> {
    let total = &report.total;
    let count = report.lines.len();
    let projects = if count == 1 { "project" } else { "projects" };
    // Figures with nothing to measure leave the bar out.
    let none = div;
    let cost = report.currency.map(|currency| {
        ui::figure(
            "Cost to date",
            Money::new(total.cost, currency).to_string(),
            Some(if report.unrated > 0 {
                format!("{} without a rate", hours_text(report.unrated.into()))
            } else {
                "at member rates".to_owned()
            }),
            none(),
            p,
        )
    });
    let (used, of, share) = match report.currency {
        Some(currency) if total.money_budget > 0 => (
            burn(total.budgeted_cost, total.money_budget, &[]).percent,
            Money::new(total.money_budget, currency).to_string(),
            ui::share(total.budgeted_cost, total.money_budget),
        ),
        _ if total.hours_budget > 0 => (
            burn(total.budgeted_minutes, total.hours_budget, &[]).percent,
            hours_text(total.hours_budget),
            ui::share(total.budgeted_minutes, total.hours_budget),
        ),
        _ => (0, String::new(), 0.),
    };
    let budget = if of.is_empty() {
        ui::figure(
            "Budget used",
            "None set".to_owned(),
            Some("set one in Time & budget".to_owned()),
            none(),
            p,
        )
    } else {
        let fill = if used > 100 { p.danger } else { p.accent };
        ui::figure(
            "Budget used",
            format!("{used}%"),
            Some(format!("of {of}")),
            ui::meter(&[(share, fill)], p),
            p,
        )
    };
    let over: Vec<&str> = total
        .over
        .iter()
        .filter_map(|at| report.lines.get(*at).map(|line| line.name.as_str()))
        .collect();
    let over_names = if over.is_empty() {
        "none".to_owned()
    } else {
        over.join(", ")
    };
    ui::strip("report-figures", p)
        .flex_none()
        .child(ui::figure(
            "Hours logged",
            hours_text(total.minutes),
            Some(format!("across {count} {projects}")),
            none(),
            p,
        ))
        .children(cost)
        .child(budget)
        .child(ui::figure(
            "Over budget",
            over.len().to_string(),
            Some(over_names),
            none(),
            p,
        ))
}

/// A titled card, as the reference draws each section.
fn card(title: &'static str, p: &theme::Palette) -> Div {
    div()
        .rounded(px(12.))
        .border_1()
        .border_color(p.card_border)
        .bg(p.card)
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .pb(px(4.))
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
}

const HOURS: f32 = 90.;
const COST: f32 = 120.;
const USED: f32 = 170.;

/// One column cell, right-aligned and tabular.
fn cell(width: f32, text: String, p: &theme::Palette) -> Div {
    div()
        .w(px(width))
        .flex_none()
        .flex()
        .justify_end()
        .font_family(theme::MONO)
        .font_features(theme::tabular())
        .text_size(px(12.5))
        .text_color(p.text)
        .child(text)
}

/// Every project's hours, cost and budget used, and the totals.
fn table(
    report: &Report,
    rows: &[FocusHandle],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let money = report.currency.is_some();
    let heading = |text: &'static str, width: Option<f32>| {
        let cell = div()
            .text_size(px(12.))
            .text_color(p.text_muted)
            .child(text);
        match width {
            Some(width) => cell.w(px(width)).flex_none().flex().justify_end(),
            None => cell.flex_1(),
        }
    };
    let lines: Vec<_> = report
        .lines
        .iter()
        .zip(rows)
        .enumerate()
        .map(|(at, (line, focus))| {
            let over = report.total.over.contains(&at);
            table_row(at, (line, over), focus, p, cx)
        })
        .collect();
    let total = &report.total;
    let cost = report
        .currency
        .map(|currency| Money::new(total.cost, currency).to_string());
    card("Projects", p)
        .flex_1()
        .min_w(px(520.))
        .child(
            div()
                .px(px(8.))
                .pb(px(6.))
                .flex()
                .gap(px(12.))
                .border_b_1()
                .border_color(p.card_border)
                .child(div().w(px(8.)))
                .child(heading("Project", None))
                .child(heading("Hours", Some(HOURS)))
                .when(money, |row| row.child(heading("Cost", Some(COST))))
                .child(heading("Budget used", Some(USED))),
        )
        .child(
            div()
                .id("report-rows")
                .role(Role::List)
                .aria_label("Projects")
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(lines),
        )
        .child(
            div()
                .px(px(8.))
                .pt(px(10.))
                .flex()
                .gap(px(12.))
                .border_t_1()
                .border_color(p.card_border)
                .font_weight(FontWeight::SEMIBOLD)
                .child(div().w(px(8.)))
                .child(div().flex_1().text_size(px(13.5)).child("Total"))
                .child(cell(HOURS, hours_text(total.minutes), p))
                .when_some(cost, |row, cost| row.child(cell(COST, cost, p)))
                .child(div().w(px(USED))),
        )
}

/// One project: its dot and name, hours, cost, and budget used as a bar and a percent.
fn table_row(
    at: usize,
    (line, over): (&Line, bool),
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let project = line.project;
    let colour = theme::hex(&line.colour, p.accent);
    let percent = line.percent;
    let fill = if over { p.danger } else { colour };
    let share = percent.map_or(0., |n| ui::share(n.into(), 100));
    control(
        SharedString::from(format!("report-row-{at}")),
        Role::ListItem,
        line.label(),
        focus,
        p,
    )
    .debug_selector(move || format!("report-row-{at}"))
    .h(px(44.))
    .px(px(8.))
    .rounded(px(8.))
    .flex()
    .items_center()
    .gap(px(12.))
    .on_click(cx.listener(move |this, _, window, cx| {
        this.open_report_line(project, window, cx);
    }))
    .child(div().size(px(8.)).flex_none().rounded_full().bg(colour))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(13.5))
            .child(line.name.clone()),
    )
    .child(cell(HOURS, hours_text(line.minutes), p))
    .when_some(line.cost.clone(), |row, cost| {
        row.child(cell(COST, cost, p))
    })
    .child(
        div()
            .w(px(USED))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().flex_1().child(ui::meter(&[(share, fill)], p)))
            .child(
                div()
                    .w(px(44.))
                    .flex()
                    .justify_end()
                    .font_family(theme::MONO)
                    .text_size(px(12.))
                    .text_color(if over { p.danger } else { p.text_muted })
                    .child(percent.map_or_else(|| "—".to_owned(), |n| format!("{n}%"))),
            ),
    )
}

/// Each project's share of logged hours as a ring, with the total inside and a legend below.
/// The donut's ring: a 22 px band just inside its box.
fn donut_ring(arcs: Vec<(f32, Rgba)>, track: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let side = crate::scale::design(bounds.size.width.min(bounds.size.height));
            let band = ui::Band {
                radius: (side - 22.) / 2.,
                width: 22.,
                round: false,
            };
            ui::ring(&arcs, track, band, bounds, window);
        },
    )
    .absolute()
    .size_full()
}

fn donut(report: &Report, p: &theme::Palette) -> Stateful<Div> {
    let total = report.total.minutes;
    let logged: Vec<&Line> = report
        .lines
        .iter()
        .filter(|line| line.minutes > 0)
        .collect();
    let arcs: Vec<(f32, Rgba)> = logged
        .iter()
        .map(|line| {
            (
                ui::share(line.minutes, total),
                theme::hex(&line.colour, p.accent),
            )
        })
        .collect();
    let label = if total == 0 {
        "Hours by project, nothing logged yet".to_owned()
    } else {
        format!("Hours by project, {} in total", hours_text(total))
    };
    let track = p.well;
    let legend: Vec<Div> = logged
        .iter()
        .map(|line| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.5))
                .child(
                    div()
                        .size(px(8.))
                        .flex_none()
                        .rounded_full()
                        .bg(theme::hex(&line.colour, p.accent)),
                )
                .child(div().flex_1().min_w_0().truncate().child(line.name.clone()))
                .child(
                    div()
                        .font_family(theme::MONO)
                        .text_color(p.text_muted)
                        .child(hours_text(line.minutes)),
                )
        })
        .collect();
    let middle = div()
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .font_family(theme::MONO)
                .text_size(px(24.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(hours_text(total)),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child("Total hours"),
        );
    div()
        .id("hours-by-project")
        .role(Role::Group)
        .aria_label(label)
        .w(px(320.))
        .flex_none()
        .child(
            card("Hours by project", p)
                .child(
                    div()
                        .relative()
                        .h(px(200.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(donut_ring(arcs, track))
                        .child(middle),
                )
                .child(
                    div()
                        .pt(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .children(legend),
                ),
        )
}
