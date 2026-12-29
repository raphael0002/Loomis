//! Polls, messages sent later, reminders, and how one sorts one's channels.
use std::collections::HashSet;

use crate::{Actor, DomainError, Room, UserId, can_moderate_channel, can_post, can_read_channel};

pub const POLL_OPTIONS_MIN: usize = 2;
pub const POLL_OPTIONS_MAX: usize = 10;
pub const POLL_OPTION_MAX: usize = 100;
pub const POLL_QUESTION_MAX: usize = 300;
/// How far ahead a poll may end, a message may be sent, or a reminder may come.
pub const LATER_MAX_MS: i64 = 366 * 24 * 60 * 60 * 1000;
/// Messages one person may have waiting to be sent, and reminders to come.
pub const SCHEDULED_MAX: i64 = 100;
pub const REMINDERS_MAX: i64 = 200;
pub const CHANNEL_GROUPS_MAX: usize = 50;
pub const CHANNEL_GROUP_NAME_MAX: usize = 40;
/// Channels one person may sort into favourites and groups.
pub const SORTED_CHANNELS_MAX: usize = 1000;

/// A poll's question as it is kept.
pub fn poll_question(raw: &str) -> Result<&str, DomainError> {
    let text = raw.trim();
    if text.is_empty() {
        Err(DomainError::EmptyMessage)
    } else if text.chars().count() > POLL_QUESTION_MAX {
        Err(DomainError::MessageTooLong)
    } else {
        Ok(text)
    }
}

/// A poll's options as they are kept: at least two, none empty, no two alike.
pub fn poll_options<T: AsRef<str>>(raw: &[T]) -> Result<Vec<String>, DomainError> {
    let options: Vec<String> = (raw.iter())
        .map(|option| option.as_ref().trim().to_owned())
        .filter(|option| !option.is_empty())
        .collect();
    let mut seen = HashSet::new();
    if options.len() < POLL_OPTIONS_MIN {
        Err(DomainError::EmptyName)
    } else if options.len() > POLL_OPTIONS_MAX
        || options.iter().any(|o| o.chars().count() > POLL_OPTION_MAX)
    {
        Err(DomainError::NameTooLong)
    } else if options.iter().any(|o| !seen.insert(o.to_lowercase())) {
        Err(DomainError::SameOptionTwice)
    } else {
        Ok(options)
    }
}

/// Whether a poll still takes votes.
pub const fn poll_open(closed: bool, ends_ms: Option<i64>, now_ms: i64) -> bool {
    !closed
        && match ends_ms {
            Some(ends) => now_ms < ends,
            None => true,
        }
}

/// Whether these are a choice in a poll with `options` options: none of them twice, and one at
/// most unless it takes `many`. None at all takes one's vote back.
pub fn is_vote(chosen: &[u8], options: usize, many: bool) -> bool {
    let mut seen = HashSet::new();
    (many || chosen.len() <= 1)
        && (chosen.iter()).all(|at| usize::from(*at) < options && seen.insert(*at))
}

/// Everyone who writes in a channel votes there.
pub fn can_vote(actor: &Actor, room: Room) -> bool {
    can_post(actor, room)
}

/// Who asked ends the poll before its time, or who moderates the channel.
pub fn can_close_poll(actor: &Actor, room: Room, author: UserId) -> bool {
    can_read_channel(actor, room)
        && !actor.timed_out
        && (actor.user == author || can_moderate_channel(actor, room))
}

/// Whether something can wait until `at_ms`: it is still to come, and within a year.
pub const fn can_wait_until(at_ms: i64, now_ms: i64) -> bool {
    at_ms > now_ms && at_ms - now_ms <= LATER_MAX_MS
}

/// A channel group's name as it is kept.
pub fn channel_group_name(raw: &str) -> Result<&str, DomainError> {
    let name = raw.trim();
    if name.is_empty() {
        Err(DomainError::EmptyName)
    } else if name.chars().count() > CHANNEL_GROUP_NAME_MAX {
        Err(DomainError::NameTooLong)
    } else {
        Ok(name)
    }
}

#[cfg(test)]
mod tests;
