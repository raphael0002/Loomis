//! A conversation as lines, for a list that draws only what is in view.
use domain::{Day, GROUPED_MS, MessageId, UserId};
use protocol::MessageRow;

use crate::views::planning::day_at;

/// One line of a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Line {
    /// What stands over the first message: who reads this, or that older ones are loading.
    Start,
    Day(Day),
    /// Over the first message this person has not read.
    New,
    Message {
        id: MessageId,
        /// It shows its author and time; the ones after it join it.
        head: bool,
    },
    /// Someone did something in the channel: "Ravi pinned a message".
    Event(MessageId),
    /// Under a thread's first message.
    Replies(usize),
}

impl Line {
    pub(super) const fn message(self) -> Option<MessageId> {
        match self {
            Self::Message { id, .. } | Self::Event(id) => Some(id),
            _ => None,
        }
    }
}

/// A channel's `messages`, oldest first, with their days. "New" stands over the first one by
/// someone else numbered after `new_after`; `None` for someone who only looks in.
pub(super) fn lines(messages: &[&MessageRow], new_after: Option<i64>, me: UserId) -> Vec<Line> {
    let mut lines = vec![Line::Start];
    lines.extend(run(messages, new_after, me, true));
    lines
}

/// `root` and its `answers`.
pub(super) fn thread_lines(root: &MessageRow, answers: &[&MessageRow], me: UserId) -> Vec<Line> {
    let mut lines = vec![Line::Message {
        id: root.id,
        head: true,
    }];
    lines.push(Line::Replies(answers.len()));
    lines.extend(run(answers, None, me, false));
    lines
}

fn run(messages: &[&MessageRow], new_after: Option<i64>, me: UserId, days: bool) -> Vec<Line> {
    let mut lines = Vec::with_capacity(messages.len() + 8);
    let mut before: Option<(&MessageRow, Day)> = None;
    let mut read = new_after;
    for message in messages {
        let day = day_at(message.created_ms);
        let new_day = before.is_none_or(|(_, was)| was != day);
        if days && new_day {
            lines.push(Line::Day(day));
        }
        let first_new = read.is_some_and(|read| is_new(message, read, me));
        if first_new {
            read = None;
            lines.push(Line::New);
        }
        if message.event.is_some() {
            lines.push(Line::Event(message.id));
            before = Some((message, day));
            continue;
        }
        let joins = before.is_some_and(|(last, _)| {
            last.author == message.author
                && last.card.is_none()
                && message.card.is_none()
                && last.event.is_none()
                && message.reply_to.is_none()
                && message.created_ms - last.created_ms < GROUPED_MS
        });
        lines.push(Line::Message {
            id: message.id,
            head: new_day || first_new || !joins,
        });
        before = Some((message, day));
    }
    lines
}

/// Whether `message` waits for someone who read up to number `read`: what others write does, what
/// they did does not.
pub(super) fn is_new(message: &MessageRow, read: i64, me: UserId) -> bool {
    message.number > read && message.author != me && message.event.is_none() && !message.deleted
}

/// The part of `old` that `new` replaces, and how many lines come in its place: what the list
/// measures again. The rest keeps its height and its place on the screen.
pub(super) fn changed<T: PartialEq>(
    old: &[T],
    new: &[T],
) -> Option<(std::ops::Range<usize>, usize)> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    if start == old.len() && start == new.len() {
        return None;
    }
    let most = old.len().min(new.len()) - start;
    let same = |(a, b): &(&T, &T)| a == b;
    let end = old.iter().rev().zip(new.iter().rev());
    let end = end.take(most).take_while(same).count();
    Some((start..old.len() - end, new.len() - end - start))
}

#[cfg(test)]
mod tests;
