//! Where the logged time went (`Insights.dc.html:144-146`).
use domain::{ProjectId, nearest_percent};
use gpui_kit::{App, Div, Rgba, Stateful, Window, div, prelude::*};
use protocol::Report;

use super::super::{project_header::avatar_slots, reports};
use crate::{
    components::charts::{
        card::{card, card_head, none},
        donut::{Donut, Look, Part},
    },
    theme::{self, Palette},
    ui::tokens::{self, PageColors},
};

/// The most parts a split names; the smallest share the last one.
const PARTS: usize = 5;

/// Logged minutes by project, or by person in one project; `None` for whoever may not see its
/// people.
pub(in crate::views) struct Split {
    total: i64,
    parts: Option<Vec<(String, Ink, i64)>>,
}

/// A part's colour, as the mode shows it.
enum Ink {
    Project(String),
    Person(usize),
    Rest,
}

impl Ink {
    fn of(&self, page: &PageColors, p: &Palette) -> Rgba {
        match self {
            Self::Project(colour) => tokens::series(theme::hex(colour, page.acc), p.mode),
            Self::Person(slot) => tokens::person(*slot),
            Self::Rest => page.b4,
        }
    }
}

pub(in crate::views) fn split(
    project: Option<ProjectId>,
    people: bool,
    report: &Report,
    model: &client::Model,
) -> Split {
    let whole = |minutes: u64| i64::try_from(minutes).unwrap_or(i64::MAX);
    let parts: Option<Vec<_>> = match project {
        None => Some(
            model
                .projects()
                .filter(|row| !row.archived)
                .map(|row| {
                    let ink = Ink::Project(row.color.clone());
                    (row.name.clone(), ink, whole(model.logged_minutes(row.id)))
                })
                .collect(),
        ),
        Some(_) => report.by_member.as_ref().filter(|_| people).map(|members| {
            let slots = avatar_slots(model);
            members
                .iter()
                .enumerate()
                .map(|(at, (user, minutes))| {
                    let name = model
                        .member(*user)
                        .map_or_else(|| "Someone".to_owned(), |member| member.name.clone());
                    let slot = slots.get(user).map_or(at, |face| face.slot);
                    (name, Ink::Person(slot), whole(*minutes))
                })
                .collect()
        }),
    };
    let total = match project {
        Some(project) => whole(model.logged_minutes(project)),
        None => parts.iter().flatten().map(|(_, _, minutes)| minutes).sum(),
    };
    let parts = parts.map(|mut parts| {
        parts.retain(|(_, _, minutes)| *minutes > 0);
        parts.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        if parts.len() > PARTS {
            let rest = parts.split_off(PARTS - 1);
            let minutes = rest.iter().map(|(_, _, minutes)| minutes).sum();
            parts.push((format!("{} others", rest.len()), Ink::Rest, minutes));
        }
        parts
    });
    Split { total, parts }
}

/// Where the logged time went, as a ring and its parts by name.
pub(in crate::views) fn split_card(
    split: &Split,
    (project, look): (Option<ProjectId>, Look),
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let title = "Where time went";
    let total = reports::hours(split.total);
    let by = if project.is_some() {
        "person"
    } else {
        "project"
    };
    let sub = format!("{total} logged, by {by}");
    let shell = card("insights-split", title, &page)
        .h_full()
        .child(card_head((title, sub), div(), &page));
    let parts = match &split.parts {
        None => {
            let text = "Who logged the time shows for people who manage the project.";
            return shell.child(none("insights-split-hidden", text, &page));
        }
        Some(parts) if parts.is_empty() => {
            let text = "No time logged yet.";
            return shell.child(none("insights-split-empty", text, &page));
        }
        Some(parts) => parts,
    };
    let ring = Donut {
        id: "insights-time",
        label: format!("{title}, by {by}"),
        play: project.map_or_else(|| "all".to_owned(), |project| project.to_string()),
        parts: parts
            .iter()
            .map(|(name, ink, minutes)| Part {
                name: name.clone().into(),
                ink: ink.of(&page, p),
                amount: *minutes,
                text: reports::hours(*minutes),
            })
            .collect(),
        total: (total, "logged"),
        look,
    };
    let largest = parts
        .first()
        .map_or(0, |(_, _, minutes)| nearest_percent(*minutes, split.total));
    shell
        .aria_label(format!("{title}, the largest part is {largest}%"))
        .child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .child(ring.render(&page, window, cx)),
        )
}
