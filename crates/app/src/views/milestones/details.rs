//! The milestone or release chosen in the list: where it stands, when it is due, who works on it
//! and its tasks.
use std::{collections::HashSet, rc::Rc, time::Duration};

use domain::{MilestoneKind, Reach};
use gpui_kit::{
    Animation, AnimationExt as _, Div, FontWeight, Rgba, Role, SharedString, Stateful, Window, div,
    prelude::*,
};

use super::{Planned, Workspace, card, words};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
    views::{
        people::kit as form,
        sprints::{
            kit::{self, Person},
            lines::{Rows, lines},
        },
    },
};

/// The statuses as the page counts them, the furthest first, with their place in the colours.
const STEPS: [(usize, &str); 4] = [
    (3, "Done"),
    (2, "In review"),
    (1, "In progress"),
    (0, "To do"),
];

/// More people than this are counted, not drawn.
const FACES: usize = 5;

pub(super) fn draw(
    this: &mut Workspace,
    one: &Rc<Planned>,
    (may, narrow): (bool, bool),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let tasks = this.rows_inside(one);
    let menu = card::menu(this, one, may, p, cx);
    let back = narrow.then(|| back(one.row.kind, &page, cx));
    let head = head(one, may, &page, cx).child(menu);
    let facts = facts(one, &tasks, p);
    let steps = (!tasks.is_empty()).then(|| steps(&tasks, p));
    let body = if tasks.is_empty() {
        nothing(one, &page).into_any_element()
    } else {
        lines(
            Rows {
                items: tasks,
                height: kit::ROW,
                id: |task| task.id,
                walk: |this| this.milestones.as_mut().map(|screen| &mut screen.tasks),
            },
            card::task_row,
            cx,
        )
    };
    let about = Some(&one.row.description).filter(|about| !about.is_empty());
    let about = about.map(|about| {
        div()
            .max_w(px(620.))
            .text_size(px(13.5))
            .line_height(px(20.))
            .text_color(page.tx3)
            .child(about.clone())
    });
    let card = kit::card(&page)
        .id("planned-details")
        .role(Role::Region)
        .aria_label(one.row.name.clone())
        .flex_1()
        .overflow_hidden()
        .flex()
        .flex_col();
    let Some(scroll) = (this.milestones.as_ref()).map(|screen| screen.tasks.scroll.clone()) else {
        return card;
    };
    let inside = div()
        .child(
            div()
                .p(px(20.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .children(back)
                .child(head)
                .children(about)
                .child(facts)
                .children(steps),
        )
        .child(div().px(px(8.)).pb(px(8.)).child(body))
        .with_animation(
            SharedString::from(format!("planned-in-{}", one.row.id.as_uuid())),
            Animation::new(Duration::from_millis(u64::from(motion::RISE)))
                .with_easing(motion::ease_standard),
            |inside, t| inside.opacity(motion::lerp(0.3, 1., t)),
        );
    card.child(kit::scrolled(
        &scroll,
        div().id("planned-inside").child(inside),
    ))
}

/// The way back to the list on a narrow page.
fn back(kind: MilestoneKind, page: &tokens::PageColors, cx: &mut Context<Workspace>) -> Div {
    let label = format!("All {}", words(kind).many);
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.choose_planned(None, cx);
    };
    let button = form::button("planned-back", label.clone(), page, press, cx)
        .child(ui::icon(Icon::Back, 14., page.tx3))
        .child(label);
    div().flex().child(button)
}

/// Its name with where it stands, and what one does with it.
fn head(one: &Planned, may: bool, page: &tokens::PageColors, cx: &mut Context<Workspace>) -> Div {
    let (id, kind) = (one.row.id, one.row.kind);
    let name = SharedString::from(one.row.name.clone());
    let ship = may && kind == MilestoneKind::Release && one.row.released.is_none();
    let ship = ship.then(|| {
        form::button(
            format!("planned-ship-{}", id.as_uuid()),
            format!("Mark {name} as released"),
            page,
            move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
                this.ship(id, window, cx);
            },
            cx,
        )
        .child(ui::icon(Icon::Release, 14., page.tx3))
        .child("Mark as released")
    });
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex_1()
                .min_w(px(180.))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .id("planned-name")
                        .role(Role::Heading)
                        .aria_label(name.clone())
                        .min_w_0()
                        .truncate()
                        .text_size(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child(name),
                )
                .child(standing(one, page)),
        )
        .child(card::add_button(one, page, cx))
        .children(ship)
}

/// "Late", "On its way", "No date", "Ready to release" or "Reached".
fn standing(one: &Planned, page: &tokens::PageColors) -> Div {
    let release = one.row.kind == MilestoneKind::Release;
    let ready = release && one.total > 0 && one.done == one.total;
    let (name, ground, ink) = match one.reach {
        Reach::Reached if release => ("Released", page.ok_bg, page.ok_fg),
        Reach::Reached => ("Reached", page.ok_bg, page.ok_fg),
        _ if ready => ("Ready to release", page.ok_bg, page.ok_fg),
        Reach::Late => ("Late", page.bad_bg, page.bad_fg),
        Reach::Upcoming => ("On its way", page.info_bg, page.info_fg),
        Reach::Undated => ("No date", page.soft, page.tx3),
    };
    div()
        .flex_none()
        .h(px(22.))
        .px(px(9.))
        .rounded_full()
        .bg(ground)
        .flex()
        .items_center()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .child(name)
}

/// The day, how far it is and who works on it, side by side.
fn facts(one: &Planned, tasks: &[Rc<card::Task>], p: &Palette) -> Div {
    let page = tokens::page(p.mode);
    let (when, ink) = card::when(one, &page);
    let done = match one.total {
        0 => "No tasks yet".to_owned(),
        total => format!(
            "{} of {total} done · {} %",
            one.done,
            u64::from(one.done) * 100 / u64::from(total)
        ),
    };
    let mut seen = HashSet::new();
    let people = tasks.iter().filter_map(|task| task.who.as_ref());
    let people: Vec<_> = people.filter(|who| seen.insert(who.user)).collect();
    let progress = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(card::ring(one, 18., &page))
        .child(text(done, page.tx));
    let day = if one.row.released.is_some() {
        "Went out"
    } else {
        "Due"
    };
    div()
        .flex()
        .flex_wrap()
        .gap(px(10.))
        .child(fact(day, text(when, ink), &page))
        .child(fact("Progress", progress, &page))
        .child(fact("People", faces(&people, p), &page))
}

fn text(says: String, ink: Rgba) -> Div {
    div()
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .font_features(theme::tabular())
        .text_color(ink)
        .child(says)
}

fn fact(name: &'static str, value: Div, page: &tokens::PageColors) -> Div {
    div()
        .flex_1()
        .min_w(px(150.))
        .px(px(14.))
        .py(px(11.))
        .rounded(px(12.))
        .bg(page.soft)
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(div().text_size(px(12.)).text_color(page.mu).child(name))
        .child(div().h(px(26.)).flex().items_center().child(value))
}

/// The first few people, and how many more there are.
fn faces(people: &[&Person], p: &Palette) -> Div {
    let page = tokens::page(p.mode);
    if people.is_empty() {
        return text("Nobody yet".to_owned(), page.mu);
    }
    let names: Vec<_> = people.iter().map(|who| who.name.as_str()).collect();
    let more = people.len().saturating_sub(FACES);
    let faces = people.iter().take(FACES).enumerate().map(|(at, who)| {
        div()
            .rounded_full()
            .border_2()
            .border_color(page.soft)
            .when(at > 0, |face| face.ml(px(-8.)))
            .child(kit::face(Some(who), 22., p))
    });
    let faces = div()
        .id("planned-people")
        .role(Role::Image)
        .aria_label(names.join(", "))
        .flex()
        .children(faces);
    let line = div().flex().items_center().gap(px(6.)).child(faces);
    match people {
        [who] => line.child(text(who.first_name(), page.tx)),
        _ if more > 0 => line.child(text(format!("+{more}"), page.tx3)),
        _ => line,
    }
}

/// How many tasks have each status, as one bar and in words.
fn steps(tasks: &[Rc<card::Task>], p: &Palette) -> Div {
    let page = tokens::page(p.mode);
    // A canceled task counts for nothing.
    let counted: Vec<_> = (tasks.iter())
        .filter(|task| task.slot == 3 || !task.closed)
        .collect();
    let part = |count: usize| f32::from(u16::try_from(count).unwrap_or(u16::MAX));
    let all = part(counted.len().max(1));
    let steps: Vec<_> = STEPS
        .into_iter()
        .map(|(slot, name)| {
            let count = counted.iter().filter(|task| task.slot == slot).count();
            (count, name, page.status_icons[slot])
        })
        .filter(|(count, ..)| *count > 0)
        .collect();
    let parts: Vec<_> = (steps.iter())
        .map(|(count, _, ink)| (part(*count) / all, *ink))
        .collect();
    let words = steps.into_iter().map(|(count, name, ink)| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(div().size(px(8.)).rounded_full().bg(ink))
            .child(format!("{name} {count}"))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(ui::meter(&parts, p))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(16.))
                .gap_y(px(4.))
                .text_size(px(12.5))
                .font_features(theme::tabular())
                .text_color(page.tx3)
                .children(words),
        )
}

fn nothing(one: &Planned, page: &tokens::PageColors) -> Div {
    let words = words(one.row.kind);
    let hint = format!(
        "Nothing is in this {} yet. Add tasks here, or pick it in a task’s {} field.",
        words.one, words.field
    );
    div()
        .py(px(32.))
        .px(px(24.))
        .flex()
        .justify_center()
        .text_center()
        .text_size(px(13.))
        .text_color(page.mu)
        .child(hint)
}
