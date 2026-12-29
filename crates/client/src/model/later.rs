//! Polls, messages that wait to be sent, reminders, and how this person sorts their channels.
use domain::{ChannelId, MessageId, PictureId, UserId, poll_open};
use protocol::{ChannelLayout, Op, Poll, PollOption, ReminderRow, Row, ScheduledMessageRow};
use uuid::Uuid;

use super::{Entity, Model, Rows, chat, restore, restore_map};

impl Model {
    /// The picture of the workspace's own emoji called `name`.
    pub fn emoji_picture(&self, name: &str) -> Option<PictureId> {
        let mut emoji = self.workspace()?.emoji.iter();
        emoji
            .find(|emoji| emoji.name == name)
            .map(|emoji| emoji.picture)
    }

    /// This person's messages that wait to be sent, the next one first.
    pub fn scheduled_messages(&self) -> Vec<&ScheduledMessageRow> {
        // One that was sent at once is a message already, before the server said so.
        let waiting = (self.shown.scheduled.values())
            .filter(|waiting| !self.shown.messages.contains_key(&waiting.id));
        let mut waiting: Vec<_> = waiting.collect();
        waiting.sort_by_key(|waiting| (waiting.send_ms, waiting.id));
        waiting
    }

    pub fn scheduled_message(&self, id: MessageId) -> Option<&ScheduledMessageRow> {
        self.shown.scheduled.get(&id)
    }

    /// When this person is told of a message again, if they asked for it.
    pub fn reminder(&self, message: MessageId) -> Option<i64> {
        self.shown.reminders.get(&message).map(|row| row.at_ms)
    }

    /// What this person is told of again, the next one first.
    pub fn reminders(&self) -> Vec<&ReminderRow> {
        let mut reminders: Vec<_> = self.shown.reminders.values().collect();
        reminders.sort_by_key(|row| (row.at_ms, row.message));
        reminders
    }

    pub fn channel_layout(&self) -> &ChannelLayout {
        &self.shown.channel_layout
    }

    pub fn is_favourite(&self, channel: ChannelId) -> bool {
        self.shown.channel_layout.favourites.contains(&channel)
    }

    /// The options this person chose in a poll, by their places.
    pub fn my_vote(&self, poll: &Poll) -> Vec<u8> {
        chosen(self.me, poll)
    }

    /// `Model::inverse` for these.
    pub(super) fn later_inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::Vote { id, .. } => {
                let poll = self.message(*id)?.poll.as_deref()?;
                poll_open(poll.closed, poll.ends_ms, crate::now_ms()).then(|| Op::Vote {
                    id: *id,
                    chosen: chosen(self.me, poll),
                })
            }
            Op::ScheduleMessage { id, .. } | Op::UnscheduleMessage { id } => {
                match self.scheduled_message(*id) {
                    Some(row) => Some(Op::ScheduleMessage {
                        id: *id,
                        channel: row.channel,
                        thread: row.thread,
                        text: row.text.clone(),
                        mentions: row.mentions.clone(),
                        send_ms: row.send_ms,
                    }),
                    None => Some(Op::UnscheduleMessage { id: *id }),
                }
            }
            Op::RemindOfMessage { id, .. } => Some(Op::RemindOfMessage {
                id: *id,
                at_ms: self.reminder(*id),
            }),
            Op::SortChannels { .. } => Some(Op::SortChannels {
                layout: self.shown.channel_layout.clone(),
            }),
            _ => None,
        }
    }

    pub(super) fn restore_later(&mut self, entity: Entity) {
        let (shown, confirmed) = (&mut self.shown, &self.confirmed);
        match entity {
            Entity::Scheduled(id) => {
                restore_map(&mut shown.scheduled, &confirmed.scheduled, id);
            }
            Entity::Reminder(id) => {
                restore_map(&mut shown.reminders, &confirmed.reminders, id);
            }
            Entity::ChannelLayout => shown.channel_layout.clone_from(&confirmed.channel_layout),
            _ => {}
        }
    }
}

impl Rows {
    /// `put` for these rows.
    pub(super) fn put_later(&mut self, row: Row) -> Option<Entity> {
        match row {
            Row::ScheduledMessage(row) => {
                let id = row.id;
                restore(&mut self.scheduled, id, (!row.removed).then_some(row));
                Some(Entity::Scheduled(id))
            }
            Row::Reminder(row) => {
                let id = row.message;
                restore(&mut self.reminders, id, (!row.removed).then_some(row));
                Some(Entity::Reminder(id))
            }
            Row::ChannelLayout(row) => {
                self.channel_layout = row.layout;
                Some(Entity::ChannelLayout)
            }
            _ => None,
        }
    }
}

fn chosen(me: UserId, poll: &Poll) -> Vec<u8> {
    (0..)
        .zip(&poll.options)
        .filter(|(_, option)| option.users.contains(&me))
        .map(|(at, _)| at)
        .collect()
}

pub(super) fn entity(op: &Op) -> Option<Entity> {
    match op {
        Op::PostVoice { id, .. }
        | Op::PostPoll { id, .. }
        | Op::Vote { id, .. }
        | Op::ClosePoll { id } => Some(Entity::Message(*id)),
        Op::ScheduleMessage { id, .. } | Op::UnscheduleMessage { id } => {
            Some(Entity::Scheduled(*id))
        }
        Op::RemindOfMessage { id, .. } => Some(Entity::Reminder(*id)),
        Op::SortChannels { .. } => Some(Entity::ChannelLayout),
        _ => None,
    }
}

pub(super) fn apply_op(me: UserId, rows: &mut Rows, op: &Op) {
    match op {
        Op::PostVoice { .. } => post_voice(me, rows, op),
        Op::PostPoll { .. } => post_poll(me, rows, op),
        Op::Vote { id, chosen } => {
            if let Some(poll) = poll_mut(rows, *id) {
                vote(me, poll, chosen);
            }
        }
        Op::ClosePoll { id } => {
            if let Some(poll) = poll_mut(rows, *id) {
                poll.closed = true;
            }
        }
        Op::ScheduleMessage {
            id,
            channel,
            thread,
            text,
            mentions,
            send_ms,
        } => {
            let row = ScheduledMessageRow {
                id: *id,
                user: me,
                channel: *channel,
                thread: *thread,
                text: text.trim().to_owned(),
                mentions: mentions.clone(),
                send_ms: *send_ms,
                failed: false,
                removed: false,
            };
            rows.scheduled.insert(*id, row);
        }
        Op::UnscheduleMessage { id } => {
            rows.scheduled.remove(id);
        }
        Op::RemindOfMessage { id, at_ms } => {
            let channel = rows.messages.get(id).map(|message| message.channel);
            let row = at_ms.zip(channel).map(|(at_ms, channel)| ReminderRow {
                message: *id,
                channel,
                user: me,
                at_ms,
                removed: false,
            });
            restore(&mut rows.reminders, *id, row);
        }
        Op::SortChannels { layout } => rows.channel_layout.clone_from(layout),
        _ => {}
    }
}

fn poll_mut(rows: &mut Rows, id: MessageId) -> Option<&mut Poll> {
    rows.messages.get_mut(&id)?.poll.as_deref_mut()
}

fn post_voice(me: UserId, rows: &mut Rows, op: &Op) {
    let Op::PostVoice {
        id,
        channel,
        thread,
        file,
        voice,
        reply_to,
        quiet,
    } = op
    else {
        return;
    };
    if rows.messages.contains_key(id) {
        return;
    }
    let message = Op::PostMessage {
        id: *id,
        channel: *channel,
        thread: *thread,
        text: String::new(),
        mentions: Vec::new(),
        files: vec![*file],
        card: None,
        share: None,
        reply_to: *reply_to,
        quiet: *quiet,
        shout: None,
    };
    chat::post(me, rows, &message);
    let message = rows.messages.get_mut(id);
    if let Some(file) = message.and_then(|message| message.files.first_mut()) {
        file.voice = Some(voice.clone());
    }
}

fn post_poll(me: UserId, rows: &mut Rows, op: &Op) {
    let Op::PostPoll {
        id,
        channel,
        thread,
        question,
        options,
        many,
        secret,
        ends_ms,
    } = op
    else {
        return;
    };
    if rows.messages.contains_key(id) {
        return;
    }
    let message = Op::PostMessage {
        id: *id,
        channel: *channel,
        thread: *thread,
        text: question.clone(),
        mentions: Vec::new(),
        files: Vec::new(),
        card: None,
        share: None,
        reply_to: None,
        quiet: false,
        shout: None,
    };
    chat::post(me, rows, &message);
    let options = options.iter().map(|option| PollOption {
        text: option.trim().to_owned(),
        votes: 0,
        users: Vec::new(),
    });
    let poll = Poll {
        options: options.collect(),
        many: *many,
        secret: *secret,
        ends_ms: *ends_ms,
        closed: false,
        voters: 0,
    };
    if let Some(message) = rows.messages.get_mut(id) {
        message.poll = Some(Box::new(poll));
    }
}

/// Makes `chosen` this person's whole vote.
fn vote(me: UserId, poll: &mut Poll, chosen: &[u8]) {
    let mut voted = false;
    for (at, option) in (0..).zip(&mut poll.options) {
        let had = option.users.contains(&me);
        voted |= had;
        match (had, chosen.contains(&at)) {
            (false, true) => {
                option.users.push(me);
                option.votes += 1;
            }
            (true, false) => {
                option.users.retain(|user| *user != me);
                option.votes = option.votes.saturating_sub(1);
            }
            _ => {}
        }
    }
    match (voted, chosen.is_empty()) {
        (false, false) => poll.voters += 1,
        (true, true) => poll.voters = poll.voters.saturating_sub(1),
        _ => {}
    }
}

/// Where someone keeps a channel in their own list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shelf {
    Favourites,
    Group(Uuid),
}

/// Where `channel` is kept; `None` while it stands among the others.
pub fn shelf_of(layout: &ChannelLayout, channel: ChannelId) -> Option<Shelf> {
    if layout.favourites.contains(&channel) {
        return Some(Shelf::Favourites);
    }
    let group = (layout.groups.iter()).find(|group| group.channels.contains(&channel));
    group.map(|group| Shelf::Group(group.id))
}

/// Puts `channel` on `to`, over `before` or last; without a shelf it goes back among the others.
pub fn shelve(
    layout: &mut ChannelLayout,
    channel: ChannelId,
    to: Option<Shelf>,
    before: Option<ChannelId>,
) {
    if before == Some(channel) {
        return;
    }
    layout.favourites.retain(|other| *other != channel);
    for group in &mut layout.groups {
        group.channels.retain(|other| *other != channel);
    }
    let shelf = match to {
        Some(Shelf::Favourites) => Some(&mut layout.favourites),
        Some(Shelf::Group(id)) => (layout.groups.iter_mut())
            .find(|group| group.id == id)
            .map(|group| &mut group.channels),
        None => None,
    };
    if let Some(shelf) = shelf {
        let at = before.and_then(|before| shelf.iter().position(|other| *other == before));
        shelf.insert(at.unwrap_or(shelf.len()), channel);
    }
}

#[cfg(test)]
mod tests;
