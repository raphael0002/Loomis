//! Chats, one of them, and the people to write to.
use std::{cmp::Reverse, collections::HashMap, sync::Arc};

use client::{Delivery, format};
use domain::{
    ChannelId, ChannelKind, MESSAGE_EMOJI, MembershipStatus, MessageId, Room, SHOUT_ASKS_ABOVE,
    Shout, UserId, Writers, can_create_channel, can_delete_message, can_edit_message,
    can_manage_channel, can_mark_message, can_open_direct, can_post, can_shout, mention_handle,
};
use protocol::{
    ChannelRow, MemberRow, MessageEvent, MessageFile, MessageRow, MessageScope, SharedMessage,
};

use super::View;
use crate::{
    mentions::{Named, first_name, to_names},
    message::{
        Chat, ChatData, ChatsData, Colleague, EmojiCount, File, Kept, KeptData, LastWord, Message,
        Person, Place, Quote, Reacted, Replied, RepliedState, ShoutSize, Voice, WhoWrites,
    },
    rich::Text,
};

/// How a direct channel is called whose other person left.
const LEFT: &str = "Former member";

impl View<'_> {
    pub(super) fn chats(&self) -> ChatsData {
        let mut chats: Vec<_> = self
            .model
            .channels()
            .into_iter()
            .chain(self.model.directs().into_iter().map(|(row, _)| row))
            .map(|row| (row.created_ms, self.chat(row)))
            .collect();
        chats.sort_by_key(|(made, chat)| {
            let last = chat.last.as_ref().map(|last| last.created_ms);
            Reverse((last.unwrap_or(*made), chat.id))
        });
        ChatsData {
            chats: chats.into_iter().map(|(_, chat)| chat).collect(),
            people: self.colleagues(),
            can_create: self
                .model
                .actor(None)
                .is_some_and(|me| can_create_channel(&me, ChannelKind::Private)),
            voice: self.model.voice_offered(),
            saved: self.model.saved_messages().len(),
            waiting: self.model.scheduled_messages().len() + self.model.reminders().len(),
            groups: self.kin(),
        }
    }

    pub(super) fn chat(&self, row: &ChannelRow) -> Chat {
        let last = self.last.get_or_init(|| self.model.last_messages());
        let other = self.model.direct_with(row.id);
        let unread = self.unread_chats().get(&row.id);
        let room = self.model.room(row.id).filter(|_| !row.archived);
        let me = self.model.actor(None);
        Chat {
            id: row.id,
            kind: row.kind,
            name: self.chat_name(row),
            topic: row.topic.clone(),
            person: other.and_then(|user| self.person(user)),
            status: other.map(|user| self.model.status(user).into()),
            people: self.model.channel_members(row.id).len(),
            last: last.get(&row.id).map(|message| LastWord {
                author: if row.kind == ChannelKind::Direct {
                    String::new()
                } else {
                    self.first(message.author)
                },
                mine: message.author == self.model.me(),
                text: if message.call.is_some() {
                    short_call(&self.said(message))
                } else {
                    self.said(message)
                },
                created_ms: message.created_ms,
            }),
            unread: unread.map_or(0, |unread| unread.messages.max(unread.to_me)),
            notify: self.model.channel_notify(row.id),
            muted_until: self.model.muted_until(row.id),
            quiet: self.model.is_quiet(row.id),
            rings: self.model.channel_rings(row.id),
            calls: self.model.has_calls(row.id),
            voice: row.voice,
            in_call: self
                .seats(row.id)
                .into_iter()
                .map(|seat| seat.person)
                .collect(),
            draft: self.model.has_draft(row.id),
            joined: room.is_some_and(|room| room.member),
            can_post: me.zip(room).is_some_and(|(me, room)| can_post(&me, room)),
        }
    }

    pub(crate) fn unread_chats(&self) -> &HashMap<domain::ChannelId, client::Unread> {
        self.unread.get_or_init(|| self.model.unread_channels())
    }

    pub(super) fn chat_name(&self, row: &ChannelRow) -> String {
        if row.kind != ChannelKind::Direct {
            return row.name.clone();
        }
        let other = self.model.direct_with(row.id);
        let other = other.and_then(|user| self.model.member(user));
        other.map_or(LEFT, |member| &member.name).to_owned()
    }

    pub(super) fn first(&self, user: UserId) -> String {
        let member = self.model.member(user);
        first_name(member.map_or(LEFT, |member| &member.name)).to_owned()
    }

    /// Whom this person may write to, by name.
    fn colleagues(&self) -> Vec<Colleague> {
        let Some(me) = self.model.actor(None) else {
            return Vec::new();
        };
        let mut people: Vec<_> = self
            .model
            .members()
            .filter(|member| {
                let direct = domain::direct_channel(me.user, member.user);
                let writes = self.model.channel(direct).is_some()
                    && member.status == MembershipStatus::Active;
                member.user != me.user
                    && (writes || can_open_direct(&me, member.user, member.status))
            })
            .filter_map(|member| self.colleague(member))
            .collect();
        people.sort_by(|a, b| by_name(&a.person, &b.person));
        people
    }

    pub(super) fn colleague(&self, member: &MemberRow) -> Option<Colleague> {
        let role = self.model.role_of(member).map(|role| role.name.as_str());
        let title = Some(member.title.as_str()).filter(|title| !title.is_empty());
        Some(Colleague {
            person: self.person(member.user)?,
            role: title.or(role).unwrap_or_default().to_owned(),
            status: self.model.status(member.user).into(),
            guest: self.model.held(member).kind.guest(),
        })
    }

    /// People to write to with `query` in their name, title or role.
    pub(super) fn found_people(&self, query: &str) -> Vec<Colleague> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let mut people = self.colleagues();
        people.retain(|one| {
            let name = one.person.name.to_lowercase();
            name.contains(&query) || one.role.to_lowercase().contains(&query)
        });
        people
    }

    pub(super) fn chat_data(
        &self,
        channel: domain::ChannelId,
        thread: Option<MessageId>,
    ) -> Option<ChatData> {
        let row = self.model.channel(channel)?;
        let place = self.model.room(channel)?;
        let root = thread.and_then(|root| self.model.message(root));
        let gone = thread.is_some_and(|root| self.model.is_absent(root)) && root.is_none();
        if gone || root.is_some_and(|root| root.channel != channel) {
            return None;
        }
        let (scope, messages) = match thread {
            Some(root) => (MessageScope::Thread { root }, self.model.thread(root)),
            None => (
                MessageScope::Channel { channel },
                self.model.messages(channel),
            ),
        };
        let me = self.model.actor(None).filter(|_| !row.archived);
        let new = self.model.first_unread(channel);
        let typing = self.model.typing(channel, thread, client::now_ms());
        let pins = self.model.pins(channel);
        Some(ChatData {
            chosen: row.writers == Writers::Chosen,
            writers: self.who_writes(row, place),
            pins: pins.len(),
            pin: pins.first().map(|row| self.said(row)),
            news: match thread {
                Some(thread) => self.model.unread_answers(thread).len(),
                None => new.map_or(0, |first| self.new_since(first)),
            },
            first_new: new.map(|first| first.id),
            shout: me
                .as_ref()
                .filter(|me| can_shout(me, place))
                .map(|_| self.shout_size(channel)),
            chat: self.chat(row),
            thread,
            root: root.map(|root| self.message(root, place, row.archived)),
            messages: messages
                .into_iter()
                .map(|message| self.message(message, place, row.archived))
                .collect(),
            loaded: self.model.is_loaded(&scope),
            older: self.model.has_older_messages(&scope),
            typing: typing.into_iter().map(|user| self.first(user)).collect(),
            people: self.people(self.model.channel_readers(channel)),
            can_post: me.is_some_and(|me| can_post(&me, place)),
            waiting: self.waiting_here(channel, thread),
            // They wait beside the model.
            going: Vec::new(),
        })
    }

    fn people(&self, users: Vec<UserId>) -> Vec<Person> {
        let people = users.into_iter().filter_map(|user| self.person(user));
        let mut people: Vec<_> = people.collect();
        people.sort_by(by_name);
        people
    }

    /// How many messages of others stand in a channel from `first` on.
    fn new_since(&self, first: &MessageRow) -> usize {
        let messages = self.model.messages(first.channel).into_iter();
        messages
            .filter(|row| row.number >= first.number && row.author != self.model.me())
            .filter(|row| !row.deleted && row.event.is_none())
            .count()
    }

    /// Who writes in `row`, for someone who may change that.
    pub(super) fn who_writes(&self, row: &ChannelRow, room: Room) -> Option<WhoWrites> {
        let me = self.model.actor(None)?;
        can_manage_channel(&me, room, row.creator).then(|| WhoWrites {
            everyone: row.writers == Writers::Everyone,
            people: self.model.chosen_writers(row.id),
            members: self.people(self.model.channel_members(row.id)),
        })
    }

    fn shout_size(&self, channel: ChannelId) -> ShoutSize {
        let mut others = self.model.channel_members(channel);
        others.retain(|user| *user != self.model.me());
        ShoutSize {
            everyone: others.len(),
            here: others
                .iter()
                .filter(|user| Shout::Here.reaches(self.model.presence(**user)))
                .count(),
            asks_above: SHOUT_ASKS_ABOVE,
        }
    }

    /// The pinned messages of a channel, the last pinned first.
    pub(super) fn pins(&self, channel: ChannelId) -> Option<KeptData> {
        self.model.channel(channel)?;
        let pins = self.model.pins(channel).into_iter();
        Some(KeptData {
            channel: Some(channel),
            items: pins.filter_map(|row| self.kept(row)).collect(),
            waiting: Vec::new(),
            reminders: Vec::new(),
        })
    }

    /// What this person keeps for later. One that is not here yet is being asked for.
    pub(super) fn saved(&self) -> KeptData {
        let saved = self.model.saved_messages().into_iter();
        let rows = saved.filter_map(|saved| self.model.message(saved.message));
        KeptData {
            channel: None,
            items: rows.filter_map(|row| self.kept(row)).collect(),
            waiting: self.waiting(),
            reminders: self.reminders(),
        }
    }

    pub(super) fn kept(&self, row: &MessageRow) -> Option<Kept> {
        let channel = self.model.channel(row.channel)?;
        let room = self.model.room(row.channel)?;
        Some(Kept {
            message: self.message(row, room, channel.archived),
            place: self.place(channel, row.thread, row.id),
        })
    }

    pub(crate) fn place(
        &self,
        channel: &ChannelRow,
        thread: Option<MessageId>,
        message: MessageId,
    ) -> Place {
        Place {
            channel: channel.id,
            name: self.chat_name(channel),
            thread,
            message: Some(message),
        }
    }

    fn message(&self, row: &MessageRow, room: Room, archived: bool) -> Message {
        let live = !row.deleted && row.event.is_none();
        let me = self.model.actor(None).filter(|_| !row.deleted && !archived);
        let may = |rule: fn(&domain::Actor, Room) -> bool| {
            live && me.as_ref().is_some_and(|me| rule(me, room))
        };
        let (text, mentions) = self.shown_text(&row.text, &row.mentions);
        let mut reactions: Vec<_> = row
            .reactions
            .iter()
            .map(|reaction| EmojiCount {
                emoji: reaction.emoji.clone(),
                count: reaction.users.len(),
                mine: reaction.users.contains(&self.model.me()),
            })
            .collect();
        reactions.sort_by_key(|reaction| {
            let mut known = MESSAGE_EMOJI.iter();
            let place = known.position(|emoji| *emoji == reaction.emoji);
            // The others stay in the order they came.
            place.unwrap_or(MESSAGE_EMOJI.len())
        });
        Message {
            id: row.id,
            author: self.person(row.author),
            mine: row.author == self.model.me(),
            text,
            mentions,
            body: self.text(row).blocks.clone(),
            said: self.said(row),
            large: format::only_emoji(&self.smiling(&row.text)),
            event: row.event.map(|event| self.happened(row, event)),
            call: self.call_line(row),
            reply: self.reply(row),
            shared: row.shared.as_ref().map(|shared| self.quote(shared)),
            created_ms: row.created_ms,
            edited: row.edited_ms.is_some(),
            deleted: row.deleted,
            decided: row.decided.is_some(),
            pinned: row.pinned.is_some(),
            saved: self.model.is_saved(row.id),
            remind_ms: self.model.reminder(row.id),
            sending: self.model.delivery(row) == Delivery::Sending,
            task: row.card.and_then(|card| self.known(card)),
            poll: self.poll(row, me.as_ref().map(|me| (me, room))),
            files: files(&row.files),
            reactions,
            replies: row.replies,
            can_edit: live
                && row.poll.is_none()
                && me
                    .as_ref()
                    .is_some_and(|me| can_edit_message(me, room, row.author)),
            can_delete: row.event != Some(MessageEvent::Call)
                && me
                    .as_ref()
                    .is_some_and(|me| can_delete_message(me, room, row.author)),
            can_answer: may(can_post),
            can_mark: may(can_mark_message),
            can_forward: self.passes_on(row).is_some(),
        }
    }

    /// Which message goes along when `row` is forwarded. A forward without words of its own is
    /// its original, for whoever may still read that.
    pub(crate) fn passes_on(&self, row: &MessageRow) -> Option<MessageId> {
        if row.deleted || row.event.is_some() {
            return None;
        }
        let Some(shared) = row.shared.as_ref().filter(|_| row.text.is_empty()) else {
            return Some(row.id);
        };
        let deleted = self.model.message(shared.id).is_some_and(|row| row.deleted);
        let there = self.model.channel(shared.channel).is_some() && !deleted;
        there.then_some(shared.id)
    }

    /// What an event says: "Ravi pinned a message".
    fn happened(&self, row: &MessageRow, event: MessageEvent) -> String {
        match event {
            MessageEvent::Pin if row.author == self.model.me() => "You pinned a message".into(),
            MessageEvent::Pin => format!("{} pinned a message", self.first(row.author)),
            // A call, for screens that show none; or from a newer version: what the server says.
            MessageEvent::Call | MessageEvent::Unknown => row.text.clone(),
        }
    }

    fn reply(&self, row: &MessageRow) -> Option<Replied> {
        let id = row.reply_to?;
        let (state, to) = match self.model.replied(row) {
            client::Replied::None => return None,
            client::Replied::Here(to) => (RepliedState::Here, Some(to)),
            client::Replied::Deleted => (RepliedState::Deleted, None),
            client::Replied::Unknown => (RepliedState::Loading, None),
        };
        Some(Replied {
            id,
            state,
            author: to.and_then(|to| self.person(to.author)),
            text: to.map_or_else(String::new, |to| self.replied_to(to)),
        })
    }

    fn replied_to(&self, row: &MessageRow) -> String {
        let spoken = row.files.iter().any(|file| file.voice.is_some());
        if spoken || row.files.is_empty() || !self.text(row).line.is_empty() {
            return self.said(row);
        }
        let pictures = row.files.iter().all(|file| file.mime.starts_with("image/"));
        if pictures { "Photo" } else { "File" }.into()
    }

    fn quote(&self, shared: &SharedMessage) -> Quote {
        let author = self.model.member(shared.author);
        let place = self.model.channel(shared.channel).map(|channel| {
            let original = self.model.message(shared.id);
            self.place(channel, original.and_then(|row| row.thread), shared.id)
        });
        Quote {
            id: shared.id,
            author: author.map_or(LEFT, |member| &member.name).to_owned(),
            text: self.shown_text(&shared.text, &[]).0,
            body: self.read(&shared.text, &[], false).blocks.clone(),
            created_ms: shared.created_ms,
            files: files(&shared.files),
            place,
        }
    }

    /// Who answered `row` with what, the most used emoji first.
    pub(crate) fn reacted(&self, row: &MessageRow) -> Vec<Reacted> {
        let reactions = row.reactions.iter().map(|reaction| Reacted {
            emoji: reaction.emoji.clone(),
            people: self.people(reaction.users.clone()),
        });
        let mut reactions: Vec<_> = reactions.collect();
        reactions.sort_by_key(|reaction| Reverse(reaction.people.len()));
        reactions
    }

    pub(super) fn read(&self, text: &str, mentions: &[UserId], shout: bool) -> Arc<Text> {
        self.texts.read(
            text,
            shout,
            self.model.me(),
            |handle| {
                let user = self.whom(handle, mentions)?;
                Some((user, self.named(user)?.name))
            },
            |key| self.model.issue_by_key(key),
        )
    }

    /// The text of `row` as the app draws it.
    pub(super) fn text(&self, row: &MessageRow) -> Arc<Text> {
        self.read(&row.text, &row.mentions, row.shout.is_some())
    }

    /// `user` as a message's text names them.
    pub(crate) fn named(&self, user: UserId) -> Option<Named> {
        let member = self.model.member(user)?;
        Some(Named {
            user,
            name: first_name(&member.name).to_owned(),
            handle: mention_handle(&member.email),
        })
    }

    /// A message's text with first names in place of handles, and whom they mean. Of two people
    /// with one handle, it is the one the message mentions.
    pub(crate) fn shown_text(&self, text: &str, mentions: &[UserId]) -> (String, Vec<UserId>) {
        if !text.contains('@') {
            return (text.to_owned(), Vec::new());
        }
        to_names(text, |handle| {
            let user = self.whom(handle, mentions)?;
            Some((user, self.named(user)?.name))
        })
    }

    /// Whom `handle` means in a message that mentions `mentions`.
    fn whom(&self, handle: &str, mentions: &[UserId]) -> Option<UserId> {
        let mut mentioned = mentions.iter().filter_map(|id| self.named(*id));
        let person = mentioned.find(|person| person.handle.as_deref() == Some(handle));
        if let Some(person) = person {
            return Some(person.user);
        }
        let handles = self.handles.get_or_init(|| {
            let mut members: Vec<_> = self.model.members().collect();
            // The one who joined first has a handle that two share.
            members.sort_by_key(|member| Reverse(member.user));
            members
                .into_iter()
                .filter_map(|member| Some((mention_handle(&member.email)?, member.user)))
                .collect()
        });
        handles.get(handle).copied()
    }

    /// A message in one line, also when it has no words.
    pub(crate) fn said(&self, row: &MessageRow) -> String {
        let text = self.text(row);
        if !text.line.is_empty() {
            return text.line.clone();
        }
        if let Some(voice) = row.files.iter().find_map(|file| file.voice.as_ref()) {
            let seconds = voice.ms / 1000;
            return format!("Voice message, {}:{:02}", seconds / 60, seconds % 60);
        }
        if !row.files.is_empty() {
            return "Sent a file".into();
        }
        if let Some(card) = row.card {
            let task = self.known(card);
            return task.map_or_else(
                || "Shared a task".into(),
                |task| format!("Shared {}", task.key),
            );
        }
        let shared = row.shared.as_ref();
        shared.map_or_else(String::new, |shared| {
            let text = self.read(&shared.text, &[], false);
            if text.line.is_empty() {
                "Forwarded a message".into()
            } else {
                text.line.clone()
            }
        })
    }
}

/// "Call · 24 minutes", without who was in it.
fn short_call(said: &str) -> String {
    let parts: Vec<&str> = said.splitn(3, " · ").take(2).collect();
    parts.join(" · ")
}

fn files(files: &[MessageFile]) -> Vec<File> {
    let files = files.iter();
    files
        .map(|one| File {
            voice: one.voice.as_ref().map(|voice| Voice {
                ms: voice.ms,
                bars: voice.bars.clone(),
            }),
            ..super::file(one.id, &one.name, one.size, &one.mime)
        })
        .collect()
}

pub(super) fn by_name(a: &Person, b: &Person) -> std::cmp::Ordering {
    a.name.cmp(&b.name).then(a.id.cmp(&b.id))
}
