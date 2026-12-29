//! What can be done with a message, and the chat's small menus: the message's own, the emoji, what
//! goes on a message, what is heard of a channel, and New.
use crate::keys::hint;
use std::time::Duration;

use domain::{
    Action, ChannelId, ChannelKind, IssueId, IssueType, MessageId, Notify, PINS_MAX, Priority,
    ProjectId, TITLE_MAX, Target, can,
};
use gpui_kit::{
    AnyElement, ClipboardItem, Entity, FocusHandle, Pixels, Point, Stateful, Subscription,
    TimedTransformation, Transformation, Window, div, prelude::*, size,
};
use protocol::{MessageEvent, Op};
use uuid::Uuid;

use super::{
    Side, Spot, Workspace,
    compose::joins,
    create::Pick,
    groups::Way,
    later::When,
    message,
    pins::{self, PINS_WIDTH, REACTED_WIDTH},
    text::MESSAGE_LINK,
};
use crate::{
    icons::Icon,
    scale::px,
    spots,
    theme::{self, StatusLook},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        call::{self, menus::Which},
        confirm::{self, Question},
        emoji::{self, Closed, EmojiPicker, Picked, ToneSet},
        menu,
        panel::Aim,
        picker::{Picker, Value},
        planning::{morning_after, plain},
        status::until_text,
    },
};

/// The message's menu has room for its longest line.
const MESSAGE_WIDTH: f32 = 264.;
/// One turn of the arc.
const SPIN: Duration = Duration::from_millis(900);

/// The picker in the open menu, and what follows what it says.
pub(super) struct Emoji {
    picker: Entity<EmojiPicker>,
    _events: [Subscription; 3],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    /// New message, New channel.
    New,
    Notify,
    /// A channel of the list, or a direct conversation.
    Row(ChannelId),
    /// One of this person's own groups of channels.
    Group(Uuid),
    Message,
    /// The answers to a message.
    Emoji,
    /// Who gave which answer.
    Reacted,
    /// The channel's pinned messages.
    Pins,
    /// Emoji for the composer under one side.
    Write(Side),
    Attach(Side),
    /// A device of a call, or a person in one.
    Call(Which),
}

/// What can be done with a message.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Act {
    Reply,
    /// Opens the thread under it.
    Thread,
    React,
    Reacted,
    Task,
    Save,
    Share,
    Decide,
    Pin,
    /// The channel counts as unread from it on.
    Unread,
    /// Tells this person of it again.
    Remind,
    Unremind,
    CopyLink,
    CopyText,
    OpenLink,
    ShowHidden,
    Edit,
    Delete,
}

pub(super) const NOTIFY: [(Notify, &str); 3] = [
    (Notify::All, "Every message"),
    (Notify::Mentions, "Mentions and replies"),
    (Notify::Nothing, "Nothing (muted)"),
];

pub(super) const fn notify_name(notify: Notify) -> &'static str {
    match notify {
        Notify::All => "Every message",
        Notify::Mentions => "Mentions and replies",
        Notify::Nothing => "Nothing (muted)",
    }
}

/// What this person hears of `channel` now.
pub(super) fn heard_name(model: &client::Model, channel: ChannelId) -> String {
    match model.muted_until(channel) {
        Some(ms) => format!("Muted until {}", until_text(ms)),
        None => notify_name(model.channel_notify(channel)).to_owned(),
    }
}

const HOUR_MS: i64 = 60 * 60 * 1000;

/// How long a channel can be muted for, and when each is over.
pub(super) fn mutes(now_ms: i64) -> [(&'static str, i64); 3] {
    [
        ("Mute for 1 hour", now_ms + HOUR_MS),
        ("Mute for 8 hours", now_ms + 8 * HOUR_MS),
        ("Mute until tomorrow", morning_after(now_ms)),
    ]
}

/// An arc that turns while something is on its way; still with Reduce motion.
pub(super) fn spinner(page: &PageColors) -> impl IntoElement + use<> {
    ui::icon(Icon::Spinner, 16., page.mu).with_timed_transformation(
        TimedTransformation::rotation(SPIN, Transformation::default()).with_max_fps(60.),
    )
}

impl super::Chat {
    /// The message whose menu or emoji are open.
    pub(super) fn menu_on(&self) -> Option<Spot> {
        self.menu.kind().and(self.target)
    }
}

impl Workspace {
    /// Opens `kind` at the control that was pressed, or at the message with the keyboard.
    pub(super) fn open_chat_menu(
        &mut self,
        kind: Kind,
        target: Option<Spot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let acts = target.map_or_else(Vec::new, |(side, id)| self.acts(side, id));
        let (count, focused) = match kind {
            Kind::New => (3 + usize::from(self.may_call_people()), 0),
            Kind::Attach(_) => (3, 0),
            Kind::Group(_) => (2, 0),
            Kind::Notify => {
                let chat = self.chat.as_ref().and_then(|chat| chat.open);
                let now = chat.map(|open| self.engine.model().channel_notify(open));
                let at = NOTIFY.iter().position(|(notify, _)| Some(*notify) == now);
                let muted = chat.is_some_and(|o| self.engine.model().muted_until(o).is_some());
                let more = if muted { 1 } else { mutes(0).len() };
                let count = NOTIFY.len() + more;
                (count, if muted { NOTIFY.len() } else { at.unwrap_or(0) })
            }
            Kind::Row(channel) => (self.row_acts(channel).len(), 0),
            Kind::Pins => {
                let model = self.engine.model();
                let open = self.chat.as_ref().and_then(|chat| chat.open);
                (open.map_or(0, |open| model.pins(open).len()), 0)
            }
            Kind::Reacted => (target.map_or(0, |(_, id)| pins::reacted_count(self, id)), 0),
            Kind::Message => (acts.len(), 0),
            Kind::Call(which) => (self.call_menu_len(which), 0),
            Kind::Emoji if !acts.contains(&Act::React) => return,
            // The picker takes the keyboard.
            Kind::Emoji | Kind::Write(_) => (1, 0),
        };
        // An empty list of pins says how to fill it.
        if count == 0 && kind != Kind::Pins {
            return;
        }
        let back = window.focused(cx);
        let held = back.as_ref().and_then(spots::held);
        let at = spots::pressed(window).or(held).unwrap_or_default();
        if let Some(chat) = &mut self.chat {
            chat.menu_at = at;
            chat.target = target;
            chat.back = back;
            chat.menu.open(kind, count, focused, window, cx);
        }
        if matches!(kind, Kind::Emoji | Kind::Write(_)) {
            self.open_emoji(kind, window, cx);
        }
        cx.notify();
    }

    /// Opens a menu of the call at `place`, its row `focused` with the keyboard.
    pub(in crate::views) fn open_call_menu(
        &mut self,
        which: Which,
        place: gpui_kit::Bounds<Pixels>,
        focused: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_chat_menu(Kind::Call(which), None, window, cx);
        if let Some(chat) = &mut self.chat {
            chat.menu_at = place;
            if let Some(row) = chat.menu.rows().get(focused) {
                row.focus(window, cx);
            }
        }
    }

    pub(in crate::views) fn is_call_menu(&self, which: Which) -> bool {
        let chat = self.chat.as_ref();
        chat.is_some_and(|chat| chat.menu.is_open(Kind::Call(which)))
    }

    fn open_emoji(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let (often, tone) = (self.engine.often_used(), self.engine.tone());
        let model = self.engine.model();
        let own = model.workspace().map(|row| row.emoji.clone());
        drop(model);
        let own = own.unwrap_or_default();
        let picker = cx.new(|cx| EmojiPicker::new(&often, tone, window, cx).with_own(own));
        let events = [
            cx.subscribe_in(
                &picker,
                window,
                move |this, _, picked: &Picked, window, cx| {
                    this.picked_emoji(kind, picked, window, cx);
                },
            ),
            cx.subscribe_in(&picker, window, |this, _, _: &Closed, window, cx| {
                this.close_chat_popup(window, cx);
            }),
            cx.subscribe(&picker, |this, _, tone: &ToneSet, _| {
                this.engine.set_tone(tone.0);
            }),
        ];
        if let Some(chat) = &mut self.chat {
            chat.emoji = Some(Emoji {
                picker,
                _events: events,
            });
        }
    }

    /// Puts `picked` on the message, or into the one being written.
    fn picked_emoji(
        &mut self,
        kind: Kind,
        picked: &Picked,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.chat.as_ref().and_then(|chat| chat.target);
        let finds = picked.more.then(|| window.focused(cx)).flatten();
        if !picked.more {
            self.close_chat_popup(window, cx);
        }
        match (kind, target) {
            (Kind::Write(side), _) => {
                if let Some(place) = self.writing_place(side) {
                    self.engine.used_emoji(&picked.glyph);
                    self.add_to_composer(place, &picked.glyph, false, window, cx);
                }
            }
            (_, Some((_, id))) => self.toggle_emoji(id, picked.glyph.clone(), cx),
            _ => {}
        }
        if let Some(finds) = finds {
            finds.focus(window, cx);
        }
    }

    /// The open menu goes to `at`, where the right button was pressed.
    pub(super) fn chat_menu_at(&mut self, at: Point<Pixels>) {
        if let Some(chat) = &mut self.chat {
            chat.menu_at = gpui_kit::Bounds::new(at, size(px(0.), px(0.)));
        }
    }

    /// True if a menu or the New channel dialog was open; what had the keyboard gets it back.
    pub(in crate::views) fn close_chat_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(chat) = &mut self.chat else {
            return false;
        };
        let mut back = None;
        let mut open = chat.menu.close().is_some();
        if !open && let Some(dialog) = chat.dialog.take() {
            (open, back) = (true, dialog.back);
        }
        open = open || chat.forward.take().is_some() || chat.poll.take().is_some();
        if open {
            chat.emoji = None;
            chat.target = None;
            if let Some(back) = back.or_else(|| chat.back.take()) {
                back.focus(window, cx);
            }
            cx.notify();
        }
        // The files and the settings stay under a menu that was opened from them.
        open || self.close_files(window, cx)
    }

    /// What this person can do with message `id`, in the menu's order.
    fn acts(&self, side: Side, id: MessageId) -> Vec<Act> {
        let model = self.engine.model();
        let allowed = || {
            let message = model.message(id)?;
            let (actor, room) = (model.actor(None)?, model.room(message.channel)?);
            let mut acts = Vec::new();
            if message.deleted {
                return Some(acts);
            }
            let deletes = domain::can_delete_message(&actor, room, message.author);
            if let Some(event) = message.event {
                let deletes = deletes && event != MessageEvent::Call;
                acts.extend(deletes.then_some(Act::Delete));
                return Some(acts);
            }
            let post = domain::can_post(&actor, room);
            let marks = domain::can_mark_message(&actor, room);
            if post && !joins(&actor, room, side == Side::Thread) {
                acts.push(Act::Reply);
            }
            if post && side == Side::Log {
                acts.push(Act::Thread);
            }
            if post {
                acts.push(Act::React);
            }
            if !message.reactions.is_empty() {
                acts.push(Act::Reacted);
            }
            if marks && message.card.is_none() && !task_projects(&model).is_empty() {
                acts.push(Act::Task);
            }
            acts.push(Act::Save);
            acts.push(Act::Remind);
            acts.extend(model.reminder(id).map(|_| Act::Unremind));
            acts.push(Act::Share);
            if marks {
                acts.extend([Act::Decide, Act::Pin]);
            }
            if room.member && message.thread.is_none() && message.number > 0 {
                acts.push(Act::Unread);
            }
            acts.push(Act::CopyLink);
            let (link, closed) = self.text_offers(id);
            acts.extend(link.map(|_| Act::OpenLink));
            if !closed.is_empty() {
                acts.push(Act::ShowHidden);
            }
            if !message.text.is_empty() {
                acts.push(Act::CopyText);
                let edits = domain::can_edit_message(&actor, room, message.author);
                if edits && message.poll.is_none() {
                    acts.push(Act::Edit);
                }
            }
            acts.extend(deletes.then_some(Act::Delete));
            Some(acts)
        };
        allowed().unwrap_or_default()
    }

    /// Does `act` with the message the keyboard is on.
    pub(super) fn act_on_focused(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let chat = self.chat.as_ref();
        if let Some(spot) = chat.and_then(|chat| chat.focused_message(window, cx)) {
            self.act(spot, act, window, cx);
        }
    }

    pub(super) fn open_message_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chat = self.chat.as_ref();
        if let Some(spot) = chat.and_then(|chat| chat.focused_message(window, cx)) {
            self.open_chat_menu(Kind::Message, Some(spot), window, cx);
        }
    }

    pub(super) fn act(
        &mut self,
        spot: Spot,
        act: Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (side, id) = spot;
        if !self.acts(side, id).contains(&act) {
            let own = {
                let model = self.engine.model();
                (model.message(id)).is_some_and(|message| message.author == model.me())
            };
            let text = match act {
                Act::Task => "You cannot make a task from this message.",
                Act::Edit if own => "This message can\u{2019}t be changed.",
                Act::Edit => "You can only change your own messages.",
                Act::Delete if own => "This line can\u{2019}t be deleted.",
                Act::Delete => "You can only delete your own messages.",
                _ => return,
            };
            return self.show_toast(text, cx);
        }
        let (saved, pinned, decided, channel) = {
            let model = self.engine.model();
            let Some(message) = model.message(id) else {
                return;
            };
            (
                model.is_saved(id),
                message.pinned.is_some(),
                message.decided.is_some(),
                message.channel,
            )
        };
        match act {
            Act::Reply => self.answer_message(spot, window, cx),
            Act::Thread => self.open_answers(id, window, cx),
            Act::React => self.open_chat_menu(Kind::Emoji, Some(spot), window, cx),
            Act::Reacted => self.open_chat_menu(Kind::Reacted, Some(spot), window, cx),
            Act::Unread => self.mark_unread(id, cx),
            Act::OpenLink => {
                if let (Some(link), _) = self.text_offers(id) {
                    self.follow_mark(link, window, cx);
                }
            }
            Act::ShowHidden => {
                let (_, closed) = self.text_offers(id);
                self.open_hidden(closed, cx);
            }
            Act::Task => self.ask_task_project(id, window, cx),
            Act::Save => {
                let said = if saved {
                    "Removed from saved"
                } else {
                    "Saved for later"
                };
                self.mark_message(Op::SaveMessage { id, on: !saved }, said, cx);
            }
            Act::Remind => self.ask_when(When::Remind(id), window, cx),
            Act::Unremind => self.remind(id, None, cx),
            Act::Share => self.open_forward(id, window, cx),
            Act::Decide => {
                let said = if decided {
                    "Removed from decisions"
                } else {
                    "Added to the decision log"
                };
                self.mark_message(Op::DecideMessage { id, on: !decided }, said, cx);
            }
            Act::Pin => {
                let count = self.engine.model().pins(channel).len();
                if !pinned && i64::try_from(count).is_ok_and(|count| count >= PINS_MAX) {
                    let text = format!("{PINS_MAX} messages are pinned here. Unpin one first.");
                    return self.show_toast(text, cx);
                }
                let said = if pinned { "Unpinned" } else { "Pinned" };
                self.mark_message(Op::PinMessage { id, on: !pinned }, said, cx);
            }
            Act::CopyLink => {
                cx.write_to_clipboard(ClipboardItem::new_string(format!("{MESSAGE_LINK}{id}")));
                self.show_toast("Message link copied", cx);
            }
            Act::CopyText => {
                let text = {
                    let model = self.engine.model();
                    model.message(id).map(|m| message::whole_text(&model, m))
                };
                let text = text.unwrap_or_default();
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.show_toast("Text copied", cx);
            }
            Act::Edit => self.edit_message(spot, window, cx),
            Act::Delete => self.ask_to_delete(spot, window, cx),
        }
    }

    /// Sends `op` and says what it did, with Undo.
    pub(super) fn mark_message(&mut self, op: Op, said: &'static str, cx: &mut Context<Self>) {
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(said, step, cx);
        }
    }

    /// The open channel counts as unread from message `id` on, though it is on the screen.
    fn mark_unread(&mut self, id: MessageId, cx: &mut Context<Self>) {
        let number = self.engine.model().message(id).map(|m| m.number);
        if !self.send(vec![Op::UnreadFrom { id }], cx) {
            return;
        }
        if let (Some(chat), Some(number)) = (&mut self.chat, number) {
            chat.new_after = number - 1;
            chat.new_seen = Some(number - 1);
            chat.kept_unread = true;
            chat.tried = None;
        }
        self.show_toast("Marked unread from here", cx);
    }

    fn ask_to_delete(&mut self, (side, id): Spot, window: &mut Window, cx: &mut Context<Self>) {
        let answered = {
            let model = self.engine.model();
            model.message(id).is_some_and(|message| message.replies > 0)
        };
        let text = if answered {
            "Everyone here stops seeing it. Its replies stay."
        } else {
            "Everyone here stops seeing it."
        };
        let question = Question {
            title: "Delete this message?".to_owned(),
            text: text.to_owned(),
            verb: "Delete",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let op = Op::DeleteMessage { id, deleted: true };
            if let Some(step) = this.edit(vec![op], cx) {
                this.show_undo("Message deleted", step, cx);
                // Its row leaves the page and would take the keyboard with it.
                this.write_message(side, window, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Which project the task from message `id` goes to; with one project there is no question.
    fn ask_task_project(&mut self, id: MessageId, window: &mut Window, cx: &mut Context<Self>) {
        let projects = task_projects(&self.engine.model());
        if let [(only, _)] = projects.as_slice() {
            return self.ask_to_make_task(id, *only, window, cx);
        }
        let now = self.selected.map(Value::Project);
        let choices = projects
            .into_iter()
            .map(|(id, name)| plain(name, Value::Project(id)))
            .collect();
        self.show_picker(Aim::Chat(Pick::Task(id)), window, cx, |window, cx| {
            Picker::new("Make the task in", choices, now, window, cx)
        });
    }

    /// Makes the task, asking first when message `id` is not for everyone: the project's people
    /// will read what it says.
    pub(super) fn ask_to_make_task(
        &mut self,
        id: MessageId,
        project: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = {
            let model = self.engine.model();
            let channel = model.message(id).map(|message| message.channel);
            let channel = channel.and_then(|channel| model.channel(channel));
            let closed = channel.filter(|row| row.kind != ChannelKind::Public);
            let project = model.project(project).map(|project| project.name.clone());
            closed
                .map(|row| super::place_name(&model, row.id))
                .zip(project)
        };
        let Some((place, name)) = from else {
            return self.make_task(id, project, cx);
        };
        let question = Question {
            title: format!("Make a task in {name}?"),
            text: format!(
                "This was written {place}, which not everyone can read. The task shows what it \
                 says to everyone in {name}."
            ),
            verb: "Make task",
            icon: Icon::OpenTask,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.make_task(id, project, cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    /// A task named by the first line of message `id`, with all it says as its description; its
    /// card goes on the message.
    fn make_task(&mut self, id: MessageId, project: ProjectId, cx: &mut Context<Self>) {
        let made = {
            let model = self.engine.model();
            let mut states: Vec<_> = model.states().filter(|s| s.project == project).collect();
            states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
            let order: Vec<_> = states.iter().map(|s| (s.id, s.category)).collect();
            let message = model.message(id);
            message
                .zip(domain::start_state(&order))
                .map(|(message, state)| (message::summary(&model, message), message, state))
                .map(|(said, message, state)| {
                    let own = message::own_text(&model, message);
                    let shared = message.shared.as_ref().map(|shared| shared.text.clone());
                    let (words, text) = if own.is_empty() {
                        let shared = shared.unwrap_or_default();
                        (shared.clone(), shared)
                    } else {
                        (own.plain(|_| true), own.whole())
                    };
                    let first = words.lines().find(|line| !line.trim().is_empty());
                    let title: String = first.map_or(said, |line| line.trim().to_owned());
                    let title: String = title.chars().take(TITLE_MAX).collect();
                    (title, text, state)
                })
        };
        let place = made.and_then(|(title, text, state)| {
            let sort_key = self.end_of(project, state)?;
            Some((title, text, state, sort_key))
        });
        let Some((title, text, state, sort_key)) = place else {
            return self.show_toast("The task could not be placed. Try again.", cx);
        };
        let issue = IssueId::from_uuid(Uuid::now_v7());
        let ops = vec![
            Op::CreateIssue {
                id: issue,
                project,
                title: title.clone(),
                description_md: text,
                state,
                issue_type: IssueType::Task,
                priority: Priority::None,
                assignee: None,
                sort_key,
            },
            Op::SetMessageCard {
                id,
                card: Some(issue),
            },
        ];
        if self.send(ops, cx) {
            self.show_toast(format!("“{title}” created from this message"), cx);
        }
    }

    /// The task that goes on the message being written under `side`.
    fn ask_card(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.writing_place(side) else {
            return;
        };
        let choices = {
            let model = self.engine.model();
            let mut issues: Vec<_> = model
                .issues()
                .filter(|issue| !issue.archived && issue.number > 0)
                .collect();
            issues.sort_by_key(|issue| std::cmp::Reverse(issue.id));
            let looks: std::collections::HashMap<_, _> = model
                .states()
                .map(|state| (state.id, StatusLook::of(state)))
                .collect();
            let choices = issues.into_iter().map(|issue| {
                let key = crate::views::planning::issue_key(&model, issue);
                let name = format!("{key} {}", issue.title);
                let mut choice = plain(name, Value::Parent(Some(issue.id)));
                choice.icon = looks.get(&issue.state).copied();
                choice
            });
            choices.collect::<Vec<_>>()
        };
        self.show_picker(Aim::Chat(Pick::Card(place)), window, cx, |window, cx| {
            Picker::new("Add a task", choices, None, window, cx)
        });
    }

    fn step_chat_menu(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = &self.chat {
            chat.menu.step(forward, window, cx);
        }
    }

    /// Closes the open menu, then does `pick`.
    fn pick_in_menu(
        &mut self,
        pick: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_chat_popup(window, cx);
        pick(self, window, cx);
    }
}

/// The projects this person may add a task to, by name.
pub(super) fn task_projects(model: &client::Model) -> Vec<(ProjectId, String)> {
    let may = |project: &protocol::ProjectRow| {
        let target = Target {
            visibility: project.visibility,
            assignee: None,
        };
        let actor = model.actor(Some(project.id));
        actor.is_some_and(|actor| can(&actor, Action::CreateIssue, &target))
    };
    let projects = model.projects().filter(|p| !p.archived && may(p));
    let mut projects: Vec<_> = projects.map(|p| (p.id, p.name.clone())).collect();
    projects.sort_by(|a, b| a.1.cmp(&b.1));
    projects
}

/// The open menu, over the page.
fn layer(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let chat = this.chat.as_ref()?;
    let (kind, at, target) = (chat.menu.kind()?, chat.menu_at, chat.target);
    let rows = chat.menu.rows().to_vec();
    if let Some(emoji) = &chat.emoji {
        let popup = spots::popup(at, emoji::WIDTH, emoji.picker.clone(), window);
        let popup = gpui_kit::deferred(popup).with_priority(1);
        return Some(popup.into_any_element());
    }
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let (width, panel) = match kind {
        Kind::New => (200., new_menu(&rows, &page, cx)),
        Kind::Notify => (260., notify_menu(this, &rows, &page, cx)?),
        Kind::Row(channel) => (240., row_menu(this, channel, &rows, &page, cx)),
        Kind::Group(id) => (220., group_menu(id, &rows, &page, cx)),
        Kind::Message => (MESSAGE_WIDTH, message_menu(this, target?, &rows, &page, cx)),
        Kind::Emoji | Kind::Write(_) => return None,
        Kind::Reacted => (REACTED_WIDTH, pins::reactions(this, target?, &rows, &p, cx)),
        Kind::Pins => (PINS_WIDTH, pins::panel(this, &rows, &p, cx)),
        Kind::Attach(side) => (240., attach_menu(side, &rows, &page, cx)),
        Kind::Call(which) => {
            let step = Workspace::step_chat_menu;
            call::menus::panel(this, which, &rows, &page, step, cx)
        }
    };
    let panel = panel
        .debug_selector(|| "chat-menu".to_owned())
        .on_mouse_down_out(cx.listener(|this, _, window, cx| {
            this.close_chat_popup(window, cx);
        }));
    let popup = spots::popup(at, width, panel, window);
    Some(
        gpui_kit::deferred(popup)
            .with_priority(1)
            .into_any_element(),
    )
}

pub(super) type Panel = Stateful<gpui_kit::Div>;

pub(super) fn surface(
    label: &'static str,
    width: f32,
    page: &PageColors,
    cx: &Context<Workspace>,
) -> Panel {
    menu::surface(label, label, width, page, Workspace::step_chat_menu, cx)
}

fn entry(name: impl Into<String>, icon: Icon, key: &str) -> menu::Text {
    menu::Text {
        name: name.into(),
        hint: key.to_owned(),
        mark: menu::Mark::Icon(icon),
        ..menu::Text::default()
    }
}

fn new_menu(rows: &[FocusHandle], page: &PageColors, cx: &mut Context<Workspace>) -> Panel {
    surface("New", 224., page, cx)
        .child(
            menu::item(
                "chat-menu-message",
                rows.first(),
                entry("New message", Icon::Chat, "N"),
                false,
                page,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.pick_in_menu(Workspace::new_message, window, cx);
            })),
        )
        .child(
            menu::item(
                "chat-menu-channel",
                rows.get(1),
                entry("New channel", Icon::Hash, hint("Shift+N")),
                false,
                page,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.pick_in_menu(Workspace::new_channel, window, cx);
            })),
        )
        .child(
            menu::item(
                "chat-menu-group",
                rows.get(2),
                entry("New group of channels", Icon::Fold, ""),
                false,
                page,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.pick_in_menu(Workspace::ask_new_group, window, cx);
            })),
        )
        .children(rows.get(3).map(|focus| {
            let text = entry("Call people\u{2026}", Icon::Phone, "");
            menu::item("chat-menu-call", Some(focus), text, false, page).on_click(cx.listener(
                |this, _, window, cx| {
                    this.pick_in_menu(Workspace::new_group_call, window, cx);
                },
            ))
        }))
}

fn notify_menu(
    this: &Workspace,
    rows: &[FocusHandle],
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Option<Panel> {
    let open = this.chat.as_ref()?.open?;
    let (now, muted) = {
        let model = this.engine.model();
        (model.channel_notify(open), model.muted_until(open))
    };
    let items = NOTIFY.iter().enumerate().map(|(at, (notify, name))| {
        let notify = *notify;
        let text = menu::Text {
            name: (*name).to_owned(),
            ..menu::Text::default()
        };
        let id = format!("chat-notify-{at}");
        menu::item(id, rows.get(at), text, notify == now, page).on_click(cx.listener(
            move |this, _, window, cx| {
                this.close_chat_popup(window, cx);
                this.set_channel_notify(open, notify, cx);
            },
        ))
    });
    let items: Vec<_> = items.collect();
    let quiet: Vec<(String, Option<i64>)> = match muted {
        Some(ms) => vec![(format!("Unmute, muted until {}", until_text(ms)), None)],
        None => mutes(client::now_ms())
            .map(|(name, until)| (name.to_owned(), Some(until)))
            .to_vec(),
    };
    let quiet = quiet.into_iter().enumerate().map(|(at, (name, until_ms))| {
        let text = entry(
            name,
            if muted.is_some() {
                Icon::Bell
            } else {
                Icon::Clock
            },
            "",
        );
        let id = format!("chat-mute-{at}");
        menu::item(id, rows.get(items.len() + at), text, false, page).on_click(cx.listener(
            move |this, _, window, cx| {
                this.close_chat_popup(window, cx);
                this.mute_channel(open, until_ms, cx);
            },
        ))
    });
    let quiet: Vec<_> = quiet.collect();
    let panel = surface("Notify me about", 260., page, cx);
    Some(
        panel
            .child(menu::title("Notify me about", page))
            .children(items)
            .child(line(page))
            .children(quiet),
    )
}

/// What a row of the list's menu does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RowAct {
    /// Mutes it until then, or not any more.
    Mute(&'static str, Option<i64>),
    Settings,
    CopyLink,
    Favourite(bool),
    Group,
    Move(Way),
    Leave,
}

impl Workspace {
    fn row_acts(&self, channel: ChannelId) -> Vec<RowAct> {
        let model = self.engine.model();
        let mut acts = Vec::new();
        let Some((room, actor)) = model.room(channel).zip(model.actor(None)) else {
            return acts;
        };
        if room.member && model.muted_until(channel).is_some() {
            acts.push(RowAct::Mute("Unmute", None));
        } else if room.member {
            let mutes = mutes(client::now_ms());
            acts.extend(mutes.map(|(name, until)| RowAct::Mute(name, Some(until))));
        }
        if room.member {
            acts.push(RowAct::Favourite(!model.is_favourite(channel)));
            acts.push(RowAct::Group);
            let ways = [Way::Up, Way::Down].into_iter();
            let ways = ways.filter(|way| self.beside_channel(channel, *way).is_some());
            acts.extend(ways.map(RowAct::Move));
        }
        if room.kind == ChannelKind::Direct {
            return acts;
        }
        acts.extend([RowAct::CopyLink, RowAct::Settings]);
        let creator = model.channel(channel).and_then(|row| row.creator);
        let leaves = domain::can_remove_from_channel(&actor, room, creator, model.me());
        acts.extend((room.member && leaves).then_some(RowAct::Leave));
        acts
    }
}

fn row_menu(
    this: &Workspace,
    channel: ChannelId,
    rows: &[FocusHandle],
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Panel {
    let mut panel = surface("Channel", 240., page, cx);
    for (at, act) in this.row_acts(channel).into_iter().enumerate() {
        let (id, name, icon) = match act {
            RowAct::Mute(name, None) => ("mute".to_owned(), name, Icon::Bell),
            RowAct::Mute(name, Some(_)) => (format!("mute-{at}"), name, Icon::Clock),
            RowAct::Settings => ("settings".to_owned(), "Channel settings", Icon::Settings),
            RowAct::CopyLink => ("link".to_owned(), "Copy link", Icon::Link),
            RowAct::Favourite(true) => ("favourite".to_owned(), "Add to favourites", Icon::Star),
            RowAct::Favourite(false) => {
                let name = "Remove from favourites";
                ("favourite".to_owned(), name, Icon::Star)
            }
            RowAct::Group => ("group".to_owned(), "Move to a group…", Icon::Fold),
            RowAct::Move(Way::Up) => ("up".to_owned(), "Move up", Icon::ChevronUp),
            RowAct::Move(Way::Down) => ("down".to_owned(), "Move down", Icon::ChevronDown),
            RowAct::Leave => ("leave".to_owned(), "Leave channel", Icon::LogOut),
        };
        let text = menu::Text {
            danger: act == RowAct::Leave,
            ..entry(name, icon, "")
        };
        let pick =
            move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| match act
            {
                RowAct::Mute(_, until) => this.mute_channel(channel, until, cx),
                RowAct::Settings => this.edit_channel(channel, window, cx),
                RowAct::CopyLink => this.copy_channel_link(channel, cx),
                RowAct::Favourite(_) => this.turn_favourite(channel, cx),
                RowAct::Group => this.ask_group(channel, window, cx),
                RowAct::Move(way) => this.move_beside(channel, way, cx),
                RowAct::Leave => this.ask_to_leave(channel, window, cx),
            };
        let id = format!("chat-row-{id}");
        panel = panel
            .when(
                matches!(act, RowAct::CopyLink | RowAct::Favourite(_)) && at > 0,
                |panel| panel.child(line(page)),
            )
            .child(menu::item(id, rows.get(at), text, false, page).on_click(
                cx.listener(move |this, _, window, cx| this.pick_in_menu(pick, window, cx)),
            ));
    }
    panel
}

fn group_menu(
    id: Uuid,
    rows: &[FocusHandle],
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Panel {
    let rename = entry("Rename", Icon::Edit, "");
    let remove = entry("Remove group", Icon::Remove, "");
    surface("Group", 220., page, cx)
        .child(
            menu::item("chat-group-rename", rows.first(), rename, false, page).on_click(
                cx.listener(move |this, _, window, cx| {
                    let pick = move |this: &mut Workspace,
                                     window: &mut Window,
                                     cx: &mut Context<Workspace>| {
                        this.ask_group_name(id, window, cx);
                    };
                    this.pick_in_menu(pick, window, cx);
                }),
            ),
        )
        .child(
            menu::item("chat-group-remove", rows.get(1), remove, false, page).on_click(
                cx.listener(move |this, _, window, cx| {
                    this.close_chat_popup(window, cx);
                    this.remove_group(id, window, cx);
                }),
            ),
        )
}

/// Between two kinds of rows.
fn line(page: &PageColors) -> gpui_kit::Div {
    div().h(px(1.)).mx(px(8.)).my(px(5.)).bg(page.b1)
}

fn attach_menu(
    side: Side,
    rows: &[FocusHandle],
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Panel {
    surface("Attach", 240., page, cx)
        .child(
            menu::item(
                "chat-attach-file",
                rows.first(),
                entry("Upload from this computer", Icon::Upload, ""),
                false,
                page,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close_chat_popup(window, cx);
                if let Some(place) = this.writing_place(side) {
                    Workspace::pick_files(place, window, cx);
                }
            })),
        )
        .child(
            menu::item(
                "chat-attach-task",
                rows.get(1),
                entry("A task", Icon::OpenTask, ""),
                false,
                page,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_in_menu(
                    |this, window, cx| this.ask_card(side, window, cx),
                    window,
                    cx,
                );
            })),
        )
        .child(
            menu::item(
                "chat-attach-poll",
                rows.get(2),
                entry("A poll", Icon::Bars, ""),
                false,
                page,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_in_menu(
                    move |this, window, cx| this.open_poll(side, window, cx),
                    window,
                    cx,
                );
            })),
        )
}

fn message_menu(
    this: &Workspace,
    spot: Spot,
    rows: &[FocusHandle],
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Panel {
    let (reminded, saved, pinned, decided) = {
        let model = this.engine.model();
        let message = model.message(spot.1);
        (
            model.reminder(spot.1).is_some(),
            model.is_saved(spot.1),
            message.is_some_and(|message| message.pinned.is_some()),
            message.is_some_and(|message| message.decided.is_some()),
        )
    };
    let acts = this.acts(spot.0, spot.1);
    let mut panel = surface("Message", MESSAGE_WIDTH, page, cx);
    let mut parted = false;
    for (at, act) in acts.into_iter().enumerate() {
        let (name, icon, key) = match act {
            Act::Reply => ("Reply", Icon::Reply, "R"),
            Act::Thread => ("Reply in thread", Icon::Chat, "H"),
            Act::Reacted => ("See who reacted", Icon::User, ""),
            Act::Unread => ("Mark unread from here", Icon::Bell, "U"),
            Act::OpenLink => ("Open the link", Icon::Outward, ""),
            Act::ShowHidden => ("Show hidden text", Icon::Eye, ""),
            Act::React => ("Add reaction", Icon::Emoji, hint("Shift+R")),
            Act::Task => ("Make a task from this", Icon::OpenTask, "T"),
            Act::Save if saved => ("Remove from saved", Icon::Bookmark, "S"),
            Act::Save => ("Save for later", Icon::Bookmark, "S"),
            Act::Remind if reminded => ("Change the reminder…", Icon::Clock, ""),
            Act::Remind => ("Remind me…", Icon::Clock, ""),
            Act::Unremind => ("Remove the reminder", Icon::Remove, ""),
            Act::Share => ("Forward…", Icon::Share, hint("Shift+S")),
            Act::Decide if decided => ("Not a decision any more", Icon::Check, "D"),
            Act::Decide => ("Mark as a decision", Icon::Check, "D"),
            Act::Pin if pinned => ("Unpin", Icon::Pin, "P"),
            Act::Pin => ("Pin to channel", Icon::Pin, "P"),
            Act::CopyLink => ("Copy link", Icon::Link, hint("Ctrl+Shift+C")),
            Act::CopyText => ("Copy text", Icon::Copy, ""),
            Act::Edit => ("Edit", Icon::Edit, "E"),
            Act::Delete => ("Delete", Icon::Trash, hint("Shift+Del")),
        };
        if matches!(act, Act::Edit | Act::Delete) && !std::mem::replace(&mut parted, true) {
            panel = panel.child(line(page));
        }
        let text = menu::Text {
            danger: act == Act::Delete,
            ..entry(name, icon, key)
        };
        let id = format!("chat-act-{act:?}").to_lowercase();
        let pick = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            this.act(spot, act, window, cx);
        };
        panel =
            panel.child(menu::item(id, rows.get(at), text, false, page).on_click(
                cx.listener(move |this, _, window, cx| this.pick_in_menu(pick, window, cx)),
            ));
    }
    panel
}

/// What a menu or dialog of the chat draws over the page.
pub(in crate::views) fn popups(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> [Option<AnyElement>; 5] {
    [
        super::sheet::layer(this, window, cx),
        layer(this, window, cx),
        super::create::layer(this, window, cx),
        super::forward::layer(this, window, cx),
        super::poll::layer(this, window, cx),
    ]
}
