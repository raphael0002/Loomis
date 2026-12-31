//! Team approvals: everyone's shown week, and any other still waiting (`Timesheet.dc.html:138`).
//! A waiting week says how many hours it holds; other people's entries never reach this app.
use crate::ui::Clickable as _;
use domain::{Approval, Day, UserId, duration_text};
use gpui_kit::{
    Div, FocusHandle, FontWeight, Role, SharedString, Stateful, div, prelude::*, relative,
};
use protocol::Op;

use super::{
    Screen, card, pill,
    sheet::{Person, Sheet},
    standing, week_text,
};
use crate::{
    scale::px,
    theme,
    ui::{self, tokens},
    views::Workspace,
};

/// The Status and actions columns' shares of the table.
const STATUS: f32 = 0.2;
const ACTIONS: f32 = 0.3;

impl Workspace {
    /// Approves someone's submitted week, or sends it back.
    fn decide_week(
        &mut self,
        (user, monday, minutes): (UserId, Day, Option<u32>),
        name: &str,
        approved: bool,
        cx: &mut Context<Self>,
    ) {
        let op = Op::DecideWeek {
            user,
            week_start: monday,
            approved,
            note: String::new(),
            minutes,
        };
        if self.send(vec![op], cx) {
            let first = name.split_whitespace().next().unwrap_or(name);
            self.show_toast(
                if approved {
                    format!("Approved {first}’s week")
                } else {
                    format!("Sent back to {first}")
                },
                cx,
            );
        }
    }
}

/// The Team approvals tab's card.
pub(super) fn render(
    sheet: &Sheet,
    screen: &Screen,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let rows: Vec<_> = sheet
        .people
        .iter()
        .enumerate()
        .map(|(at, person)| {
            let focus = screen.decisions.get(&(person.user, person.monday));
            row(at, person, sheet, focus, p, cx)
        })
        .collect();
    card("sheet-approvals", "Team approvals", &page)
        .overflow_hidden()
        .child(
            div()
                .h(px(38.))
                .border_b_1()
                .border_color(page.line)
                .flex()
                .items_center()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.mu)
                .child(div().flex_1().pl(px(16.)).child("Person"))
                .child(div().w(relative(STATUS)).px(px(10.)).child("Status"))
                .child(div().w(relative(ACTIONS))),
        )
        .child(
            div()
                .id("sheet-people")
                .role(Role::List)
                .aria_label("Weeks")
                .children(rows),
        )
        .children(ui::corners(14., page.b1, page.bg))
}

/// One person's week: who, how it stands, and Send back and Approve while it waits.
fn row(
    at: usize,
    person: &Person,
    sheet: &Sheet,
    focus: Option<&[FocusHandle; 2]>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (word, look) = standing(person.status, "Not submitted", &page);
    let other = (person.monday != sheet.monday).then(|| week_text(person.monday));
    let hours = person.minutes.map(duration_text);
    let label = [
        Some(person.name.as_str()),
        other.as_deref(),
        hours.as_deref(),
        Some(word),
    ];
    let label = label.into_iter().flatten().collect::<Vec<_>>().join(", ");
    let below = [other, hours]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    let decide = focus
        .filter(|_| person.status.is_some_and(Approval::waits))
        .map(|focus| decision(at, person, focus, p, cx));
    let hov = page.row_hov_card;
    div()
        .id(SharedString::from(format!("sheet-person-{at}")))
        .role(Role::ListItem)
        .aria_label(label)
        .h(px(58.))
        .when(at > 0, |row| row.border_t_1().border_color(page.line))
        .hover(move |row| row.bg(hov))
        .flex()
        .items_center()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pl(px(16.))
                .pr(px(10.))
                .flex()
                .items_center()
                .gap(px(11.))
                .child(ui::avatar(&person.name, person.slot, 30., p))
                .child(
                    div()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(page.tx)
                                .child(person.name.clone()),
                        )
                        .when(!below.is_empty(), |name| {
                            name.child(div().text_size(px(12.)).text_color(page.mu).child(below))
                        }),
                ),
        )
        .child(
            div()
                .w(relative(STATUS))
                .px(px(10.))
                .flex()
                .child(pill(word, look)),
        )
        .child(
            div()
                .w(relative(ACTIONS))
                .pl(px(10.))
                .pr(px(16.))
                .flex()
                .justify_end()
                .children(decide),
        )
}

fn decision(
    at: usize,
    person: &Person,
    [approve, back]: &[FocusHandle; 2],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let week = (person.user, person.monday, person.minutes);
    let button = |id: &str, name: &'static str, main: bool, focus: &FocusHandle| {
        let id = SharedString::from(format!("{id}-{at}"));
        let selector = id.clone();
        let (fill, ink, edge) = if main {
            (page.pri, page.onpri, page.pri)
        } else {
            (page.card, page.tx, page.b2)
        };
        let hov = if main {
            page.pri.opacity(0.88)
        } else {
            page.hov
        };
        div()
            .id(id)
            .debug_selector(move || selector.to_string())
            .role(Role::Button)
            .aria_label(SharedString::from(format!("{name}, {}", person.name)))
            .track_focus(focus)
            .flex_none()
            .h(px(30.))
            .px(px(10.))
            .rounded(px(10.))
            .border_1()
            .border_color(edge)
            .bg(fill)
            .text_color(ink)
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .flex()
            .items_center()
            .clickable()
            .hover(move |button| button.bg(hov))
            .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
            .child(name)
    };
    let (yes, no) = (person.name.clone(), person.name.clone());
    div()
        .flex()
        .gap(px(6.))
        .child(
            button("sheet-send-back", "Send back", false, back).on_click(
                cx.listener(move |this, _, _, cx| this.decide_week(week, &no, false, cx)),
            ),
        )
        .child(
            button("sheet-approve", "Approve", true, approve).on_click(
                cx.listener(move |this, _, _, cx| this.decide_week(week, &yes, true, cx)),
            ),
        )
}
