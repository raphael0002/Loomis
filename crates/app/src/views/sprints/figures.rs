//! The running sprint in four figures.
use domain::{Day, rounded_percent, sprint_day};

use super::{
    Sprint,
    burndown::{Burn, Unit, tenths_text},
    kit::Figure,
    share,
};
use crate::{
    theme::Palette,
    ui::{self, tokens},
};

/// Progress, Time, Pace and Scope. Pace and the scope's change come with the server's report.
pub(super) fn of(sprint: &Sprint, burn: &Burn, day: Day, p: &Palette) -> [Figure; 4] {
    let page = tokens::page(p.mode);
    let (unit, points) = (sprint.unit(), sprint.work());
    let all = points.committed;
    let (at, length) = sprint_day(sprint.starts, sprint.ends, day);
    let figure = |name: &'static str, meta: String, value: String, parts| Figure {
        name: name.into(),
        meta,
        meta_ink: page.mu,
        value,
        parts,
        mark: None,
    };
    let progress = figure(
        "Progress",
        format!("{} of {}", points.done, unit.amount(all)),
        format!("{}%", rounded_percent(points.done, all)),
        vec![
            (share(points.done, all), tokens::MARK_DONE),
            (share(points.review, all), tokens::MARK_REVIEW),
            (share(points.doing, all), tokens::MARK_DOING),
        ],
    );
    let time = figure(
        "Time",
        match sprint.ends.days() - day.days() {
            0 => "Last day".to_owned(),
            1 => "1 day left".to_owned(),
            -1 => "1 day over".to_owned(),
            left if left < 0 => format!("{} days over", left.unsigned_abs()),
            left => format!("{left} days left"),
        },
        format!("Day {at} of {length}"),
        vec![(ui::share(at.into(), length.into()), page.mu2)],
    );
    let last = if let Burn::Ready(chart) = burn {
        let (left, ideal, behind) = chart.pace(unit);
        let (first, now) = chart.scope(unit);
        let ink = if behind > 0 {
            tokens::MARK_DOING
        } else {
            tokens::MARK_DONE
        };
        let most = now.max(first).max(1);
        let speed = Figure {
            mark: Some(ui::share(ideal, i64::from(most) * 10)),
            ..figure(
                "Pace",
                format!("Ideal is {} left", tenths_text(ideal)),
                pace_text(behind, unit),
                vec![(share(left, most), ink)],
            )
        };
        let scope = figure(
            "Scope",
            match i64::from(now) - i64::from(first) {
                0 => "No change".to_owned(),
                more if more > 0 => format!("+{more} since start"),
                fewer => format!("\u{2212}{} since start", fewer.unsigned_abs()),
            },
            unit.amount(now),
            vec![
                (share(first.min(now), most), page.b4),
                (share(now.saturating_sub(first), most), page.acc),
            ],
        );
        [speed, scope]
    } else {
        let wait = match burn {
            Burn::Offline => "Offline",
            Burn::Missing | Burn::Ready(_) => "Not known",
            Burn::Loading => "Loading",
        };
        [
            figure("Pace", wait.to_owned(), "\u{2013}".to_owned(), Vec::new()),
            figure(
                "Scope",
                wait.to_owned(),
                unit.amount(all),
                vec![(share(all, all), page.b4)],
            ),
        ]
    };
    let [speed, scope] = last;
    [progress, time, speed, scope]
}

/// "4.5 pts behind", "2 tasks ahead" or "On pace".
fn pace_text(behind: i64, unit: Unit) -> String {
    let name = match unit {
        Unit::Points => "pts",
        Unit::Tasks => "tasks",
    };
    match behind {
        0 => "On pace".to_owned(),
        behind if behind > 0 => format!("{} {name} behind", tenths_text(behind)),
        ahead => format!("{} {name} ahead", tenths_text(ahead)),
    }
}
