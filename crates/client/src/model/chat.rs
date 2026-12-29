//! Chat as the UI reads it: channels, their people and messages, what is unread, who is typing.
//!
//! The rows hold each channel's newest messages without a gap, from `Reach::from` on. Older pages
//! join them as they are asked for; answers are held only for threads that were opened. Other
//! messages (saved ones, pinned ones) may be held too, but a channel does not list them.
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet, hash_map::Entry},
    sync::PoisonError,
};

use domain::{
    AttachmentId, ChannelId, ChannelKind, MessageId, NotificationId, Notify, READ_BATCH_MAX,
    RECENT_MESSAGES, Room, Shout, TYPING_MS, UserId, Writers, can_read_channel, channel_name,
    direct_channel, message_emoji,
};
use protocol::{
    ChannelReadRow, ChannelRow, ChatNoticeKind, ChatNoticeRow, Mark, MessageFile, MessageReaction,
    MessageRow, MessageScope, Op, Row, SavedMessageRow, SharedMessage,
};

use super::{
    Entity, Model, Rows, keep,
    moderation::{Calls, Stands},
    restore, restore_map,
    ring::Ringing,
};

/// Most messages asked for by id at once, as the server allows.
const EXACTLY_MAX: usize = 50;

/// How much of a channel or thread is here.
#[derive(Debug, Clone, Copy)]
struct Reach {
    /// Every message numbered from this on is here.
    from: i64,
    /// There may be older ones.
    older: bool,
    /// They were asked for and are not here yet.
    asked: bool,
}

/// What this device knows beyond the rows; none of it is stored.
#[derive(Debug, Default)]
pub(super) struct Chat {
    channels: HashMap<ChannelId, Reach>,
    /// The number each channel's messages in the cache start at. Only a snapshot, the cache or the
    /// newest page tells: a streamed message may be an old one that changed, whatever its number.
    stored: HashMap<ChannelId, i64>,
    threads: HashMap<MessageId, Reach>,
    /// Channels whose pinned messages, decisions, files and tasks were loaded.
    detailed: HashSet<ChannelId>,
    /// The decisions of every channel were loaded: `Some(true)` for the latest ones only.
    decisions: Option<bool>,
    /// Messages the server was asked for by id and answered without.
    absent: HashSet<MessageId>,
    /// When each person was last heard typing, and where.
    typing: HashMap<(ChannelId, UserId), (Option<MessageId>, i64)>,
    /// The voice channel each person is in who is in one.
    voices: HashMap<UserId, ChannelId>,
    pub(super) calls: Calls,
    pub(super) ringing: Ringing,
    /// The server this device is connected to has voice channels.
    voice_offered: bool,
}

impl Chat {
    /// Knows the stored rows: what a snapshot or the cache holds of a channel has no gap.
    pub(super) fn of(rows: &Rows) -> Self {
        let mut channels = HashMap::new();
        for message in rows.messages.values().filter(|m| m.thread.is_none()) {
            let reach = channels.entry(message.channel).or_insert(Reach {
                from: message.number,
                older: true,
                asked: false,
            });
            reach.from = reach.from.min(message.number);
        }
        Self {
            stored: channels
                .iter()
                .map(|(&id, reach)| (id, reach.from))
                .collect(),
            channels,
            ..Self::default()
        }
    }

    /// A snapshot took the place of every row; who is here did not change.
    pub(super) fn replaced(&mut self, rows: &Rows) {
        let live = std::mem::take(self);
        *self = Self {
            typing: live.typing,
            voices: live.voices,
            calls: live.calls,
            ringing: live.ringing,
            voice_offered: live.voice_offered,
            ..Self::of(rows)
        };
    }

    /// The call someone is in.
    pub(super) fn voice_of(&self, user: UserId) -> Option<ChannelId> {
        self.voices.get(&user).copied()
    }

    pub(super) fn forget_live(&mut self) {
        self.typing.clear();
        self.voices.clear();
        self.calls = Calls::default();
        self.ringing.forget_live();
        self.voice_offered = false;
        // An answer that was on its way will not come.
        let reaches = self.channels.values_mut().chain(self.threads.values_mut());
        for reach in reaches {
            reach.asked = false;
        }
    }
}

/// What this person hears about a channel.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Hears {
    notify: Notify,
    muted_until: Option<i64>,
    pub(super) rings_off: bool,
}

impl Hears {
    /// The end of a mute that is not over at `now_ms`.
    fn muted_at(self, now_ms: i64) -> Option<i64> {
        self.muted_until.filter(|&until| until > now_ms)
    }

    fn at(self, now_ms: i64) -> Notify {
        match self.muted_at(now_ms) {
            Some(_) => Notify::Nothing,
            None => self.notify,
        }
    }
}

/// What a message replies to, for the line above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replied<'a> {
    /// It is no reply.
    None,
    Here(&'a MessageRow),
    /// The message is gone, or not for this person.
    Deleted,
    /// It is not here: ask for it with `Engine::load_messages`.
    Unknown,
}

/// What waits for this person in a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Unread {
    /// Messages here that they have not read.
    pub messages: usize,
    /// There are probably more, older than what this device holds: show "30+".
    pub more: bool,
    /// Mentions of them and answers to them.
    pub to_me: usize,
}

/// How far a message of this person got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// On its way, or waiting for a connection.
    Sending,
    Sent,
    /// In a direct channel, the other person has read it.
    Seen,
}

impl Model {
    /// The open channels this person may read, whether or not they are in them, by name. Direct
    /// ones are in [`Model::directs`].
    pub fn channels(&self) -> Vec<&ChannelRow> {
        let mut channels: Vec<&ChannelRow> = self
            .shown
            .channels
            .values()
            .filter(|channel| channel.kind != ChannelKind::Direct && !channel.archived)
            .collect();
        channels.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
        channels
    }

    /// This person's direct channels with the other person of each, the last written in first.
    pub fn directs(&self) -> Vec<(&ChannelRow, UserId)> {
        let last = self.last_written();
        let mut directs: Vec<_> = self
            .shown
            .channels
            .values()
            .filter_map(|channel| Some((channel, self.direct_with(channel.id)?)))
            .collect();
        directs.sort_by_key(|(channel, _)| {
            let at = last.get(&channel.id).copied();
            Reverse((at.unwrap_or(channel.created_ms), channel.id))
        });
        directs
    }

    /// When something was last written in each channel, as far as it is here.
    pub fn last_written(&self) -> HashMap<ChannelId, i64> {
        let mut last: HashMap<ChannelId, i64> = HashMap::new();
        for message in self.shown.messages.values() {
            let at = last.entry(message.channel).or_default();
            *at = (*at).max(message.created_ms);
        }
        last
    }

    /// The newest message that is here in each channel, answers in threads too, deleted ones aside.
    pub fn last_messages(&self) -> HashMap<ChannelId, &MessageRow> {
        let mut last: HashMap<ChannelId, &MessageRow> = HashMap::new();
        for message in self.shown.messages.values().filter(|m| !m.deleted) {
            let newest = last.entry(message.channel).or_insert(message);
            if (message.created_ms, message.id) > (newest.created_ms, newest.id) {
                *newest = message;
            }
        }
        last
    }

    pub fn channel(&self, id: ChannelId) -> Option<&ChannelRow> {
        self.shown.channels.get(&id)
    }

    /// The other person of a direct channel; `None` for any other channel.
    pub fn direct_with(&self, channel: ChannelId) -> Option<UserId> {
        self.channel(channel)
            .filter(|row| row.kind == ChannelKind::Direct)?;
        let people = self.shown.channel_members.keys();
        people
            .filter(|&&(of, user)| of == channel && user != self.me)
            .map(|&(_, user)| user)
            .next()
    }

    /// The people in a channel, in a stable order.
    pub fn channel_members(&self, channel: ChannelId) -> Vec<UserId> {
        self.people_of(channel, |_| true)
    }

    /// The people chosen to write in a channel, in a stable order. They matter while its
    /// `ChannelRow::writers` is `Writers::Chosen`; whoever made it or runs the workspace writes
    /// without being one of them.
    pub fn chosen_writers(&self, channel: ChannelId) -> Vec<UserId> {
        self.people_of(channel, |stands| stands.writes)
    }

    pub(super) fn people_of(
        &self,
        channel: ChannelId,
        pick: impl Fn(Stands) -> bool,
    ) -> Vec<UserId> {
        let members = self.shown.channel_members.iter();
        let mut people: Vec<UserId> = members
            .filter(|&(&(of, _), &stands)| of == channel && pick(stands))
            .map(|(&(_, user), _)| user)
            .collect();
        people.sort_unstable();
        people
    }

    /// A channel as this person stands to it, for the rules in `domain`; `None` when it is not
    /// here. Whether they may do something is `can_post(&actor, room)` and its neighbours, with
    /// the actor from [`Model::actor`].
    pub fn room(&self, channel: ChannelId) -> Option<Room> {
        Some(self.room_of(self.channel(channel)?, self.me))
    }

    pub(super) fn room_of(&self, channel: &ChannelRow, user: UserId) -> Room {
        let inside = self.shown.channel_members.get(&(channel.id, user)).copied();
        let stands = inside.unwrap_or_default();
        let made = channel.creator == Some(user);
        Room::new(channel.kind, inside.is_some())
            .written_by(channel.writers, stands.writes || made)
            .managed(stands.manager || made)
            .banned(self.shown.is_banned(channel.id, user))
    }

    /// Whether this person is in a channel.
    fn is_in(&self, channel: ChannelId) -> bool {
        self.shown.channel_members.contains_key(&(channel, self.me))
    }

    /// The people who may be mentioned in a channel: everyone who reads it, but this person.
    pub fn channel_readers(&self, channel: ChannelId) -> Vec<UserId> {
        let Some(row) = self.channel(channel) else {
            return Vec::new();
        };
        let mut readers: Vec<UserId> = self
            .members()
            .filter(|member| member.user != self.me)
            .filter(|member| {
                can_read_channel(&self.acting(member, None), self.room_of(row, member.user))
            })
            .map(|member| member.user)
            .collect();
        readers.sort_unstable();
        readers
    }

    /// What this person chose to hear about a channel; a mute goes before it, see
    /// [`Model::is_quiet`].
    pub fn channel_notify(&self, channel: ChannelId) -> Notify {
        self.hears(channel).notify
    }

    /// Until when a channel is muted, in milliseconds since 1970; `None` once that is over.
    pub fn muted_until(&self, channel: ChannelId) -> Option<i64> {
        self.hears(channel).muted_at(crate::now_ms())
    }

    /// Whether this person hears nothing about a channel now, for a while or until they change it.
    pub fn is_quiet(&self, channel: ChannelId) -> bool {
        self.hears(channel).at(crate::now_ms()) == Notify::Nothing
    }

    pub(super) fn hears(&self, channel: ChannelId) -> Hears {
        let hears = self.shown.channel_notify.get(&channel).copied();
        hears.unwrap_or_default()
    }

    /// Whether this person began to write in a channel or in a thread of it, on this device.
    pub fn has_draft(&self, channel: ChannelId) -> bool {
        let device = self.device.lock().unwrap_or_else(PoisonError::into_inner);
        device.has_draft(channel)
    }

    pub fn message(&self, id: MessageId) -> Option<&MessageRow> {
        self.shown.messages.get(&id)
    }

    /// A channel's own messages that are here, oldest first, ones being sent last. A deleted one
    /// shows only while it has answers.
    pub fn messages(&self, channel: ChannelId) -> Vec<&MessageRow> {
        let from = self.chat.channels.get(&channel).map_or(0, |r| r.from);
        self.listed_messages(|m| {
            m.thread.is_none() && m.channel == channel && (m.number >= from || m.number == 0)
        })
    }

    /// The answers to `root` that are here, oldest first, ones being sent last.
    pub fn thread(&self, root: MessageId) -> Vec<&MessageRow> {
        let from = self.chat.threads.get(&root).map_or(0, |r| r.from);
        self.listed_messages(|m| m.thread == Some(root) && (m.number >= from || m.number == 0))
    }

    /// A channel's pinned messages and decisions that are here, newest first. Complete, as far as
    /// the server sends them, once the channel is open.
    pub fn marked_messages(&self, channel: ChannelId) -> Vec<&MessageRow> {
        let mut marked = self.listed_messages(|m| {
            m.channel == channel && (m.pinned.is_some() || m.decided.is_some())
        });
        marked.reverse();
        marked
    }

    /// A channel's pinned messages that are here, the last pinned first; complete like
    /// [`Model::marked_messages`].
    pub fn pins(&self, channel: ChannelId) -> Vec<&MessageRow> {
        let mut pins =
            self.listed_messages(|m| m.channel == channel && m.pinned.is_some() && !m.deleted);
        pins.sort_by_key(|m| Reverse(m.pinned.map(|mark| (mark.at_ms, m.number))));
        pins
    }

    /// What `message` replies to, as it is now.
    pub fn replied(&self, message: &MessageRow) -> Replied<'_> {
        let Some(id) = message.reply_to else {
            return Replied::None;
        };
        match self.message(id) {
            Some(original) if original.deleted => Replied::Deleted,
            Some(original) => Replied::Here(original),
            None if self.is_absent(id) => Replied::Deleted,
            None => Replied::Unknown,
        }
    }

    /// The messages marked as decisions in every channel, the last decided first. Those that are
    /// here, until [`Model::has_decisions`].
    pub fn decisions(&self) -> Vec<&MessageRow> {
        let mut decided = self.listed_messages(|m| m.decided.is_some() && !m.deleted);
        decided.sort_by_key(|m| Reverse(m.decided.map(|mark| mark.at_ms)));
        decided
    }

    /// Whether the decision log came from the server.
    pub const fn has_decisions(&self) -> bool {
        self.chat.decisions.is_some()
    }

    /// Whether the server has older decisions than it sent.
    pub fn has_more_decisions(&self) -> bool {
        self.chat.decisions == Some(true)
    }

    /// The files in a channel that are here, newest first, with their messages.
    pub fn channel_files(&self, channel: ChannelId) -> Vec<(&MessageRow, &MessageFile)> {
        let with_files =
            self.listed_messages(|m| m.channel == channel && !m.deleted && !m.files.is_empty());
        let files = with_files.into_iter().rev();
        files
            .flat_map(|message| message.files.iter().map(move |file| (message, file)))
            .collect()
    }

    fn listed_messages(&self, pick: impl Fn(&MessageRow) -> bool) -> Vec<&MessageRow> {
        let mut messages: Vec<&MessageRow> = self
            .shown
            .messages
            .values()
            .filter(|m| (!m.deleted || m.replies > 0) && pick(m))
            .collect();
        // Ids are made in order, so those without a number keep the order they were written in.
        messages.sort_by_key(|m| (m.number == 0, m.number, m.id));
        messages
    }

    /// Whether older messages of a channel or thread can be asked for now, with
    /// `Engine::load_older_messages`.
    pub fn has_older_messages(&self, scope: &MessageScope) -> bool {
        self.reach(scope).is_some_and(|reach| reach.older)
    }

    /// Whether the newest page of a channel or thread is here. Until then single messages of it may
    /// be, such as decisions, but they say nothing about the rest.
    pub fn is_loaded(&self, scope: &MessageScope) -> bool {
        self.reach(scope).is_some()
    }

    /// Whether the server, asked with `Engine::load_messages`, answered without this message: it
    /// was deleted, or is not for this person.
    pub fn is_absent(&self, message: MessageId) -> bool {
        self.chat.absent.contains(&message)
    }

    /// `messages` are being asked for, whatever was answered before.
    pub(crate) fn expect_messages(&mut self, messages: &[MessageId]) {
        self.chat.absent.retain(|id| !messages.contains(id));
    }

    /// Whether opening a channel should ask for its newest messages: a channel this person is not
    /// in comes without them, and what streamed since says nothing about what came before.
    pub(crate) fn lacks_messages(&self, channel: ChannelId) -> bool {
        let reach = self.chat.channels.get(&channel);
        let recent = usize::try_from(RECENT_MESSAGES).unwrap_or(usize::MAX);
        reach.is_none_or(|reach| reach.older && self.messages(channel).len() < recent)
    }

    fn reach(&self, scope: &MessageScope) -> Option<Reach> {
        match scope {
            MessageScope::Channel { channel } => self.chat.channels.get(channel).copied(),
            MessageScope::Thread { root } => self.chat.threads.get(root).copied(),
            _ => None,
        }
    }

    /// The first message here that this person has not read in a channel: "New" goes before it.
    pub fn first_unread(&self, channel: ChannelId) -> Option<&MessageRow> {
        let mut messages = self.messages(channel).into_iter();
        messages.find(|message| self.is_unread(message))
    }

    /// Whether a message of a channel itself is news to this person.
    fn is_unread(&self, message: &MessageRow) -> bool {
        message.thread.is_none()
            && !message.deleted
            && message.event.is_none()
            && message.author != self.me
            && message.number > self.read_up_to(message.channel)
    }

    /// The number of the last message this person read in a channel.
    pub fn read_up_to(&self, channel: ChannelId) -> i64 {
        let key = (channel, self.me);
        self.shown.channel_reads.get(&key).copied().unwrap_or(0)
    }

    /// The write that marks a channel read up to its newest message here; `None` when there is
    /// nothing new, or this person is not in it.
    pub fn read_channel(&self, channel: ChannelId) -> Option<Op> {
        self.room(channel).filter(|room| room.member)?;
        let up_to = self
            .shown
            .messages
            .values()
            .filter(|m| m.channel == channel && m.thread.is_none())
            .map(|m| m.number)
            .max()?;
        (up_to > self.read_up_to(channel)).then_some(Op::ReadChannel { channel, up_to })
    }

    /// What waits in each channel this person is in and has not muted; channels with nothing new
    /// are left out.
    pub fn unread_channels(&self) -> HashMap<ChannelId, Unread> {
        let mut unread: HashMap<ChannelId, Unread> = HashMap::new();
        let counts = |channel: ChannelId| {
            self.is_in(channel)
                && !self.is_quiet(channel)
                && self.channel(channel).is_some_and(|row| !row.archived)
        };
        for message in self.shown.messages.values() {
            if self.is_unread(message) && counts(message.channel) {
                unread.entry(message.channel).or_default().messages += 1;
            }
        }
        for notice in self.listed_notices().filter(|n| !self.notice_read(n)) {
            if counts(notice.channel) {
                unread.entry(notice.channel).or_default().to_me += 1;
            }
        }
        for (channel, unread) in &mut unread {
            let reach = self.chat.channels.get(channel);
            unread.more = reach.is_some_and(|r| r.older && r.from > self.read_up_to(*channel) + 1)
                && i64::try_from(unread.messages).unwrap_or(i64::MAX) >= RECENT_MESSAGES;
        }
        unread
    }

    /// How far one of this person's messages got.
    pub fn delivery(&self, message: &MessageRow) -> Delivery {
        if message.number == 0 {
            return Delivery::Sending;
        }
        let seen = self.direct_with(message.channel).is_some_and(|other| {
            let read = self.shown.channel_reads.get(&(message.channel, other));
            read.is_some_and(|&up_to| up_to >= message.number)
        });
        if seen { Delivery::Seen } else { Delivery::Sent }
    }

    /// Messages this person keeps for later, the last saved first. One whose message is not here
    /// (yet) is still being asked for, or was deleted.
    pub fn saved_messages(&self) -> Vec<&SavedMessageRow> {
        let mut saved: Vec<&SavedMessageRow> = self
            .shown
            .saved
            .values()
            .filter(|saved| self.message(saved.message).is_none_or(|m| !m.deleted))
            .collect();
        saved.sort_by_key(|saved| Reverse((saved.saved_ms, saved.message)));
        saved
    }

    pub fn is_saved(&self, message: MessageId) -> bool {
        self.shown.saved.contains_key(&message)
    }

    /// Activity about messages, newest first: beside [`Model::inbox`], which is about tasks.
    pub fn chat_notices(&self) -> Vec<&ChatNoticeRow> {
        let mut notices: Vec<&ChatNoticeRow> = self.listed_notices().collect();
        notices.sort_by_key(|n| Reverse((n.created_ms, n.id)));
        notices
    }

    /// How many of [`Model::chat_notices`] are unread.
    pub fn unread_chat_notices(&self) -> usize {
        let notices = self.listed_notices();
        notices.filter(|notice| !self.notice_read(notice)).count()
    }

    /// Whether a notice counts as read: marked so, or its message in the channel was read. One in
    /// a thread waits for `Op::ReadNotifications`; so does a missed call, as its line is from when
    /// the call began, before it was missed, and a reminder, of a message read long ago.
    pub fn notice_read(&self, notice: &ChatNoticeRow) -> bool {
        let waits = notice.thread.is_some()
            || matches!(
                notice.kind,
                ChatNoticeKind::MissedCall | ChatNoticeKind::Reminder
            );
        notice.read || (!waits && notice.number <= self.read_up_to(notice.channel))
    }

    /// What is unread about calls missed in a channel, to be marked with `Op::ReadNotifications`
    /// once the channel is on screen.
    pub fn missed_calls(&self, channel: ChannelId) -> Vec<NotificationId> {
        let missed = self.listed_notices().filter(|notice| {
            notice.kind == ChatNoticeKind::MissedCall
                && notice.channel == channel
                && !self.notice_read(notice)
        });
        missed.map(|n| n.id).take(READ_BATCH_MAX).collect()
    }

    /// What is unread about the answers in a thread, to be marked with `Op::ReadNotifications` once
    /// they are on screen: reading their channel does not read them.
    pub fn unread_answers(&self, thread: MessageId) -> Vec<NotificationId> {
        let told = self
            .listed_notices()
            .filter(|notice| notice.thread == Some(thread) && !self.notice_read(notice));
        told.map(|n| n.id).take(READ_BATCH_MAX).collect()
    }

    fn listed_notices(&self) -> impl Iterator<Item = &ChatNoticeRow> {
        self.shown.chat_notices.values().filter(|notice| {
            notice.kind != ChatNoticeKind::Unknown
                && self.message(notice.message).is_none_or(|m| !m.deleted)
        })
    }

    /// Who is typing in a channel, or in a thread of it, at `now_ms`, in a stable order.
    pub fn typing(
        &self,
        channel: ChannelId,
        thread: Option<MessageId>,
        now_ms: i64,
    ) -> Vec<UserId> {
        let mut typing: Vec<UserId> = self
            .chat
            .typing
            .iter()
            .filter(|&(&(of, _), &(place, at))| {
                of == channel && place == thread && now_ms.saturating_sub(at) < TYPING_MS
            })
            .map(|(&(_, user), _)| user)
            .collect();
        typing.sort_unstable();
        typing
    }

    pub(crate) fn hear_typing(
        &mut self,
        channel: ChannelId,
        thread: Option<MessageId>,
        user: UserId,
        now_ms: i64,
    ) {
        self.chat.typing.insert((channel, user), (thread, now_ms));
    }

    /// Who is in the call of a voice channel, in a stable order; nobody while this device is
    /// offline.
    pub fn in_voice(&self, channel: ChannelId) -> Vec<UserId> {
        let people = self.chat.voices.iter();
        let mut people: Vec<UserId> = people
            .filter(|&(_, &of)| of == channel)
            .map(|(&user, _)| user)
            .collect();
        people.sort_unstable();
        people
    }

    /// Whether voice channels can be made and joined now.
    pub const fn voice_offered(&self) -> bool {
        self.chat.voice_offered
    }

    pub(crate) fn see_voice(&mut self, user: UserId, channel: Option<ChannelId>) {
        let was = match channel {
            Some(channel) => self.chat.voices.insert(user, channel),
            None => self.chat.voices.remove(&user),
        };
        if let Some(left) = was.filter(|was| Some(*was) != channel) {
            self.chat.ringing.left(left, user);
        }
        self.chat.calls.placed(self.me, user, channel);
        self.see_alone(crate::now_ms());
    }

    pub(crate) const fn offer_voice(&mut self) {
        self.chat.voice_offered = true;
    }

    /// A file this device sent since it started.
    pub fn uploaded_file(&self, id: AttachmentId) -> Option<&MessageFile> {
        self.confirmed.uploads.get(&id)
    }

    /// A file that just reached the server, so its message shows it before the server's row does.
    pub(crate) fn uploaded(&mut self, file: &MessageFile) {
        for rows in [&mut self.confirmed, &mut self.shown] {
            rows.uploads.insert(file.id, file.clone());
        }
    }

    /// Whether `message`, new to this device, should ring: someone else's, in a channel this
    /// person is in, as they set it. One this device already has does not ring again. `told` is
    /// whether a notice about it came along: only the server knows whom a reply, which may be
    /// quiet, or a shout to those online tells.
    pub(crate) fn rings(&self, message: &MessageRow, told: bool) -> bool {
        let answers_me = message
            .thread
            .filter(|_| message.reply_to.is_none())
            .and_then(|root| self.message(root))
            .is_some_and(|root| root.author == self.me);
        let to_me = told
            || message.mentions.contains(&self.me)
            || message.shout == Some(Shout::Everyone)
            || answers_me;
        let known = self.chat.channels.get(&message.channel);
        message.author != self.me
            && !message.deleted
            && message.event.is_none()
            && message.edited_ms.is_none()
            && message.number > self.read_up_to(message.channel)
            && known.is_none_or(|reach| message.number >= reach.from)
            && !self.shown.messages.contains_key(&message.id)
            && self.is_in(message.channel)
            && (message.thread.is_none() || to_me)
            && self.hears(message.channel).at(crate::now_ms()).rings(to_me)
    }

    /// Whether a streamed message belongs in memory: a channel's without leaving a gap, an answer
    /// in a loaded thread, and what is here for another reason.
    pub(super) fn keeps_message(&self, message: &MessageRow) -> bool {
        self.confirmed.messages.contains_key(&message.id)
            || self.confirmed.saved.contains_key(&message.id)
            || message.mentions.contains(&self.me)
            || self.names_notice(message.id)
            || self.chat.decisions.is_some() && message.decided.is_some()
            || self.chat.detailed.contains(&message.channel)
                && (message.pinned.is_some()
                    || message.decided.is_some()
                    || message.card.is_some()
                    || !message.files.is_empty())
            || match message.thread {
                None => self.in_reach(message),
                Some(root) => {
                    let mine = self.message(root).is_some_and(|m| m.author == self.me);
                    let reach = self.chat.threads.get(&root);
                    mine || reach.is_some_and(|reach| message.number >= reach.from)
                }
            }
    }

    fn names_notice(&self, message: MessageId) -> bool {
        let mut notices = self.confirmed.chat_notices.values();
        notices.any(|notice| notice.message == message)
    }

    fn in_reach(&self, message: &MessageRow) -> bool {
        let reach = self.chat.channels.get(&message.channel);
        reach.is_none_or(|reach| message.number >= reach.from)
    }

    /// Whether the cache may keep a streamed row: from a channel only what leaves no gap, as that
    /// is what a restart takes the cached messages for.
    pub(crate) fn caches(&self, row: &Row) -> bool {
        match row {
            Row::Message(message) => {
                let from = self.chat.stored.get(&message.channel);
                message.thread.is_none() && from.is_some_and(|&from| message.number >= from)
            }
            _ => true,
        }
    }

    /// Before a streamed message is put with the rows: its author is done typing.
    pub(super) fn take_message(&mut self, message: &MessageRow) {
        self.chat.typing.remove(&(message.channel, message.author));
    }

    /// Whether this page is a channel's newest, for which the cache has nothing yet: it goes there
    /// too, before [`Model::load_messages`] takes it.
    pub(crate) fn starts_cache(&self, scope: &MessageScope, before: Option<i64>) -> bool {
        matches!(scope, MessageScope::Channel { channel }
            if before.is_none() && !self.chat.stored.contains_key(channel))
    }

    /// Takes a page of messages, keeping this person's pending writes on top. An older page joins
    /// only what it was asked for: anything else could leave a gap.
    pub(crate) fn load_messages(
        &mut self,
        scope: &MessageScope,
        before: Option<i64>,
        rows: Vec<MessageRow>,
        older: Option<i64>,
    ) {
        let first = rows.first().map(|message| message.number);
        let reach = Reach {
            // With nothing older on the server, whatever comes is here in full.
            from: older.and(first).unwrap_or(0),
            older: older.is_some(),
            asked: false,
        };
        let joins = match scope {
            MessageScope::Channel { channel } => {
                if before.is_none() {
                    self.chat.stored.entry(*channel).or_insert(reach.from);
                }
                extend(self.chat.channels.entry(*channel), before, reach)
            }
            MessageScope::Thread { root } => extend(self.chat.threads.entry(*root), before, reach),
            MessageScope::Details { channel } => {
                self.chat.detailed.insert(*channel);
                true
            }
            MessageScope::Decisions => {
                self.chat.decisions = Some(older.is_some());
                true
            }
            MessageScope::Exactly { ids } => {
                // A page that was cut says nothing about the rest.
                let gone = ids.iter().filter(|_| older.is_none());
                let gone = gone.filter(|id| rows.iter().all(|row| row.id != **id));
                self.chat.absent.extend(gone);
                true
            }
            MessageScope::Unknown => false,
        };
        if !joins {
            return;
        }
        let ids: Vec<MessageId> = rows.iter().map(|message| message.id).collect();
        for message in rows {
            self.confirmed.messages.insert(message.id, message);
        }
        for id in ids {
            self.recompute(Entity::Message(id));
        }
    }

    /// Notes that older messages of `scope` are being asked for: the `before` to ask with. `None`
    /// when there are none, or they are on their way.
    pub(crate) fn ask_older_messages(&mut self, scope: &MessageScope) -> Option<i64> {
        let reach = match scope {
            MessageScope::Channel { channel } => self.chat.channels.get_mut(channel),
            MessageScope::Thread { root } => self.chat.threads.get_mut(root),
            _ => None,
        }?;
        if !reach.older || reach.asked {
            return None;
        }
        reach.asked = true;
        Some(reach.from)
    }

    /// The channels this person is in whose newest messages never came, as they joined since the
    /// last snapshot: what is unread there is counted from them.
    pub(crate) fn missing_channels(&self, asked: &HashSet<ChannelId>) -> Vec<ChannelId> {
        let live = self.confirmed.channels.values().filter(|c| !c.archived);
        live.map(|channel| channel.id)
            .filter(|&id| self.confirmed.channel_members.contains_key(&(id, self.me)))
            .filter(|id| !self.chat.channels.contains_key(id) && !asked.contains(id))
            .collect()
    }

    /// Messages the Saved list and Activity name that are not here, to ask the server for.
    pub(crate) fn missing_messages(&self, asked: &HashSet<MessageId>) -> Vec<MessageId> {
        let saved = self.confirmed.saved.keys().copied();
        let told = self.confirmed.chat_notices.values().map(|n| n.message);
        let mut missing: Vec<MessageId> = saved
            .chain(told)
            .filter(|id| !self.confirmed.messages.contains_key(id) && !asked.contains(id))
            .collect();
        // The newest first: they are at the top of both lists.
        missing.sort_unstable_by_key(|&id| Reverse(id));
        missing.dedup();
        missing.truncate(EXACTLY_MAX);
        missing
    }

    /// `inverse` for what can be taken back in chat.
    pub(super) fn chat_inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::CreateChannel { id, .. } => Some(Op::UpdateChannel {
                id: *id,
                name: None,
                topic: None,
                archived: Some(true),
            }),
            Op::UpdateChannel {
                id,
                name,
                topic,
                archived,
            } => {
                let was = self.channel(*id)?;
                Some(Op::UpdateChannel {
                    id: *id,
                    name: name.as_ref().map(|_| was.name.clone()),
                    topic: topic.as_ref().map(|_| was.topic.clone()),
                    archived: archived.map(|_| was.archived),
                })
            }
            Op::SetChannelMember { channel, user, .. } => Some(Op::SetChannelMember {
                channel: *channel,
                user: *user,
                on: self.shown.channel_members.contains_key(&(*channel, *user)),
            }),
            Op::MuteChannel { channel, .. } => Some(Op::MuteChannel {
                channel: *channel,
                until_ms: self.muted_until(*channel),
            }),
            Op::SetChannelRings { channel, .. } => Some(Op::SetChannelRings {
                channel: *channel,
                on: self.channel_rings(*channel),
            }),
            Op::SetChannelWriters { channel, .. } => Some(Op::SetChannelWriters {
                channel: *channel,
                writers: self.channel(*channel)?.writers,
                people: self.chosen_writers(*channel),
            }),
            Op::SetChannelNotify { channel, .. } => Some(Op::SetChannelNotify {
                channel: *channel,
                notify: self.channel_notify(*channel),
            }),
            Op::EditMessage { id, .. } => {
                let was = self.message(*id)?;
                Some(Op::EditMessage {
                    id: *id,
                    text: was.text.clone(),
                    mentions: was.mentions.clone(),
                })
            }
            Op::DeleteMessage { id, .. } => Some(Op::DeleteMessage {
                id: *id,
                deleted: self.message(*id)?.deleted,
            }),
            Op::PinMessage { id, .. } => Some(Op::PinMessage {
                id: *id,
                on: self.message(*id)?.pinned.is_some(),
            }),
            Op::DecideMessage { id, .. } => Some(Op::DecideMessage {
                id: *id,
                on: self.message(*id)?.decided.is_some(),
            }),
            Op::SetMessageCard { id, .. } => Some(Op::SetMessageCard {
                id: *id,
                card: self.message(*id)?.card,
            }),
            Op::ReactToMessage { id, emoji, .. } => {
                let reactions = &self.message(*id)?.reactions;
                let on = reactions
                    .iter()
                    .any(|r| r.emoji == *emoji && r.users.contains(&self.me));
                Some(Op::ReactToMessage {
                    id: *id,
                    emoji: emoji.clone(),
                    on,
                })
            }
            Op::SaveMessage { id, .. } => Some(Op::SaveMessage {
                id: *id,
                on: self.is_saved(*id),
            }),
            _ => None,
        }
    }

    /// Shows a channel, a message or a saved mark as confirmed.
    pub(super) fn restore_chat(&mut self, entity: Entity) {
        match entity {
            Entity::Channel(id) => {
                restore_map(&mut self.shown.channels, &self.confirmed.channels, id);
                restore_map(
                    &mut self.shown.channel_notify,
                    &self.confirmed.channel_notify,
                    id,
                );
                self.shown.channel_reads.retain(|&(of, _), _| of != id);
                let reads = self.confirmed.channel_reads.iter();
                let reads = reads.filter(|&(&(of, _), _)| of == id);
                self.shown.channel_reads.extend(reads);
                self.shown.channel_members.retain(|&(of, _), _| of != id);
                let people = self.confirmed.channel_members.iter();
                let people = people.filter(|&(&(of, _), _)| of == id);
                self.shown.channel_members.extend(people);
            }
            Entity::Message(id) => {
                restore_map(&mut self.shown.messages, &self.confirmed.messages, id);
            }
            Entity::Saved(id) => restore_map(&mut self.shown.saved, &self.confirmed.saved, id),
            _ => {}
        }
    }
}

/// Lets a page of older messages, or the newest page, reach further back than what is here; both
/// run without a gap to now, as the stream adds what is new. False for a page asked for `before`
/// a message that is not the first one here any more.
fn extend<K>(place: Entry<'_, K, Reach>, before: Option<i64>, page: Reach) -> bool {
    match (place, before) {
        (Entry::Occupied(mut place), Some(before)) if place.get().from == before => {
            place.insert(page);
        }
        (Entry::Occupied(mut place), None) => {
            if page.from < place.get().from {
                place.insert(page);
            }
        }
        (Entry::Vacant(place), None) => {
            place.insert(page);
        }
        (_, Some(_)) => return false,
    }
    true
}

impl Rows {
    /// `put` for chat rows.
    pub(super) fn put_chat(&mut self, row: Row) -> Option<Entity> {
        match row {
            Row::Channel(channel) => Some(Entity::Channel(keep(
                &mut self.channels,
                channel.id,
                channel,
            ))),
            Row::ChannelMember(member) => {
                let key = (member.channel, member.user);
                let stands = (!member.removed).then_some(Stands {
                    writes: member.writes,
                    manager: member.manager,
                });
                restore(&mut self.channel_members, key, stands);
                Some(Entity::Channel(member.channel))
            }
            Row::ChannelRead(read) => {
                self.read(read);
                Some(Entity::Channel(read.channel))
            }
            Row::ChannelNotify(row) => {
                let hears = Hears {
                    notify: row.notify,
                    muted_until: row.muted_until_ms,
                    rings_off: row.rings_off,
                };
                self.channel_notify.insert(row.channel, hears);
                Some(Entity::Channel(row.channel))
            }
            Row::Message(message) => Some(Entity::Message(keep(
                &mut self.messages,
                message.id,
                message,
            ))),
            Row::SavedMessage(saved) => {
                let id = saved.message;
                restore(&mut self.saved, id, (!saved.removed).then_some(saved));
                Some(Entity::Saved(id))
            }
            Row::RingsFrom(row) => {
                self.rings_from = row.from;
                Some(Entity::RingsFrom)
            }
            Row::ChatNotice(notice) => {
                self.chat_notices.insert(notice.id, notice);
                Some(Entity::Inbox)
            }
            _ => None,
        }
    }

    /// Reading goes back only when the person marked something unread.
    fn read(&mut self, read: ChannelReadRow) {
        let up_to = self.channel_reads.entry((read.channel, read.user));
        let up_to = up_to.or_insert(0);
        *up_to = if read.back {
            read.up_to
        } else {
            (*up_to).max(read.up_to)
        };
    }

    fn join(&mut self, channel: ChannelId, user: UserId) {
        self.channel_members.entry((channel, user)).or_default();
    }
}

/// What a pending chat write touches.
pub(super) fn entity(me: UserId, op: &Op) -> Option<Entity> {
    match op {
        Op::CreateChannel { id, .. } | Op::UpdateChannel { id, .. } => Some(Entity::Channel(*id)),
        Op::OpenDirect { user } => Some(Entity::Channel(direct_channel(me, *user))),
        Op::SetChannelMember { channel, .. }
        | Op::ReadChannel { channel, .. }
        | Op::SetChannelNotify { channel, .. }
        | Op::MuteChannel { channel, .. }
        | Op::SetChannelRings { channel, .. }
        | Op::SetChannelWriters { channel, .. } => Some(Entity::Channel(*channel)),
        Op::UnreadFrom { .. } => Some(Entity::Reading),
        Op::PostMessage { id, .. }
        | Op::EditMessage { id, .. }
        | Op::DeleteMessage { id, .. }
        | Op::PinMessage { id, .. }
        | Op::DecideMessage { id, .. }
        | Op::SetMessageCard { id, .. }
        | Op::ReactToMessage { id, .. } => Some(Entity::Message(*id)),
        Op::SaveMessage { id, .. } => Some(Entity::Saved(*id)),
        _ => None,
    }
}

/// The optimistic effect of a chat op. Times come from the ids, which hold when they were made.
pub(super) fn apply_op(me: UserId, rows: &mut Rows, op: &Op) {
    match op {
        Op::CreateChannel {
            id,
            kind,
            name,
            topic,
            members,
            voice,
        } => {
            rows.channels.entry(*id).or_insert_with(|| ChannelRow {
                id: *id,
                kind: *kind,
                name: channel_name(name).unwrap_or_else(|_| name.clone()),
                topic: topic.trim().to_owned(),
                creator: Some(me),
                created_ms: made_ms(id.as_uuid()),
                archived: false,
                writers: Writers::Everyone,
                voice: *voice,
                call_places: None,
            });
            for &user in members.iter().chain([&me]) {
                rows.join(*id, user);
            }
        }
        Op::OpenDirect { user } => {
            let id = direct_channel(me, *user);
            rows.channels.entry(id).or_insert_with(|| ChannelRow {
                id,
                kind: ChannelKind::Direct,
                name: String::new(),
                topic: String::new(),
                creator: Some(me),
                created_ms: crate::now_ms(),
                archived: false,
                writers: Writers::Everyone,
                voice: false,
                call_places: None,
            });
            rows.join(id, me);
            rows.join(id, *user);
        }
        Op::SetChannelMember { channel, user, on } => {
            if *on {
                rows.join(*channel, *user);
            } else {
                rows.channel_members.remove(&(*channel, *user));
            }
        }
        Op::UpdateChannel { .. } | Op::SetChannelWriters { .. } => change_channel(rows, op),
        Op::ReadChannel { channel, up_to } => rows.read(ChannelReadRow {
            channel: *channel,
            user: me,
            up_to: *up_to,
            back: false,
        }),
        Op::UnreadFrom { id } => {
            let message = rows.messages.get(id).filter(|m| m.thread.is_none());
            // One still on its way has no number, and is this person's own.
            let message = message.filter(|m| m.number > 0);
            if let Some((channel, number)) = message.map(|m| (m.channel, m.number)) {
                rows.read(ChannelReadRow {
                    channel,
                    user: me,
                    up_to: number - 1,
                    back: true,
                });
            }
        }
        Op::SetChannelNotify { channel, notify } => {
            rows.channel_notify.entry(*channel).or_default().notify = *notify;
        }
        Op::SetChannelRings { channel, on } => {
            rows.channel_notify.entry(*channel).or_default().rings_off = !on;
        }
        Op::MuteChannel { channel, until_ms } => {
            rows.channel_notify.entry(*channel).or_default().muted_until = *until_ms;
        }
        Op::PostMessage { .. } => post(me, rows, op),
        Op::SaveMessage { id, on } => {
            let saved = rows.messages.get(id).map(|message| SavedMessageRow {
                message: *id,
                channel: message.channel,
                user: me,
                saved_ms: crate::now_ms(),
                removed: false,
            });
            if !*on {
                rows.saved.remove(id);
            } else if let Some(saved) = saved {
                rows.saved.entry(*id).or_insert(saved);
            }
        }
        _ => change_message(me, rows, op),
    }
}

/// `apply_op` for a channel's own settings.
fn change_channel(rows: &mut Rows, op: &Op) {
    match op {
        Op::UpdateChannel {
            id,
            name,
            topic,
            archived,
        } => {
            let Some(channel) = rows.channels.get_mut(id) else {
                return;
            };
            if let Some(name) = name {
                channel.name = channel_name(name).unwrap_or_else(|_| name.clone());
            }
            if let Some(topic) = topic {
                topic.trim().clone_into(&mut channel.topic);
            }
            channel.archived = archived.unwrap_or(channel.archived);
        }
        Op::SetChannelWriters {
            channel,
            writers,
            people,
        } => {
            if let Some(row) = rows.channels.get_mut(channel) {
                row.writers = *writers;
            }
            for ((of, user), stands) in &mut rows.channel_members {
                if of == channel {
                    stands.writes = people.contains(user);
                }
            }
        }
        _ => {}
    }
}

/// When a time-ordered id was made, in milliseconds since 1970.
fn made_ms(id: uuid::Uuid) -> i64 {
    id.get_timestamp().map_or(0, |at| {
        let (seconds, nanos) = at.to_unix();
        i64::try_from(seconds * 1_000 + u64::from(nanos / 1_000_000)).unwrap_or(0)
    })
}

pub(super) fn post(me: UserId, rows: &mut Rows, op: &Op) {
    let Op::PostMessage {
        id,
        channel,
        thread,
        text,
        mentions,
        files,
        card,
        share,
        reply_to,
        // Only the server tells anybody.
        quiet: _,
        shout,
    } = op
    else {
        return;
    };
    if rows.messages.contains_key(id) {
        return;
    }
    let shared = share.and_then(|id| passed_on(rows, id));
    let files = files.iter().filter_map(|id| rows.uploads.get(id).cloned());
    let row = MessageRow {
        id: *id,
        channel: *channel,
        author: me,
        number: 0,
        text: text.trim().to_owned(),
        thread: *thread,
        reply_to: *reply_to,
        shout: *shout,
        event: None,
        call: None,
        poll: None,
        created_ms: made_ms(id.as_uuid()),
        edited_ms: None,
        deleted: false,
        mentions: mentions.clone(),
        files: files.collect(),
        card: *card,
        shared,
        pinned: None,
        decided: None,
        reactions: Vec::new(),
        replies: 0,
        repliers: Vec::new(),
        last_reply_ms: None,
    };
    rows.messages.insert(*id, row);
}

/// Message `id` as one that passes it on carries it. One that is not here may still be known from
/// another that passed it on.
fn passed_on(rows: &Rows, id: MessageId) -> Option<SharedMessage> {
    let Some(from) = rows.messages.get(&id) else {
        let mut carried = rows.messages.values().filter_map(|m| m.shared.as_ref());
        return carried.find(|shared| shared.id == id).cloned();
    };
    Some(SharedMessage {
        id: from.id,
        channel: from.channel,
        author: from.author,
        text: from.text.clone(),
        created_ms: Some(from.created_ms),
        files: from.files.clone(),
    })
}

/// `apply_op` for a write to a message that is here.
fn change_message(me: UserId, rows: &mut Rows, op: &Op) {
    let (Op::EditMessage { id, .. }
    | Op::DeleteMessage { id, .. }
    | Op::PinMessage { id, .. }
    | Op::DecideMessage { id, .. }
    | Op::SetMessageCard { id, .. }
    | Op::ReactToMessage { id, .. }) = op
    else {
        return;
    };
    let Some(message) = rows.messages.get_mut(id) else {
        return;
    };
    let mark = |on: bool| {
        on.then(|| Mark {
            by: me,
            at_ms: crate::now_ms(),
        })
    };
    match op {
        Op::EditMessage { text, mentions, .. } => {
            text.trim().clone_into(&mut message.text);
            message.mentions.clone_from(mentions);
            message.edited_ms = Some(crate::now_ms());
        }
        // What it said stays until the server took it, so an Undo before that shows it again.
        // Afterwards only the server can bring it back.
        Op::DeleteMessage { deleted, .. } => {
            let emptied = message.text.is_empty()
                && message.files.is_empty()
                && message.shared.is_none()
                && message.card.is_none();
            message.deleted = *deleted || (message.deleted && emptied);
        }
        Op::PinMessage { on, .. } => message.pinned = mark(*on),
        Op::DecideMessage { on, .. } => message.decided = mark(*on),
        Op::SetMessageCard { card, .. } => message.card = *card,
        Op::ReactToMessage { emoji, on, .. } => {
            // A workspace's own stays as it is.
            let emoji = message_emoji(emoji).unwrap_or(emoji);
            react(&mut message.reactions, emoji, me, *on);
        }
        _ => {}
    }
}

fn react(reactions: &mut Vec<MessageReaction>, emoji: &str, user: UserId, on: bool) {
    let found = reactions.iter_mut().find(|r| r.emoji == emoji);
    match (found, on) {
        (Some(reaction), true) if !reaction.users.contains(&user) => reaction.users.push(user),
        (Some(reaction), false) => reaction.users.retain(|&other| other != user),
        (None, true) => reactions.push(MessageReaction {
            emoji: emoji.to_owned(),
            users: vec![user],
        }),
        _ => {}
    }
    reactions.retain(|reaction| !reaction.users.is_empty());
}

#[cfg(test)]
mod tests;
