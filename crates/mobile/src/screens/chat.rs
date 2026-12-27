//! Chats, one of them, and the people to write to.
use std::{cmp::Reverse, collections::HashMap};

use client::Delivery;
use domain::{
    ChannelKind, MESSAGE_EMOJI, MembershipStatus, MessageId, Online, Room, UserId,
    can_create_channel, can_delete_message, can_edit_message, can_open_direct, can_post,
    mention_handle,
};
use protocol::{ChannelRow, MessageRow, MessageScope};

use super::{View, home::one_line};
use crate::{
    mentions::{Named, first_name, to_names},
    message::{
        Chat, ChatData, ChatsData, Colleague, EmojiCount, File, LastWord, Message, Person, Quote,
    },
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
        }
    }

    fn chat(&self, row: &ChannelRow) -> Chat {
        let last = self.last.get_or_init(|| self.model.last_messages());
        let other = self.model.direct_with(row.id);
        let unread = self.unread_chats().get(&row.id);
        Chat {
            id: row.id,
            kind: row.kind,
            name: self.chat_name(row),
            topic: row.topic.clone(),
            person: other.and_then(|user| self.person(user)),
            online: other.is_some_and(|user| self.online(user)),
            people: self.model.channel_members(row.id).len(),
            last: last.get(&row.id).map(|message| LastWord {
                author: if row.kind == ChannelKind::Direct {
                    String::new()
                } else {
                    self.first(message.author)
                },
                mine: message.author == self.model.me(),
                text: self.said(message),
                created_ms: message.created_ms,
            }),
            unread: unread.map_or(0, |unread| unread.messages.max(unread.to_me)),
            notify: self.model.channel_notify(row.id),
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

    fn online(&self, user: UserId) -> bool {
        self.model.online(user) == Online::Active
    }

    fn first(&self, user: UserId) -> String {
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
            .filter_map(|member| {
                let role = self.model.role_of(member).map(|role| role.name.as_str());
                let title = Some(member.title.as_str()).filter(|title| !title.is_empty());
                Some(Colleague {
                    person: self.person(member.user)?,
                    role: title.or(role).unwrap_or_default().to_owned(),
                    online: self.online(member.user),
                })
            })
            .collect();
        people.sort_by(|a, b| by_name(&a.person, &b.person));
        people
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
        let mut people: Vec<_> = self
            .model
            .channel_readers(channel)
            .into_iter()
            .filter_map(|user| self.person(user))
            .collect();
        people.sort_by(by_name);
        let typing = self.model.typing(channel, thread, client::now_ms());
        Some(ChatData {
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
            people,
            can_post: !row.archived
                && self
                    .model
                    .actor(None)
                    .is_some_and(|me| can_post(&me, place)),
        })
    }

    fn message(&self, row: &MessageRow, room: Room, archived: bool) -> Message {
        let me = self.model.actor(None).filter(|_| !row.deleted && !archived);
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
            known.position(|emoji| *emoji == reaction.emoji)
        });
        Message {
            id: row.id,
            author: self.person(row.author),
            mine: row.author == self.model.me(),
            text,
            mentions,
            shared: row.shared.as_ref().map(|shared| Quote {
                author: self
                    .model
                    .member(shared.author)
                    .map_or(LEFT, |member| &member.name)
                    .to_owned(),
                text: self.shown_text(&shared.text, &[]).0,
            }),
            created_ms: row.created_ms,
            edited: row.edited_ms.is_some(),
            deleted: row.deleted,
            decided: row.decided.is_some(),
            sending: self.model.delivery(row) == Delivery::Sending,
            task: row.card.and_then(|card| self.known(card)),
            files: row
                .files
                .iter()
                .map(|file| File {
                    id: file.id,
                    name: file.name.clone(),
                    size: file.size,
                })
                .collect(),
            reactions,
            replies: row.replies,
            can_edit: me
                .as_ref()
                .is_some_and(|me| can_edit_message(me, room, row.author)),
            can_delete: me
                .as_ref()
                .is_some_and(|me| can_delete_message(me, room, row.author)),
        }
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
        let handles = self.handles.get_or_init(|| {
            let mut members: Vec<_> = self.model.members().collect();
            // The one who joined first has a handle that two share.
            members.sort_by_key(|member| Reverse(member.user));
            members
                .into_iter()
                .filter_map(|member| Some((mention_handle(&member.email)?, member.user)))
                .collect()
        });
        let mentioned: Vec<_> = mentions.iter().filter_map(|id| self.named(*id)).collect();
        to_names(text, |handle| {
            let mut mentioned = mentioned.iter();
            let person = mentioned.find(|person| person.handle.as_deref() == Some(handle));
            let user = person.map(|person| person.user);
            let user = user.or_else(|| handles.get(handle).copied())?;
            Some((user, self.named(user)?.name))
        })
    }

    /// A message in one line, also when it has no words.
    pub(crate) fn said(&self, row: &MessageRow) -> String {
        let text = one_line(&self.shown_text(&row.text, &row.mentions).0);
        if !text.is_empty() {
            return text;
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
            one_line(&self.shown_text(&shared.text, &[]).0)
        })
    }
}

fn by_name(a: &Person, b: &Person) -> std::cmp::Ordering {
    a.name.cmp(&b.name).then(a.id.cmp(&b.id))
}
