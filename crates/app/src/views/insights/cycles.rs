//! The cycle part of Insights: the shown cycle's burndown and burnup, and the velocity of the
//! cycles that ended. Counted in points when the cycle has estimates, else in issues.
use std::cmp::Ordering;

use crate::scale::px;
use domain::{CyclePhase, Day, ideal_remaining, phase, velocity_tenths};
use gpui_kit::{div, prelude::*};
use protocol::{CycleDay, CycleProgress, CycleReport};

use super::super::planning::day_text;
use super::burn::{Chart, Plot, Tile, chart_element, frac, tenths_text, tile_element};
use crate::theme;

/// The cycle's tiles stacked beside its burndown and burnup.
pub(super) fn band(tiles: &[Tile], charts: Vec<Chart>, p: &theme::Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .min_w(px(200.))
                .children(tiles.iter().map(|tile| tile_element(tile, p))),
        )
        .children(charts.into_iter().map(|chart| chart_element(chart, p)))
}

/// "5 points" or "1 issue".
fn amount(n: u32, points: bool) -> String {
    let unit = if points { "point" } else { "issue" };
    if n == 1 {
        format!("1 {unit}")
    } else {
        format!("{n} {unit}s")
    }
}

/// Points when anything in the cycle is estimated, else issues.
fn in_points(cycle: &CycleProgress) -> bool {
    cycle.days.iter().any(|d| d.scope_points > 0)
}

/// A day's scope and what of it is done.
fn figures(day: &CycleDay, points: bool) -> (u32, u32) {
    if points {
        (day.scope_points, day.done_points)
    } else {
        (day.scope_issues, day.done_issues)
    }
}

pub(super) fn tiles(report: Option<&CycleReport>, today: Day) -> Vec<Tile> {
    let Some(report) = report else {
        return vec![Tile {
            name: "Cycle",
            value: "None yet".to_owned(),
            detail: "Shift+C on an issue starts one".to_owned(),
            label: "Cycle: none yet. Press Shift+C on an issue and type its days to start one."
                .to_owned(),
        }];
    };
    let cycle = match &report.shown {
        Some(cycle) => {
            let points = in_points(cycle);
            let (scope, done) = cycle.days.last().map_or((0, 0), |d| figures(d, points));
            let when = match phase(cycle.starts, cycle.ends, today) {
                CyclePhase::Current => match cycle.ends.days() - today.days() {
                    0 => "last day".to_owned(),
                    1 => "1 day left".to_owned(),
                    n => format!("{n} days left"),
                },
                CyclePhase::Ended | CyclePhase::Upcoming => {
                    format!("ended {}", day_text(cycle.ends, today))
                }
            };
            Tile::new(
                "Cycle",
                format!("{done} of {}", amount(scope, points)),
                format!("Cycle {}, {when}", cycle.number),
            )
        }
        None => Tile::new(
            "Cycle",
            "None running".to_owned(),
            "The next one has not started".to_owned(),
        ),
    };
    vec![cycle, velocity(report)]
}

/// The mean finished per cycle over the last three that ended.
fn velocity(report: &CycleReport) -> Tile {
    let points = report.ended.iter().any(|c| c.points > 0);
    let done: Vec<u32> = report
        .ended
        .iter()
        .map(|c| if points { c.points } else { c.issues })
        .collect();
    let Some(tenths) = velocity_tenths(&done) else {
        return Tile {
            name: "Velocity",
            value: "None yet".to_owned(),
            detail: "Mean of the last 3 cycles".to_owned(),
            label: "Velocity: none yet. It shows once a cycle ends.".to_owned(),
        };
    };
    let unit = match (points, tenths) {
        (true, 10) => "point",
        (true, _) => "points",
        (false, 10) => "issue",
        (false, _) => "issues",
    };
    let over = match done.len().min(3) {
        1 => "the last cycle".to_owned(),
        n => format!("the last {n} cycles"),
    };
    Tile::new(
        "Velocity",
        format!("{} {unit}", tenths_text(tenths)),
        format!("A cycle, over {over}"),
    )
}

pub(super) fn charts(report: Option<&CycleReport>, today: Day) -> Vec<Chart> {
    let Some(cycle) = report.and_then(|r| r.shown.as_ref()) else {
        return Vec::new();
    };
    if cycle.days.is_empty() {
        let empty = |id, title| Chart {
            id,
            title,
            summary: format!("{title} of Cycle {}: no figures yet.", cycle.number),
            empty: Some("Each day's figures are taken at night."),
            plot: Plot::default(),
            legend: false,
        };
        return vec![empty("burndown", "Burndown"), empty("burnup", "Burnup")];
    }
    let points = in_points(cycle);
    vec![burndown(cycle, points, today), burnup(cycle, points, today)]
}

/// Where a day and an amount fall in the chart: the cycle spans its width, the largest scope
/// plus a tenth its height.
fn scale(cycle: &CycleProgress, points: bool) -> (impl Fn(Day) -> f32, impl Fn(u32) -> f32) {
    let starts = cycle.starts.days();
    let span = i64::from((cycle.ends.days() - starts).max(1));
    let top = cycle
        .days
        .iter()
        .map(|d| figures(d, points).0)
        .max()
        .unwrap_or(0)
        .max(1);
    let top = i64::from(top) * 11 / 10;
    (
        move |day: Day| frac(i64::from(day.days() - starts), span),
        move |n: u32| frac(i64::from(n), top),
    )
}

/// What is left each day against the straight line from the first day's scope to nothing.
fn burndown(cycle: &CycleProgress, points: bool, today: Day) -> Chart {
    let (x, y) = scale(cycle, points);
    let first = cycle.days.first().map_or(0, |d| figures(d, points).0);
    let left = |d: &CycleDay| {
        let (scope, done) = figures(d, points);
        scope.saturating_sub(done)
    };
    let last = cycle
        .days
        .last()
        .map_or((cycle.ends, 0), |d| (d.day, left(d)));
    let current = phase(cycle.starts, cycle.ends, today) == CyclePhase::Current;
    let summary = if current {
        let ideal = ideal_remaining(i64::from(first), cycle.starts, cycle.ends, today);
        format!(
            "Burndown of Cycle {}: {} left; the ideal is {ideal} by today.",
            cycle.number,
            amount(last.1, points)
        )
    } else {
        format!(
            "Burndown of Cycle {}: ended with {} left.",
            cycle.number,
            amount(last.1, points)
        )
    };
    Chart {
        id: "burndown",
        title: "Burndown",
        summary,
        empty: None,
        plot: Plot {
            lines: vec![cycle.days.iter().map(|d| (x(d.day), y(left(d)))).collect()],
            dashed: vec![vec![(x(cycle.starts), y(first)), (1., 0.)]],
            dots: vec![(x(last.0), y(last.1))],
            today: current.then(|| x(today)),
            ..Plot::default()
        },
        legend: false,
    }
}

/// Scope, dashed to the last day, and what is done each day.
fn burnup(cycle: &CycleProgress, points: bool, today: Day) -> Chart {
    let (x, y) = scale(cycle, points);
    let first = cycle.days.first().map_or(0, |d| figures(d, points).0);
    let (scope, done) = cycle.days.last().map_or((0, 0), |d| figures(d, points));
    let last = cycle.days.last().map_or(cycle.ends, |d| d.day);
    let change = match scope.cmp(&first) {
        Ordering::Greater => format!(" Scope grew by {} since it started.", scope - first),
        Ordering::Less => format!(" Scope shrank by {} since it started.", first - scope),
        Ordering::Equal => String::new(),
    };
    let line = |pick: fn((u32, u32)) -> u32| -> Vec<(f32, f32)> {
        cycle
            .days
            .iter()
            .map(|d| (x(d.day), y(pick(figures(d, points)))))
            .collect()
    };
    let current = phase(cycle.starts, cycle.ends, today) == CyclePhase::Current;
    // Scope as it stands, carried on to the last day, so even a first day draws a line.
    let mut scope_line = line(|(scope, _)| scope);
    if last < cycle.ends {
        scope_line.push((x(cycle.ends), y(scope)));
    }
    Chart {
        id: "burnup",
        title: "Burnup",
        summary: format!(
            "Burnup of Cycle {}: {done} of {} done.{change}",
            cycle.number,
            amount(scope, points)
        ),
        empty: None,
        plot: Plot {
            lines: vec![line(|(_, done)| done)],
            dashed: vec![scope_line],
            dots: vec![(x(last), y(done))],
            today: current.then(|| x(today)),
            ..Plot::default()
        },
        legend: false,
    }
}
