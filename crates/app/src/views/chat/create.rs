//! Making a channel or changing its name and topic, starting a direct conversation, and what the
//! chat's pickers do with a pick (`Inbox.dc.html:236-240`).
use crate::ui::Clickable as _;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use domain::{
    CHANNEL_START_MAX, ChannelId, ChannelKind, DomainError, MessageId, RINGS_AT_ONCE, RoleKind,
    Room, UserId, Writers,
};
use gpui_kit::{
    AnyElement, Div, Entity, FocusHandle, Focusable, FontWeight, Role, SharedString, Stateful,
    Subscription, Toggled, Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    transparent_black,
};
use protocol::{MemberRow, Op, RingState};
use uuid::Uuid;

use super::{
    Place, Workspace, avatar_slots, conversation,
    details::settings::{self, Page},
    later::When,
    who,
};
use crate::{
    components::{
        scroller::Scroller,
        segmented::{self, Size},
    },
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
        picker::{Choice, Picker, Value},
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
    /// Who is rung into its call.
    Ring(ChannelId),
    /// Whose messages a search looks for.
    Writer,
    /// Where it looks.
    Place,
    /// Before which day.
    Before,
    /// Which of one's own groups a channel goes to.
    Shelf(ChannelId),
    NewGroup,
    /// What a group is called.
    GroupName(Uuid),
    /// A day and a time.
    When(When),
}

/// Somebody new in a channel is rung once the server has them there, which may take this long.
const ADDED: Duration = Duration::from_secs(10);

/// New channel, or a channel's settings.
pub(super) struct Dialog {
    pub(super) ends: kit::Ends,
    /// The channel being changed; a new one is made without it.
    pub(super) editing: Option<ChannelId>,
    /// The open page of its settings, and what names the pages.
    pub(super) page: Page,
    pub(super) pages: [FocusHandle; 5],
    pub(super) name: Entity<InputState>,
    pub(super) topic: Entity<InputState>,
    /// Most people in its call; empty for as many as there can be.
    pub(super) places: Entity<InputState>,
    pub(super) filter: Entity<InputState>,
    kind: ChannelKind,
    pub(super) writers: Writers,
    /// People talk in it.
    voice: bool,
    /// Whoever is chosen is called into it at once.
    calls: bool,
    types: [FocusHandle; 2],
    /// Who is in a new channel from the start, or the chosen writers of one being changed.
    people: HashSet<UserId>,
    /// What stood in it when it opened.
    was: ([SharedString; 3], HashSet<UserId>),
    /// What was written when it was refused, and why.
    pub(super) wrong: Option<([SharedString; 3], String)>,
    /// What had the keyboard. A menu opened from the settings keeps its own.
    pub(super) back: Option<FocusHandle>,
    _events: [Subscription; 4],
}

impl Dialog {
    /// Whether closing it would lose words or a choice of people.
    pub(super) fn typed(&self, cx: &gpui_kit::App) -> bool {
        let (written, people) = &self.was;
        self.written(cx) != *written || self.people != *people
    }

    fn written(&self, cx: &gpui_kit::App) -> [SharedString; 3] {
        [&self.name, &self.topic, &self.places].map(|field| field.read(cx).value())
    }
}

/// Four people and half of the next, so it shows that there are more.
const PEOPLE_HEIGHT: f32 = 180.;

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
                .filter(|m| !members.contains(&m.user) && !model.is_banned(channel, m.user))
                .map(|m| plain(m.name.clone(), Value::Assignee(Some(m.user))))
                .collect();
            (choices, avatar_slots(&model))
        };
        if choices.is_empty() {
            return self.show_toast("Everyone who can be here already is.", cx);
        }
        // The channel's settings stay open under the picker that was opened from them.
        let settings = self.chat.as_mut().and_then(|chat| chat.dialog.take());
        self.show_picker(Aim::Chat(Pick::AddTo(channel)), window, cx, |window, cx| {
            Picker::new("Add people", choices, None, window, cx)
                .faces(slots)
                .multi(Vec::new())
        });
        if let Some(chat) = &mut self.chat {
            chat.dialog = settings;
        }
    }

    /// Who is rung into the call of `channel`: those who read it, and those who can be added to
    /// it. The picker stays open for the next one.
    pub(in crate::views) fn invite_to_call(
        &mut self,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (choices, rung, slots) = {
            let model = self.engine.model();
            let Some(room) = model.room(channel) else {
                return;
            };
            let inside = model.in_voice(channel);
            let mut members: Vec<_> = model
                .members()
                .filter(|m| model.may_ring(channel, m.user) && !inside.contains(&m.user))
                .collect();
            members.sort_by(|a, b| (&a.name, a.user).cmp(&(&b.name, b.user)));
            let new = addable(&model, room).into_iter();
            let new = new.filter(|m| {
                !model.may_ring(channel, m.user)
                    && !model.is_banned(channel, m.user)
                    && !model.channel_members(channel).contains(&m.user)
            });
            let choice =
                |member: &MemberRow| plain(member.name.clone(), Value::Assignee(Some(member.user)));
            let mut choices: Vec<_> = members.into_iter().map(choice).collect();
            choices.extend(new.map(|member| Choice {
                detail: Some("Joins the channel"),
                ..choice(member)
            }));
            let rung = model.rings_going(channel).into_iter();
            let rung = rung.filter(|ring| ring.state == RingState::Ringing);
            let rung: Vec<_> = rung.map(|ring| Value::Assignee(Some(ring.user))).collect();
            (choices, rung, avatar_slots(&model))
        };
        if choices.is_empty() {
            return self.show_toast("Everyone who can be here already is.", cx);
        }
        self.show_picker(Aim::Chat(Pick::Ring(channel)), window, cx, |window, cx| {
            Picker::new("Invite to the call", choices, None, window, cx)
                .faces(slots)
                .multi(rung)
        });
    }

    fn ring_or_stop(&mut self, channel: ChannelId, user: UserId, cx: &mut Context<Self>) {
        let (rings, member) = {
            let model = self.engine.model();
            let going = model.rings_going(channel);
            let rings = going
                .iter()
                .any(|r| r.user == user && r.state == RingState::Ringing);
            (rings, model.may_ring(channel, user))
        };
        if rings {
            return self.stop_ring(user, cx);
        }
        if member {
            return self.ring(channel, vec![user], false, cx);
        }
        let op = Op::SetChannelMember {
            channel,
            user,
            on: true,
        };
        if self.edit(vec![op], cx).is_none() {
            return;
        }
        let ring = cx.spawn(async move |this, cx| {
            let until = Instant::now() + ADDED;
            while Instant::now() < until {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let there = this.update(cx, |this, cx| {
                    let model = this.engine.model();
                    let there = model.pending() == 0 && model.may_ring(channel, user);
                    drop(model);
                    if there {
                        this.ring(channel, vec![user], false, cx);
                    }
                    there
                });
                // Rung, or the window is gone.
                if there.unwrap_or(true) {
                    return;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.show_toast("They could not be added, so nobody was called.", cx);
            });
        });
        ring.detach();
    }

    /// A pick in one of the chat's pickers.
    pub(in crate::views) fn chat_picked(
        &mut self,
        pick: Pick,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (Pick::Ring(channel), Value::Assignee(Some(user))) = (pick, &value) {
            return self.ring_or_stop(channel, *user, cx);
        }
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
            (Pick::Writer | Pick::Place | Pick::Before, value) => {
                self.hunt_picked(value, window, cx);
            }
            (Pick::Shelf(channel), Value::Shelf(group)) => self.group_picked(channel, group, cx),
            _ => {}
        }
    }

    /// What was typed in one of them.
    pub(in crate::views) fn chat_typed(
        &mut self,
        pick: Pick,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match pick {
            Pick::Shelf(channel) => self.make_group(text, Some(channel), cx),
            Pick::NewGroup => self.make_group(text, None, cx),
            Pick::GroupName(id) => self.name_group(id, text, cx),
            Pick::When(when) => self.when_typed(when, text, window, cx),
            _ => {}
        }
    }

    pub(super) fn new_channel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.make_channel(false, window, cx);
    }

    /// Whether this person can call several people at once: into a channel made for them.
    pub(super) fn may_call_people(&self) -> bool {
        let model = self.engine.model();
        let actor = model.actor(None);
        model.voice_offered()
            && actor.is_some_and(|actor| domain::can_create_channel(&actor, ChannelKind::Private))
    }

    /// Whom to call together, and what the channel of that call is named.
    pub(in crate::views) fn new_group_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_channel_dialog(None, true, window, cx);
        if let Some(dialog) = self.chat.as_mut().and_then(|chat| chat.dialog.as_mut()) {
            (dialog.calls, dialog.kind) = (true, ChannelKind::Private);
        }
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

    /// The settings of `channel`, which opens under them.
    pub(in crate::views) fn edit_channel(
        &mut self,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat.as_ref().and_then(|chat| chat.open) != Some(channel) {
            self.open_voice_chat(channel, window, cx);
        }
        self.show_channel_dialog(Some(channel), false, window, cx);
    }

    fn show_channel_dialog(
        &mut self,
        editing: Option<ChannelId>,
        voice: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (places_now, voice, (name_now, topic_now, kind, writers, people)) = {
            let model = self.engine.model();
            let row = editing.and_then(|id| model.channel(id));
            let most = row.and_then(|row| row.call_places);
            let most = most.map_or_else(String::new, |most| most.to_string());
            let voice = row.map_or(voice, |row| row.voice);
            let chosen = editing.map_or_else(Vec::new, |id| model.chosen_writers(id));
            let people: HashSet<UserId> = chosen.into_iter().collect();
            let now = match row {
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
            };
            (most, voice, now)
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
        let written = [&name, &topic, &places].map(|field| field.read(cx).value());
        let mut ends = kit::Ends::new(cx);
        if editing.is_none() {
            ends.first = name.focus_handle(cx);
        }
        let pages = [(); 5].map(|()| cx.focus_handle().tab_stop(true));
        let back = window.focused(cx);
        if editing.is_none_or(|channel| self.manages(channel)) {
            name.update(cx, |name, cx| name.focus(window, cx));
        } else {
            pages[0].focus(window, cx);
        }
        if let Some(chat) = &mut self.chat {
            chat.menu.close();
            chat.dialog = Some(Dialog {
                ends,
                editing,
                page: Page::Overview,
                pages,
                name,
                topic,
                places,
                filter,
                kind,
                writers,
                voice,
                calls: false,
                types: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
                was: (written, people.clone()),
                people,
                wrong: None,
                back,
                _events: events,
            });
        }
        cx.notify();
    }

    fn manages(&self, channel: ChannelId) -> bool {
        let model = self.engine.model();
        let room = model.room(channel).zip(model.channel(channel));
        room.zip(model.actor(None))
            .is_some_and(|((room, row), actor)| {
                domain::can_manage_channel(&actor, room, row.creator)
            })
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
    pub(super) fn turn_writers(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.chat.as_mut().and_then(|chat| chat.dialog.as_mut()) {
            dialog.writers = match dialog.writers {
                Writers::Everyone => Writers::Chosen,
                Writers::Chosen => Writers::Everyone,
            };
        }
        cx.notify();
    }

    /// What is wrong with the name or the topic, at the name.
    fn refuse_channel(&mut self, wrong: String, window: &mut Window, cx: &mut Context<Self>) {
        self.refuse_on(Page::Overview, wrong, window, cx);
    }

    /// What is wrong with what is typed on `page`, where that is.
    fn refuse_on(
        &mut self,
        page: Page,
        wrong: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(dialog) = self.chat.as_mut().and_then(|chat| chat.dialog.as_mut()) {
            dialog.page = page;
            dialog.wrong = Some((dialog.written(cx), wrong));
            let field = if page == Page::Voice {
                &dialog.places
            } else {
                &dialog.name
            };
            let field = field.clone();
            field.update(cx, |field, cx| field.focus(window, cx));
        }
        cx.notify();
    }

    /// Calls the chosen people. Without a name the channel is called after them.
    fn start_group_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.chat.as_ref().and_then(|chat| chat.dialog.as_ref()) else {
            return;
        };
        let mut users: Vec<UserId> = dialog.people.iter().copied().collect();
        users.sort_unstable();
        let raw = dialog.name.read(cx).value();
        let checked = {
            let model = self.engine.model();
            let names = model.channels().into_iter().map(|row| row.name.clone());
            group_name(&model, &raw, &users, &names.collect())
        };
        match checked {
            Ok(name) => {
                self.close_chat_popup(window, cx);
                self.call_people(name, users, cx);
            }
            Err(wrong) => self.refuse_channel(wrong, window, cx),
        }
    }

    /// The name and topic as they are kept, or what is wrong with them. No other channel than
    /// `editing` has the name.
    fn checked_channel(
        &self,
        editing: Option<ChannelId>,
        raw: &str,
        topic: &str,
    ) -> Result<(String, String), String> {
        let name = domain::channel_name(raw).map_err(|error| match error {
            DomainError::EmptyName => "Give the channel a name".to_owned(),
            _ => format!(
                "A name can have at most {} letters",
                domain::CHANNEL_NAME_MAX
            ),
        })?;
        let model = self.engine.model();
        let mut others = (model.channels().into_iter()).filter(|row| Some(row.id) != editing);
        if others.any(|row| row.name == name) {
            return Err(format!("There is already a channel called {name}"));
        }
        let topic = domain::channel_topic(topic).map_err(|_| {
            format!(
                "A topic can have at most {} letters",
                domain::CHANNEL_TOPIC_MAX
            )
        })?;
        Ok((name, topic.to_owned()))
    }

    fn save_channel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.chat.as_ref().and_then(|chat| chat.dialog.as_ref()) else {
            return;
        };
        if dialog.calls {
            return self.start_group_call(window, cx);
        }
        let (editing, kind, voice) = (dialog.editing, dialog.kind, dialog.voice);
        let writers = dialog.writers;
        let mut members: Vec<UserId> = dialog.people.iter().copied().collect();
        members.sort_unstable();
        let raw = dialog.name.read(cx).value();
        let topic = dialog.topic.read(cx).value();
        let places = dialog.places.read(cx).value();
        let checked = self.checked_channel(editing, &raw, &topic);
        let (name, topic) = match checked {
            Ok(checked) => checked,
            Err(wrong) => return self.refuse_channel(wrong, window, cx),
        };
        let places = if voice {
            typed_places(&places)
        } else {
            Ok(None)
        };
        let places = match places {
            Ok(places) => places,
            Err(wrong) => return self.refuse_on(Page::Voice, wrong, window, cx),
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
        let mut ops = vec![Op::CreateChannel {
            id,
            kind,
            name,
            topic,
            members,
            voice,
        }];
        ops.extend(places.map(|most| Op::SetCallPlaces {
            channel: id,
            most: Some(most),
        }));
        if self.send(ops, cx) {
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
            let most = if dialog.calls {
                RINGS_AT_ONCE
            } else {
                CHANNEL_START_MAX
            };
            if dialog.people.len() >= most {
                let text = format!("Start with at most {most} people.");
                return self.show_toast(text, cx);
            }
            dialog.people.insert(user);
        }
        cx.notify();
    }
}

/// What the channel of a new call is named: as typed, or after the people in it.
fn group_name(
    model: &client::Model,
    raw: &str,
    users: &[UserId],
    taken: &HashSet<String>,
) -> Result<String, String> {
    let long = || {
        format!(
            "A name can have at most {} letters",
            domain::CHANNEL_NAME_MAX
        )
    };
    if users.is_empty() {
        return Err("Choose whom to call".to_owned());
    }
    if !raw.trim().is_empty() {
        let name = domain::channel_name(raw).map_err(|_| long())?;
        return if taken.contains(&name) {
            Err(format!("There is already a channel called {name}"))
        } else {
            Ok(name)
        };
    }
    let first = |user: &UserId| {
        let member = model.member(*user)?;
        Some(conversation::first_name(&member.name).to_owned())
    };
    let names: Vec<String> = users.iter().take(3).filter_map(first).collect();
    let name = format!("call {}", names.join(" "));
    let short: String = name.chars().take(domain::CHANNEL_NAME_MAX - 4).collect();
    let free = (1..1000).find_map(|at| {
        let numbered = if at == 1 {
            short.clone()
        } else {
            format!("{short} {at}")
        };
        let name = domain::channel_name(&numbered).ok()?;
        (!taken.contains(&name)).then_some(name)
    });
    free.ok_or_else(|| "Give the call a name".to_owned())
}

/// The open dialog over the whole window.
pub(super) fn layer(
    this: &mut Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let dialog = this.chat.as_ref()?.dialog.as_ref()?;
    if let Some(channel) = dialog.editing {
        return settings::layer(this, channel, window, cx);
    }
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let calls = dialog.calls;
    let (title, verb) = if calls {
        ("Call people", "Call")
    } else {
        ("New channel", "Create channel")
    };
    let foot = foot(dialog, verb, &page, cx);
    let head = div()
        .id("channel-dialog-title")
        .role(Role::Heading)
        .aria_label(title)
        .flex_none()
        .px(px(20.))
        .pt(px(20.))
        .pb(px(8.))
        .text_size(px(17.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title);
    let fields = Scroller::new("channel-dialog-body", Role::Group, title, page.menu)
        .px(px(20.))
        .pt(px(8.))
        .pb(px(20.))
        .flex()
        .flex_col()
        .gap(px(16.))
        .when(!calls && this.engine.model().voice_offered(), |body| {
            body.child(types(dialog, &p, cx))
        })
        .when(calls, |body| {
            body.child(people(this, dialog, &p, window, cx))
        })
        .child(labelled(
            if calls {
                "Name of the call, optional"
            } else {
                "Name"
            },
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
        .when(!calls, |body| {
            let topic = field(&dialog.topic, "Topic, optional", false, &page, window, cx);
            body.child(labelled("Topic", topic))
        })
        .when(dialog.voice && !calls, |body| {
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
        .when(!calls, |body| {
            body.children(kinds(dialog.kind, &page, cx))
                .child(people(this, dialog, &p, window, cx))
        });
    let body = div()
        .min_h_0()
        .flex()
        .flex_col()
        .child(head)
        .child(fields)
        .child(foot);
    let shown = kit::Dialog {
        id: "channel-dialog",
        label: title.into(),
        width: 440.,
        top: if calls { 0.22 } else { 0.12 },
        stays: true,
    };
    Some(shown.show(&dialog.ends, body, &page, window, cx))
}

pub(super) fn foot(
    dialog: &Dialog,
    verb: &'static str,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .py(px(12.))
        .px(px(20.))
        .border_t_1()
        .border_color(page.b1)
        .child(kit::button("channel-cancel", "Cancel", page, kit::close, cx).child("Cancel"))
        .child(
            kit::primary("channel-save", verb, page, Workspace::save_channel, cx)
                .track_focus(&dialog.ends.last)
                .child(verb),
        )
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

pub(super) fn labelled(name: &'static str, field: impl IntoElement) -> Div {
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

pub(super) fn field(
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
pub(super) fn setting(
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

/// Who is in a new channel from the start, or who writes in one being changed.
pub(super) fn people(
    this: &Workspace,
    dialog: &Dialog,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let query = dialog.filter.read(cx).value().trim().to_lowercase();
    let room = Room::new(dialog.kind, true);
    let all: Vec<_> = {
        let model = this.engine.model();
        let slots = avatar_slots(&model);
        let all = match dialog.editing {
            Some(channel) => choosable(&model, channel),
            None => addable(&model, room),
        };
        all.into_iter()
            .map(|m| (m.user, who(&model, &slots, m.user), m.title.clone()))
            .collect()
    };
    let title = match dialog.people.len() {
        0 => "People".to_owned(),
        count => format!("People, {count} of {} chosen", all.len()),
    };
    let chosen = all.iter().filter(|(user, ..)| dialog.people.contains(user));
    let chosen = chosen.map(|&(user, ref person, _)| {
        let take_out = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.choose_person(user, cx);
        };
        let names = (person.first(), person.name.as_str());
        kit::chip(format!("channel-chosen-{user}"), names, &page, take_out, cx)
    });
    let chosen: Vec<_> = chosen.collect();
    let found = |name: &str| name.to_lowercase().contains(&query);
    let rows = all.into_iter().filter(|(_, person, _)| found(&person.name));
    let rows = rows.map(|(user, person, job)| {
        let on = dialog.people.contains(&user);
        person_row(user, &person, job, on, p, cx)
    });
    let rows: Vec<_> = rows.collect();
    let none = rows.is_empty();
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
            Scroller::new("channel-people", Role::List, title, page.menu)
                .most(px(PEOPLE_HEIGHT))
                .mx(px(-8.))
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
        .when(!chosen.is_empty(), |people| {
            people.child(div().flex().flex_wrap().gap(px(6.)).children(chosen))
        })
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
        .clickable()
        .hover(move |row| row.bg(hov))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| this.choose_person(user, cx)))
        .child(person.face(26., p))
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
