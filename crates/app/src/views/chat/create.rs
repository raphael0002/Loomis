//! Making a channel or changing its name and topic, starting a direct conversation, and what the
//! chat's pickers do with a pick (`Inbox.dc.html:236-240`).
use std::collections::HashSet;

use domain::{
    CHANNEL_START_MAX, ChannelId, ChannelKind, DomainError, MessageId, RoleKind, Room, UserId,
    Writers,
};
use gpui_kit::{
    AnyElement, Div, Entity, FocusHandle, Focusable, FontWeight, Role, SharedString, Stateful,
    Subscription, Toggled, Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    transparent_black,
};
use protocol::{MemberRow, Op};
use uuid::Uuid;

use super::{Place, Workspace, avatar_slots, who};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    scale::px,
    theme,
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        menu,
        panel::Aim,
        people::kit,
        picker::{Picker, Value},
        planning::plain,
    },
};

/// What a picker opened from the chat is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::views) enum Pick {
    /// Whom to write to.
    Person,
    /// Which project a task from a message goes to.
    Task(MessageId),
    /// The task that goes on the message being written.
    Card(Place),
    /// Who joins a channel.
    AddTo(ChannelId),
}

/// New channel, or a channel's name and topic.
pub(super) struct Dialog {
    ends: kit::Ends,
    /// The channel being changed; a new one is made without it.
    editing: Option<ChannelId>,
    name: Entity<InputState>,
    topic: Entity<InputState>,
    /// Most people in its call; empty for as many as there can be.
    places: Entity<InputState>,
    filter: Entity<InputState>,
    kind: ChannelKind,
    writers: Writers,
    /// People talk in it.
    voice: bool,
    types: [FocusHandle; 2],
    /// Who is in a new channel from the start, or the chosen writers of one being changed.
    people: HashSet<UserId>,
    /// What was written when it was refused, and why.
    wrong: Option<([SharedString; 3], String)>,
    _events: [Subscription; 4],
}

impl Dialog {
    fn written(&self, cx: &gpui_kit::App) -> [SharedString; 3] {
        [&self.name, &self.topic, &self.places].map(|field| field.read(cx).value())
    }
}

/// How many people a call is limited to, as someone typed it.
fn typed_places(raw: &str) -> Result<Option<u8>, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let most = raw
        .parse()
        .ok()
        .filter(|&most| domain::can_limit_call(most));
    most.map(Some).ok_or_else(|| {
        format!(
            "A call can be limited to between {} and {} people",
            domain::CALL_PLACES_MIN,
            domain::VOICE_MAX
        )
    })
}

/// The people of `channel` who can be chosen to write there, by name: whoever made it writes there
/// anyway.
fn choosable(model: &client::Model, channel: ChannelId) -> Vec<&MemberRow> {
    let creator = model.channel(channel).and_then(|row| row.creator);
    let members = model.channel_members(channel).into_iter();
    let mut people: Vec<_> = members
        .filter(|user| Some(*user) != creator)
        .filter_map(|user| model.member(user))
        .collect();
    people.sort_by(|a, b| (&a.name, a.user).cmp(&(&b.name, b.user)));
    people
}

/// Everyone who may be brought into `room`, by name.
fn addable(model: &client::Model, room: Room) -> Vec<&MemberRow> {
    let Some(actor) = model.actor(None) else {
        return Vec::new();
    };
    let kind = |member: &MemberRow| {
        let role = model.role_of(member).map(|role| role.kind);
        role.unwrap_or_else(|| RoleKind::of(member.role))
    };
    let mut people: Vec<_> = model
        .members()
        .filter(|member| member.user != model.me())
        .filter(|member| domain::can_add_to_channel(&actor, room, kind(member), member.status))
        .collect();
    people.sort_by(|a, b| (&a.name, a.user).cmp(&(&b.name, b.user)));
    people
}

impl Workspace {
    /// Whom to write to: the direct conversation opens.
    pub(super) fn new_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (choices, slots) = {
            let model = self.engine.model();
            let Some(actor) = model.actor(None) else {
                return;
            };
            let mut people: Vec<_> = model
                .members()
                .filter(|m| domain::can_open_direct(&actor, m.user, m.status))
                .collect();
            people.sort_by(|a, b| a.name.cmp(&b.name));
            let choices: Vec<_> = people
                .into_iter()
                .map(|m| plain(m.name.clone(), Value::Assignee(Some(m.user))))
                .collect();
            (choices, avatar_slots(&model))
        };
        if choices.is_empty() {
            return self.show_toast("There is nobody to write to yet.", cx);
        }
        self.show_picker(Aim::Chat(Pick::Person), window, cx, |window, cx| {
            Picker::new("Message", choices, None, window, cx).faces(slots)
        });
    }

    /// Who joins `channel`; the picker stays open for the next one.
    pub(in crate::views) fn add_people(
        &mut self,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (choices, slots) = {
            let model = self.engine.model();
            let Some(room) = model.room(channel) else {
                return;
            };
            let members: HashSet<UserId> = model.channel_members(channel).into_iter().collect();
            let people = addable(&model, room).into_iter();
            let choices: Vec<_> = people
                .filter(|m| !members.contains(&m.user))
                .map(|m| plain(m.name.clone(), Value::Assignee(Some(m.user))))
                .collect();
            (choices, avatar_slots(&model))
        };
        if choices.is_empty() {
            return self.show_toast("Everyone who can be here already is.", cx);
        }
        self.show_picker(Aim::Chat(Pick::AddTo(channel)), window, cx, |window, cx| {
            Picker::new("Add people", choices, None, window, cx)
                .faces(slots)
                .multi(Vec::new())
        });
    }

    /// A pick in one of the chat's pickers.
    pub(in crate::views) fn chat_picked(
        &mut self,
        pick: Pick,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (Pick::AddTo(channel), Value::Assignee(Some(user))) = (pick, value) {
            let here = self.engine.model().channel_members(channel).contains(&user);
            let op = Op::SetChannelMember {
                channel,
                user,
                on: !here,
            };
            self.edit(vec![op], cx);
            return;
        }
        self.close_picker(window, cx);
        match (pick, value) {
            (Pick::Person, Value::Assignee(Some(user))) => self.message_person(user, window, cx),
            (Pick::Task(id), Value::Project(project)) => {
                self.ask_to_make_task(id, project, window, cx);
            }
            (Pick::Card(place), Value::Parent(Some(issue))) => {
                self.attach_card(place, Some(issue), window, cx);
            }
            _ => {}
        }
    }

    pub(super) fn new_channel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.make_channel(false, window, cx);
    }

    /// The New channel dialog, on Text or on Voice.
    pub(super) fn make_channel(
        &mut self,
        voice: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let actor = self.engine.model().actor(None);
        let may = |kind| actor.is_some_and(|actor| domain::can_create_channel(&actor, kind));
        if !may(ChannelKind::Public) {
            return self.show_toast("Your role cannot make channels.", cx);
        }
        self.show_channel_dialog(None, voice, window, cx);
    }

    /// The name and topic of `channel`.
    pub(in crate::views) fn edit_channel(
        &mut self,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_channel_dialog(Some(channel), false, window, cx);
    }

    fn show_channel_dialog(
        &mut self,
        editing: Option<ChannelId>,
        voice: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (places_now, voice) = {
            let model = self.engine.model();
            let row = editing.and_then(|id| model.channel(id));
            let most = row.and_then(|row| row.call_places);
            (
                most.map_or_else(String::new, |most| most.to_string()),
                row.map_or(voice, |row| row.voice),
            )
        };
        let (name_now, topic_now, kind, writers, people) = {
            let model = self.engine.model();
            let row = editing.and_then(|id| model.channel(id));
            let chosen = editing.map_or_else(Vec::new, |id| model.chosen_writers(id));
            let people: HashSet<UserId> = chosen.into_iter().collect();
            match row {
                None => (
                    String::new(),
                    String::new(),
                    ChannelKind::Public,
                    Writers::Everyone,
                    people,
                ),
                Some(row) => (
                    row.name.clone(),
                    row.topic.clone(),
                    row.kind,
                    row.writers,
                    people,
                ),
            }
        };
        let mut field = |hint: &'static str, value: String| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(value)
            })
        };
        let name = field("for example, finance-q1", name_now);
        let topic = field("What it is about", topic_now);
        let places = field("No limit", places_now);
        let filter = field("Find people", String::new());
        let heard = |this: &mut Self,
                     _: &Entity<InputState>,
                     event: &InputEvent,
                     window: &mut Window,
                     cx: &mut Context<Self>| match event {
            InputEvent::PressEnter { .. } => this.save_channel(window, cx),
            InputEvent::Change => {
                if let Some(dialog) = this.chat.as_mut().and_then(|chat| chat.dialog.as_mut()) {
                    // Enter is also a change, of nothing.
                    let now = dialog.written(cx);
                    dialog.wrong.take_if(|(written, _)| *written != now);
                }
                cx.notify();
            }
            _ => {}
        };
        let events = [
            cx.subscribe_in(&name, window, heard),
            cx.subscribe_in(&topic, window, heard),
            cx.subscribe_in(&places, window, heard),
            cx.subscribe_in(&filter, window, |_, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        let ends = kit::Ends {
            first: name.focus_handle(cx),
            ..kit::Ends::new(cx)
        };
        let back = window.focused(cx);
        name.update(cx, |name, cx| name.focus(window, cx));
        if let Some(chat) = &mut self.chat {
            chat.menu.close();
            chat.back = back;
            chat.dialog = Some(Dialog {
                ends,
                editing,
                name,
                topic,
                places,
                filter,
                kind,
                writers,
                voice,
                types: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
                people,
                wrong: None,
                _events: events,
            });
        }
        cx.notify();
    }

    /// The channel's kind turns to `kind`, or back to public; who cannot be in it any more leaves
    /// the choice.
    fn set_channel_kind(&mut self, kind: ChannelKind, cx: &mut Context<Self>) {
        let model = self.engine.model();
        if let Some(dialog) = self.chat.as_mut().and_then(|chat| chat.dialog.as_mut()) {
            dialog.kind = if dialog.kind == kind {
                ChannelKind::Public
            } else {
                kind
            };
            let room = Room::new(dialog.kind, true);
            let may: HashSet<UserId> = addable(&model, room).iter().map(|m| m.user).collect();
            dialog.people.retain(|user| may.contains(user));
        }
        cx.notify();
    }

    /// Everyone writes in the channel, or the chosen people alone.
    fn turn_writers(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.chat.as_mut().and_then(|chat| chat.dialog.as_mut()) {
            dialog.writers = match dialog.writers {
                Writers::Everyone => Writers::Chosen,
                Writers::Chosen => Writers::Everyone,
            };
        }
        cx.notify();
    }

    fn save_channel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.chat.as_ref().and_then(|chat| chat.dialog.as_ref()) else {
            return;
        };
        let (editing, kind, voice) = (dialog.editing, dialog.kind, dialog.voice);
        let writers = dialog.writers;
        let mut members: Vec<UserId> = dialog.people.iter().copied().collect();
        members.sort_unstable();
        let raw = dialog.name.read(cx).value();
        let topic = dialog.topic.read(cx).value();
        let places = dialog.places.read(cx).value();
        let checked = domain::channel_name(&raw)
            .map_err(|error| match error {
                DomainError::EmptyName => "Give the channel a name".to_owned(),
                _ => format!(
                    "A name can have at most {} letters",
                    domain::CHANNEL_NAME_MAX
                ),
            })
            .and_then(|name| {
                let model = self.engine.model();
                let taken = model
                    .channels()
                    .into_iter()
                    .any(|row| row.name == name && Some(row.id) != editing);
                if taken {
                    return Err(format!("There is already a channel called {name}"));
                }
                let topic = domain::channel_topic(&topic).map_err(|_| {
                    format!(
                        "A topic can have at most {} letters",
                        domain::CHANNEL_TOPIC_MAX
                    )
                })?;
                let places = if voice { typed_places(&places)? } else { None };
                Ok((name, topic.to_owned(), places))
            });
        let (name, topic, places) = match checked {
            Ok(checked) => checked,
            Err(wrong) => {
                if let Some(dialog) = self.chat.as_mut().and_then(|chat| chat.dialog.as_mut()) {
                    dialog.wrong = Some((dialog.written(cx), wrong));
                    let name = dialog.name.clone();
                    name.update(cx, |name, cx| name.focus(window, cx));
                }
                return cx.notify();
            }
        };
        if let Some(id) = editing {
            let mut ops = vec![Op::UpdateChannel {
                id,
                name: Some(name),
                topic: Some(topic),
                archived: None,
            }];
            {
                let model = self.engine.model();
                if model
                    .channel(id)
                    .is_some_and(|row| row.call_places != places)
                {
                    ops.push(Op::SetCallPlaces {
                        channel: id,
                        most: places,
                    });
                }
                let was = model.channel(id).map(|row| row.writers);
                let chosen = writers == Writers::Chosen;
                if chosen {
                    // Someone may have left while the dialog was open.
                    let there = model.channel_members(id);
                    members.retain(|user| there.contains(user));
                } else {
                    members.clear();
                }
                if was != Some(writers) || (chosen && model.chosen_writers(id) != members) {
                    ops.push(Op::SetChannelWriters {
                        channel: id,
                        writers,
                        people: members,
                    });
                }
            }
            if self.can_write(cx) {
                self.close_chat_popup(window, cx);
                self.edit(ops, cx);
            }
            return;
        }
        let id = ChannelId::from_uuid(Uuid::now_v7());
        let op = Op::CreateChannel {
            id,
            kind,
            name,
            topic,
            members,
            voice,
        };
        if self.send(vec![op], cx) {
            self.close_chat_popup(window, cx);
            self.open_channel(id, window, cx);
        }
    }

    fn set_channel_voice(&mut self, voice: bool, cx: &mut Context<Self>) {
        if let Some(dialog) = self.chat.as_mut().and_then(|chat| chat.dialog.as_mut()) {
            dialog.voice = voice;
        }
        cx.notify();
    }

    fn choose_person(&mut self, user: UserId, cx: &mut Context<Self>) {
        let Some(dialog) = self.chat.as_mut().and_then(|chat| chat.dialog.as_mut()) else {
            return;
        };
        if !dialog.people.remove(&user) {
            if dialog.people.len() >= CHANNEL_START_MAX {
                let text = format!("Start with at most {CHANNEL_START_MAX} people.");
                return self.show_toast(text, cx);
            }
            dialog.people.insert(user);
        }
        cx.notify();
    }
}

/// The open dialog over the whole window.
pub(super) fn layer(
    this: &mut Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let dialog = this.chat.as_ref()?.dialog.as_ref()?;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let new = dialog.editing.is_none();
    let (title, verb) = if new {
        ("New channel", "Create channel")
    } else {
        ("Channel details", "Save")
    };
    let close = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.close_chat_popup(window, cx);
    };
    let foot = div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .py(px(12.))
        .px(px(20.))
        .border_t_1()
        .border_color(page.b1)
        .child(kit::button("channel-cancel", "Cancel", &page, close, cx).child("Cancel"))
        .child(
            kit::primary("channel-save", verb, &page, Workspace::save_channel, cx)
                .track_focus(&dialog.ends.last)
                .child(verb),
        );
    let fields = div()
        .id("channel-dialog-body")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(
            div()
                .id("channel-dialog-title")
                .role(Role::Heading)
                .aria_label(title)
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .when(new && this.engine.model().voice_offered(), |body| {
            body.child(types(dialog, &p, cx))
        })
        .child(labelled(
            "Name",
            field(
                &dialog.name,
                "Name",
                dialog.wrong.is_some(),
                &page,
                window,
                cx,
            ),
        ))
        .children(
            dialog
                .wrong
                .clone()
                .map(|(_, wrong)| ui::field_error("channel-wrong", wrong, &p)),
        )
        .child(labelled(
            "Topic",
            field(&dialog.topic, "Topic, optional", false, &page, window, cx),
        ))
        .when(dialog.voice, |body| {
            let places = field(
                &dialog.places,
                "Most people in the call",
                false,
                &page,
                window,
                cx,
            );
            body.child(labelled("Most people in the call", places))
        })
        .when(new, |body| {
            body.children(kinds(dialog.kind, &page, cx))
                .child(people(this, dialog, &p, window, cx))
        })
        .when(!new, |body| {
            body.child(writers(dialog.writers, &page, cx))
                .when(dialog.writers == Writers::Chosen, |body| {
                    body.child(people(this, dialog, &p, window, cx))
                })
        });
    let body = div().min_h_0().flex().flex_col().child(fields).child(foot);
    let shown = kit::Dialog {
        id: "channel-dialog",
        label: title.into(),
        width: 440.,
        top: if new { 0.12 } else { 0.22 },
        stays: true,
    };
    Some(shown.show(&dialog.ends, body, &page, window, cx))
}

/// Who a new channel is for.
fn kinds(now: ChannelKind, page: &PageColors, cx: &mut Context<Workspace>) -> [Div; 2] {
    let private = ("Private", "Only people you add can find and read it.");
    let client = (
        "For a client",
        "Guests you add read and write here. Everyone sees that they do.",
    );
    [
        turn(
            "channel-private",
            private,
            ChannelKind::Private,
            now,
            page,
            cx,
        ),
        turn("channel-client", client, ChannelKind::Client, now, page, cx),
    ]
}

/// Whether everyone in a channel writes in it, or some alone.
fn writers(now: Writers, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let texts = (
        "Only chosen people can write",
        "Everyone else here reads. Whoever made the channel, owners and admins always write.",
    );
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.turn_writers(cx);
    };
    let on = now == Writers::Chosen;
    setting(("channel-writers", on), texts, page, press, cx)
}

/// Text or Voice, and what that means.
fn types(dialog: &Dialog, p: &theme::Palette, cx: &mut Context<Workspace>) -> Div {
    let line = if dialog.voice {
        "People talk here, and write beside it."
    } else {
        "People write here."
    };
    let choices = [("Text", Icon::Hash, false), ("Voice", Icon::Voice, true)];
    let tabs = choices.into_iter().zip(&dialog.types);
    let tabs: Vec<_> = tabs
        .map(|((name, icon, voice), focus)| {
            let on = dialog.voice == voice;
            let page = tokens::page(p.mode);
            let id = SharedString::from(format!("channel-type-{}", name.to_lowercase()));
            segmented::tab(id, name, on, focus, Size::Large, p.mode)
                .flex_1()
                .on_click(cx.listener(move |this, _, _, cx| this.set_channel_voice(voice, cx)))
                .child(ui::icon(icon, 14., if on { page.tx } else { page.mu }))
                .child(name)
        })
        .collect();
    let page = tokens::page(p.mode);
    labelled(
        "Type",
        segmented::track("channel-type", "Type", Size::Large, p.mode).children(tabs),
    )
    .child(div().text_size(px(12.5)).text_color(page.mu).child(line))
}

fn labelled(name: &'static str, field: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .child(name),
        )
        .child(field)
}

fn field(
    state: &Entity<InputState>,
    label: &'static str,
    wrong: bool,
    page: &PageColors,
    window: &Window,
    cx: &gpui_kit::App,
) -> Div {
    let focused = state.focus_handle(cx).is_focused(window);
    kit::field_box(page)
        .h(px(38.))
        .border_color(if wrong {
            page.bad_fg
        } else if focused {
            page.acc
        } else {
            page.b2
        })
        .child(
            Input::new(state)
                .aria_label(label)
                .appearance(false)
                .p_0()
                .text_size(px(14.)),
        )
}

fn turn(
    id: &'static str,
    texts: (&'static str, &'static str),
    kind: ChannelKind,
    now: ChannelKind,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let press = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.set_channel_kind(kind, cx);
    };
    setting((id, now == kind), texts, page, press, cx)
}

/// A switch with its name and what it does.
fn setting(
    (id, on): (&'static str, bool),
    (name, line): (&'static str, &'static str),
    page: &PageColors,
    press: impl kit::Press,
    cx: &mut Context<Workspace>,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(name),
                )
                .child(div().text_size(px(12.5)).text_color(page.mu).child(line)),
        )
        .child(kit::switch(
            id,
            format!("{name}. {line}"),
            on,
            page,
            press,
            cx,
        ))
}

/// Who is in the channel from the start.
fn people(
    this: &Workspace,
    dialog: &Dialog,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let query = dialog.filter.read(cx).value().trim().to_lowercase();
    let room = Room::new(dialog.kind, true);
    let rows: Vec<_> = {
        let model = this.engine.model();
        let slots = avatar_slots(&model);
        let all = match dialog.editing {
            Some(channel) => choosable(&model, channel),
            None => addable(&model, room),
        };
        all.into_iter()
            .filter(|m| m.name.to_lowercase().contains(&query))
            .map(|m| (m.user, who(&model, &slots, m.user), m.title.clone()))
            .collect()
    };
    let none = rows.is_empty();
    let rows = rows.into_iter().map(|(user, person, job)| {
        let on = dialog.people.contains(&user);
        person_row(user, &person, job, on, p, cx)
    });
    let rows: Vec<_> = rows.collect();
    let count = dialog.people.len();
    let title = match count {
        0 => "People".to_owned(),
        count => format!("People, {count} chosen"),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .child(title.clone()),
        )
        .child(field(
            &dialog.filter,
            "Find people",
            false,
            &page,
            window,
            cx,
        ))
        .child(
            div()
                .id("channel-people")
                .role(Role::List)
                .aria_label(title)
                .max_h(px(164.))
                .overflow_y_scroll()
                .mx(px(-6.))
                .children(rows)
                .when(none, |list| {
                    list.child(
                        div()
                            .px(px(8.))
                            .py(px(10.))
                            .text_size(px(12.5))
                            .text_color(page.mu)
                            .child("Nobody of that name."),
                    )
                }),
        )
}

fn person_row(
    user: UserId,
    person: &super::Who,
    job: String,
    on: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let hov = page.hov;
    let selector = format!("channel-person-{}", person.first().to_lowercase());
    div()
        .id(SharedString::from(format!("channel-person-{user}")))
        .debug_selector(move || selector)
        .role(Role::CheckBox)
        .aria_label(person.name.clone())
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
        .cursor_pointer()
        .hover(move |row| row.bg(hov))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| this.choose_person(user, cx)))
        .child(person.face(26., 9.5, p))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(person.name.clone()),
        )
        .child(
            div()
                .flex_none()
                .max_w(px(140.))
                .truncate()
                .text_size(px(12.))
                .text_color(page.mu)
                .child(job),
        )
        .child(menu::tick(on, &page))
}
