//! Hours or cost logged so far against the budget and the plan, as a line over time that is also
//! told in a sentence.
use domain::{Day, nearest_percent, plan_at};
use gpui_kit::{
    Bounds, Div, FontWeight, PathBuilder, Pixels, Rgba, Role, Window, canvas, div, fill, point,
    prelude::*, size,
};
use protocol::Series;

use super::super::planning::date_text;
use crate::{
    components::charts,
    scale::px,
    theme,
    ui::{self, tokens::PageColors},
};

/// The plot's height.
const PLOT: f32 = 140.;

/// The shortest span a burn chart shows, in days.
const MIN_DAYS: i32 = 14;

/// A chart drawn from fractions of its box, 0 to 1 from the bottom left.
#[derive(Default)]
struct Plot {
    lines: Vec<Vec<(f32, f32)>>,
    /// Dashed: the plan, then the budget's level.
    dashed: Vec<Vec<(f32, f32)>>,
    dots: Vec<(f32, f32)>,
    /// Where today is, as a thin vertical mark.
    today: Option<f32>,
}

/// A chart with its title, its sentence and, when there is nothing to draw, what fills it.
pub(super) struct Chart {
    id: &'static str,
    title: &'static str,
    /// Where it stands, at the right of the title.
    note: String,
    pub(super) summary: String,
    empty: Option<&'static str>,
    plot: Plot,
    /// The first and last day of the axis.
    ends: Option<[String; 2]>,
}

/// Running totals against the budget, and the straight plan between the project's dates.
/// `text` writes an amount in the sentence and `brief` beside the title; the hints say what
/// fills the chart and what plans it.
pub(super) fn burn_chart(
    (id, title): (&'static str, &'static str),
    series: &Series,
    (start, target): (Option<Day>, Option<Day>),
    today: Day,
    (text, brief): (&dyn Fn(i64) -> String, &dyn Fn(i64) -> String),
    (empty, no_budget): (&'static str, &'static str),
) -> Chart {
    let (Some(&(first, _)), Some(&(_, last))) = (series.daily.first(), series.daily.last()) else {
        return Chart {
            id,
            title,
            note: String::new(),
            summary: format!("{title}: no time logged yet."),
            empty: Some(empty),
            plot: Plot::default(),
            ends: None,
        };
    };
    // The line rises from nothing the day before the first time, and the axis spans at least
    // two weeks, so a young project still reads as a slope rather than a dot at the edge.
    let zero = first.plus(-1);
    let plan_start = start.unwrap_or(first);
    let end = target.map_or(today, |t| t.max(today));
    let axis = plan_start.min(zero).min(end.plus(-MIN_DAYS));
    let span = i64::from(end.days() - axis.days());
    let x = |day: Day| ui::frac(i64::from(day.days() - axis.days()), span);
    let top = series
        .budget
        .unwrap_or(0)
        .max(last)
        .max(1)
        .saturating_mul(11)
        / 10;
    let y = |value: i64| ui::frac(value, top);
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
    let note = series.budget.map_or_else(
        || brief(last),
        |budget| format!("{}% of {}", nearest_percent(last, budget), brief(budget)),
    );
    Chart {
        id,
        title,
        note,
        summary,
        empty: None,
        plot,
        ends: Some([axis, end].map(|day| date_text(day, today))),
    }
}

/// The chart as a card inside the open row, its line in the project's `colour`.
pub(super) fn chart_card(chart: Chart, colour: Rgba, page: &PageColors) -> Div {
    let body = if let Some(hint) = chart.empty {
        div()
            .id((chart.id, 1_usize))
            .role(Role::Label)
            .aria_label(hint)
            .h(px(PLOT))
            .flex()
            .items_center()
            .justify_center()
            .text_center()
            .text_color(page.mu)
            .child(hint)
            .into_any_element()
    } else {
        let (plot, page) = (chart.plot, *page);
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| paint(&plot, bounds, colour, &page, window),
        )
        .w_full()
        .h(px(PLOT))
        .into_any_element()
    };
    div()
        .flex_1()
        .min_w(px(260.))
        .p(px(14.))
        .rounded(px(12.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .flex()
        .flex_col()
        .gap(px(10.))
        .text_size(px(12.5))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child(chart.title),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_features(theme::tabular())
                        .text_color(page.tx2)
                        .child(chart.note),
                ),
        )
        .child(
            div()
                .id(chart.id)
                .role(Role::Image)
                .aria_label(chart.summary.clone())
                .child(body),
        )
        .children(chart.ends.map(|ends| {
            div()
                .flex()
                .justify_between()
                .mt(px(-4.))
                .text_size(px(11.5))
                .text_color(page.mu)
                .children(ends)
        }))
        .child(
            div()
                .text_size(px(12.))
                .line_height(gpui_kit::relative(1.4))
                .text_color(page.mu)
                .child(chart.summary),
        )
}

fn polyline(points: &[(f32, f32)], bounds: Bounds<Pixels>, builder: PathBuilder) -> PathBuilder {
    let mut builder = builder;
    for (n, point) in points.iter().enumerate() {
        if n == 0 {
            builder.move_to(ui::plot_at(bounds, *point));
        } else {
            builder.line_to(ui::plot_at(bounds, *point));
        }
    }
    builder
}

fn paint(
    plot: &Plot,
    bounds: Bounds<Pixels>,
    colour: Rgba,
    page: &PageColors,
    window: &mut Window,
) {
    for level in [0.25_f32, 0.5, 0.75, 0.] {
        let y = ui::plot_at(bounds, (0., level)).y;
        window.paint_quad(fill(
            Bounds::new(point(bounds.origin.x, y), size(bounds.size.width, px(1.))),
            page.line,
        ));
    }
    if let Some(x) = plot.today {
        let top = ui::plot_at(bounds, (x, 1.));
        window.paint_quad(fill(
            Bounds::new(top, size(px(1.), bounds.size.height)),
            page.b4,
        ));
    }
    for line in &plot.dashed {
        let dashes = PathBuilder::stroke(px(1.5)).dash_array(&[px(4.), px(3.)]);
        if let Ok(path) = polyline(line, bounds, dashes).build() {
            window.paint_path(path, page.mu);
        }
    }
    for line in &plot.lines {
        let mut path = charts::pen(2.25);
        charts::trace(&mut path, line, None, |at| ui::plot_at(bounds, at));
        if let Ok(path) = path.build() {
            window.paint_path(path, colour);
        }
    }
    for dot in &plot.dots {
        let centre = ui::plot_at(bounds, *dot);
        window.paint_quad(
            fill(Bounds::centered_at(centre, size(px(6.), px(6.))), colour).corner_radii(px(3.)),
        );
    }
}
