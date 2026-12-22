//! Where a project's tasks spend their time, and who has how much in progress
//! (`Insights.dc.html:138-143`).
use std::collections::{BTreeMap, HashSet};

use crate::scale::px;
use domain::{ProjectId, StageTime, StatusCategory, UserId, WIP_LIMIT, stage_shares};
use gpui_kit::{Div, FontWeight, Rgba, Role, SharedString, Stateful, div, prelude::*, relative};
use protocol::Report;

use super::{super::project_header::avatar_slots, card, card_head, days_text};
use crate::{
    theme,
    ui::tokens::{self, PageColors},
};

/// A person with work in progress in the project.
pub(super) struct Person {
    name: String,
    slot: usize,
    here: usize,
    /// In every project this viewer reads.
    total: usize,
}

/// Where the project's tasks spent their time.
pub(super) struct Stages {
    /// Percent of the time from start to done spent in progress; the rest was in review.
    working: Option<u32>,
    /// Hours a task waits before work starts.
    waiting: Option<u32>,
}

pub(super) fn stages(report: &Report, model: &client::Model) -> Stages {
    let spent: Vec<_> = report
        .status_time
        .iter()
        .filter_map(|spent| {
            let state = model.states().find(|state| state.id == spent.state)?;
            Some(StageTime {
                project: state.project,
                category: state.category,
                review: state.name == domain::REVIEW_STATE,
                minutes: spent.minutes,
                issues: spent.issues,
            })
        })
        .collect();
    let (working, waiting) = stage_shares(&spent);
    Stages { working, waiting }
}

/// Everyone with work in progress in `project`, or in any, the busiest first.
pub(super) fn people(project: Option<ProjectId>, model: &client::Model) -> Vec<Person> {
    let doing: HashSet<_> = model
        .states()
        .filter(|state| state.category == StatusCategory::InProgress)
        .map(|state| state.id)
        .collect();
    let mut counts: BTreeMap<UserId, (usize, usize)> = BTreeMap::new();
    for issue in model.issues() {
        if let Some(user) = issue.assignee
            && !issue.archived
            && doing.contains(&issue.state)
            && model.project(issue.project).is_some_and(|p| !p.archived)
        {
            let (here, total) = counts.entry(user).or_default();
            *here += usize::from(project.is_none_or(|only| only == issue.project));
            *total += 1;
        }
    }
    let slots = avatar_slots(model);
    let mut people: Vec<_> = counts
        .into_iter()
        .filter(|(_, (here, _))| *here > 0)
        .map(|(user, (here, total))| Person {
            name: model
                .member(user)
                .map_or_else(|| "Former member".to_owned(), |m| m.name.clone()),
            slot: slots.get(&user).copied().unwrap_or(0),
            here,
            total,
        })
        .collect();
    people.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.name.cmp(&b.name)));
    people
}

/// A line where a card has nothing to list.
fn none(id: &'static str, text: &'static str, page: &PageColors) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(text)
        .text_size(px(13.))
        .line_height(px(34.))
        .text_color(page.mu)
        .child(text)
}

/// The share of the time in progress beside the share in review, and the wait before them, which
/// the time to finish leaves out. `median` is the shown tasks' time to finish, in tenths of days.
pub(super) fn stages_card(
    stages: &Stages,
    median: Option<u32>,
    p: &theme::Palette,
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
                ("In progress", working, tokens::MARK_DOING, tokens::ON_DOING),
                ("In review", 100 - working, page.acc_fill, tokens::WHITE),
            ];
            shell.child(
                div().flex().gap(px(6.)).px(px(2.)).children(
                    chips
                        .into_iter()
                        .filter(|(_, share, ..)| *share > 0)
                        .map(stage_chip),
                ),
            )
        }
        None => shell.child(none(
            "insights-stages-empty",
            "No task has been worked on yet.",
            &page,
        )),
    };
    shell.children(stages.waiting.map(|hours| waiting_row(hours, &page)))
}

/// One stage as its share of the bar.
fn stage_chip((name, share, fill, ink): (&'static str, u32, Rgba, Rgba)) -> Stateful<Div> {
    div()
        .id(name)
        .role(Role::Image)
        .aria_label(SharedString::from(format!("{name}, {share}%")))
        .min_w_0()
        .overflow_hidden()
        .w(relative(super::burn::frac(share.into(), 100)))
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

fn waiting_row(hours: u32, page: &PageColors) -> Stateful<Div> {
    let days = days_text(domain::days_tenths(hours));
    div()
        .id("insights-waiting")
        .role(Role::Label)
        .aria_label(SharedString::from(format!(
            "Waiting before work starts, {days}, not counted"
        )))
        .min_h(px(34.))
        .px(px(11.))
        .rounded(px(9.))
        .border_1()
        .border_color(page.b1)
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.5))
        .child(div().flex_1().child("Waiting before work starts"))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .font_features(theme::tabular())
                .child(days),
        )
        .child(div().text_color(page.mu).child("not counted"))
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
    let (face, ink) = tokens::avatar(person.slot, p.mode);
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
        .child(
            div()
                .flex_none()
                .size(px(28.))
                .rounded_full()
                .bg(face)
                .text_color(ink)
                .text_size(px(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .flex()
                .items_center()
                .justify_center()
                .child(theme::initials(&person.name)),
        )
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
