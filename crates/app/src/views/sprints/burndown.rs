//! The running sprint's work left: each day against the ideal straight line and the total scope,
//! read day by day under the pointer or the keyboard (`Sprints.dc.html`, "Work left"). The days
//! come from the server's report, the same one Insights draws.
use domain::{Day, behind_tenths, ideal_tenths};
use gpui_kit::{
    AnyElement, Bounds, BoxShadow, Div, FocusHandle, FontWeight, LineCap, LineJoin, PathBuilder,
    PathStyle, Pixels, Point, Rgba, Role, SharedString, Stateful, StrokeOptions, Window, canvas,
    div, point, prelude::*, relative,
};
use protocol::{CycleDay, CycleProgress};

use super::{
    super::{
        Workspace,
        planning::{WEEKDAYS, date_text, weekday},
    },
    kit,
};
use crate::{
    components::segmented::{self, Size},
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// The plot's height.
const PLOT: f32 = 212.;

/// What the card can show.
pub(super) enum Burn {
    /// The server has not sent the report yet.
    Loading,
    /// The report waits on a connection.
    Offline,
    /// No report for this person.
    Missing,
    Ready(Chart),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Unit {
    Points,
    Tasks,
}

const UNITS: [(Unit, &str, &str); 2] = [
    (Unit::Points, "Points", "sprints-unit-points"),
    (Unit::Tasks, "Tasks", "sprints-unit-tasks"),
];

impl Unit {
    /// "26 pts", "1 task".
    pub(super) fn amount(self, n: u32) -> String {
        match self {
            Self::Points => format!("{n} pts"),
            Self::Tasks if n == 1 => "1 task".to_owned(),
            Self::Tasks => format!("{n} tasks"),
        }
    }
}

/// What the card keeps between draws.
pub(super) struct View {
    /// The measure picked; until then points when the sprint has estimates, else tasks.
    unit: Option<Unit>,
    units: [FocusHandle; 2],
    /// The day under the pointer.
    hovered: Option<i32>,
    days: Vec<FocusHandle>,
}

impl View {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        Self {
            unit: None,
            units: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
            hovered: None,
            days: Vec::new(),
        }
    }
}

pub(super) struct Chart {
    starts: Day,
    ends: Day,
    today: Day,
    /// Known days, oldest first.
    days: Vec<CycleDay>,
}

/// One measure of a chart: what was in the sprint and what was left, by day.
struct Series<'a> {
    chart: &'a Chart,
    unit: Unit,
}

impl Chart {
    /// The days of `cycle` as of `today`.
    pub(super) fn of(cycle: &CycleProgress, today: Day) -> Self {
        Self {
            starts: cycle.starts,
            ends: cycle.ends,
            today,
            days: cycle.days.clone(),
        }
    }

    /// Last day's index: the sprint's length less one.
    fn span(&self) -> i32 {
        (self.ends.days() - self.starts.days()).max(0)
    }

    fn index(&self, day: Day) -> i32 {
        day.days() - self.starts.days()
    }

    const fn series(&self, unit: Unit) -> Series<'_> {
        Series { chart: self, unit }
    }

    /// Where a day falls across the plot, 0 to 1.
    fn x(&self, index: i32) -> f32 {
        ui::share(index.clamp(0, self.span()).into(), self.span().into())
    }

    /// The work the sprint started with and holds on its last known day.
    pub(super) fn scope(&self, unit: Unit) -> (u32, u32) {
        let series = self.series(unit);
        let last = self.days.last().map_or(0, |day| series.figures(day).0);
        (series.first(), last)
    }

    /// Work left on the last known day, today's ideal, and how far above it what is left
    /// stands; the last two in tenths.
    pub(super) fn pace(&self, unit: Unit) -> (u32, i64, i64) {
        let series = self.series(unit);
        let (first, now) = (series.first(), series.now());
        (
            now,
            ideal_tenths(first, self.starts, self.ends, self.today),
            behind_tenths(first, now, self.starts, self.ends, self.today),
        )
    }
}

impl Series<'_> {
    /// A day's scope and what of it was left.
    const fn figures(&self, day: &CycleDay) -> (u32, u32) {
        let (scope, done) = match self.unit {
            Unit::Points => (day.scope_points, day.done_points),
            Unit::Tasks => (day.scope_issues, day.done_issues),
        };
        (scope, scope.saturating_sub(done))
    }

    fn first(&self) -> u32 {
        self.chart.days.first().map_or(0, |day| self.figures(day).0)
    }

    fn now(&self) -> u32 {
        self.chart.days.last().map_or(0, |day| self.figures(day).1)
    }

    /// The day `index` counts from the first, when the report knows it.
    fn day(&self, index: i32) -> Option<(u32, u32)> {
        let mut days = self.chart.days.iter();
        days.find(|day| self.chart.index(day.day) == index)
            .map(|day| self.figures(day))
    }

    /// The ideal line on that day, in tenths.
    fn ideal(&self, index: i32) -> i64 {
        let chart = self.chart;
        ideal_tenths(
            self.first(),
            chart.starts,
            chart.ends,
            chart.starts.plus(index),
        )
    }

    fn ticks(&self) -> [u32; 4] {
        let scopes = self.chart.days.iter().map(|day| self.figures(day).0);
        y_ticks(scopes.max().unwrap_or(0))
    }
}

/// "2.5", or "3" for a whole number, from tenths.
pub(super) fn tenths_text(tenths: i64) -> String {
    let tenths = tenths.unsigned_abs();
    if tenths.is_multiple_of(10) {
        (tenths / 10).to_string()
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

/// The y axis values, top first: three even steps that hold `most`, then 0 (36, 24, 12 and 0
/// for 34 points).
pub(in super::super) fn y_ticks(most: u32) -> [u32; 4] {
    let mut step = most.div_ceil(3).max(1);
    if step > 1 && step % 2 == 1 {
        step += 1;
    }
    [3 * step, 2 * step, step, 0]
}

/// The x axis days: the first, the last, and every third day back from the last while it stays
/// two days clear of the first (days 0, 4, 7, 10 and 13 of a 14-day sprint).
pub(in super::super) fn x_ticks(span: i32) -> Vec<i32> {
    let mut ticks: Vec<i32> = (0..=span.max(0) / 3)
        .map(|k| span - 3 * k)
        .take_while(|day| *day >= 2)
        .collect();
    ticks.push(0);
    ticks.reverse();
    ticks
}

/// The same with `today` among them, and without the days its label would touch.
pub(in super::super) fn x_ticks_around(span: i32, today: i32) -> Vec<i32> {
    let mut ticks = x_ticks(span);
    if (0..=span).contains(&today) {
        ticks.retain(|day| (day - today).abs() >= 2);
        ticks.push(today);
        ticks.sort_unstable();
    }
    ticks
}

impl Workspace {
    fn burn_view(&mut self) -> Option<&mut View> {
        self.sprints.as_mut().map(|screen| &mut screen.burn)
    }

    fn show_burn_unit(&mut self, unit: Unit, cx: &mut Context<Self>) {
        if let Some(view) = self.burn_view() {
            view.unit = Some(unit);
            cx.notify();
        }
    }

    fn hover_burn_day(&mut self, day: Option<i32>, cx: &mut Context<Self>) {
        if let Some(view) = self.burn_view()
            && view.hovered != day
        {
            view.hovered = day;
            cx.notify();
        }
    }
}

/// The card: its name and what is left, Points or Tasks, the plot and its legend.
pub(super) fn card(
    this: &mut Workspace,
    burn: &Burn,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (sub, tabs, body) = match burn {
        Burn::Loading => (None, None, note("Working out the work left…", &page)),
        Burn::Offline => (
            None,
            None,
            note("The work left comes back when you are online.", &page),
        ),
        Burn::Missing => (
            None,
            None,
            note("Nothing to draw for this sprint yet.", &page),
        ),
        Burn::Ready(chart) => ready(this, chart, window, p, cx),
    };
    // A blank line until there are figures, so the tasks under the card stay put.
    let sub = sub.map_or_else(
        || {
            div()
                .id("sprints-burndown-sub")
                .text_size(px(12.5))
                .child("\u{a0}")
        },
        |sub| kit::sub("sprints-burndown-sub", sub, &page),
    );
    kit::card(&page)
        .id("sprints-burndown")
        .debug_selector(|| "sprints-burndown".to_owned())
        .role(Role::Group)
        .aria_label("Burndown")
        .px(px(16.))
        .pt(px(13.))
        .pb(px(14.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(kit::card_head("Work left", Some(sub), &page).children(tabs))
        .child(body)
        .child(legend(&page))
}

fn ready(
    this: &mut Workspace,
    chart: &Chart,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> (Option<String>, Option<AnyElement>, AnyElement) {
    let page = tokens::page(p.mode);
    let count = usize::try_from(chart.span() + 1).unwrap_or(1);
    let Some(view) = this.burn_view() else {
        return (None, None, div().into_any_element());
    };
    while view.days.len() < count {
        view.days.push(cx.focus_handle().tab_stop(true));
    }
    view.days.truncate(count);
    let estimated = chart.days.iter().any(|day| day.scope_points > 0);
    let unit = view
        .unit
        .unwrap_or(if estimated { Unit::Points } else { Unit::Tasks });
    let focused = view
        .days
        .iter()
        .zip(0..)
        .find(|(day, _)| day.is_focused(window))
        .map(|(_, at)| at);
    let picked = view.hovered.or(focused);
    let shown = picked
        .unwrap_or_else(|| chart.index(chart.today))
        .clamp(0, chart.span());
    let (units, days) = (view.units.clone(), view.days.clone());
    let series = chart.series(unit);
    let sub = format!(
        "{} left, ideal {}",
        unit.amount(series.now()),
        tenths_text(series.ideal(chart.index(chart.today)))
    );
    let tabs = segmented::track("sprints-units", "Measure", Size::Large, p.mode)
        .children(UNITS.iter().zip(&units).map(|((each, name, id), focus)| {
            let each = *each;
            segmented::tab(
                (*id).into(),
                *name,
                each == unit,
                focus,
                Size::Large,
                p.mode,
            )
            .h(px(26.))
            .px(px(13.))
            .on_click(cx.listener(move |this, _, _, cx| this.show_burn_unit(each, cx)))
            .child(*name)
        }))
        .into_any_element();
    let body = plot(&series, (shown, picked.is_some()), &days, &page, cx);
    (Some(sub), Some(tabs), body)
}

fn note(text: &'static str, page: &PageColors) -> AnyElement {
    div()
        .id("sprints-burndown-note")
        .role(Role::Label)
        .aria_label(text)
        .h(px(PLOT + 24.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.))
        .text_color(page.mu)
        .child(text)
        .into_any_element()
}

fn legend(page: &PageColors) -> Div {
    let entry = |name: &'static str, swatch: Div| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(swatch.w(px(14.)))
            .child(name)
    };
    div()
        .flex()
        .flex_wrap()
        .gap_x(px(16.))
        .gap_y(px(6.))
        .text_size(px(12.))
        .text_color(page.mu)
        .child(entry(
            "Work left",
            div().h(px(2.5)).rounded(px(2.)).bg(page.acc),
        ))
        .child(entry(
            "Ideal pace",
            div()
                .h(px(2.))
                .border_t_2()
                .border_dashed()
                .border_color(page.mu2),
        ))
        .child(entry("Total scope", div().h(px(2.)).bg(page.b4)))
}

fn label(text: String, ink: Rgba) -> Div {
    div()
        .flex_none()
        .font_features(theme::tabular())
        .text_size(px(11.5))
        .text_color(ink)
        .whitespace_nowrap()
        .child(text)
}

/// What the chart says to a screen reader.
fn summary(series: &Series) -> String {
    let left: Vec<String> = series
        .chart
        .days
        .iter()
        .map(|day| series.figures(day).1.to_string())
        .collect();
    if left.len() > 1 {
        format!("Work left went from {}.", left.join(" to "))
    } else {
        format!("Work left is {}.", series.unit.amount(series.now()))
    }
}

/// The ring on the shown day's amount.
fn dot((x, height): (f32, f32), page: &PageColors) -> Div {
    div()
        .absolute()
        .left(relative(x))
        .top(px(PLOT * height))
        .ml(px(-5.))
        .mt(px(-5.))
        .size(px(10.))
        .rounded_full()
        .bg(page.card)
        .border(px(2.5))
        .border_color(page.acc)
}

/// The y labels, the grid, the lines, the shown day's rule, dot and figures, and the days'
/// hit areas over it all.
fn plot(
    series: &Series,
    (shown, picked): (i32, bool),
    days: &[FocusHandle],
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let chart = series.chart;
    let ticks = series.ticks();
    let top = i64::from(ticks[0]) * 10;
    // Where an amount in tenths falls down the plot, 0 at the top to 1 at the bottom.
    let y = |tenths: i64| 1. - ui::share(tenths, top);
    let at = |amount: u32| y(i64::from(amount) * 10);
    let y_axis = div()
        .relative()
        .flex_none()
        .w(px(20.))
        .h(px(PLOT))
        .children(ticks.iter().map(|tick| {
            // A zero-height row on the line centres the label on it, as `translateY(-50%)` does.
            div()
                .absolute()
                .right_0()
                .top(px(PLOT * at(*tick)))
                .h(px(0.))
                .flex()
                .items_center()
                .child(label(tick.to_string(), page.mu))
        }));
    let grid = ticks.iter().map(|tick| {
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(PLOT * at(*tick)))
            .border_t_1()
            .border_color(page.grid)
    });
    let line = |amount: fn((u32, u32)) -> u32| -> Vec<(f32, f32)> {
        chart
            .days
            .iter()
            .map(|day| {
                (
                    chart.x(chart.index(day.day)),
                    at(amount(series.figures(day))),
                )
            })
            .collect()
    };
    let painted = Painted {
        left: line(|(_, left)| left),
        scope: line(|(scope, _)| scope),
        ideal: ((0., at(series.first())), (1., 1.)),
        inks: [page.acc, page.mu2, page.b4],
        area: page.area,
    };
    let (x, known) = (chart.x(shown), series.day(shown));
    let height = known.map_or_else(|| y(series.ideal(shown)), |(_, left)| at(left));
    let plot = div()
        .relative()
        .h(px(PLOT))
        .children(grid)
        .child(rule(x, page))
        .child(
            div()
                .id("sprints-burndown-plot")
                .role(Role::Image)
                .aria_label(SharedString::from(summary(series)))
                .absolute()
                .inset_0()
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, _| painted.paint(bounds, window),
                    )
                    .size_full(),
                ),
        )
        .child(dot((x, height), page))
        // Unasked, it would hide the line; the heading has the figures of today.
        .children(picked.then(|| tooltip(series, shown, page)))
        .child(day_areas(series, days, cx));
    div()
        .id("sprints-burndown-days")
        .flex()
        .gap(px(10.))
        .on_hover(cx.listener(|this, over: &bool, _, cx| {
            if !over {
                this.hover_burn_day(None, cx);
            }
        }))
        .child(y_axis)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(plot)
                .child(x_axis(chart, page)),
        )
        .into_any_element()
}

/// The shown day's rule down the plot.
fn rule(x: f32, page: &PageColors) -> Div {
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(relative(x))
        .border_l_1()
        .border_color(page.b4)
}

/// The shown day and its figures, beside the rule: at its right in the sprint's first half, at
/// its left after. A day still to come has only its ideal.
fn tooltip(series: &Series, shown: i32, page: &PageColors) -> Div {
    let chart = series.chart;
    let day = chart.starts.plus(shown);
    let name = WEEKDAYS[usize::try_from(weekday(day)).unwrap_or(0)];
    let today = if day == chart.today {
        " \u{b7} today"
    } else {
        ""
    };
    let ideal = ("Ideal pace", tenths_text(series.ideal(shown)), page.mu2);
    let rows = match series.day(shown) {
        Some((scope, left)) => vec![
            ("Work left", left.to_string(), page.acc),
            ideal,
            ("Total scope", scope.to_string(), page.b4),
        ],
        None => vec![ideal],
    };
    let x = chart.x(shown);
    div()
        .absolute()
        .top_0()
        .map(|tip| {
            if shown > chart.span() / 2 + 1 {
                tip.right(relative(1. - x)).mr(px(12.))
            } else {
                tip.left(relative(x)).ml(px(12.))
            }
        })
        .min_w(px(172.))
        .px(px(12.))
        .py(px(9.))
        .rounded(px(10.))
        .bg(page.menu)
        .border_1()
        .border_color(page.b2)
        .shadow(vec![
            BoxShadow::new(px(0.), px(6.), page.sh_h.into()).blur_radius(px(16.)),
        ])
        .flex()
        .flex_col()
        .gap(px(4.))
        .text_size(px(12.5))
        .whitespace_nowrap()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(format!(
                    "{}, {}{today}",
                    &name[..3],
                    date_text(day, chart.starts)
                )),
        )
        .children(rows.into_iter().map(|(name, value, ink)| {
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .text_color(page.tx3)
                .child(div().w(px(8.)).h(px(2.5)).rounded(px(2.)).bg(ink))
                .child(div().flex_1().child(name))
                .child(
                    div()
                        .font_features(theme::tabular())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(page.tx)
                        .child(value),
                )
        }))
}

/// A strip over each day, half as wide for the first and the last: the pointer or the keyboard
/// on it shows that day.
fn day_areas(series: &Series, days: &[FocusHandle], cx: &mut Context<Workspace>) -> Div {
    let chart = series.chart;
    let areas: Vec<_> = days
        .iter()
        .zip(0_i32..)
        .map(|(focus, at)| {
            let day = date_text(chart.starts.plus(at), chart.starts);
            let label = series.day(at).map_or_else(
                || format!("{day}, ideal {}", tenths_text(series.ideal(at))),
                |(_, left)| format!("{day}, {} left", series.unit.amount(left)),
            );
            let edge = chart.span() > 0 && (at == 0 || at == chart.span());
            div()
                .id(("sprints-day", focus_index(at)))
                .debug_selector(move || format!("sprints-day-{at}"))
                .role(Role::Button)
                .aria_label(label)
                .track_focus(focus)
                .flex_grow(if edge { 0.5 } else { 1. })
                .flex_basis(px(0.))
                .h_full()
                .rounded(px(6.))
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .focus_visible(|day| day.border_color(tokens::FOCUS_RING))
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    if *over {
                        this.hover_burn_day(Some(at), cx);
                    }
                }))
        })
        .collect();
    div().absolute().inset_0().flex().children(areas)
}

fn focus_index(at: i32) -> usize {
    usize::try_from(at).unwrap_or(0)
}

/// The day labels under the plot: the first flush left, the last flush right, the rest centred
/// on their day; today's by name.
fn x_axis(chart: &Chart, page: &PageColors) -> Div {
    let today = chart.index(chart.today);
    div().relative().h(px(16.)).mt(px(8.)).children(
        x_ticks_around(chart.span(), today).into_iter().map(|day| {
            let (text, ink) = if day == today {
                ("Today".to_owned(), page.tx)
            } else {
                (date_text(chart.starts.plus(day), chart.starts), page.mu)
            };
            let at = div().absolute().top_0().flex();
            let placed = if day == 0 {
                at.left_0()
            } else if day == chart.span() {
                at.right_0()
            } else {
                // A zero-width column on the day centres it, as `translateX(-50%)` does.
                at.left(relative(chart.x(day))).w(px(0.)).justify_center()
            };
            placed.child(label(text, ink))
        }),
    )
}

/// What the canvas draws, in fractions of the plot: across, then down from the top.
struct Painted {
    left: Vec<(f32, f32)>,
    scope: Vec<(f32, f32)>,
    ideal: ((f32, f32), (f32, f32)),
    /// The colours of what is left, the ideal and the scope.
    inks: [Rgba; 3],
    area: Rgba,
}

impl Painted {
    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let at = |(x, y): (f32, f32)| {
            point(
                bounds.origin.x + bounds.size.width * x,
                bounds.origin.y + bounds.size.height * y,
            )
        };
        let stroke = |width: f32, round: bool| {
            let (line_cap, line_join) = if round {
                (LineCap::Round, LineJoin::Round)
            } else {
                (LineCap::Butt, LineJoin::Miter)
            };
            PathBuilder::fill().with_style(PathStyle::Stroke(StrokeOptions {
                line_width: f32::from(px(width)),
                line_cap,
                line_join,
                ..StrokeOptions::default()
            }))
        };
        let [left, ideal, scope] = self.inks;
        // Each day holds the scope of the day before until it changes.
        let steps: Vec<Point<Pixels>> = self
            .scope
            .iter()
            .enumerate()
            .flat_map(|(i, &(x, y))| {
                let before = i.checked_sub(1).map(|i| at((x, self.scope[i].1)));
                before.into_iter().chain([at((x, y))])
            })
            .collect();
        let mut drawn = Vec::new();
        if steps.len() > 1 {
            let mut line = stroke(1.5, false);
            line.add_polygon(&steps, false);
            drawn.push((line, scope));
        }
        let mut dashes = stroke(1.5, false).dash_array(&[px(4.), px(5.)]);
        dashes.move_to(at(self.ideal.0));
        dashes.line_to(at(self.ideal.1));
        drawn.push((dashes, ideal));
        let points: Vec<Point<Pixels>> = self.left.iter().map(|xy| at(*xy)).collect();
        if let ([_, _, ..], Some(first), Some(last)) =
            (&points[..], self.left.first(), self.left.last())
        {
            let mut outline = points.clone();
            outline.push(at((last.0, 1.)));
            outline.push(at((first.0, 1.)));
            let mut area = PathBuilder::fill();
            area.add_polygon(&outline, true);
            drawn.push((area, self.area));
            let mut line = stroke(2.5, true);
            line.add_polygon(&points, false);
            drawn.push((line, left));
        }
        for (path, ink) in drawn {
            if let Ok(path) = path.build() {
                window.paint_path(path, ink);
            }
        }
    }
}
