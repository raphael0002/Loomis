//! The composer under a conversation and under a thread, with a draft for each, and the field a
//! sent message is changed in (`Inbox.dc.html:192-199`).
use crate::ui::Clickable as _;
use std::{cell::RefCell, path::PathBuf};

use client::{Connection, Draft, FileSource, NewFile};
use domain::{
    AttachmentId, ChannelId, FILES_PER_MESSAGE_MAX, IssueId, MessageId, Presence, SHOUT_ASKS_ABOVE,
    Shout, UserId, attachment_name, mention_handle, mention_handles, message_text,
};
use gpui_kit::{
    AnyElement, App, BoxShadow, ClipboardItem, Div, Entity, FocusHandle, Focusable, FontWeight,
    PathPromptOptions, Role, SharedString, Subscription, Task, Toggled, Window,
    component::{
        Disableable as _,
        input::{InputEvent, TextareaState},
    },
    div,
    prelude::*,
    relative, transparent_black,
};
use protocol::{AttachTo, Op};
use uuid::Uuid;

use super::{
    EMPTY, Side, Spot, Workspace, channel_label, channel_title,
    marks::{self, WRITES},
    menus::Kind,
    message::{self, Original},
    spoken, tool,
};
use crate::views::unsaved;
use crate::{
    icons::Icon,
    motion,
    scale::px,
    theme::Palette,
    ui::{
        self, Button,
        tokens::{self, PageColors},
    },
    views::{
        confirm::{self, Question},
        files::{NO_FOLDERS, on_clipboard, on_disk, percent},
        mention,
        people::kit,
        planning::{issue_key, moment, size_text},
        status,
    },
};

/// A channel, or a thread in it: each keeps its own draft.
pub(in crate::views) type Place = (ChannelId, Option<MessageId>);

pub(super) struct Composer {
    pub(super) input: Entity<TextareaState>,
    /// "Message #design", also what a screen reader calls the field.
    hint: SharedString,
    send: FocusHandle,
    /// Holds what stands over the text: Esc there gives the reply up too.
    bar: FocusHandle,
    files: Vec<Upload>,
    card: Option<IssueId>,
    reply: Option<Reply>,
    _events: Subscription,
}

/// The message the one being written answers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Reply {
    pub(super) to: MessageId,
    /// Whoever wrote that one is not told.
    pub(super) quiet: bool,
}

/// A file on its way to the server, before its message is.
impl Composer {
    pub(super) fn sending(&self) -> usize {
        let going = |file: &&Upload| matches!(file.state, Progress::Sending(_));
        self.files.iter().filter(going).count()
    }
}

struct Upload {
    key: Uuid,
    name: String,
    size: Option<u64>,
    /// Where it is read from; nowhere for one that is there already.
    source: Option<FileSource>,
    state: Progress,
    /// Reads and sends it; a cross stops it.
    run: Option<Task<()>>,
}

enum Progress {
    /// So much of it is there, from 0 to 100.
    Sending(u64),
    Ready(AttachmentId),
    Failed(String),
}

/// A sent message being changed.
pub(super) struct Edit {
    pub(super) input: Entity<TextareaState>,
    _events: Subscription,
}

/// The handles in `text` that are drawn as mentions: in code or an address they are only words.
fn named(text: &str) -> Vec<String> {
    let drawn = RefCell::new(Vec::new());
    let person = |handle: &str| {
        drawn.borrow_mut().push(handle.to_owned());
        None
    };
    super::text::read(text, person, |_| None, |_| None);
    let drawn = drawn.into_inner();
    let handles = mention_handles(text).into_iter();
    handles.filter(|handle| drawn.contains(handle)).collect()
}

/// The people `text` mentions, of those who read `channel`.
pub(super) fn mentioned(model: &client::Model, channel: ChannelId, text: &str) -> Vec<UserId> {
    let handles = named(text);
    let readers = model.channel_readers(channel).into_iter();
    readers
        .filter(|user| {
            let handle = model.member(*user).and_then(|m| mention_handle(&m.email));
            handle.is_some_and(|handle| handles.contains(&handle))
        })
        .collect()
}

/// How many people of `channel` `shout` tells, but for this person.
pub(in crate::views) fn told(model: &client::Model, channel: ChannelId, shout: Shout) -> usize {
    let members = model.channel_members(channel).into_iter();
    let others = members.filter(|user| *user != model.me());
    others
        .filter(|user| shout.reaches(model.presence(*user)))
        .count()
}

/// Whether this person may tell the whole of `channel` at once.
pub(in crate::views) fn may_shout(model: &client::Model, channel: ChannelId) -> bool {
    let may = model.actor(None).zip(model.room(channel));
    may.is_some_and(|(actor, room)| domain::can_shout(&actor, room))
}

/// Whether `actor`, who only looks at a public channel, joins it before they write in it. Its
/// threads are open to them.
pub(in crate::views) fn joins(actor: &domain::Actor, room: domain::Room, in_thread: bool) -> bool {
    !in_thread && !room.member && domain::can_add_to_channel(actor, room, actor.kind, actor.status)
}

/// Whom `text` tells at once, where its writer may do that.
fn shouted(model: &client::Model, channel: ChannelId, text: &str) -> Option<Shout> {
    let handles = named(text);
    let shouts = [Shout::Everyone, Shout::Here].into_iter();
    let mut named = shouts.filter(|shout| {
        let name = message::shout_name(*shout);
        handles.iter().any(|handle| handle == name)
    });
    named.next().filter(|_| may_shout(model, channel))
}

fn too_long() -> String {
    format!(
        "A message can have at most {} characters.",
        domain::MESSAGE_MAX
    )
}

/// What someone wrote, as the composer can show it again.
struct Written {
    place: Place,
    text: String,
    files: Vec<AttachmentId>,
    card: Option<IssueId>,
    reply: Option<Reply>,
}

impl Written {
    /// `None` when `op` wrote nothing. A poll comes back as its question and a line for each answer.
    fn of(op: Op) -> Option<Self> {
        let words = |place, text| Self {
            place,
            text,
            files: Vec::new(),
            card: None,
            reply: None,
        };
        match op {
            // A forward without a note has nothing to write again.
            Op::PostMessage {
                share: Some(_),
                text,
                ..
            } if text.is_empty() => None,
            Op::PostMessage {
                channel,
                thread,
                text,
                files,
                card,
                reply_to,
                quiet,
                ..
            } => Some(Self {
                files,
                card,
                reply: reply_to.map(|to| Reply { to, quiet }),
                ..words((channel, thread), text)
            }),
            Op::ScheduleMessage {
                channel,
                thread,
                text,
                ..
            } => Some(words((channel, thread), text)),
            Op::PostPoll {
                channel,
                thread,
                question,
                options,
                ..
            } => {
                let lines = options.into_iter().map(|option| format!("- {option}"));
                let text: Vec<_> = std::iter::once(question).chain(lines).collect();
                Some(words((channel, thread), text.join("\n")))
            }
            _ => None,
        }
    }
}

impl Workspace {
    /// The composer of `place`, with what was typed there before.
    pub(super) fn composer(
        &mut self,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> &mut Composer {
        let hint = self.composer_hint(place);
        let known = (self.chat.as_ref()).is_some_and(|chat| chat.composers.contains_key(&place));
        let draft = if known {
            None
        } else {
            self.engine.draft(place.0, place.1)
        };
        // Reading them is reading a file: only when they are not here.
        let habits = self.chat.is_none().then(|| self.chat_habits());
        let chat = (self.chat)
            .get_or_insert_with(|| super::Chat::new(habits.unwrap_or_default(), window, cx));
        let composer =
            chat.composers.entry(place).or_insert_with(|| {
                let Draft {
                    text,
                    reply_to,
                    quiet,
                } = draft.unwrap_or_default();
                let end = text.len();
                let input = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .auto_grow(1, 8)
                        .submit_on_enter(true)
                        .default_value(text)
                });
                input.update(cx, |input, cx| input.set_selected_range(end..end, cx));
                let events =
                    cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
                        match event {
                            InputEvent::PressEnter {
                                secondary: false,
                                shift: false,
                            } => this.send_message(place, window, cx),
                            InputEvent::Change => {
                                this.mention_typed(input.entity_id(), cx);
                                this.keep_draft(place, cx);
                                if !input.read(cx).value().trim().is_empty() {
                                    this.engine.typing(place.0, place.1);
                                }
                                cx.notify();
                            }
                            _ => {}
                        }
                    });
                Composer {
                    input,
                    hint: SharedString::default(),
                    send: cx.focus_handle().tab_stop(true),
                    bar: cx.focus_handle(),
                    files: Vec::new(),
                    card: None,
                    reply: reply_to.map(|to| Reply { to, quiet }),
                    _events: events,
                }
            });
        if composer.hint != hint {
            composer.hint = hint.clone().into();
            composer
                .input
                .update(cx, |input, cx| input.set_placeholder(hint, window, cx));
        }
        composer
    }

    /// "Message #design", "Message Rohan" or "Reply in thread".
    fn composer_hint(&self, (channel, thread): Place) -> String {
        if thread.is_some() {
            return "Reply in thread".to_owned();
        }
        let model = self.engine.model();
        let label = model
            .channel(channel)
            .map_or_else(String::new, |row| channel_label(&model, row));
        if model.direct_with(channel).is_some() {
            format!("Message {}", super::conversation::first_name(&label))
        } else {
            format!("Message {label}")
        }
    }

    /// The field with this id and the channel its text is for, for `@` and `#`.
    pub(in crate::views) fn chat_field(
        &self,
        id: gpui_kit::EntityId,
    ) -> Option<(Entity<TextareaState>, ChannelId)> {
        let chat = self.chat.as_ref()?;
        let mut composers = chat.composers.iter();
        if let Some(((channel, _), composer)) =
            composers.find(|(_, composer)| composer.input.entity_id() == id)
        {
            return Some((composer.input.clone(), *channel));
        }
        let mut edits = chat.editing.iter();
        let (spot, edit) = edits.find(|(_, edit)| edit.input.entity_id() == id)?;
        Some((edit.input.clone(), self.channel_of(spot.1)?))
    }

    /// Keeps what stands in `place` on this device until it is sent.
    fn keep_draft(&self, place: Place, cx: &App) {
        let composers = self.chat.as_ref().map(|chat| &chat.composers);
        let Some(composer) = composers.and_then(|all| all.get(&place)) else {
            return;
        };
        let draft = Draft {
            text: composer.input.read(cx).value().to_string(),
            reply_to: composer.reply.map(|reply| reply.to),
            quiet: composer.reply.is_some_and(|reply| reply.quiet),
        };
        self.engine.save_draft(place.0, place.1, Some(draft));
    }

    /// The message being written under the side of `spot` answers the one at `spot`.
    pub(super) fn answer_message(
        &mut self,
        (side, id): Spot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(place) = self.writing_place(side) else {
            return;
        };
        let quiet = self.chat.as_ref().is_some_and(|chat| chat.habits.quiet);
        self.composer(place, window, cx).reply = Some(Reply { to: id, quiet });
        self.keep_draft(place, cx);
        self.write_message(side, window, cx);
        let Some(chat) = self.chat.as_mut().filter(|chat| !chat.habits.told) else {
            return;
        };
        chat.habits.told = true;
        chat.habits.keep();
        self.show_toast("R replies here now. H opens the thread.", cx);
    }

    /// The message being written in `place` answers nothing any more; its text stays.
    fn cancel_reply(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let composer = self.composer(place, window, cx);
        composer.reply = None;
        let input = composer.input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
        self.keep_draft(place, cx);
        cx.notify();
    }

    /// True if the composer with the keyboard was answering a message.
    pub(super) fn cancel_reply_here(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let place = self.chat.as_ref().and_then(|chat| {
            let mut composers = chat.composers.iter().filter(|(_, c)| c.reply.is_some());
            let written = composers.find(|(_, c)| {
                let input = c.input.focus_handle(cx).is_focused(window);
                input || c.bar.contains_focused(window, cx)
            });
            written.map(|(place, _)| *place)
        });
        if let Some(place) = place {
            self.cancel_reply(place, window, cx);
        }
        place.is_some()
    }

    /// Whether the author of the message being answered is told; the next replies start the same.
    fn turn_quiet(&mut self, place: Place, cx: &mut Context<Self>) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        let composer = chat.composers.get_mut(&place);
        if let Some(reply) = composer.and_then(|composer| composer.reply.as_mut()) {
            reply.quiet = !reply.quiet;
            chat.habits.quiet = reply.quiet;
            chat.habits.keep();
        }
        self.keep_draft(place, cx);
        cx.notify();
    }

    /// The write that sends what stands in `place`; `None` when it cannot go, with the reason
    /// said.
    pub(super) fn written(&mut self, place: Place, cx: &mut Context<Self>) -> Option<Op> {
        let composer = self.chat.as_ref()?.composers.get(&place)?;
        let raw = composer.input.read(cx).value().to_string();
        let mut files = Vec::new();
        for file in &composer.files {
            match file.state {
                Progress::Ready(id) => files.push(id),
                Progress::Sending(_) => {
                    self.show_toast("Your files are still on their way.", cx);
                    return None;
                }
                Progress::Failed(_) => {
                    self.show_toast("Send the file again or take it off first.", cx);
                    return None;
                }
            }
        }
        let card = composer.card;
        let text = match message_text(&raw, !files.is_empty() || card.is_some()) {
            Ok(text) => text.to_owned(),
            // Enter in an empty composer does nothing.
            Err(domain::DomainError::EmptyMessage) => return None,
            Err(_) => {
                self.show_toast(too_long(), cx);
                return None;
            }
        };
        if !self.can_write(cx) {
            return None;
        }
        let reply = self.reply_in(place);
        let model = self.engine.model();
        Some(Op::PostMessage {
            id: super::message_id(),
            channel: place.0,
            thread: place.1,
            mentions: mentioned(&model, place.0, &text),
            shout: shouted(&model, place.0, &text),
            text,
            files,
            card,
            share: None,
            reply_to: reply.map(|reply| reply.to),
            quiet: reply.is_some_and(|reply| reply.quiet),
        })
    }

    /// What is replied to in `place`. One that was deleted meanwhile cannot be answered; what was
    /// written or said goes all the same.
    pub(super) fn reply_in(&self, place: Place) -> Option<Reply> {
        let composer = self.chat.as_ref()?.composers.get(&place)?;
        let model = self.engine.model();
        composer
            .reply
            .filter(|reply| match model.message(reply.to) {
                Some(first) => !first.deleted && domain::can_reply(place.1, reply.to, first.thread),
                None => !model.is_absent(reply.to),
            })
    }

    /// The reply in `place` went with a voice message; words that stand there stay.
    pub(super) fn reply_went(&mut self, place: Place, cx: &mut Context<Self>) {
        let composers = self.chat.as_mut().map(|chat| &mut chat.composers);
        if let Some(composer) = composers.and_then(|all| all.get_mut(&place)) {
            composer.reply = None;
            self.keep_draft(place, cx);
        }
    }

    /// Sends what stands in `place`; asks first when it tells many people at once.
    pub(super) fn send_message(
        &mut self,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(op) = self.written(place, cx) else {
            return;
        };
        let count = match &op {
            Op::PostMessage {
                shout: Some(shout), ..
            } => told(&self.engine.model(), place.0, *shout),
            _ => 0,
        };
        if count <= SHOUT_ASKS_ABOVE {
            return self.post(place, op, window, cx);
        }
        let question = Question {
            title: "Tell everyone at once?".to_owned(),
            text: format!("This tells {count} people."),
            verb: "Send",
            icon: Icon::AtSign,
        };
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.post(place, op, window, cx);
            this.write_message(side_of(place), window, cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Sends `op` and empties the composer it was written in.
    pub(super) fn post(
        &mut self,
        place: Place,
        op: Op,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.mutate(op, cx) {
            return;
        }
        let Some(chat) = &mut self.chat else {
            return;
        };
        let side = side_of(place);
        chat.log(side).to_end();
        chat.came_from = None;
        if side == Side::Log {
            // Whoever answers has read what is over it.
            chat.kept_unread = false;
        }
        if let Some(composer) = chat.composers.get_mut(&place) {
            composer.files.clear();
            composer.card = None;
            composer.reply = None;
            composer
                .input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.engine.save_draft(place.0, place.1, None);
        cx.notify();
    }

    /// What the server did not take goes back to where it was written, before anything typed there
    /// since.
    pub(in crate::views) fn put_back(
        &mut self,
        refused: &[client::Rejection],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut lost: Vec<String> = Vec::new();
        for rejection in refused.iter().rev() {
            let op = match &rejection.op {
                // One that only was to go at another time still waits as it did.
                Op::ScheduleMessage { id, .. }
                    if self.engine.model().scheduled_message(*id).is_some() =>
                {
                    continue;
                }
                op => op.clone(),
            };
            let Some(Written {
                place: (channel, thread),
                text,
                files,
                card,
                reply,
            }) = Written::of(op)
            else {
                continue;
            };
            if self.engine.model().channel(channel).is_none() {
                lost.insert(0, text);
                continue;
            }
            let files: Vec<Upload> = {
                let model = self.engine.model();
                let files = files.iter().filter_map(|id| model.uploaded_file(*id));
                let upload = |file: &protocol::MessageFile| Upload {
                    key: Uuid::now_v7(),
                    name: file.name.clone(),
                    size: Some(file.size),
                    source: None,
                    state: Progress::Ready(file.id),
                    run: None,
                };
                files.map(upload).collect()
            };
            let composer = self.composer((channel, thread), window, cx);
            composer.files.splice(0..0, files);
            composer.card = composer.card.or(card);
            composer.reply = composer.reply.or(reply);
            let newer = composer.input.read(cx).value();
            let both = if newer.trim().is_empty() {
                text
            } else if text.is_empty() {
                newer.to_string()
            } else {
                format!("{text}\n{newer}")
            };
            composer
                .input
                .update(cx, |input, cx| input.set_value(both, window, cx));
            self.keep_draft((channel, thread), cx);
        }
        if !lost.is_empty() {
            lost.retain(|text| !text.is_empty());
            let text = if lost.is_empty() {
                "You are no longer in that conversation."
            } else {
                cx.write_to_clipboard(ClipboardItem::new_string(lost.join("\n")));
                "You are no longer in that conversation. What you wrote is copied: paste it \
                 somewhere else."
            };
            self.show_toast(text, cx);
        }
    }

    /// Writes `text` where the cursor of `place` is; `apart` puts a space before it when one is
    /// missing.
    pub(super) fn add_to_composer(
        &mut self,
        place: Place,
        text: &str,
        apart: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.composer(place, window, cx).input.clone();
        input.update(cx, |input, cx| {
            let before = input.value()[..input.cursor()].chars().next_back();
            let space = apart && before.is_some_and(|c| !c.is_whitespace());
            let text = format!("{}{text}", if space { " " } else { "" });
            input.replace(text, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Asks for files to send from `place`.
    pub(super) fn pick_files(place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            // The window may be gone; nothing to attach to then.
            let _ = this.update_in(cx, |this, window, cx| {
                this.attach_paths(place, &paths, window, cx);
            });
        })
        .detach();
    }

    pub(super) fn attach_paths(
        &mut self,
        place: Place,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = on_disk(paths);
        if files.is_empty() {
            return self.show_toast(NO_FOLDERS, cx);
        }
        self.attach_files(place, files, window, cx);
    }

    fn attach_files(
        &mut self,
        place: Place,
        files: Vec<(String, FileSource)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composer = self.composer(place, window, cx);
        let left = FILES_PER_MESSAGE_MAX.saturating_sub(composer.files.len());
        let over = files.len() > left;
        let mut keys = Vec::new();
        for (name, source) in files.into_iter().take(left) {
            let key = Uuid::now_v7();
            keys.push(key);
            composer.files.push(Upload {
                key,
                name,
                size: None,
                source: Some(source),
                state: Progress::Sending(0),
                run: None,
            });
        }
        let input = composer.input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
        for key in keys {
            self.upload_file(place, key, cx);
        }
        if over {
            let text = format!("A message can carry {FILES_PER_MESSAGE_MAX} files.");
            self.show_toast(text, cx);
        }
        cx.notify();
    }

    fn file(&mut self, place: Place, key: Uuid) -> Option<&mut Upload> {
        let composer = self.chat.as_mut()?.composers.get_mut(&place)?;
        composer.files.iter_mut().find(|file| file.key == key)
    }

    /// Reads file `key` and sends it to the server, where it waits for its message.
    fn upload_file(&mut self, place: Place, key: Uuid, cx: &mut Context<Self>) {
        let Some(file) = self.file(place, key) else {
            return;
        };
        let (name, Some(source)) = (file.name.clone(), file.source.clone()) else {
            return;
        };
        let id = AttachmentId::from_uuid(key);
        let file = NewFile {
            id,
            name: attachment_name(&name),
            source,
        };
        let mut going = self.engine.send_file(AttachTo::Channel(place.0), file);
        let run = cx.spawn(async move |this, cx| {
            while going.sent.changed().await.is_ok() {
                let so_far = *going.sent.borrow_and_update();
                let known = this.update(cx, |this, cx| {
                    if let Some(file) = this.file(place, key) {
                        let part = percent(so_far.bytes, so_far.of);
                        if !matches!(file.state, Progress::Sending(shown) if shown == part) {
                            file.state = Progress::Sending(part);
                            cx.notify();
                        }
                        file.size = so_far.of;
                    }
                });
                if known.is_err() {
                    return;
                }
            }
            let state = match going.done.await {
                Some(Ok(())) => Progress::Ready(id),
                Some(Err(error)) => Progress::Failed(error.to_string()),
                None => Progress::Failed("Loomis was stopped".to_owned()),
            };
            // The window may have closed meanwhile; a file with no message goes away by itself.
            let _ = this.update(cx, |this, cx| {
                if let Some(file) = this.file(place, key) {
                    file.state = state;
                }
                cx.notify();
            });
        });
        if let Some(file) = self.file(place, key) {
            file.state = Progress::Sending(0);
            file.run = Some(run);
        }
        cx.notify();
    }

    /// Takes file `key` off the message, and stops sending it.
    fn take_off(&mut self, place: Place, key: Uuid, cx: &mut Context<Self>) {
        let composers = self.chat.as_mut().map(|chat| &mut chat.composers);
        if let Some(composer) = composers.and_then(|all| all.get_mut(&place)) {
            composer.files.retain_mut(|file| {
                let stays = file.key != key;
                if !stays {
                    file.run = None;
                }
                stays
            });
        }
        cx.notify();
    }

    /// Puts `issue`'s card on the message being written in `place`, or takes it off.
    pub(super) fn attach_card(
        &mut self,
        place: Place,
        issue: Option<IssueId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composer = self.composer(place, window, cx);
        composer.card = issue;
        let input = composer.input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Pictures and files on the clipboard go on the message; text goes where the cursor is.
    fn pasted(
        &mut self,
        place: Place,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let files = on_clipboard(item);
        let any = !files.is_empty();
        if any {
            self.attach_files(place, files, window, cx);
        }
        any
    }

    /// ↑ in an empty composer: this person's last message there, if they may still change it.
    pub(super) fn edit_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = &self.chat else {
            return;
        };
        let mut composers = chat.composers.iter();
        let written = composers.find(|(_, c)| c.input.focus_handle(cx).is_focused(window));
        let side = written.map_or(Side::Log, |(place, _)| side_of(*place));
        let last = {
            let model = self.engine.model();
            let lines = chat.log(side).lines.iter().rev();
            lines.filter_map(|line| line.message()).find(|id| {
                model.message(*id).is_some_and(|message| {
                    message.author == model.me() && !message.deleted && !message.text.is_empty()
                })
            })
        };
        if let Some(last) = last {
            self.edit_message((side, last), window, cx);
        }
    }

    pub(super) fn edit_message(&mut self, spot: Spot, window: &mut Window, cx: &mut Context<Self>) {
        let text = {
            let model = self.engine.model();
            model.message(spot.1).map(|message| message.text.clone())
        };
        let (Some(text), Some(chat)) = (text, &mut self.chat) else {
            return;
        };
        if let Some(edit) = chat.editing.get(&spot) {
            return edit.input.update(cx, |input, cx| input.focus(window, cx));
        }
        let end = text.len();
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .default_value(text)
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.set_selected_range(end..end, cx);
        });
        let events =
            cx.subscribe_in(
                &input,
                window,
                move |this, input, event, window, cx| match event {
                    InputEvent::PressEnter {
                        secondary: false,
                        shift: false,
                    } => this.save_edit(spot, window, cx),
                    InputEvent::Change => {
                        this.mention_typed(input.entity_id(), cx);
                        cx.notify();
                    }
                    _ => {}
                },
            );
        let edit = Edit {
            input,
            _events: events,
        };
        chat.editing.insert(spot, edit);
        let log = chat.log(spot.0);
        let at = log.lines.iter().position(|l| l.message() == Some(spot.1));
        if let Some(at) = at.filter(|_| !log.at_end()) {
            log.scroll.scroll_to_reveal_item(at);
        }
        cx.notify();
    }

    fn save_edit(&mut self, spot: Spot, window: &mut Window, cx: &mut Context<Self>) {
        let edit = self.chat.as_ref().and_then(|chat| chat.editing.get(&spot));
        let Some(raw) = edit.map(|edit| edit.input.read(cx).value().to_string()) else {
            return;
        };
        let op = {
            let model = self.engine.model();
            let Some(message) = model.message(spot.1) else {
                return;
            };
            let carries =
                !message.files.is_empty() || message.card.is_some() || message.shared.is_some();
            message_text(&raw, carries).map(|text| {
                (text != message.text).then(|| Op::EditMessage {
                    id: spot.1,
                    text: text.to_owned(),
                    mentions: mentioned(&model, message.channel, text),
                })
            })
        };
        match op {
            Ok(op) => {
                self.edit(op.into_iter().collect(), cx);
            }
            Err(domain::DomainError::EmptyMessage) => {
                return self.show_toast("Write something, or delete the message instead.", cx);
            }
            Err(_) => return self.show_toast(too_long(), cx),
        }
        self.end_edit(spot, window, cx);
    }

    /// True if a message on the screen was being changed; it stays as it was.
    pub(super) fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let spot = self.chat.as_ref().and_then(|chat| {
            let shown = |(side, id): Spot| {
                let mut lines = chat.log(side).lines.iter();
                self.on_screen(side, window) && lines.any(|line| line.message() == Some(id))
            };
            let here = |edit: &Edit| edit.input.focus_handle(cx).is_focused(window);
            // A thread or the details lying over the messages close first.
            let aside = chat.thread.is_some() || self.details_shown(window);
            let under = aside && self.room(window).floats;
            let edits = (chat.editing.iter())
                .filter(|(spot, _)| shown(**spot))
                .filter(|(spot, edit)| spot.0 == Side::Thread || !under || here(edit));
            let edit = edits.max_by_key(|(_, edit)| here(edit));
            edit.map(|(spot, _)| *spot)
        });
        let Some(spot) = spot else {
            return false;
        };
        let edit = self.chat.as_ref().and_then(|chat| chat.editing.get(&spot));
        let text = edit.map(|edit| edit.input.read(cx).value());
        let was = self
            .engine
            .model()
            .message(spot.1)
            .map(|message| message.text.clone());
        let changed = was.is_some_and(|was| text.is_some_and(|text| *text != *was));
        if changed {
            let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.end_edit(spot, window, cx);
            };
            unsaved::ask("your changes to this message", yes, window, cx);
        } else {
            self.end_edit(spot, window, cx);
        }
        true
    }

    fn end_edit(&mut self, spot: Spot, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = &mut self.chat {
            chat.editing.remove(&spot);
        }
        self.write_message(spot.0, window, cx);
    }

    /// Something else opens: the messages being changed stay so only where the text differs.
    pub(super) fn close_idle_edits(&mut self, cx: &gpui_kit::App) {
        let model = self.engine.model();
        if let Some(chat) = &mut self.chat {
            chat.editing.retain(|(_, id), edit| {
                let text = edit.input.read(cx).value();
                (model.message(*id)).is_some_and(|message| *text != *message.text)
            });
        }
    }

    /// Whether this person may write in `place`, and whether they have to join its channel first.
    pub(super) fn writes(&self, (channel, thread): Place) -> Option<(bool, bool)> {
        let model = self.engine.model();
        let (actor, room) = (model.actor(None)?, model.room(channel)?);
        let join = joins(&actor, room, thread.is_some());
        Some((domain::can_post(&actor, room), join))
    }

    fn cannot_write(&self, channel: ChannelId) -> SharedString {
        let model = self.engine.model();
        let quiet = model.time_out(model.me());
        if let Some((row, until)) = quiet.and_then(|row| row.until_ms.map(|until| (row, until))) {
            let why = format!("You can\u{2019}t write until {}.", moment(until));
            return if row.reason.is_empty() {
                why.into()
            } else {
                format!("{why} \u{201c}{}\u{201d}", row.reason).into()
            };
        }
        if model.room(channel).is_some_and(|room| !room.writes) {
            "Only chosen people can write here.".into()
        } else {
            "You can read this channel but not write in it.".into()
        }
    }

    /// The composer under `side`, or why this person cannot write there.
    pub(super) fn writing(
        &mut self,
        side: Side,
        tight: bool,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let place = self.writing_place(side)?;
        let (post, join) = self.writes(place)?;
        if join {
            let name = {
                let model = self.engine.model();
                channel_title(&model, model.channel(place.0)?)
            };
            return Some(join_bar(place.0, &name, p, cx));
        }
        if !post {
            return Some(bar(self.cannot_write(place.0), p));
        }
        self.composer(place, window, cx);
        if let Some(strip) = spoken::strip(self, place, p, cx) {
            return Some(framed(strip, &tokens::page(p.mode)));
        }
        let said = self.mention_said(window, cx);
        let composer = self.chat.as_ref()?.composers.get(&place)?;
        let card = {
            let model = self.engine.model();
            let issue = composer.card.and_then(|id| model.issue(id));
            issue.map(|issue| (issue_key(&model, issue), issue.title.clone()))
        };
        let offline = self.engine.watch().borrow().connection != Connection::Online;
        let input = composer.input.clone();
        let text = input.read(cx).value();
        let state = State {
            blank: text.trim().is_empty() && composer.files.is_empty() && card.is_none(),
            empty: text.is_empty(),
            focused: input.focus_handle(cx).is_focused(window),
            offline,
            tight: tight || side == Side::Thread,
            label: mention::label(composer.hint.clone(), input.entity_id(), said.as_ref()),
            send: composer.send.clone(),
        };
        let key = SharedString::from(format!("chat-composer-{}", side.name()));
        let answers = composer.reply.map(|reply| {
            let model = self.engine.model();
            let slots = self.chat.as_ref().map(|chat| &chat.slots);
            let first = slots.map(|slots| message::replied_to(&model, slots, reply.to));
            let mine = model.message(reply.to).map(|m| m.author) == Some(model.me());
            (reply, first.unwrap_or(Original::Deleted), mine)
        });
        let unknown = answers.as_ref().and_then(|(_, first, _)| match first {
            Original::Unknown(id) => Some(*id),
            _ => None,
        });
        let holds = composer.bar.clone();
        let quiet = quiet_reader(&self.engine.model(), place.0);
        let drawn = {
            let page = tokens::page(p.mode);
            let waits = super::later::waiting_line(self, place, p, cx);
            let answers = answers
                .map(|(reply, first, mine)| reply_bar(place, (reply, &first, mine), &holds, p, cx));
            let format = marks::bar(&input, p, window, cx);
            let files = composer.files.iter();
            let files: Vec<_> = files.map(|file| chip(place, file, p, cx)).collect();
            let card = card.map(|card| card_chip(place, card, p, cx));
            let glow = BoxShadow::new(px(0.), px(0.), tokens::FOCUS_RING.opacity(0.15).into())
                .spread_radius(px(3.));
            let field = field(place, side, &input, &state, &page, cx);
            let quiet = quiet.map(|words| quiet_line(words, p));
            div()
                .flex_none()
                .px(px(16.))
                .pb(px(16.))
                .children(quiet)
                .children(waits)
                .child(
                    div()
                        .debug_selector(move || key.to_string())
                        .rounded(px(14.))
                        .border_1()
                        .border_color(if state.focused { page.acc } else { page.b2 })
                        .bg(page.card)
                        .when(state.focused, |card| card.shadow(vec![glow]))
                        .children(answers)
                        .when(!files.is_empty() || card.is_some(), |column| {
                            column.child(
                                div()
                                    .pt(px(10.))
                                    .px(px(10.))
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(8.))
                                    .children(card)
                                    .children(files),
                            )
                        })
                        .child(field)
                        .child(tools(place, side, &state, p, cx))
                        .children(format),
                )
        };
        if let Some(id) = unknown {
            self.ask_original(id, cx);
        }
        Some(drawn.into_any_element())
    }
}

pub(super) const fn side_of((_, thread): Place) -> Side {
    if thread.is_some() {
        Side::Thread
    } else {
        Side::Log
    }
}

/// How a composer is drawn now.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent state of the composer"
)]
struct State {
    blank: bool,
    empty: bool,
    focused: bool,
    offline: bool,
    tight: bool,
    label: SharedString,
    send: FocusHandle,
}

/// That the other person of a direct conversation is not to be disturbed, and until when.
fn quiet_reader(model: &client::Model, channel: ChannelId) -> Option<String> {
    let shown = model.status(model.direct_with(channel)?);
    (shown.presence == Presence::DoNotDisturb).then(|| status::words(&shown))
}

/// Said before one writes: nothing will sound over there.
fn quiet_line(words: String, p: &Palette) -> impl IntoElement + use<> {
    let page = tokens::page(p.mode);
    let label = format!("{words}. Your message waits in their Inbox without a sound.");
    let line = div()
        .id("chat-quiet")
        .debug_selector(|| "chat-quiet".to_owned())
        .role(Role::Status)
        .aria_label(label)
        .px(px(4.))
        .pb(px(8.))
        .flex()
        .items_center()
        .gap(px(7.))
        .text_size(px(12.5))
        .child(ui::sign(Presence::DoNotDisturb, 11., p.mode))
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(words),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(page.mu)
                .child("Your message waits without a sound."),
        );
    motion::enter("chat-quiet-in", line, gpui_kit::Styled::opacity)
}

/// "Replying to Aisha", whether she is told, and a cross that gives the reply up.
fn reply_bar(
    place: Place,
    (reply, first, mine): (Reply, &Original, bool),
    holds: &FocusHandle,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let page = tokens::page(p.mode);
    let side = side_of(place).name();
    let words = div().flex_1().min_w_0().flex().items_center().gap(px(6.));
    let words = match first {
        Original::Here { who, text, .. } => words
            .child(div().flex_none().child("Replying to"))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(page.tx)
                    .child(who.name.clone()),
            )
            .child(div().min_w_0().truncate().child(text.clone())),
        Original::Deleted => words.child(
            div()
                .min_w_0()
                .truncate()
                .child("That message was deleted. Yours goes out as a message of its own."),
        ),
        Original::Unknown(_) => words.child("Replying to a message"),
    };
    let label = match first {
        Original::Here { who, .. } => format!("Replying to {}", who.name),
        _ => "Replying to a message".to_owned(),
    };
    let told = match first {
        Original::Here { who, .. } if !mine => {
            Some(tells(place, who.first(), !reply.quiet, &page, cx))
        }
        _ => None,
    };
    let row = div()
        .id(SharedString::from(format!("chat-replying-{side}")))
        .debug_selector(move || format!("chat-replying-{side}"))
        .role(Role::Group)
        .aria_label(label)
        .track_focus(holds)
        .h(px(36.))
        .pl(px(14.))
        .pr(px(6.))
        .flex()
        .items_center()
        .gap(px(8.))
        .border_b_1()
        .border_color(page.b1)
        .text_size(px(12.5))
        .text_color(page.mu)
        .child(ui::icon(Icon::Reply, 13., page.mu))
        .child(words)
        .children(told)
        .child(
            tool(
                SharedString::from(format!("chat-no-reply-{side}")),
                "Do not reply, Esc",
                (Icon::Remove, 14.),
                p,
                move |this, window, cx| this.cancel_reply(place, window, cx),
                cx,
            )
            .size(px(26.)),
        );
    motion::enter(
        SharedString::from(format!("chat-replying-in-{side}")),
        row,
        gpui_kit::Styled::opacity,
    )
}

/// "@ On": whether whoever wrote the first message is told.
fn tells(
    place: Place,
    name: &str,
    on: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<Div> {
    let hov = page.hov;
    let side = side_of(place).name();
    div()
        .id(SharedString::from(format!("chat-tells-{side}")))
        .debug_selector(move || format!("chat-tells-{side}"))
        .role(Role::Switch)
        .aria_label(format!("Tell {name} about this reply"))
        .aria_toggled(Toggled::from(on))
        .tab_index(0)
        .flex_none()
        .h(px(24.))
        .px(px(8.))
        .rounded(px(7.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .font_weight(FontWeight::MEDIUM)
        .text_color(if on { page.acc } else { page.mu })
        .clickable()
        .hover(move |part| part.bg(hov))
        .focus_visible(|part| part.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| this.turn_quiet(place, cx)))
        .child(if on { "@ On" } else { "@ Off" })
}

fn field(
    place: Place,
    side: Side,
    input: &Entity<TextareaState>,
    state: &State,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let this = cx.weak_entity();
    div()
        .key_context(if state.empty { EMPTY } else { WRITES })
        .debug_selector(move || format!("chat-input-{}", side.name()))
        .pt(px(12.))
        .px(px(14.))
        .pb(px(6.))
        .child(
            marks::area(input, page)
                .aria_label(state.label.clone())
                .on_paste(move |item, window, cx| {
                    // The window may be on its way out; nothing takes the paste then.
                    this.update(cx, |this, cx| this.pasted(place, item, window, cx))
                        .unwrap_or(false)
                }),
        )
}

/// Attach, Mention, Task and Emoji, then Send.
fn tools(place: Place, side: Side, state: &State, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let id = |part: &str| SharedString::from(format!("chat-{part}-{}", side.name()));
    let hint = if state.offline {
        "Offline: messages go out when you are back"
    } else {
        "Enter to send, Shift Enter for a new line"
    };
    div()
        .px(px(8.))
        .pb(px(8.))
        .flex()
        .items_center()
        .gap(px(2.))
        .child(tool(
            id("attach"),
            "Attach",
            (Icon::Attach, 16.),
            p,
            move |this, window, cx| this.open_chat_menu(Kind::Attach(side), None, window, cx),
            cx,
        ))
        .child(tool(
            id("mention"),
            "Mention someone",
            (Icon::AtSign, 16.),
            p,
            move |this, window, cx| this.add_to_composer(place, "@", true, window, cx),
            cx,
        ))
        .child(tool(
            id("link-task"),
            "Link a task",
            (Icon::Check, 16.),
            p,
            move |this, window, cx| this.add_to_composer(place, "#", true, window, cx),
            cx,
        ))
        .child(tool(
            id("write-emoji"),
            "Emoji",
            (Icon::Emoji, 16.),
            p,
            move |this, window, cx| this.open_chat_menu(Kind::Write(side), None, window, cx),
            cx,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pr(px(8.))
                .flex()
                .justify_end()
                .when(!state.tight || state.offline, |row| {
                    row.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(page.mu)
                            .child(hint),
                    )
                }),
        )
        // With nothing written there is nothing to send later, but something to say.
        .when(state.blank, |row| row.child(spoken::begin(place, p, cx)))
        .when(!state.blank, |row| row.child(
            tool(
                id("later"),
                "Send later",
                (Icon::Clock, 16.),
                p,
                move |this, window, cx| this.ask_to_send_later(place, window, cx),
                cx,
            )
            .mr(px(4.)),
        ))
        .child(send_button(place, side, state, p, cx))
}

fn send_button(
    place: Place,
    side: Side,
    state: &State,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Button {
    let page = tokens::page(p.mode);
    let id = match side {
        Side::Log => "chat-send",
        Side::Thread => "chat-send-reply",
    };
    ui::primary(id, "Send, Enter", &state.send, p)
        .w(px(34.))
        .h(px(32.))
        .p_0()
        .rounded(px(9.))
        // The kit keeps these over its disabled look; the design only fades it.
        .bg(page.pri)
        .text_color(page.onpri)
        .disabled(state.blank)
        .when(state.blank, |button| button.opacity(0.35))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.send_message(place, window, cx);
            this.write_message(side, window, cx);
        }))
        .child(ui::icon(Icon::SendUp, 16., page.onpri))
}

/// A box for something that goes with the message, with a cross that takes it off.
fn chip_box(label: String, page: &PageColors) -> gpui_kit::Stateful<Div> {
    div()
        .id(SharedString::from(label.clone()))
        .role(Role::Group)
        .aria_label(label)
        .max_w(px(260.))
        .h(px(44.))
        .pl(px(8.))
        .pr(px(6.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b1)
        .bg(page.soft)
        .flex()
        .items_center()
        .gap(px(9.))
}

fn two_lines(name: String, line: String, ink: gpui_kit::Rgba, page: &PageColors) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .line_height(relative(1.35))
        .child(
            div()
                .truncate()
                .text_size(px(12.5))
                .text_color(page.tx)
                .child(name),
        )
        .child(
            div()
                .truncate()
                .text_size(px(11.5))
                .text_color(ink)
                .child(line),
        )
}

fn chip(place: Place, file: &Upload, p: &Palette, cx: &mut Context<Workspace>) -> AnyElement {
    let page = tokens::page(p.mode);
    let (key, name) = (file.key, file.name.clone());
    let size = file.size.map(size_text);
    let (line, ink) = match &file.state {
        Progress::Sending(0) => ("Uploading…".to_owned(), page.mu),
        Progress::Sending(percent) => (format!("Uploading, {percent}%"), page.mu),
        Progress::Ready(_) => (size.unwrap_or_default(), page.mu),
        Progress::Failed(reason) => (format!("Not sent: {reason}"), page.bad_fg),
    };
    let tile = match file.state {
        Progress::Sending(_) => div()
            .size(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(super::menus::spinner(&page))
            .into_any_element(),
        _ => message::file_tile(&name, 28., 7., &page).into_any_element(),
    };
    chip_box(format!("{name}, {line}"), &page)
        .debug_selector(|| "chat-upload".to_owned())
        .child(tile)
        .child(two_lines(name.clone(), line, ink, &page))
        .when(matches!(file.state, Progress::Failed(_)), |chip| {
            chip.child(
                tool(
                    SharedString::from(format!("chat-again-{key}")),
                    format!("Send {name} again"),
                    (Icon::Reset, 13.),
                    p,
                    move |this, _, cx| this.upload_file(place, key, cx),
                    cx,
                )
                .size(px(24.)),
            )
        })
        .child(
            tool(
                SharedString::from(format!("chat-off-{key}")),
                format!("Remove {name}"),
                (Icon::Remove, 14.),
                p,
                move |this, _, cx| this.take_off(place, key, cx),
                cx,
            )
            .size(px(24.)),
        )
        .into_any_element()
}

fn card_chip(
    place: Place,
    (key, title): (String, String),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    chip_box(format!("Task {key}, {title}"), &page)
        .debug_selector(|| "chat-card-chip".to_owned())
        .child(
            div()
                .size(px(28.))
                .flex_none()
                .rounded(px(7.))
                .bg(page.info_bg)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(Icon::OpenTask, 14., page.info_fg)),
        )
        .child(two_lines(title, key.clone(), page.mu, &page))
        .child(
            tool(
                SharedString::from(format!("chat-off-{key}")),
                format!("Remove {key}"),
                (Icon::Remove, 14.),
                p,
                move |this, window, cx| this.attach_card(place, None, window, cx),
                cx,
            )
            .size(px(24.)),
        )
        .into_any_element()
}

/// The field in place of a message's text while it is being changed.
pub(super) fn editor(
    spot: Spot,
    input: &Entity<TextareaState>,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let focused = input.focus_handle(cx).is_focused(window);
    div()
        .key_context(WRITES)
        .debug_selector(|| "chat-edit".to_owned())
        .rounded(px(10.))
        .border_1()
        .border_color(if focused { page.acc } else { page.b2 })
        .bg(page.card)
        .pl(px(12.))
        .pr(px(6.))
        .py(px(4.))
        .flex()
        .items_end()
        .gap(px(6.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .py(px(5.))
                .child(marks::area(input, &page).aria_label("Edit message")),
        )
        .children(marks::bar(input, p, window, cx))
        .child(
            kit::primary(
                format!("chat-edit-save-{}-{}", spot.0.name(), spot.1),
                "Save, Enter",
                &page,
                move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
                    this.save_edit(spot, window, cx);
                },
                cx,
            )
            .h(px(28.))
            .mb(px(2.))
            .px(px(10.))
            .rounded(px(8.))
            .text_size(px(12.5))
            .child("Save"),
        )
}

/// What stands where the composer would.
fn bar(text: impl Into<SharedString>, p: &Palette) -> AnyElement {
    let text = text.into();
    let page = tokens::page(p.mode);
    div()
        .flex_none()
        .px(px(16.))
        .pb(px(16.))
        .child(
            div()
                .id("chat-cannot-write-text")
                .role(Role::Label)
                .aria_label(text.clone())
                .min_h(px(46.))
                .px(px(14.))
                .py(px(10.))
                .rounded(px(14.))
                .border_1()
                .border_color(page.b1)
                .bg(page.soft)
                .flex()
                .items_center()
                .text_size(px(13.))
                .text_color(page.mu)
                .child(text),
        )
        .into_any_element()
}

/// `strip` in the composer's place, framed as it is.
fn framed(strip: impl IntoElement, page: &PageColors) -> AnyElement {
    let card = div()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .child(strip);
    let bar = div().flex_none().px(px(16.)).pb(px(16.)).child(card);
    bar.into_any_element()
}

/// Under a public channel this person is not in.
fn join_bar(
    channel: ChannelId,
    name: &str,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let text = format!("You are looking at #{name}. Join to write and to follow what is new.");
    let page = tokens::page(p.mode);
    let join = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.join_channel(channel, cx);
        this.write_message(Side::Log, window, cx);
    };
    div()
        .flex_none()
        .px(px(16.))
        .pb(px(16.))
        .child(
            div()
                .min_h(px(56.))
                .pl(px(14.))
                .pr(px(9.))
                .py(px(9.))
                .rounded(px(14.))
                .border_1()
                .border_color(page.b2)
                .bg(page.card)
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.))
                        .text_color(page.tx2)
                        .child(text),
                )
                .child(
                    kit::primary("chat-join", format!("Join #{name}"), &page, join, cx)
                        .child("Join channel"),
                ),
        )
        .into_any_element()
}
