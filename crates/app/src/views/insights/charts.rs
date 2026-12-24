//! A project's tasks by status over time, and how long each finished task took
//! (`Insights.dc.html:125-136`).
use std::{rc::Rc, time::Duration};

use crate::scale::px;
use domain::{Day, days_tenths, percentile};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, Bounds, Div, Entity, FontWeight, PathBuilder, Pixels,
    Rgba, Role, SharedString, Stateful, Window, canvas, div, prelude::*, relative,
};

use super::{super::planning::date_text, days_text, tasks_text};
use crate::{
    components::charts::{
        DRAW, Spot, Walk,
        card::{card, card_head},
        dashes, reveal, stop, swatch, trace, walk_keys,
    },
    theme,
    ui::{
        frac, plot_at,
        tokens::{self, PageColors},
    },
};

/// Both plots are this tall.
const PLOT: f32 = 200.;
/// The bands fill this share of the plot at their highest: 192 of 200.
const FILL: f32 = 0.96;
/// The scatter's axis labels stand this far left of it.
const GUTTER: f32 = 24.;
/// What stands at the right of a chart's head.
fn note(text: String, page: &PageColors) -> Div {
    div().text_size(px(12.5)).text_color(page.mu).child(text)
}

/// The first and last week under a plot.
fn axis(starts: &[Day], inset: f32, today: Day, page: &PageColors) -> Div {
    let ends = starts.first().into_iter().chain(starts.last());
    div()
        .flex()
        .justify_between()
        .mt(px(-6.))
        .ml(px(inset))
        .text_size(px(11.5))
        .text_color(page.mu)
        .children(ends.map(|day| div().child(date_text(*day, today))))
}

fn legend<const N: usize>(items: [(Rgba, &'static str, String); N], page: &PageColors) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_x(px(16.))
        .gap_y(px(6.))
        .text_size(px(12.))
        .text_color(page.mu)
        .children(items.map(|(colour, name, value)| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(swatch(9., colour))
                .child(name)
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .font_features(theme::tabular())
                        .text_color(page.tx2)
                        .child(value),
                )
        }))
}

/// Fills a plot that has nothing to draw.
fn nothing(id: &'static str, text: &'static str, page: &PageColors) -> AnyElement {
    div()
        .id(id)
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

/// Finished, in progress or review, and to do, stacked from the bottom, week by week.
pub(super) fn flow_card(
    weeks: &[[u32; 3]],
    (starts, today): (&[Day], Day),
    p: &theme::Palette,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let spot = Spot::of("insights-flow-spot", weeks.len(), window, cx);
    let hov = spot.read(cx).shown(window);
    let colours = tokens::flow_bands(p.mode);
    let week = |at: usize| {
        let day = starts.get(at).copied().unwrap_or(today);
        format!("Week of {}", date_text(day, today))
    };
    let top = weeks.iter().map(|w| w.iter().sum()).max().unwrap_or(0);
    let shown = hov.or(weeks.len().checked_sub(1));
    let [done, doing, todo] = shown
        .and_then(|at| weeks.get(at))
        .copied()
        .unwrap_or_default();
    let steps = i64::try_from(weeks.len()).unwrap_or(1) - 1;
    let along = |at: usize| frac(i64::try_from(at).unwrap_or(0), steps);
    let plot = if top == 0 {
        nothing(
            "insights-flow-empty",
            "Create tasks to see them move from to do to finished.",
            &page,
        )
    } else {
        let column = weeks.iter().enumerate().map(|(at, [done, doing, todo])| {
            // The first and last week stand at the edges, so their columns are half as wide.
            let edge = at == 0 || at + 1 == weeks.len();
            let said = format!(
                "{}: {done} finished, {doing} in progress or review, {todo} to do",
                week(at)
            );
            let column = div()
                .id(("insights-flow-week", at))
                .debug_selector(move || format!("insights-flow-{at}"))
                .h_full()
                .w(relative(frac(1, steps) * if edge { 0.5 } else { 1. }));
            stop(column, at, said, &spot, cx)
        });
        let play = format!("insights-flow-draw-{}", weeks.len());
        div()
            .relative()
            .h(px(PLOT))
            .child(bands(play, weeks, top, colours))
            .children(hov.map(|at| {
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(along(at)))
                    .w(px(1.5))
                    .bg(page.tx)
            }))
            .child(div().absolute().inset_0().flex().children(column))
            .into_any_element()
    };
    card("insights-flow", "Tasks by status over time", &page)
        .h_full()
        .child(card_head(
            (
                "Tasks by status over time",
                "A widening middle band means work is piling up",
            ),
            note(hov.map_or_else(|| "Now".to_owned(), week), &page),
            &page,
        ))
        .child(plot)
        .child(axis(starts, 0., today, &page))
        .child(legend(
            [
                (colours[2], "To do", todo.to_string()),
                (colours[1], "In progress or review", doing.to_string()),
                (colours[0], "Finished in this period", done.to_string()),
            ],
            &page,
        ))
}

/// The three bands: each edge a smooth line, drawn from the top one down so that the lower ones
/// cover it.
fn bands(play: String, weeks: &[[u32; 3]], top: u32, colours: [Rgba; 3]) -> impl IntoElement {
    let steps = i64::try_from(weeks.len()).unwrap_or(1) - 1;
    let edge = |upto: usize| -> Vec<(f32, f32)> {
        (0_i64..)
            .zip(weeks)
            .map(|(at, week)| {
                let sum: u32 = week[..=upto].iter().sum();
                (frac(at, steps), frac(sum.into(), top.into()) * FILL)
            })
            .collect()
    };
    let edges = Rc::new([2, 1, 0].map(|band| (edge(band), colours[band])));
    div().absolute().inset_0().with_animation(
        SharedString::from(play),
        Animation::new(Duration::from_millis(900)),
        move |plot, t| {
            let edges = edges.clone();
            let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
                window.with_content_mask(Some(reveal(bounds, 0., t * DRAW)), |window| {
                    for (edge, colour) in edges.iter() {
                        let mut area = PathBuilder::fill();
                        trace(&mut area, edge, Some(0.), |xy| plot_at(bounds, xy));
                        if let Ok(path) = area.build() {
                            window.paint_path(path, *colour);
                        }
                    }
                });
            };
            plot.child(canvas(|_, _, _| {}, paint).size_full())
        },
    )
}

/// Each finished task by its day and how long it took, with the middle and the 85% line.
pub(super) fn finish_card(
    done: &[(Day, u32)],
    (starts, today): (&[Day], Day),
    p: &theme::Palette,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let walk = Walk::of("insights-finish-walk", window, cx);
    let last = done.len().saturating_sub(1);
    let hov = walk.read(cx).shown(last, window);
    let said = |&(day, hours): &(Day, u32)| {
        format!(
            "Finished {} after {}",
            date_text(day, today),
            days_text(days_tenths(hours))
        )
    };
    let hours: Vec<u32> = done.iter().map(|(_, hours)| *hours).collect();
    let levels = percentile(&hours, 50).zip(percentile(&hours, 85));
    let title = "Time to finish, task by task";
    let head = hov.and_then(|at| done.get(at)).map_or_else(
        || tasks_text(u32::try_from(done.len()).unwrap_or(u32::MAX)),
        said,
    );
    let shell = card("insights-finish", title, &page)
        .h_full()
        .child(card_head(
            (
                title,
                "Each dot is a finished task. High dots are worth a look",
            ),
            note(head, &page),
            &page,
        ));
    let Some((median, p85)) = levels else {
        return shell.child(nothing(
            "insights-finish-empty",
            "Finished tasks show here by how long they took.",
            &page,
        ));
    };
    // Whole pairs of days, half a day above the slowest (`Insights.dc.html:286`).
    let days = (hours.iter().max().copied().unwrap_or(0) + 12).div_ceil(48) * 2;
    let up = |hours: u32| frac(hours.into(), i64::from(days) * 24);
    // A line every 2 days, further apart once there would be more than ten.
    let step = usize::try_from(days.div_ceil(20) * 2).unwrap_or(2);
    let grid = (0..=days)
        .step_by(step)
        .map(|day| grid_line(day, up(day * 24), &page));
    let first = starts.first().copied().unwrap_or(today);
    let span = i64::from(today.days() - first.days() + 1) * 2;
    let dots = done.iter().enumerate().map(|(at, task)| {
        let (day, hours) = *task;
        let x = frac(i64::from(day.days() - first.days()) * 2 + 1, span);
        let colour = if hours > p85 {
            tokens::CYCLE_SLOW
        } else {
            page.acc
        };
        dot(
            (at, hov == Some(at)),
            (x, up(hours)),
            colour,
            said(task),
            &walk,
        )
    });
    let dots: Vec<_> = dots.collect();
    // One tab stop for every dot; the arrows walk them by day.
    let plot = div()
        .id("insights-dots")
        .role(Role::Group)
        .aria_label(format!(
            "{title}, {}",
            hov.and_then(|at| done.get(at))
                .map_or_else(String::new, said)
        ))
        .relative()
        .h(px(PLOT))
        .ml(px(GUTTER))
        .children(grid)
        .child(level(up(median), page.acc))
        .child(level(up(p85), tokens::MARK_DOING))
        .children(dots);
    shell
        .child(walk_keys(plot, &walk, (last, 1), cx))
        .child(axis(starts, GUTTER, today, &page))
        .child(legend(
            [
                (
                    page.acc,
                    "Half finish within",
                    days_text(days_tenths(median)),
                ),
                (
                    tokens::MARK_DOING,
                    "85% finish within",
                    days_text(days_tenths(p85)),
                ),
            ],
            &page,
        ))
}

/// A dashed line across the plot, `at` of its height.
fn level(at: f32, colour: Rgba) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(relative(at))
        .h(px(1.5))
        .child(dashes(colour, 1.5))
}

/// The `at`th finished task, half as large again under the pointer, its centre at `x`, `y`.
fn dot(
    (at, on): (usize, bool),
    (x, y): (f32, f32),
    colour: Rgba,
    label: String,
    walk: &Entity<Walk>,
) -> Stateful<Div> {
    let walk = walk.clone();
    let size = if on { 15. } else { 10. };
    div()
        .id(("insights-dot", at))
        .debug_selector(move || format!("insights-dot-{at}"))
        .role(Role::Image)
        .aria_label(SharedString::from(label))
        .absolute()
        .left(relative(x))
        .bottom(relative(y))
        .ml(px(-size / 2.))
        .mb(px(-size / 2.))
        .size(px(size))
        .rounded_full()
        .bg(colour)
        .opacity(if on { 1. } else { 0.75 })
        .on_hover(move |over, _, cx| walk.update(cx, |walk, cx| walk.point(at, *over, cx)))
}

/// One level of the scatter with its days at the left.
fn grid_line(day: u32, up: f32, page: &PageColors) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(relative(up))
        .h(px(1.))
        .bg(page.grid)
        .child(
            div()
                .absolute()
                .left(px(-GUTTER))
                .top(px(-7.))
                .text_size(px(11.5))
                .line_height(px(15.))
                .whitespace_nowrap()
                .text_color(page.mu)
                .child(format!("{day} d")),
        )
}
