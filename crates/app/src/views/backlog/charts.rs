//! How many tasks the project had open week by week, and what the backlog holds by type
//! (`Backlog.dc.html:126-160`).
use client::{Insights, InsightsOf};
use domain::{ProjectId, axis_top, sprints_left, weekly_open};
use gpui_kit::{App, Div, Stateful, Window, div, prelude::*};

use super::{
    super::{insights::week_starts, planning::date_text},
    Item, KINDS, Kind, count,
};
use crate::{
    components::charts::{
        THIN,
        area::{self, Area, Line, Look, Step},
        card::{card, card_head, none},
        donut::{self, Donut, Part},
    },
    scale::px,
    theme::Palette,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

const WEEKS: u16 = 8;

/// "About 2 sprints of work" for `points` at the team's pace, once it has one.
fn work_left(points: u32, pace: Option<u32>) -> Option<String> {
    let left = sprints_left(points, pace?).filter(|left| *left > 0)?;
    let sprints = if left == 1 { "sprint" } else { "sprints" };
    Some(format!("{left} {sprints} of work"))
}

/// The tasks open at the end of each week, and how long the `points` in the backlog last.
pub(super) fn size_card(
    project: ProjectId,
    (points, pace): (u32, Option<u32>),
    (model, width): (&client::Model, f32),
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let title = "Size of the backlog";
    let sub = match (work_left(points, pace), pace) {
        (Some(left), Some(pace)) => {
            format!("Tasks still open. At {pace} points a sprint, this is about {left}")
        }
        _ => "Tasks still open at the end of each week".to_owned(),
    };
    let shell =
        card("backlog-size", title, &page)
            .h_full()
            .child(card_head((title, sub), div(), &page));
    let report = match model.insights(InsightsOf::Project(project)) {
        Insights::Ready(report) => report,
        Insights::Loading => {
            return shell.child(none(
                "backlog-size-state",
                "Working out the figures…",
                &page,
            ));
        }
        Insights::Hidden => {
            let text = "The history shows for members of this project.";
            return shell.child(none("backlog-size-state", text, &page));
        }
    };
    let flow: Vec<_> = report
        .flow
        .iter()
        .map(|day| (day.day, day.counts))
        .collect();
    let open = weekly_open(&flow, report.today, WEEKS);
    let top = axis_top(open.iter().flatten().copied().max().unwrap_or(0).into());
    let whole = i64::try_from(top).unwrap_or(i64::MAX);
    let last = open.len().saturating_sub(1);
    let steps = week_starts(report.today).into_iter().enumerate();
    let chart = Area {
        id: "backlog-weeks",
        label: format!("{title}, week by week"),
        play: project.to_string(),
        plot: 126.,
        look: Look::Filled(30.),
        grid: area::grid(top, |n| n.to_string()),
        steps: steps
            .map(|(at, day)| {
                let day = date_text(day, report.today);
                if at == last {
                    return Step {
                        long: "Now".to_owned(),
                        short: "Now".to_owned(),
                    };
                }
                Step {
                    long: format!("Week of {day}"),
                    short: day,
                }
            })
            .collect(),
        lines: vec![Line {
            name: "Open".into(),
            ink: page.acc,
            points: open
                .iter()
                .map(|open| {
                    open.map(|n| {
                        let tasks = if n == 1 { "task" } else { "tasks" };
                        (ui::share(n.into(), whole), format!("{n} {tasks}"))
                    })
                })
                .collect(),
            quiet: false,
        }],
        over: None,
        thin: width <= THIN,
    };
    shell.child(chart.render(&page, window, cx))
}

/// The backlog's points by type; its items while none is estimated.
pub(super) fn split_card(
    project: ProjectId,
    items: &[&Item],
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let title = "What’s in it";
    let shell = card("backlog-split", title, &page).h_full().child(
        div()
            .min_h(px(30.))
            .flex()
            .items_center()
            .text_size(px(15.))
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .text_color(page.tx)
            .child(title),
    );
    if items.is_empty() {
        return shell.child(none("backlog-split-empty", "Nothing here yet.", &page));
    }
    let estimated = items.iter().any(|item| item.points.is_some_and(|n| n > 0));
    let size = |item: &Item| {
        if estimated {
            item.points.map_or(0, i64::from)
        } else {
            1
        }
    };
    let said = |n: i64| {
        if estimated {
            format!("{n} {}", if n == 1 { "pt" } else { "pts" })
        } else {
            count(usize::try_from(n).unwrap_or(0))
        }
    };
    let parts = KINDS.iter().skip(1).map(|(kind, name, _)| {
        let held = items.iter().filter(|item| kind.holds(item.kind));
        let amount = held.map(|item| size(item)).sum();
        Part {
            name: (*name).into(),
            ink: ink(*kind, &page),
            amount,
            text: said(amount),
        }
    });
    let parts: Vec<_> = parts.filter(|part| part.amount > 0).collect();
    let ring = Donut {
        id: "backlog-types-ring",
        label: format!("{title}, by type"),
        play: project.to_string(),
        total: (said(parts.iter().map(|part| part.amount).sum()), "open"),
        parts,
        look: donut::Look::Beside,
    };
    shell.child(
        div()
            .flex_1()
            .flex()
            .items_center()
            .child(ring.render(&page, window, cx)),
    )
}

const fn ink(kind: Kind, page: &PageColors) -> gpui_kit::Rgba {
    match kind {
        Kind::All | Kind::Feature => page.acc,
        Kind::Bug => tokens::MARK_LATE,
        Kind::Chore => page.mu,
    }
}

#[cfg(test)]
mod tests;
