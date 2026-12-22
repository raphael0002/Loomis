//! The running sprint's burndown: what is left each day against the ideal straight line, with
//! today marked (`Sprints.dc.html:68-87`). The days come from the server's report, the same one
//! Insights draws.
use crate::scale::px;
use domain::{Day, behind_tenths, ideal_tenths};
use gpui_kit::{
    AnyElement, Bounds, Div, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point, Rgba, Role,
    SharedString, StrokeOptions, Window, canvas, div, point, prelude::*, relative,
};
use protocol::CycleProgress;

use super::super::planning::date_text;
use crate::{
    theme,
    ui::tokens::{self, PageColors},
};

/// The plot's height (`Sprints.dc.html:74`).
const PLOT: f32 = 210.;

/// What the card can show.
pub(super) enum Burn {
    /// The server has not sent the report yet.
    Loading,
    /// The report waits on a connection.
    Offline,
    /// No report for this person, or none for this sprint.
    Missing,
    Ready(Chart),
}

pub(super) struct Chart {
    /// Points when the sprint has estimates, else tasks.
    points: bool,
    scope: u32,
    /// Every known day as its index from the first day and what was left.
    left: Vec<(i32, u32)>,
    /// Last day's index: the sprint's length less one.
    span: i32,
    starts: Day,
    today: i32,
    /// Today's ideal and how far above it what is left stands, in tenths.
    ideal: i64,
    behind: i64,
}

impl Chart {
    /// The burndown of `cycle` as of `day`.
    pub(super) fn of(cycle: &CycleProgress, day: Day) -> Self {
        let points = cycle.days.iter().any(|d| d.scope_points > 0);
        let figures = |d: &protocol::CycleDay| {
            if points {
                (d.scope_points, d.done_points)
            } else {
                (d.scope_issues, d.done_issues)
            }
        };
        let scope = cycle.days.first().map_or(0, |d| figures(d).0);
        let left: Vec<(i32, u32)> = cycle
            .days
            .iter()
            .map(|d| {
                let (scope, done) = figures(d);
                (
                    d.day.days() - cycle.starts.days(),
                    scope.saturating_sub(done),
                )
            })
            .collect();
        let now = left.last().map_or(scope, |(_, left)| *left);
        Self {
            points,
            scope,
            span: (cycle.ends.days() - cycle.starts.days()).max(0),
            starts: cycle.starts,
            today: day.days() - cycle.starts.days(),
            ideal: ideal_tenths(scope, cycle.starts, cycle.ends, day),
            behind: behind_tenths(scope, now, cycle.starts, cycle.ends, day),
            left,
        }
    }

    fn now(&self) -> u32 {
        self.left.last().map_or(self.scope, |(_, left)| *left)
    }

    const fn unit(&self) -> &'static str {
        if self.points { "pts" } else { "tasks" }
    }

    /// The highest figure the plot reaches.
    fn top(&self) -> u32 {
        self.left
            .iter()
            .map(|(_, left)| *left)
            .chain([self.scope])
            .max()
            .unwrap_or(0)
            .max(1)
    }

    /// Where a day falls across the plot, 0 to 1.
    fn x(&self, index: i32) -> f32 {
        if self.span == 0 {
            0.
        } else {
            crate::ui::share(index.clamp(0, self.span).into(), self.span.into())
        }
    }

    /// Where an amount falls down the plot, 0 at the top to 1 at the bottom.
    fn y(&self, amount: u32) -> f32 {
        1. - crate::ui::share(amount.into(), self.top().into())
    }
}

/// "2.5", or "3" for a whole number, from tenths.
fn tenths_text(tenths: i64) -> String {
    let tenths = tenths.unsigned_abs();
    if tenths.is_multiple_of(10) {
        (tenths / 10).to_string()
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

/// The y axis values: the top, then multiples of an even step about a third of it, then 0
/// (`Sprints.dc.html:153`: 34, 24, 12, 0). A multiple within half a step of the top is left out.
pub(in super::super) fn y_ticks(top: u32) -> Vec<u32> {
    let mut step = top.div_ceil(3).max(1);
    if step > 1 && step % 2 == 1 {
        step += 1;
    }
    let mut ticks = vec![top];
    let mut middle: Vec<u32> = (1..=top / step)
        .map(|k| k * step)
        .take_while(|at| *at < top)
        .filter(|at| top - at > step / 2)
        .collect();
    middle.reverse();
    ticks.extend(middle);
    if top > 0 {
        ticks.push(0);
    }
    ticks
}

/// The x axis days: the first, the last, and every third day back from the last while it stays
/// two days clear of the first (`Sprints.dc.html:154`: days 0, 4, 7, 10 and 13 of a 14-day
/// sprint).
pub(in super::super) fn x_ticks(span: i32) -> Vec<i32> {
    let mut ticks: Vec<i32> = (0..=span.max(0) / 3)
        .map(|k| span - 3 * k)
        .take_while(|day| *day >= 2)
        .collect();
    ticks.push(0);
    ticks.reverse();
    ticks
}

/// The burndown card (`Sprints.dc.html:68-87`).
pub(super) fn card(burn: &Burn, p: &theme::Palette) -> gpui_kit::Stateful<Div> {
    let page = tokens::page(p.mode);
    let body = match burn {
        Burn::Loading => note("Working out the burndown…", &page),
        Burn::Offline => note("The burndown comes back when you are online.", &page),
        Burn::Missing => note("No burndown for this sprint yet.", &page),
        Burn::Ready(chart) => plot(chart, p),
    };
    let header = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .id("sprints-burndown-title")
                .role(Role::Heading)
                .flex_1()
                .text_size(px(15.))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child("Burndown"),
        )
        .child(legend(
            "Ideal",
            div()
                .w(px(14.))
                .h(px(2.))
                .border_t_2()
                .border_dashed()
                .border_color(page.b4),
            &page,
        ))
        .child(legend(
            "Remaining",
            div().w(px(14.)).h(px(2.5)).rounded(px(2.)).bg(page.acc),
            &page,
        ))
        .children(match burn {
            Burn::Ready(chart) => Some(pace(chart, &page)),
            Burn::Loading | Burn::Offline | Burn::Missing => None,
        });
    div()
        .id("sprints-burndown")
        .role(Role::Group)
        .aria_label("Burndown")
        .flex_grow(1.7)
        .flex_basis(px(0.))
        .min_w_0()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .py(px(16.))
        .px(px(18.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(header)
        .child(body)
}

fn note(text: &'static str, page: &PageColors) -> AnyElement {
    div()
        .id("sprints-burndown-note")
        .role(Role::Label)
        .aria_label(text)
        .h(px(PLOT))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.))
        .text_color(page.mu)
        .child(text)
        .into_any_element()
}

fn legend(name: &'static str, swatch: Div, page: &PageColors) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .text_color(page.mu)
        .child(swatch)
        .child(name)
}

/// "2.5 pts behind" on `warnBg`; ahead or on pace in the done look.
fn pace(chart: &Chart, page: &PageColors) -> AnyElement {
    let (text, fill, ink) = match chart.behind {
        0 => ("On pace".to_owned(), page.ok_bg, page.ok_fg),
        behind if behind > 0 => (
            format!("{} {} behind", tenths_text(behind), chart.unit()),
            page.warn_bg,
            page.warn_fg,
        ),
        ahead => (
            format!("{} {} ahead", tenths_text(ahead), chart.unit()),
            page.ok_bg,
            page.ok_fg,
        ),
    };
    div()
        .id("sprints-pace")
        .role(Role::Label)
        .aria_label(SharedString::from(text.clone()))
        .px(px(8.))
        .py(px(2.))
        .rounded_full()
        .bg(fill)
        .text_color(ink)
        .text_size(px(12.))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .child(text)
        .into_any_element()
}

fn mono(text: String, ink: Rgba) -> Div {
    div()
        .font_family(theme::MONO)
        .font_features(theme::tabular())
        .text_size(px(11.))
        .text_color(ink)
        .whitespace_nowrap()
        .child(text)
}

/// What the chart says to a screen reader (`Sprints.dc.html:76`).
fn summary(chart: &Chart) -> String {
    let (first, now, unit) = (chart.scope, chart.now(), chart.unit());
    let went = match now.cmp(&first) {
        std::cmp::Ordering::Less => format!("fell from {first} to {now}"),
        std::cmp::Ordering::Greater => format!("rose from {first} to {now}"),
        std::cmp::Ordering::Equal => format!("stayed at {now}"),
    };
    let over = match chart.today.clamp(0, chart.span) {
        0 => "on the first day".to_owned(),
        1 => "over the first day".to_owned(),
        n => format!("over the first {n} days"),
    };
    format!(
        "Remaining {unit} {went} {over}. The ideal pace would be {}.",
        tenths_text(chart.ideal)
    )
}

/// The y labels, the grid, the lines and today's mark (`Sprints.dc.html:70-86`).
fn plot(chart: &Chart, p: &theme::Palette) -> AnyElement {
    let page = tokens::page(p.mode);
    let ticks = y_ticks(chart.top());
    let y_axis = div()
        .relative()
        .flex_none()
        .w(px(26.))
        .h(px(PLOT))
        .children(ticks.iter().map(|tick| {
            // A zero-height row on the line centres the label on it, as `translateY(-50%)` does.
            div()
                .absolute()
                .right_0()
                .top(px(PLOT * chart.y(*tick)))
                .h(px(0.))
                .flex()
                .items_center()
                .child(mono(tick.to_string(), page.mu))
        }));
    let grid = ticks.iter().map(|tick| {
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(PLOT * chart.y(*tick)))
            .border_t_1()
            .border_color(page.grid)
    });
    let painted = Painted {
        left: chart
            .left
            .iter()
            .map(|(day, left)| (chart.x(*day), chart.y(*left)))
            .collect(),
        ideal: ((0., chart.y(chart.scope)), (1., chart.y(0))),
        line: page.acc,
        dashes: page.ideal,
        area: page.area,
    };
    let mut plot = div().relative().h(px(PLOT)).children(grid).child(
        div()
            .id("sprints-burndown-plot")
            .role(Role::Image)
            .aria_label(SharedString::from(summary(chart)))
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, _| painted.paint(bounds, window),
                )
                .size_full(),
            ),
    );
    if (0..=chart.span).contains(&chart.today) {
        plot = today_mark(plot, chart, &page);
    }
    div()
        .flex()
        .gap(px(10.))
        .child(y_axis)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(plot)
                .child(x_axis(chart, &page)),
        )
        .into_any_element()
}

/// Today's dashed line, then the dot on the last day the report knows with its label
/// (`Sprints.dc.html:78-80`). The label reads "Today" when that day is today.
fn today_mark(plot: Div, chart: &Chart, page: &PageColors) -> Div {
    let known = chart.left.last().map_or(chart.today, |(day, _)| *day);
    let (x, y) = (chart.x(known), chart.y(chart.now()));
    let when = if known == chart.today {
        "Today".to_owned()
    } else {
        date_text(chart.starts.plus(known), chart.starts)
    };
    let label = format!("{when} \u{b7} {} {} left", chart.now(), chart.unit());
    // Late in a sprint the label sits left of the dot, near the top it sits below, so it stays
    // inside the plot.
    let late = x > 0.75;
    let top = if PLOT * y < 30. {
        PLOT * y + 10.
    } else {
        PLOT * y - 30.
    };
    plot.child(
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(chart.x(chart.today)))
            // Centred on the day, as the dot is.
            .ml(px(-0.75))
            .border_l(px(1.5))
            .border_dashed()
            .border_color(page.acc)
            .opacity(0.5),
    )
    .child(
        div()
            .absolute()
            .left(relative(x))
            .top(px(PLOT * y))
            .ml(px(-5.5))
            .mt(px(-5.5))
            .size(px(11.))
            .rounded_full()
            .bg(page.card)
            .border(px(2.5))
            .border_color(page.acc),
    )
    .child(
        div()
            .absolute()
            .top(px(top))
            .map(|tag| {
                if late {
                    tag.right(relative(1. - x)).mr(px(10.))
                } else {
                    tag.left(relative(x)).ml(px(10.))
                }
            })
            .px(px(8.))
            .py(px(3.))
            .rounded(px(7.))
            .bg(page.pri)
            .text_color(page.onpri)
            .text_size(px(11.5))
            .whitespace_nowrap()
            .child(label),
    )
}

/// The day labels under the plot: the first flush left, the last flush right, the rest centred
/// on their day (`Sprints.dc.html:84-86`).
fn x_axis(chart: &Chart, page: &PageColors) -> Div {
    let days = x_ticks(chart.span);
    let last = days.last().copied();
    div()
        .relative()
        .h(px(18.))
        .mt(px(6.))
        .children(days.into_iter().map(|day| {
            let text = date_text(chart.starts.plus(day), chart.starts);
            let at = div().absolute().top_0().flex();
            let placed = if day == 0 {
                at.left_0()
            } else if Some(day) == last {
                at.right_0()
            } else {
                // A zero-width column on the day centres it, as `translateX(-50%)` does.
                at.left(relative(chart.x(day))).w(px(0.)).justify_center()
            };
            placed.child(mono(text, page.mu).flex_none())
        }))
}

/// What the canvas draws, in fractions of the plot: across, then down from the top.
struct Painted {
    left: Vec<(f32, f32)>,
    ideal: ((f32, f32), (f32, f32)),
    line: Rgba,
    dashes: Rgba,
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
                line_width: width,
                line_cap,
                line_join,
                ..StrokeOptions::default()
            }))
        };
        let mut ideal = stroke(2., false).dash_array(&[px(6.), px(6.)]);
        ideal.move_to(at(self.ideal.0));
        ideal.line_to(at(self.ideal.1));
        if let Ok(path) = ideal.build() {
            window.paint_path(path, self.dashes);
        }
        let points: Vec<Point<Pixels>> = self.left.iter().map(|xy| at(*xy)).collect();
        if let (Some(first), Some(last)) = (self.left.first(), self.left.last()) {
            let mut outline = points.clone();
            outline.push(at((last.0, 1.)));
            outline.push(at((first.0, 1.)));
            let mut area = PathBuilder::fill();
            area.add_polygon(&outline, true);
            if let Ok(path) = area.build() {
                window.paint_path(path, self.area);
            }
        }
        if points.len() > 1 {
            let mut line = stroke(2.5, true);
            line.add_polygon(&points, false);
            if let Ok(path) = line.build() {
                window.paint_path(path, self.line);
            }
        }
    }
}
