//! Insights (Ctrl+Shift+I) for the open project: how much is open and done, how fast work
//! finishes, where it waits, how logged time (and for finance members, cost) burns against the
//! budget and the plan between the project's dates, and how the current cycle burns down. D sets
//! the dates. The server works the figures out; this file only lays them out, with every chart
//! also told as a sentence.
use crate::scale::px;
use client::Insights as Loaded;
use domain::{
    Action, Currency, Day, Money, ProjectId, Target, burn, can, parse_dates, plan_at,
    weekly_mean_tenths,
};
use gpui_kit::{
    AnyElement, Bounds, FocusHandle, FontWeight, PathBuilder, Pixels, Point, Rgba, Role,
    SharedString, Window, canvas, div, fill, point, prelude::*, size,
};
use protocol::{Op, Report, Series};

use super::{
    OpenInsights, SetProjectDates, Workspace,
    budget::hours_text,
    panel::Aim,
    picker::{Picker, Typed},
    planning::{date_text, day_text, today},
};
use crate::{theme, ui};

mod cycles;
mod waits;

pub(super) struct Screen {
    /// The screen itself, focused so its keys work.
    focus: FocusHandle,
}

pub(super) fn actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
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
        _ => "Clear the dates".to_owned(),
    })
}

/// `n` of `d` as a fraction from 0 to 1, in whole thousandths; for drawing only.
fn frac(n: i64, d: i64) -> f32 {
    if d <= 0 {
        return 0.;
    }
    let thousandths = i128::from(n).clamp(0, i128::from(d)) * 1000 / i128::from(d);
    f32::from(u16::try_from(thousandths).unwrap_or(1000)) / 1000.
}

/// Tenths as "1.5" or "2".
fn tenths_text(tenths: u32) -> String {
    if tenths.is_multiple_of(10) {
        (tenths / 10).to_string()
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

/// The shortest span a burn chart shows, in days.
const MIN_DAYS: i32 = 14;

/// One figure at the top of the screen.
struct Tile {
    name: &'static str,
    value: String,
    detail: String,
    /// What a screen reader hears.
    label: String,
}

impl Tile {
    fn new(name: &'static str, value: String, detail: String) -> Self {
        let label = format!("{name}: {value}. {detail}");
        Self {
            name,
            value,
            detail,
            label,
        }
    }
}

/// A chart drawn from fractions of its box, 0 to 1 from the bottom left.
#[derive(Default)]
struct Plot {
    lines: Vec<Vec<(f32, f32)>>,
    /// Dashed: the plan, and the budget or percentile levels.
    dashed: Vec<Vec<(f32, f32)>>,
    /// Stacked areas, bottom first, each with its status colour index.
    areas: Vec<(Vec<(f32, f32)>, usize)>,
    dots: Vec<(f32, f32)>,
    /// Where today is, as a thin vertical mark.
    today: Option<f32>,
}

/// A chart with its title, its sentence and, when there is nothing to draw, what fills it.
struct Chart {
    id: &'static str,
    title: &'static str,
    summary: String,
    empty: Option<&'static str>,
    plot: Plot,
    legend: bool,
}

/// Everything the screen reads from the model, taken in one go.
struct Shown {
    key: String,
    dates: String,
    may_dates: bool,
    tiles: Vec<Tile>,
    charts: Vec<Chart>,
    /// Hours per member, for project managers.
    members: Option<Vec<String>>,
    /// The cycle's tiles beside its charts, once the project has cycles.
    cycle: Option<(Vec<Tile>, Vec<Chart>)>,
    waits: Option<waits::Waits>,
}

impl Workspace {
    pub(super) fn open_insights(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return self.show_toast("Create a project first: press Ctrl+Shift+N.", cx);
        };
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
            });
            self.engine.open_insights(Some(project));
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
        let Some(project) = self.selected else {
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
                       a target only, or clear.",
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
            _ => format!("{key} has no dates now."),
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

    fn insights_shown(&self) -> Option<(Shown, bool)> {
        let project = self.selected?;
        let today = today();
        let model = self.engine.model();
        let row = model.project(project)?;
        let dates = match (row.start, row.target) {
            (Some(start), Some(target)) => format!(
                "Runs {} to {}",
                day_text(start, today),
                day_text(target, today)
            ),
            (None, Some(target)) => format!("Due {}", day_text(target, today)),
            _ => "No dates".to_owned(),
        };
        let key = row.key.clone();
        let (start, target) = (row.start, row.target);
        let Loaded::Ready(report) = model.insights(project) else {
            let loading = matches!(model.insights(project), Loaded::Loading);
            drop(model);
            let shown = Shown {
                key,
                dates,
                may_dates: self.may_set_dates(project),
                tiles: Vec::new(),
                charts: Vec::new(),
                members: None,
                cycle: None,
                waits: None,
            };
            return Some((shown, loading));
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
        let mut tiles = tiles(report);
        let mut charts = vec![burn_chart(
            ("hours-burn", "Hours burn"),
            &report.hours,
            (start, target),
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
                (start, target),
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
        charts.push(flow_chart(report));
        charts.push(cycle_chart(report));
        let waits = Some(waits::waits(report, &model));
        drop(model);
        let shown = Shown {
            key,
            dates,
            may_dates: self.may_set_dates(project),
            tiles,
            charts,
            members,
            cycle,
            waits,
        };
        Some((shown, false))
    }
}

fn tiles(report: &Report) -> Vec<Tile> {
    let cycle = match (report.cycle_median, report.cycle_p85) {
        (Some(median), Some(p85)) => {
            let value = hours_text(i64::from(median) * 60);
            let within = hours_text(i64::from(p85) * 60);
            let detail = match report.lead_median {
                Some(lead) => format!(
                    "85% within {within}; lead time {}",
                    hours_text(i64::from(lead) * 60)
                ),
                None => format!("85% within {within}"),
            };
            Tile::new("Cycle time", value, detail)
        }
        _ => Tile {
            name: "Cycle time",
            value: "None yet".to_owned(),
            detail: "Median of the last 90 days".to_owned(),
            label: "Cycle time: none yet. Issues finished in the last 90 days show here."
                .to_owned(),
        },
    };
    let logged = report.hours.daily.last().map_or(0, |(_, minutes)| *minutes);
    let hours_detail = match report.hours.budget {
        Some(budget) => format!(
            "{}% of {}",
            burn(logged, budget, &[]).percent,
            hours_text(budget)
        ),
        None => "No hours budget".to_owned(),
    };
    vec![
        Tile::new(
            "Open",
            report.open.to_string(),
            format!("{} in progress", report.in_progress),
        ),
        Tile::new(
            "Done",
            report.done.to_string(),
            format!(
                "{} a week lately",
                tenths_text(weekly_mean_tenths(&report.throughput))
            ),
        ),
        cycle,
        Tile::new("Hours", hours_text(logged), hours_detail),
    ]
}

fn cost_tile(cost: &Series, burn_rate: i64, text: &dyn Fn(i64) -> String) -> Tile {
    let spent = cost.daily.last().map_or(0, |(_, minor)| *minor);
    let budget = match cost.budget {
        Some(budget) => format!("{}% of {}", burn(spent, budget, &[]).percent, text(budget)),
        None => "No money budget".to_owned(),
    };
    Tile::new(
        "Cost",
        text(spent),
        format!("{budget}, {} a week lately", text(burn_rate)),
    )
}

/// Running totals against the budget, and the straight plan between the project's dates.
/// `names` is the chart's id and title; `hints` say what fills it and what plans it.
fn burn_chart(
    (id, title): (&'static str, &'static str),
    series: &Series,
    (start, target): (Option<Day>, Option<Day>),
    today: Day,
    text: &dyn Fn(i64) -> String,
    (empty, no_budget): (&'static str, &'static str),
) -> Chart {
    let (Some(&(first, _)), Some(&(_, last))) = (series.daily.first(), series.daily.last()) else {
        return Chart {
            id,
            title,
            summary: format!("{title}: no time logged yet."),
            empty: Some(empty),
            plot: Plot::default(),
            legend: false,
        };
    };
    // The line rises from nothing the day before the first time, and the axis spans at least
    // two weeks, so a young project still reads as a slope rather than a dot at the edge.
    let zero = first.plus(-1);
    let plan_start = start.unwrap_or(first);
    let end = target.map_or(today, |t| t.max(today));
    let axis = plan_start.min(zero).min(end.plus(-MIN_DAYS));
    let span = i64::from(end.days() - axis.days());
    let x = |day: Day| frac(i64::from(day.days() - axis.days()), span);
    let top = series
        .budget
        .unwrap_or(0)
        .max(last)
        .max(1)
        .saturating_mul(11)
        / 10;
    let y = |value: i64| frac(value, top);
    let mut actual = vec![(x(zero), 0.)];
    actual.extend(series.daily.iter().map(|(d, v)| (x(*d), y(*v))));
    actual.push((x(today), y(last)));
    let mut plot = Plot {
        lines: vec![actual],
        dots: vec![(x(today), y(last))],
        today: Some(x(today)),
        ..Plot::default()
    };
    let summary = match (series.budget, target) {
        (Some(budget), Some(target)) => {
            let plan_start = plan_start.min(target);
            plot.dashed.push(vec![
                (x(plan_start), 0.),
                (x(target), y(budget)),
                (1., y(budget)),
            ]);
            let planned = plan_at(budget, plan_start, target, today);
            format!(
                "{title}: {} logged against a plan of {} by today; {} by {}.",
                text(last),
                text(planned),
                text(budget),
                date_text(target, today)
            )
        }
        (Some(budget), None) => {
            plot.dashed.push(vec![(0., y(budget)), (1., y(budget))]);
            format!(
                "{title}: {} of {} logged. Set the project's dates to see the plan.",
                text(last),
                text(budget)
            )
        }
        (None, _) => format!("{title}: {} logged. {no_budget}", text(last)),
    };
    Chart {
        id,
        title,
        summary,
        empty: None,
        plot,
        legend: false,
    }
}

/// Status categories drawn in the flow, bottom first: done, in progress, to do, backlog.
const FLOW: [(usize, &str); 4] = [
    (3, "done"),
    (2, "in progress"),
    (1, "to do"),
    (0, "backlog"),
];

fn flow_chart(report: &Report) -> Chart {
    let stacked = |counts: &[u32; 5]| -> u32 { FLOW.iter().map(|(i, _)| counts[*i]).sum() };
    let total = report
        .flow
        .iter()
        .map(|d| stacked(&d.counts))
        .max()
        .unwrap_or(0);
    let Some(now) = report.flow.last().filter(|_| total > 0) else {
        return Chart {
            id: "flow",
            title: "Cumulative flow",
            summary: "Cumulative flow: no issues yet.".to_owned(),
            empty: Some("Create issues to see them move from backlog to done."),
            plot: Plot::default(),
            legend: false,
        };
    };
    let days: Vec<(f32, &[u32; 5])> = if report.flow.len() == 1 {
        vec![(0., &now.counts), (1., &now.counts)]
    } else {
        let (first, last) = (report.flow[0].day, now.day);
        let span = i64::from((last.days() - first.days()).max(1));
        report
            .flow
            .iter()
            .map(|d| {
                (
                    frac(i64::from(d.day.days() - first.days()), span),
                    &d.counts,
                )
            })
            .collect()
    };
    let total = i64::from(total);
    let mut areas = Vec::new();
    for (layer, (status, _)) in FLOW.iter().enumerate() {
        let height = |counts: &[u32; 5], upto: usize| -> i64 {
            FLOW[..upto]
                .iter()
                .map(|(i, _)| i64::from(counts[*i]))
                .sum()
        };
        let mut outline: Vec<(f32, f32)> = days
            .iter()
            .map(|(x, counts)| (*x, frac(height(counts, layer + 1), total)))
            .collect();
        outline.extend(
            days.iter()
                .rev()
                .map(|(x, counts)| (*x, frac(height(counts, layer), total))),
        );
        areas.push((outline, *status));
    }
    let today: Vec<String> = FLOW
        .iter()
        .rev()
        .map(|(i, name)| format!("{} {name}", now.counts[*i]))
        .collect();
    Chart {
        id: "flow",
        title: "Cumulative flow",
        summary: format!(
            "Cumulative flow over {}: today {}.",
            match report.flow.len() {
                1 => "1 day".to_owned(),
                n => format!("{n} days"),
            },
            today.join(", ")
        ),
        empty: None,
        plot: Plot {
            areas,
            ..Plot::default()
        },
        legend: true,
    }
}

fn cycle_chart(report: &Report) -> Chart {
    let (Some(median), Some(p85)) = (report.cycle_median, report.cycle_p85) else {
        return Chart {
            id: "cycle",
            title: "Cycle time",
            summary: "Cycle time: nothing finished in the last 90 days yet.".to_owned(),
            empty: Some("Finished issues show here by how long they took from start to done."),
            plot: Plot::default(),
            legend: false,
        };
    };
    let first = report.today.plus(-90);
    let top = i64::from(
        report
            .cycle
            .iter()
            .map(|p| p.hours)
            .max()
            .unwrap_or(0)
            .max(p85)
            .max(1),
    ) * 11
        / 10;
    let y = |hours: u32| frac(i64::from(hours), top);
    let dots = report
        .cycle
        .iter()
        .map(|p| {
            (
                frac(i64::from(p.completed.days() - first.days()), 90),
                y(p.hours),
            )
        })
        .collect();
    Chart {
        id: "cycle",
        title: "Cycle time",
        summary: format!(
            "Cycle time of {} issues finished in the last 90 days: median {}, 85% within {}.",
            report.cycle.len(),
            hours_text(i64::from(median) * 60),
            hours_text(i64::from(p85) * 60)
        ),
        empty: None,
        plot: Plot {
            dots,
            dashed: vec![
                vec![(0., y(median)), (1., y(median))],
                vec![(0., y(p85)), (1., y(p85))],
            ],
            ..Plot::default()
        },
        legend: false,
    }
}

pub(super) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let focus = this.insights.as_ref()?.focus.clone();
    let p = theme::palette(cx);
    let (shown, loading) = this.insights_shown()?;
    let mut screen = div()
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
        .flex()
        .flex_col()
        .gap_4()
        .p_4()
        .rounded(px(8.))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .child(header(&shown.key, &shown.dates, shown.may_dates, &p));
    if shown.tiles.is_empty() {
        let text = if loading {
            "Working out the figures…"
        } else {
            "Insights are for members of this project."
        };
        return Some(
            screen
                .child(
                    div()
                        .id("insights-state")
                        .role(Role::Label)
                        .aria_label(text)
                        .text_color(p.text_muted)
                        .child(text),
                )
                .into_any_element(),
        );
    }
    screen = screen.child(
        div()
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .gap_3()
            .children(shown.tiles.iter().map(|tile| tile_element(tile, &p))),
    );
    // Right under the figures: the cycle is what a team checks day to day.
    if let Some((tiles, charts)) = shown.cycle {
        screen = screen.child(cycles::band(&tiles, charts, &p));
    }
    screen = screen.child(
        div().flex().flex_wrap().flex_shrink_0().gap_3().children(
            shown
                .charts
                .into_iter()
                .map(|chart| chart_element(chart, &p)),
        ),
    );
    if let Some(waits) = shown.waits {
        screen = screen.child(waits::element(waits, &p));
    }
    if let Some(members) = shown.members {
        screen = screen.child(member_list(members, &p));
    }
    Some(screen.into_any_element())
}

fn header(key: &str, dates: &str, may_dates: bool, p: &theme::Palette) -> impl IntoElement {
    div()
        .flex()
        .items_baseline()
        .gap_2()
        .child(
            div()
                .id("insights-title")
                .role(Role::Heading)
                .aria_label("Insights")
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Insights"),
        )
        .child(div().text_color(p.text_muted).child(key.to_owned()))
        .child(div().text_color(p.text_faint).child(dates.to_owned()))
        .child(div().flex_1())
        .when(may_dates, |row| {
            row.child(ui::action_button(
                "set-dates",
                "Project dates",
                "D",
                SetProjectDates,
            ))
        })
}

fn tile_element(tile: &Tile, p: &theme::Palette) -> AnyElement {
    div()
        .id(SharedString::from(format!("tile-{}", tile.name)))
        .role(Role::Group)
        .aria_label(tile.label.clone())
        .flex_1()
        .min_w(px(150.))
        .p_3()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_color(p.text_muted).child(tile.name))
        .child(
            div()
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .font_features(theme::tabular())
                .child(tile.value.clone()),
        )
        .child(
            div()
                .text_color(p.text_muted)
                .text_size(px(12.))
                .child(tile.detail.clone()),
        )
        .into_any_element()
}

fn chart_element(chart: Chart, p: &theme::Palette) -> AnyElement {
    let body = if let Some(hint) = chart.empty {
        div()
            .id(SharedString::from(format!("{}-empty", chart.id)))
            .role(Role::Label)
            .aria_label(hint)
            .h(px(140.))
            .flex()
            .items_center()
            .justify_center()
            .text_color(p.text_muted)
            .child(hint)
            .into_any_element()
    } else {
        let (plot, p) = (chart.plot, *p);
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| paint(&plot, bounds, &p, window),
        )
        .w_full()
        .h(px(140.))
        .into_any_element()
    };
    let legend = chart.legend.then(|| {
        div()
            .flex()
            .gap_3()
            .children(FLOW.iter().rev().map(|(i, name)| {
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(12.))
                    .text_color(p.text_muted)
                    .child(div().size(px(8.)).rounded(px(2.)).bg(area_colour(p, *i)))
                    .child(*name)
            }))
    });
    div()
        .flex_1()
        .min_w(px(280.))
        .p_3()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_color(p.text_muted).child(chart.title))
        .child(
            div()
                .id(chart.id)
                .role(Role::Image)
                .aria_label(chart.summary.clone())
                .child(body),
        )
        .children(legend)
        .child(
            div()
                .text_size(px(12.))
                .text_color(p.text_faint)
                .child(chart.summary),
        )
        .into_any_element()
}

fn member_list(members: Vec<String>, p: &theme::Palette) -> impl IntoElement {
    let empty = members.is_empty();
    div()
        .id("by-member")
        .role(Role::List)
        .aria_label("Hours by member")
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .text_color(p.text_muted)
                .pb_1()
                .child("Hours by member"),
        )
        .children(members.into_iter().enumerate().map(|(n, line)| {
            div()
                .id(("member", n))
                .role(Role::ListItem)
                .aria_label(line.clone())
                .px_2()
                .child(line)
        }))
        .when(empty, |list| {
            list.child(
                div()
                    .id("by-member-empty")
                    .role(Role::Label)
                    .aria_label("No time logged yet.")
                    .px_2()
                    .text_color(p.text_muted)
                    .child("No time logged yet."),
            )
        })
}

fn status_colour(p: &theme::Palette, index: usize) -> Rgba {
    use domain::StatusCategory::{Backlog, Canceled, Done, InProgress, Todo};
    p.status([Backlog, Todo, InProgress, Done, Canceled][index.min(4)])
}

/// Status colours softened for large areas, so the flow reads as bands rather than blocks.
fn area_colour(p: &theme::Palette, index: usize) -> Rgba {
    Rgba {
        a: 0.6,
        ..status_colour(p, index)
    }
}

fn at(bounds: Bounds<Pixels>, (x, y): (f32, f32)) -> Point<Pixels> {
    point(
        bounds.origin.x + bounds.size.width * x,
        bounds.origin.y + bounds.size.height * (1. - y),
    )
}

fn polyline(points: &[(f32, f32)], bounds: Bounds<Pixels>, builder: PathBuilder) -> PathBuilder {
    let mut builder = builder;
    for (n, point) in points.iter().enumerate() {
        if n == 0 {
            builder.move_to(at(bounds, *point));
        } else {
            builder.line_to(at(bounds, *point));
        }
    }
    builder
}

fn paint(plot: &Plot, bounds: Bounds<Pixels>, p: &theme::Palette, window: &mut Window) {
    for level in [0.25_f32, 0.5, 0.75, 0.] {
        let y = at(bounds, (0., level)).y;
        window.paint_quad(fill(
            Bounds::new(point(bounds.origin.x, y), size(bounds.size.width, px(1.))),
            p.border,
        ));
    }
    for (outline, status) in &plot.areas {
        let mut area = PathBuilder::fill();
        let points: Vec<Point<Pixels>> = outline.iter().map(|xy| at(bounds, *xy)).collect();
        area.add_polygon(&points, true);
        if let Ok(path) = area.build() {
            window.paint_path(path, area_colour(p, *status));
        }
    }
    if let Some(x) = plot.today {
        let top = at(bounds, (x, 1.));
        window.paint_quad(fill(
            Bounds::new(top, size(px(1.), bounds.size.height)),
            p.text_faint,
        ));
    }
    for line in &plot.dashed {
        let dashes = PathBuilder::stroke(px(1.5)).dash_array(&[px(4.), px(3.)]);
        if let Ok(path) = polyline(line, bounds, dashes).build() {
            window.paint_path(path, p.text_muted);
        }
    }
    for line in &plot.lines {
        if let Ok(path) = polyline(line, bounds, PathBuilder::stroke(px(2.))).build() {
            window.paint_path(path, p.accent);
        }
    }
    for dot in &plot.dots {
        let centre = at(bounds, *dot);
        window.paint_quad(
            fill(Bounds::centered_at(centre, size(px(6.), px(6.))), p.accent).corner_radii(px(3.)),
        );
    }
}
