//! The Backlog page's figures and charts, folded away until asked for.
use domain::{BacklogHealth, ProjectId};
use gpui_kit::{Div, Window, div, prelude::*};

use super::{Plan, charts, count};
use crate::{
    scale::px,
    theme::Palette,
    ui::{self, tokens},
    views::{
        Workspace,
        sprints::{
            self,
            kit::{self, Figure},
        },
    },
};

pub(super) fn render(
    this: &Workspace,
    project: ProjectId,
    plan: &Plan,
    width: f32,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let strip = kit::figures("backlog-health", "Backlog health", health(plan, p), p);
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(sprints::rise("backlog-health-in", strip, 0))
        .child(charts::render(this, project, plan, width, p, window, cx))
}

/// Waiting to be planned, planned in sprints, high priority and without an owner.
fn health(plan: &Plan, p: &Palette) -> [Figure; 4] {
    let page = tokens::page(p.mode);
    let mut health = BacklogHealth::default();
    for group in &plan.groups {
        for item in group.items.iter().filter(|item| !item.done) {
            let planned = group.sprint.is_some();
            health.add(item.priority, item.points, item.who.is_some(), planned);
        }
    }
    let all_points = health.waiting_points + health.planned_points;
    let share = |part: u32, all: u32| ui::share(part.into(), all.into());
    let figure = |name: &'static str, meta: String, value: String, (part, all, ink)| Figure {
        name: name.into(),
        meta,
        meta_ink: page.mu,
        value,
        parts: vec![(share(part, all), ink)],
        mark: None,
    };
    let items = |n: u32| count(usize::try_from(n).unwrap_or(usize::MAX));
    let (owners, ink) = if health.unowned > 0 {
        ("Assign before planning", page.warn_fg)
    } else {
        ("All assigned", page.ok_fg)
    };
    [
        figure(
            "Waiting to be planned",
            items(health.waiting),
            format!("{} pts", health.waiting_points),
            (health.waiting_points, all_points, page.b4),
        ),
        figure(
            "Open in sprints",
            items(health.planned),
            format!("{} pts", health.planned_points),
            (health.planned_points, all_points, page.acc),
        ),
        figure(
            "High priority",
            format!("{} of {}", health.high, health.items()),
            items(health.high),
            (health.high, health.items(), tokens::MARK_LATE),
        ),
        Figure {
            meta_ink: ink,
            ..figure(
                "Without an owner",
                owners.to_owned(),
                items(health.unowned),
                (health.unowned, health.items(), tokens::MARK_DOING),
            )
        },
    ]
}
