//! Passing a message on: to a few channels and people at once, with a note of one's own.
use crate::ui::Clickable as _;
use domain::{ChannelId, ChannelKind, FORWARD_MAX, MESSAGE_MAX, MessageId, UserId, message_text};
use gpui_kit::{
    AnyElement, Div, Entity, Focusable, FontWeight, Role, SharedString, Stateful, Subscription,
    Toggled, Window,
    component::input::{Input, InputEvent, InputState, Textarea, TextareaState},
    div,
    prelude::*,
    transparent_black,
};
use protocol::{MessageRow, Op};

use super::{
    GONE, Who, Workspace, avatar_slots, channel_label, compose::mentioned, message::summary,
    talk::kind_icon, who,
};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        confirm::{self, Question},
        menu,
        people::kit,
        picker::matches,
    },
};

/// Most places the list shows; typing finds the others.
const LISTED: usize = 50;

/// Where a message can go. A person may have no conversation with this one yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum To {
    Channel(ChannelId),
    Person(UserId),
}

struct Place {
    to: To,
    /// "#design", or a person's name.
    name: String,
    kind: ChannelKind,
    voice: bool,
    person: Option<Who>,
}

pub(super) struct Dialog {
    ends: kit::Ends,
    message: MessageId,
    find: Entity<InputState>,
    note: Entity<TextareaState>,
    chosen: Vec<To>,
    _events: [Subscription; 2],
}

impl Dialog {
    /// Whether closing it would lose a note.
    pub(super) fn typed(&self, cx: &gpui_kit::App) -> bool {
        !self.note.read(cx).value().trim().is_empty()
    }
}

/// Everywhere this person may pass `message` on to: whom they write with, the last first, then the
/// channels, then everyone else.
fn places(model: &client::Model, message: &MessageRow) -> Vec<Place> {
    let Some(actor) = model.actor(None) else {
        return Vec::new();
    };
    let slots = avatar_slots(model);
    let open = |channel: ChannelId| {
        let room = model.room(channel);
        channel != message.channel && room.is_some_and(|room| domain::can_post(&actor, room))
    };
    let person = |user: UserId| {
        let person = who(model, &slots, user);
        Place {
            to: To::Person(user),
            name: person.name.clone(),
            kind: ChannelKind::Direct,
            voice: false,
            person: Some(person),
        }
    };
    let directs = model.directs();
    let mut others: Vec<_> = model
        .members()
        .filter(|m| domain::can_open_direct(&actor, m.user, m.status))
        .filter(|m| !directs.iter().any(|(_, user)| *user == m.user))
        .collect();
    others.sort_by(|a, b| (&a.name, a.user).cmp(&(&b.name, b.user)));
    let known = directs.iter().filter(|(row, _)| open(row.id));
    let channels = model.channels().into_iter().filter(|row| open(row.id));
    known
        .map(|(_, user)| person(*user))
        .chain(channels.map(|row| Place {
            to: To::Channel(row.id),
            name: channel_label(model, row),
            kind: row.kind,
            voice: row.voice,
            person: None,
        }))
        .chain(others.into_iter().map(|m| person(m.user)))
        .collect()
}

/// The places whose name has `query` in it, those that start with it first.
fn found(places: Vec<Place>, query: &str) -> Vec<Place> {
    let names: Vec<&str> = places
        .iter()
        .map(|place| place.name.trim_start_matches('#'))
        .collect();
    let order = matches(&names, query.trim().trim_start_matches('#'));
    let mut places: Vec<_> = places.into_iter().map(Some).collect();
    let taken = order.into_iter().filter_map(|at| places[at].take());
    taken.take(LISTED).collect()
}

/// What goes along when `message` is forwarded: one that only passes on another says nothing
/// itself, so that other one does, where this person reads it.
fn origin(model: &client::Model, message: &MessageRow) -> MessageId {
    let says_nothing =
        message.text.is_empty() && message.files.is_empty() && message.card.is_none();
    let first = message.shared.as_ref().filter(|_| says_nothing);
    let first = first.filter(|first| {
        let reader = model.actor(None).zip(model.room(first.channel));
        reader.is_some_and(|(actor, room)| domain::can_read_channel(&actor, room))
    });
    first.map_or(message.id, |first| first.id)
}

/// What sends `message` to `chosen` with `note`; a conversation that is not there yet opens first.
fn ops(model: &client::Model, message: MessageId, chosen: &[To], note: &str) -> Vec<Op> {
    let mut ops = Vec::new();
    for to in chosen {
        let channel = match *to {
            To::Channel(channel) => channel,
            To::Person(user) => {
                let channel = domain::direct_channel(model.me(), user);
                if model.channel(channel).is_none() {
                    ops.push(Op::OpenDirect { user });
                }
                channel
            }
        };
        ops.push(Op::PostMessage {
            id: super::message_id(),
            channel,
            thread: None,
            text: note.to_owned(),
            mentions: mentioned(model, channel, note),
            files: Vec::new(),
            card: None,
            share: Some(message),
            reply_to: None,
            quiet: false,
            shout: None,
        });
    }
    ops
}

impl Workspace {
    fn forwarding(&mut self) -> Option<&mut Dialog> {
        self.chat.as_mut()?.forward.as_mut()
    }

    /// Asks where message `id` goes.
    pub(super) fn open_forward(
        &mut self,
        id: MessageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let nowhere = {
            let model = self.engine.model();
            // Nobody forwards a line such as "pinned a message".
            let said = |message: &&MessageRow| !message.deleted && message.event.is_none();
            let message = model.message(id).filter(said);
            message.map(|message| places(&model, message).is_empty())
        };
        match nowhere {
            None => return self.show_toast(GONE, cx),
            Some(true) => {
                return self.show_toast("There is nowhere else to forward it yet.", cx);
            }
            Some(false) => {}
        }
        let find = cx.new(|cx| InputState::new(window, cx).placeholder("Find channels and people"));
        let note = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 4)
                .placeholder("Add a note, if you like")
        });
        let events = [
            cx.subscribe_in(&find, window, |this, find, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    let query = find.read(cx).value();
                    if query.trim().is_empty() {
                        return;
                    }
                    let first = this.forward_places(&query).first().map(|place| place.to);
                    if let Some(first) = first {
                        this.choose_place(first, cx);
                        find.update(cx, |find, cx| find.set_value("", window, cx));
                    }
                }
                InputEvent::Focus | InputEvent::Blur => {}
            }),
            cx.subscribe_in(&note, window, |_, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        let ends = kit::Ends {
            first: find.focus_handle(cx),
            ..kit::Ends::new(cx)
        };
        let back = window.focused(cx);
        find.update(cx, |find, cx| find.focus(window, cx));
        if let Some(chat) = &mut self.chat {
            chat.menu.close();
            chat.back = back;
            chat.forward = Some(Dialog {
                ends,
                message: id,
                find,
                note,
                chosen: Vec::new(),
                _events: events,
            });
        }
        cx.notify();
    }

    fn forward_places(&mut self, query: &str) -> Vec<Place> {
        let Some(id) = self.forwarding().map(|dialog| dialog.message) else {
            return Vec::new();
        };
        let model = self.engine.model();
        let message = model.message(id);
        let places = message.map_or_else(Vec::new, |message| places(&model, message));
        found(places, query)
    }

    fn choose_place(&mut self, to: To, cx: &mut Context<Self>) {
        let Some(dialog) = self.forwarding() else {
            return;
        };
        if let Some(at) = dialog.chosen.iter().position(|chosen| *chosen == to) {
            dialog.chosen.remove(at);
        } else if dialog.chosen.len() < FORWARD_MAX {
            dialog.chosen.push(to);
        } else {
            let text = format!("Forward to at most {FORWARD_MAX} at once.");
            return self.show_toast(text, cx);
        }
        cx.notify();
    }

    /// Sends it; asks first when a client reads one of the places.
    fn forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.forwarding() else {
            return;
        };
        let (id, chosen, note) = (dialog.message, dialog.chosen.clone(), dialog.note.clone());
        if chosen.is_empty() {
            return self.show_toast("Choose where it goes first.", cx);
        }
        let raw = note.read(cx).value();
        let Ok(note) = message_text(&raw, true).map(str::to_owned) else {
            let text = format!("A note can have at most {MESSAGE_MAX} letters.");
            return self.show_toast(text, cx);
        };
        let going = {
            let model = self.engine.model();
            let message = model.message(id).filter(|message| !message.deleted);
            message.map(|message| {
                let shared = message.shared.as_ref();
                let files = !message.files.is_empty()
                    || shared.is_some_and(|shared| !shared.files.is_empty());
                let mut going = places(&model, message);
                going.retain(|place| chosen.contains(&place.to));
                (origin(&model, message), files, going)
            })
        };
        let Some((id, files, going)) = going else {
            self.close_chat_popup(window, cx);
            return self.show_toast(GONE, cx);
        };
        if going.len() < chosen.len() {
            return self.show_toast("You can no longer write in one of these places.", cx);
        }
        let done = match going.as_slice() {
            [one] => format!("Forwarded to {}", one.name),
            many => format!("Forwarded to {} places", many.len()),
        };
        let clients: Vec<String> = going
            .into_iter()
            .filter(|place| place.kind == ChannelKind::Client)
            .map(|place| place.name)
            .collect();
        let send = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let ops = ops(&this.engine.model(), id, &chosen, &note);
            if this.send(ops, cx) {
                this.close_chat_popup(window, cx);
                this.show_toast(done, cx);
            }
        };
        if clients.is_empty() {
            return send(self, window, cx);
        }
        let what = if files {
            "the whole message, see who wrote it and open its files"
        } else {
            "the whole message and see who wrote it"
        };
        let question = Question {
            title: format!("Forward to {}?", clients.join(" and ")),
            text: format!("A client can see what is written there. They will read {what}."),
            verb: "Forward",
            icon: Icon::Share,
        };
        confirm::ask(question, send, window, cx);
    }
}

/// The open dialog over the whole window.
pub(super) fn layer(
    this: &mut Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let query = this.forwarding()?.find.clone().read(cx).value();
    let places = this.forward_places(&query);
    let dialog = this.chat.as_ref()?.forward.as_ref()?;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let (preview, chosen) = {
        let model = this.engine.model();
        let slots = avatar_slots(&model);
        let message = model.message(dialog.message);
        let preview = message.map(|message| {
            (
                who(&model, &slots, message.author),
                summary(&model, message),
            )
        });
        let name = |to: &To| match *to {
            To::Channel(id) => model.channel(id).map(|row| channel_label(&model, row)),
            To::Person(user) => Some(who(&model, &slots, user).name),
        };
        let chosen = dialog.chosen.iter();
        let chosen: Vec<_> = chosen.filter_map(|to| Some((*to, name(to)?))).collect();
        (preview, chosen)
    };

    let edge = |focused: bool| if focused { page.acc } else { page.b2 };
    let find = kit::field_box(&page)
        .h(px(38.))
        .flex_none()
        .border_color(edge(dialog.find.focus_handle(cx).is_focused(window)))
        .child(ui::icon(Icon::Search, 14., page.mu))
        .child(
            Input::new(&dialog.find)
                .aria_label("Find channels and people")
                .appearance(false)
                .p_0()
                .text_size(px(14.)),
        );
    let note = div()
        .flex_none()
        .px(px(12.))
        .py(px(8.))
        .rounded(px(10.))
        .border_1()
        .border_color(edge(dialog.note.focus_handle(cx).is_focused(window)))
        .bg(page.card)
        .child(
            Textarea::new(&dialog.note)
                .aria_label("Note, optional")
                .appearance(false)
                .p_0()
                .text_size(px(14.)),
        );
    let body = div()
        .min_h_0()
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            div()
                .id("forward-title")
                .role(Role::Heading)
                .aria_label("Forward message")
                .flex_none()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Forward message"),
        )
        .child(find)
        .child(list(&places, &dialog.chosen, &p, cx))
        .child(going(chosen, &page, cx))
        .children(preview.map(|(author, text)| quote(&author, text, &p)))
        .child(note)
        .child(foot(dialog, &page, cx));
    let shown = kit::Dialog {
        id: "forward-dialog",
        label: "Forward message".into(),
        width: 440.,
        top: 0.12,
        stays: true,
    };
    Some(shown.show(&dialog.ends, body, &page, window, cx))
}

/// How many places are chosen, and each as a chip that takes it out again.
fn going(chosen: Vec<(To, String)>, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let count = match chosen.len() {
        0 => format!("Choose up to {FORWARD_MAX}."),
        count => format!("{count} of up to {FORWARD_MAX} chosen"),
    };
    let chosen = chosen.into_iter().enumerate().map(|(at, (to, name))| {
        let take_out = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.choose_place(to, cx);
        };
        kit::chip(
            format!("forward-to-{at}"),
            (&name, &name),
            page,
            take_out,
            cx,
        )
    });
    let chosen: Vec<_> = chosen.collect();
    div()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .id("forward-chosen")
                .role(Role::Status)
                .aria_label(count.clone())
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(count),
        )
        .children(chosen)
}

fn foot(dialog: &Dialog, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(kit::button("forward-cancel", "Cancel", page, kit::close, cx).child("Cancel"))
        .child(
            kit::primary("forward-send", "Forward", page, Workspace::forward, cx)
                .track_focus(&dialog.ends.last)
                .when(dialog.chosen.is_empty(), |button| button.opacity(0.5))
                .child("Forward"),
        )
}

fn list(places: &[Place], chosen: &[To], p: &Palette, cx: &mut Context<Workspace>) -> Scroller {
    let page = tokens::page(p.mode);
    let rows: Vec<_> = places
        .iter()
        .enumerate()
        .map(|(at, place)| row(at, place, chosen.contains(&place.to), p, cx))
        .collect();
    let label = "Channels and people";
    // The same height whatever is found, so that the dialog does not jump.
    Scroller::new("forward-places", Role::List, label, page.menu)
        .h(px(204.))
        .mx(px(-8.))
        .when(rows.is_empty(), |list| {
            list.child(
                div()
                    .px(px(8.))
                    .py(px(10.))
                    .text_size(px(12.5))
                    .text_color(page.mu)
                    .child("No channel or person of that name."),
            )
        })
        .children(rows)
}

fn row(
    at: usize,
    place: &Place,
    on: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let hov = page.hov;
    let to = place.to;
    let label = match place.kind {
        ChannelKind::Client => format!("{}, a client reads it", place.name),
        ChannelKind::Private => format!("{}, private", place.name),
        ChannelKind::Public | ChannelKind::Direct => place.name.clone(),
    };
    let id = match to {
        To::Channel(id) => format!("forward-{id}"),
        To::Person(user) => format!("forward-{user}"),
    };
    div()
        .id(SharedString::from(id))
        .debug_selector(move || format!("forward-place-{at}"))
        .role(Role::CheckBox)
        .aria_label(label)
        .aria_toggled(Toggled::from(on))
        .tab_index(0)
        .h(px(40.))
        .px(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(px(13.))
        .clickable()
        .hover(move |row| row.bg(hov))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| this.choose_place(to, cx)))
        .child(match &place.person {
            Some(person) => person.face(26., p),
            None => channel_mark(place, &page),
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(place.name.trim_start_matches('#').to_owned()),
        )
        .when(place.kind == ChannelKind::Client, |row| {
            row.child(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(page.mu)
                    .child("A client reads it"),
            )
        })
        .child(menu::tick(on, &page))
}

fn channel_mark(place: &Place, page: &PageColors) -> Div {
    div()
        .size(px(26.))
        .flex_none()
        .rounded(px(8.))
        .bg(page.hov)
        .flex()
        .items_center()
        .justify_center()
        .child(ui::icon(kind_icon(place.kind, place.voice), 13., page.tx3))
}

/// What goes along: who wrote it, and how it begins.
fn quote(author: &Who, text: String, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    div()
        .id("forward-preview")
        .role(Role::Label)
        .aria_label(format!("{} wrote: {text}", author.name))
        .flex_none()
        .pl(px(10.))
        .border_l_2()
        .border_color(page.b3)
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .child(author.face(18., p))
                .child(author.name.clone()),
        )
        .child(
            div()
                .text_size(px(13.))
                .line_height(px(19.))
                .text_color(page.tx3)
                .line_clamp(3)
                .child(text),
        )
}

#[cfg(test)]
mod tests;
