//! The project's older Insights charts, kept under the v3 page until their new homes work
//! (UX-06 ID4): hours and cost burn against the budget and the plan. Every chart is also told as
//! a sentence.
use crate::scale::px;
use domain::{Day, burn, plan_at};
use gpui_kit::{
    AnyElement, Bounds, FontWeight, PathBuilder, Pixels, Point, Role, SharedString, Window, canvas,
    div, fill, point, prelude::*, size,
};
use protocol::{Report, Series};

use super::super::{budget::hours_text, planning::date_text};
use crate::theme;

/// `n` of `d` as a fraction from 0 to 1, in whole thousandths; for drawing only.
pub(super) fn frac(n: i64, d: i64) -> f32 {
    if d <= 0 {
        return 0.;
    }
    let thousandths = i128::from(n).clamp(0, i128::from(d)) * 1000 / i128::from(d);
    f32::from(u16::try_from(thousandths).unwrap_or(1000)) / 1000.
}

/// Tenths as "1.5" or "2".
pub(super) fn tenths_text(tenths: u32) -> String {
    if tenths.is_multiple_of(10) {
        (tenths / 10).to_string()
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

/// The shortest span a burn chart shows, in days.
const MIN_DAYS: i32 = 14;

/// One figure at the top of the screen.
pub(super) struct Tile {
    pub(super) name: &'static str,
    pub(super) value: String,
    pub(super) detail: String,
    /// What a screen reader hears.
    pub(super) label: String,
}

impl Tile {
    pub(super) fn new(name: &'static str, value: String, detail: String) -> Self {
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
pub(super) struct Plot {
    pub(super) lines: Vec<Vec<(f32, f32)>>,
    /// Dashed: the plan, and the budget or percentile levels.
    pub(super) dashed: Vec<Vec<(f32, f32)>>,
    pub(super) dots: Vec<(f32, f32)>,
    /// Where today is, as a thin vertical mark.
    pub(super) today: Option<f32>,
}

/// A chart with its title, its sentence and, when there is nothing to draw, what fills it.
pub(super) struct Chart {
    pub(super) id: &'static str,
    pub(super) title: &'static str,
    pub(super) summary: String,
    pub(super) empty: Option<&'static str>,
    pub(super) plot: Plot,
}

/// Hours logged so far, against the hours budget.
pub(super) fn hours_tile(report: &Report) -> Tile {
    let logged = report.hours.daily.last().map_or(0, |(_, minutes)| *minutes);
    let hours_detail = match report.hours.budget {
        Some(budget) => format!(
            "{}% of {}",
            burn(logged, budget, &[]).percent,
            hours_text(budget)
        ),
        None => "No hours budget".to_owned(),
    };
    Tile::new("Hours", hours_text(logged), hours_detail)
}

pub(super) fn cost_tile(cost: &Series, burn_rate: i64, text: &dyn Fn(i64) -> String) -> Tile {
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
pub(super) fn burn_chart(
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
                "{title}: {} of {} logged. Set a target date to see the plan.",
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
    }
}

pub(super) fn tile_element(tile: &Tile, p: &theme::Palette) -> AnyElement {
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

pub(super) fn chart_element(chart: Chart, p: &theme::Palette) -> AnyElement {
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
        .child(
            div()
                .text_size(px(12.))
                .text_color(p.text_faint)
                .child(chart.summary),
        )
        .into_any_element()
}

pub(super) fn member_list(members: Vec<String>, p: &theme::Palette) -> impl IntoElement {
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

pub(super) fn at(bounds: Bounds<Pixels>, (x, y): (f32, f32)) -> Point<Pixels> {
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
