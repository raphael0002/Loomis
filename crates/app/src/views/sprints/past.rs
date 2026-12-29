//! The sprints that ended: a list with what each finished of what was planned, and the points
//! finished in the last ones side by side.
use std::time::Duration;

use domain::{SprintPoints, rounded_percent};
use gpui_kit::{
    Animation, AnimationExt as _, Div, FontWeight, Role, SharedString, Stateful, div, prelude::*,
    relative,
};

use super::{
    Sprint,
    burndown::{self, Unit},
    change::points_count,
    dates, kit, share, whole,
};
use crate::{
    motion,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
};

/// How many ended sprints the velocity chart compares.
const VELOCITY_SHOWN: usize = 8;

/// A bar's track.
fn bar(height: f32, page: &tokens::PageColors) -> Div {
    div()
        .h(px(height))
        .rounded(px(3.))
        .overflow_hidden()
        .bg(page.track)
}

/// `.gx`: a bar's fill growing to its share over .6 s.
fn filled(id: impl Into<gpui_kit::ElementId>, share: f32, ink: gpui_kit::Rgba) -> impl IntoElement {
    div().h_full().rounded(px(3.)).bg(ink).with_animation(
        id,
        Animation::new(Duration::from_millis(600)).with_easing(motion::delayed(0, 600)),
        move |bar, t| bar.w(relative(share * t)),
    )
}

/// The Past sprints table's columns: Sprint 22%, Dates 24%, Completed 36% and Points 18%.
fn past_columns<E: ParentElement + Styled>(row: E, [name, dates, done, points]: [Div; 4]) -> E {
    let cell = |cell: Div, share: f32| {
        cell.w(relative(share))
            .flex_none()
            .min_w_0()
            .px(px(10.))
            .whitespace_nowrap()
    };
    row.flex()
        .items_center()
        .child(cell(name, 0.22).pl(px(16.)))
        .child(cell(dates, 0.24))
        .child(cell(done, 0.36))
        .child(cell(points, 0.18).pr(px(16.)).text_right())
}

/// The ended sprints, newest first: when each ran and how much of it was finished.
pub(super) fn list(ended: &[Sprint], usual: Option<u32>, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let rows = ended.iter().rev().enumerate().map(|(at, sprint)| {
        let SprintPoints {
            done, committed, ..
        } = sprint.work();
        let all = sprint.unit().amount(committed);
        let percent = rounded_percent(done, committed);
        let ink = if done == committed {
            tokens::MARK_DONE
        } else {
            page.acc
        };
        let figures = |text: String| div().font_features(theme::tabular()).child(text);
        let row = div()
            .id(("sprints-past", at))
            .role(Role::Row)
            .aria_label(SharedString::from(format!(
                "{}, {}, {done} of {all}",
                sprint.name,
                dates(sprint.starts, sprint.ends)
            )))
            .h(px(46.))
            .when(at + 1 < ended.len(), |row| {
                row.border_b_1().border_color(page.line)
            })
            .hover(move |row| row.bg(page.row_hov));
        past_columns(
            row,
            [
                div()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(sprint.name.clone()),
                div()
                    .text_color(page.tx3)
                    .child(dates(sprint.starts, sprint.ends)),
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(bar(5., &page).flex_1().child(filled(
                        ("sprints-past-fill", at),
                        share(done, committed).min(1.),
                        ink,
                    )))
                    .child(figures(format!("{percent}%")).w(px(40.))),
                figures(format!("{done} of {all}")),
            ],
        )
    });
    let speed = usual.map(|usual| {
        let text = format!("Usual speed: {} a sprint", points_count(whole(usual)));
        kit::sub("sprints-past-speed", text, &page)
    });
    let head = |name: &'static str| div().font_weight(FontWeight::MEDIUM).child(name);
    kit::card(&page)
        .id("sprints-past")
        .role(Role::Table)
        .aria_label("Past sprints")
        .overflow_hidden()
        .text_size(px(13.))
        .text_color(page.tx)
        .child(
            div()
                .px(px(16.))
                .pt(px(13.))
                .pb(px(6.))
                .child(kit::card_head("Past sprints", speed, &page)),
        )
        .child(past_columns(
            div()
                .h(px(38.))
                .border_b_1()
                .border_color(page.line)
                .text_size(px(12.))
                .text_color(page.mu),
            [
                head("Sprint"),
                head("Dates"),
                head("Completed"),
                head("Done"),
            ],
        ))
        .children(rows)
        .children(ui::corners(14., page.b1, page.bg))
}

/// Points finished in each of the last ended sprints, oldest first.
pub(super) fn velocity(ended: &[Sprint], page: &tokens::PageColors) -> Stateful<Div> {
    let ended: Vec<_> = (ended.iter())
        .filter(|sprint| sprint.unit() == Unit::Points)
        .collect();
    let shown = &ended[ended.len().saturating_sub(VELOCITY_SHOWN)..];
    let most = shown.iter().map(|s| s.points.committed.max(s.points.done));
    let [top, ..] = burndown::y_ticks(most.max().unwrap_or(0));
    let columns = shown.iter().enumerate().map(|(at, sprint)| {
        let done = sprint.points.done;
        let height = 120. * share(done, top);
        div()
            .id(("sprints-velocity-sprint", at))
            .role(Role::Group)
            .aria_label(SharedString::from(format!(
                "{}, {done} points finished",
                sprint.name
            )))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .justify_end()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .font_features(theme::tabular())
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(page.tx)
                    .child(done.to_string()),
            )
            .child(
                div()
                    .w_full()
                    .max_w(px(56.))
                    .rounded_t(px(7.))
                    .rounded_b(px(3.))
                    .bg(page.acc)
                    .with_animation(
                        ("sprints-completed", at),
                        // `.gy`: .5 s.
                        Animation::new(Duration::from_millis(500))
                            .with_easing(motion::delayed(0, 500)),
                        move |bar, t| bar.h(px(height * t)),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(page.mu)
                    .child(match sprint.number {
                        0 => "S…".to_owned(),
                        number => format!("S{number}"),
                    }),
            )
    });
    kit::card(page)
        .id("sprints-velocity")
        .role(Role::Group)
        .aria_label("Velocity")
        .px(px(16.))
        .pt(px(13.))
        .pb(px(16.))
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(kit::card_head(
            "Velocity",
            Some(kit::sub(
                "sprints-velocity-sub",
                "Points finished per sprint",
                page,
            )),
            page,
        ))
        .child(
            div()
                .h(px(170.))
                .flex()
                .items_end()
                .gap(px(14.))
                .children(columns),
        )
}
