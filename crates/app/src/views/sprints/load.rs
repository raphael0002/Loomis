//! How much of the running sprint each person has.
use crate::ui::Clickable as _;
use gpui_kit::{Div, FontWeight, Role, SharedString, Stateful, div, prelude::*, relative};

use super::{Load, Sprint, Sprints, burndown::Unit, kit, share, whole};
use crate::{
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
    views::Workspace,
};

/// Everyone's bars share a scale of at least this many points.
const LOAD_SCALE: u32 = 13;

/// Each person's points by where their tasks stand; pressing one shows only their tasks.
pub(super) fn card(
    this: &Workspace,
    sprint: &Sprint,
    sprints: &Sprints,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let who = (this.sprints.as_ref()).map_or(&[][..], |screen| &screen.who);
    let note = sprints.velocity.map(|tenths| {
        let over = match sprints.ended.len() {
            1 => "in the last sprint",
            2 => "per sprint on average over the last two sprints",
            _ => "per sprint on average over the last three sprints",
        };
        format!("The team finished {} points {over}.", whole(tenths))
    });
    let people: Vec<_> = sprint
        .load
        .iter()
        .enumerate()
        .map(|(at, row)| {
            person_load(
                at,
                row,
                sprint.unit(),
                who.contains(&row.person.user),
                p,
                cx,
            )
        })
        .collect();
    let nobody = people.is_empty().then(|| {
        div()
            .px(px(8.))
            .py(px(9.))
            .text_size(px(13.))
            .text_color(page.mu)
            .child("Nobody has a task in this sprint yet.")
    });
    kit::card(&page)
        .id("sprints-load")
        .role(Role::Group)
        .aria_label("Team load")
        .pt(px(13.))
        .px(px(10.))
        .pb(px(10.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(div().px(px(6.)).child(kit::card_head(
            "Team load",
            Some(kit::sub(
                "sprints-load-sub",
                "Pick a person to filter the tasks",
                &page,
            )),
            &page,
        )))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(people)
                .children(nobody),
        )
        .children(note.map(|note| {
            div()
                .id("sprints-velocity-note")
                .role(Role::Label)
                .aria_label(SharedString::from(note.clone()))
                .pt(px(12.))
                .px(px(8.))
                .pb(px(4.))
                .border_t_1()
                .border_color(page.line)
                .text_size(px(12.5))
                .line_height(relative(1.5))
                .text_color(page.mu)
                .child(note)
        }))
}

/// One person: face, name and "0 of 7 pts" over a bar of done, in review, in progress and to do.
fn person_load(
    at: usize,
    row: &Load,
    unit: Unit,
    on: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let points = match unit {
        Unit::Points => row.points,
        Unit::Tasks => row.counts,
    };
    let most = points.committed.max(LOAD_SCALE);
    let text = format!("{} of {}", points.done, unit.amount(points.committed));
    let user = row.person.user;
    div()
        .id(("sprints-person", at))
        .debug_selector(move || format!("sprints-person-{at}"))
        .role(Role::Button)
        .aria_label(SharedString::from(format!("{}, {text}", row.person.name)))
        .aria_toggled(on.into())
        .tab_index(0)
        .w_full()
        .flex()
        .items_center()
        .gap(px(11.))
        .px(px(8.))
        .py(px(9.))
        .rounded(px(10.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .m(px(-1.))
        .clickable()
        .when(on, |row| row.bg(page.hov))
        .hover(move |row| row.bg(page.hov))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.show_sprint_person((!on).then_some(user), cx);
        }))
        .child(kit::face(Some(&row.person), 28., p))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(7.))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(page.tx)
                                .child(row.person.name.clone()),
                        )
                        .child(
                            div()
                                .font_features(theme::tabular())
                                .text_size(px(12.5))
                                .text_color(page.tx3)
                                .child(text),
                        ),
                )
                .child(ui::meter(
                    &[
                        (share(points.done, most), tokens::MARK_DONE),
                        (share(points.review, most), tokens::MARK_REVIEW),
                        (share(points.doing, most), tokens::MARK_DOING),
                        (share(points.to_do(), most), page.b4),
                    ],
                    p,
                )),
        )
}
