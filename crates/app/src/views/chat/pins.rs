//! The channel's pinned messages, opened from its header, and who reacted to a message.
use std::rc::Rc;

use domain::{MessageId, UserId};
use gpui_kit::{
    Div, FocusHandle, FontWeight, Role, SharedString, Window, div, prelude::*, relative,
};
use protocol::Op;

use super::{
    Spot, Who, Workspace,
    menus::{Kind, Panel, surface},
    message::{self, when},
    tool, who,
};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::tokens::{self, PageColors},
    views::menu,
};

pub(super) const PINS_WIDTH: f32 = 380.;
pub(super) const REACTED_WIDTH: f32 = 260.;

pub(super) struct Pinned {
    id: MessageId,
    who: Who,
    when: String,
    text: String,
}

/// The pins of a channel, the last pinned first, and whether this person may unpin them.
pub(super) type Pins = (Vec<Pinned>, bool);

/// Those of the open channel, read once for each state of the model.
fn read(this: &mut Workspace) -> Rc<Pins> {
    let version = this.engine.watch().borrow().version;
    let model = this.engine.model();
    let open = this.chat.as_mut().and_then(|chat| Some((chat.open?, chat)));
    let Some((channel, chat)) = open else {
        return Rc::default();
    };
    let known = chat.pinned.as_ref();
    if let Some((.., pins)) = known.filter(|known| (known.0, known.1) == (version, channel)) {
        return Rc::clone(pins);
    }
    let may = model.actor(None).zip(model.room(channel));
    let may = may.is_some_and(|(actor, room)| domain::can_mark_message(&actor, room));
    let pins = model.pins(channel).into_iter().map(|message| Pinned {
        id: message.id,
        who: who(&model, &chat.slots, message.author),
        when: when(message.created_ms),
        text: message::summary(&model, message),
    });
    let pins = Rc::new((pins.collect(), may));
    chat.pinned = Some((version, channel, Rc::clone(&pins)));
    pins
}

impl Workspace {
    /// Unpins from the panel, which stays; the keyboard goes to the next one.
    fn unpin(&mut self, (at, id): (usize, MessageId), window: &mut Window, cx: &mut Context<Self>) {
        self.mark_message(Op::PinMessage { id, on: false }, "Unpinned", cx);
        let left = read(self).0.len();
        if left == 0 {
            self.close_chat_popup(window, cx);
        } else if let Some(chat) = &mut self.chat {
            let next = at.min(left - 1);
            chat.menu.open(Kind::Pins, left, next, window, cx);
        }
        cx.notify();
    }
}

/// Every pin at once.
// ponytail: not virtual; a channel has at most `domain::PINS_MAX`, one short row each.
pub(super) fn panel(
    this: &mut Workspace,
    rows: &[FocusHandle],
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Panel {
    let page = tokens::page(p.mode);
    let read = read(this);
    let (pins, may) = (&read.0, read.1);
    let none = pins.is_empty();
    let pins = pins.iter().enumerate().map(|(at, pin)| {
        let row = pinned(pin, rows.get(at), p, &page, cx);
        let id = pin.id;
        let off = may.then(|| {
            tool(
                SharedString::from(format!("chat-unpin-{at}")),
                format!("Unpin {}", pin.text),
                (Icon::Remove, 13.),
                p,
                move |this, window, cx| this.unpin((at, id), window, cx),
                cx,
            )
            .size(px(26.))
        });
        row.children(off)
    });
    let pins: Vec<_> = pins.collect();
    let panel = surface("Pinned messages", PINS_WIDTH, &page, cx)
        .child(menu::title("Pinned messages", &page));
    if none {
        return panel.child(
            div()
                .px(px(9.))
                .pb(px(10.))
                .text_size(px(13.))
                .text_color(page.tx2)
                .child("Nothing is pinned yet. Pin a message to keep it at hand for everyone."),
        );
    }
    panel.child(
        Scroller::new("chat-pins", Role::Group, "Pinned messages", page.menu)
            .most(px(420.))
            .children(pins),
    )
}

fn pinned(
    pin: &Pinned,
    focus: Option<&FocusHandle>,
    p: &Palette,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<Div> {
    let id = pin.id;
    let label = format!("{}, {}: {}. Go to it", pin.who.name, pin.when, pin.text);
    let row = SharedString::from(format!("chat-pin-{id}"));
    menu::row(row, || "chat-pin".to_owned(), label, focus, page)
        .items_start()
        .py(px(7.))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.close_chat_popup(window, cx);
            this.go_to_message(id, window, cx);
        }))
        .child(pin.who.face(26., p))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(7.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(pin.who.name.clone()),
                        )
                        .child(quiet(pin.when.clone(), page)),
                )
                .child(
                    div()
                        .line_clamp(2)
                        .line_height(relative(1.45))
                        .text_color(page.tx2)
                        .child(pin.text.clone()),
                ),
        )
}

fn quiet(text: String, page: &PageColors) -> Div {
    div()
        .flex_none()
        .text_size(px(11.5))
        .text_color(page.mu)
        .child(text)
}

/// Everyone who reacted to message `id`, by emoji.
fn reacted(this: &Workspace, id: MessageId) -> Vec<(String, Vec<Who>)> {
    let model = this.engine.model();
    let Some((chat, message)) = this.chat.as_ref().zip(model.message(id)) else {
        return Vec::new();
    };
    let name = |user: &UserId| who(&model, &chat.slots, *user);
    let reactions = message.reactions.iter();
    reactions
        .map(|r| (r.emoji.clone(), r.users.iter().map(name).collect()))
        .collect()
}

/// How many rows [`reactions`] has.
pub(super) fn reacted_count(this: &Workspace, id: MessageId) -> usize {
    let model = this.engine.model();
    let message = model.message(id);
    message.map_or(0, |message| {
        message.reactions.iter().map(|r| r.users.len()).sum()
    })
}

/// Who reacted with what.
pub(super) fn reactions(
    this: &Workspace,
    (_, id): Spot,
    rows: &[FocusHandle],
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Panel {
    let page = tokens::page(p.mode);
    let mut list = Vec::new();
    let mut at = 0;
    for (emoji, people) in reacted(this, id) {
        list.push(menu::title(format!("{emoji}  {}", people.len()), &page).into_any_element());
        for person in people {
            let row = SharedString::from(format!("chat-reacted-{at}"));
            let selector = row.to_string();
            let label = format!("{emoji} {}", person.name);
            let row = menu::row(row, move || selector, label, rows.get(at), &page);
            list.push(
                row.cursor_default()
                    .child(person.face(22., p))
                    .child(div().flex_1().min_w_0().truncate().child(person.name))
                    .into_any_element(),
            );
            at += 1;
        }
    }
    let list = Scroller::new("chat-reacted", Role::Group, "Reactions", page.menu)
        .most(px(360.))
        .children(list);
    surface("Reactions", REACTED_WIDTH, &page, cx).child(list)
}
