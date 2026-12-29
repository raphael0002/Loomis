//! Where a project's tasks spend their time, which are longest at each stage, and who has how much in progress
//! (`Insights.dc.html:138-143`).
use crate::ui::Clickable as _;

use crate::scale::px;
use client::insights::{Stage, Stages, Stay};
use domain::{ProjectId, WIP_LIMIT};
use gpui_kit::{
    BoxShadow, Context, Div, FontWeight, Rgba, Role, SharedString, Stateful, Toggled, div,
    prelude::*, relative, transparent_black,
};

use super::{
    super::{Workspace, project_header::avatar_slots},
    days_text,
};
use crate::{
    components::charts::card::{card, card_head, none},
    theme,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// A person with work in progress in the project.
pub(super) struct Person {
    name: String,
    slot: ui::Face,
    here: usize,
    /// In every project this viewer reads.
    total: usize,
}

const fn name(stage: Stage) -> &'static str {
    match stage {
        Stage::Doing => "In progress",
        Stage::Review => "In review",
        Stage::Waiting => "Waiting before work starts",
    }
}

const fn list(stage: Stage) -> &'static str {
    match stage {
        Stage::Doing => "Longest in progress",
        Stage::Review => "Longest in review",
        Stage::Waiting => "Longest waiting to start",
    }
}

fn mark(stage: Stage, page: &PageColors) -> Rgba {
    match stage {
        Stage::Doing => tokens::MARK_DOING,
        Stage::Review => page.acc_fill,
        Stage::Waiting => page.b4,
    }
}

/// How many of a stage's longest tasks are listed.
const LISTED: usize = 3;

impl Workspace {
    fn pick_stage(&mut self, stage: Stage, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.insights {
            screen.stage = stage;
            cx.notify();
        }
    }
}

/// Everyone with work in progress in `project`, or in any, the busiest first.
pub(super) fn people(project: Option<ProjectId>, model: &client::Model) -> Vec<Person> {
    let slots = avatar_slots(model);
    client::insights::people(project, model)
        .into_iter()
        .map(|person| Person {
            slot: slots.get(&person.user).copied().unwrap_or_default(),
            name: person.name,
            here: person.here,
            total: person.total,
        })
        .collect()
}

/// The share of the time in progress beside the share in review, the wait before them, which the
/// time to finish leaves out, and the open tasks longest at the picked `stage`. `median` is the
/// shown tasks' time to finish, in tenths of days.
pub(super) fn stages_card(
    stages: &Stages,
    stage: Stage,
    median: Option<u32>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let title = "Where tasks spend time";
    let sub = median.map_or_else(
        || "Share of the time from start to done".to_owned(),
        |tenths| format!("Share of the {} from start to done", days_text(tenths)),
    );
    let shell = card("insights-stages", title, &page)
        .h_full()
        .child(card_head((title, sub), div(), &page));
    let shell = match stages.working {
        Some(working) => {
            let chips = [
                (Stage::Doing, working, tokens::ON_DOING),
                (Stage::Review, 100 - working, tokens::WHITE),
            ];
            shell.child(
                div().flex().gap(px(6.)).px(px(2.)).children(
                    chips
                        .into_iter()
                        .map(|chip| stage_chip(chip, stage, &page, cx)),
                ),
            )
        }
        None => shell.child(none(
            "insights-stages-empty",
            "No task has been worked on yet.",
            &page,
        )),
    };
    let waiting = stages
        .waiting
        .map(|hours| waiting_row(hours, stage == Stage::Waiting, &page, cx));
    shell
        .children(waiting)
        .children(stages.named.then(|| longest_list(stages, stage, &page, cx)))
}

/// The open tasks longest at `stage`; a press opens one.
fn longest_list(
    stages: &Stages,
    stage: Stage,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let mut rows: Vec<_> = stages
        .stays
        .iter()
        .filter(|(of, _)| *of == stage)
        .take(LISTED)
        .enumerate()
        .map(|(at, (_, stay))| stay_row(at, stay, page, cx).into_any_element())
        .collect();
    if rows.is_empty() {
        rows.push(none("insights-longest-none", "None right now", page).into_any_element());
    }
    div()
        .id("insights-longest")
        .role(Role::List)
        .aria_label(list(stage))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .pb(px(4.))
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(
                    div()
                        .flex_none()
                        .size(px(8.))
                        .rounded(px(3.))
                        .bg(mark(stage, page)),
                )
                .child(list(stage)),
        )
        .children(rows)
}

fn stay_row(
    at: usize,
    stay: &Stay,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let hours = u32::try_from(stay.minutes / 60).unwrap_or(u32::MAX);
    let days = days_text(domain::days_tenths(hours));
    let (issue, hov) = (stay.issue, page.hov);
    div()
        .id(("insights-stay", at))
        .debug_selector(move || format!("insights-stay-{at}"))
        .role(Role::Link)
        .aria_label(format!("{} {}, {days}", stay.key, stay.title))
        .tab_index(0)
        .h(px(34.))
        .mx(px(-8.))
        .px(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .hover(move |row| row.bg(hov))
        .clickable()
        .on_click(cx.listener(move |this, _, window, cx| this.open_task(issue, window, cx)))
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(px(13.))
        .child(
            div()
                .flex_none()
                .font_family(theme::MONO)
                .text_size(px(12.))
                .text_color(page.mu)
                .child(stay.key.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(page.tx)
                .child(stay.title.clone()),
        )
        .child(
            div()
                .flex_none()
                .font_features(theme::tabular())
                .text_color(page.tx3)
                .child(days),
        )
}

/// One stage as its share of the bar; a press lists its longest tasks.
fn stage_chip(
    (stage, share, ink): (Stage, u32, Rgba),
    picked: Stage,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (name, fill, on) = (name(stage), mark(stage, page), stage == picked);
    let ring = |spread: f32, ink: Rgba| {
        BoxShadow::new(px(0.), px(0.), ink.into()).spread_radius(px(spread))
    };
    // `0 0 0 2px card, 0 0 0 4px tx`; the outer one lies under.
    let rings = vec![ring(4., page.tx), ring(2., page.card)];
    div()
        .id(name)
        .debug_selector(move || format!("insights-stage-{name}"))
        .role(Role::Button)
        .aria_label(SharedString::from(format!("{name}, {share}%")))
        .aria_toggled(Toggled::from(on))
        .tab_index(0)
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|chip| chip.border_color(tokens::FOCUS_RING))
        .clickable()
        .on_click(cx.listener(move |this, _, _, cx| this.pick_stage(stage, cx)))
        .when(on, |chip| chip.shadow(rings))
        .min_w(px(36.))
        .overflow_hidden()
        .w(relative(crate::ui::frac(share.into(), 100)))
        .h(px(32.))
        .rounded(px(8.))
        .bg(fill)
        .text_color(ink)
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(format!("{share}%"))
}

fn waiting_row(
    hours: u32,
    on: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let days = days_text(domain::days_tenths(hours));
    div()
        .id("insights-waiting")
        .debug_selector(|| "insights-waiting".to_owned())
        .role(Role::Button)
        .aria_toggled(Toggled::from(on))
        .tab_index(0)
        .clickable()
        .on_click(cx.listener(|this, _, _, cx| this.pick_stage(Stage::Waiting, cx)))
        .aria_label(SharedString::from(format!(
            "Waiting before work starts, {days}, not counted"
        )))
        .min_h(px(34.))
        .px(px(11.))
        .py(px(6.))
        .rounded(px(9.))
        .border_1()
        .border_color(if on { page.tx } else { page.b1 })
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.5))
        .child(div().flex_1().min_w_0().child("Waiting before work starts"))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .font_features(theme::tabular())
                .flex_none()
                .child(days),
        )
        .child(div().flex_none().text_color(page.mu).child("not counted"))
}

/// Each person's tasks in progress against the limit, filled for the ones in this project.
pub(super) fn people_card(people: &[Person], one: bool, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let title = "Work in progress";
    let sub = format!("A limit of {WIP_LIMIT} per person keeps work moving");
    let shell = card("insights-people", title, &page)
        .h_full()
        .child(card_head((title, sub), div(), &page));
    if people.is_empty() {
        return shell.child(none(
            "insights-people-empty",
            "Nobody has work in progress.",
            &page,
        ));
    }
    let rows = people.iter().enumerate();
    shell.child(
        div()
            .flex()
            .flex_col()
            .gap(px(13.))
            .children(rows.map(|(at, person)| person_row(at, person, one, p))),
    )
}

fn person_row(at: usize, person: &Person, one: bool, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (here, total) = (person.here, person.total);
    let full = total >= WIP_LIMIT;
    let said = if one {
        format!("{here} here, {total} in total")
    } else if full {
        "At the limit".to_owned()
    } else {
        format!("{here} of {WIP_LIMIT}")
    };
    let slots = (0..WIP_LIMIT).map(|slot| {
        let colour = if slot < here {
            if full { tokens::MARK_DOING } else { page.acc }
        } else if slot < total {
            page.b4
        } else {
            page.track
        };
        div().flex_1().h(px(6.)).rounded(px(3.)).bg(colour)
    });
    let line = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(13.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(person.name.clone()),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(12.5))
                .text_color(if full { page.warn_fg } else { page.mu })
                .child(said.clone()),
        );
    div()
        .id(("insights-person", at))
        .role(Role::Label)
        .aria_label(SharedString::from(format!("{}: {said}", person.name)))
        .flex()
        .items_center()
        .gap(px(11.))
        .child(ui::avatar(&person.name, Some(person.slot), 28., p))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(line)
                .child(div().flex().gap(px(3.)).children(slots)),
        )
}
