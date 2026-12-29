//! Ringing people: who may ring whom, what the one called gets and the caller is told, how often
//! somebody may be rung, and how long a call goes on. Times are milliseconds since 1970.
use serde::{Deserialize, Serialize};

use crate::{
    Actor, ChannelKind, DomainError, MembershipStatus, Room, can_call_people, can_read_channel,
};

/// How long a device rings.
pub const RING_MS: i64 = 30_000;
/// Most people one person rings at once.
pub const RINGS_AT_ONCE: usize = 24;
/// Who rang the same person this often within `RINGS_WITHIN_MS` waits `RINGS_PAUSE_MS`.
pub const RINGS_MAX: usize = 3;
pub const RINGS_WITHIN_MS: i64 = 5 * 60_000;
pub const RINGS_PAUSE_MS: i64 = 5 * 60_000;
/// Longest short answer, in characters.
pub const SHORT_ANSWER_MAX: usize = 80;
/// What an app offers to say with a decline.
pub const SHORT_ANSWERS: [&str; 3] = [
    "Can't talk now",
    "I'll call you in 10 minutes",
    "In a meeting",
];
/// How long someone may take to join after they accepted, or after they began a call.
pub const JOIN_MS: i64 = 30_000;
/// Whoever is left alone in a direct call is asked after this long, and leaves after `ALONE_MAX_MS`.
pub const ALONE_ASKS_MS: i64 = 60_000;
pub const ALONE_MAX_MS: i64 = 5 * 60_000;
/// The same in a voice channel, where someone may sit and wait for others.
pub const WAITS_ASKS_MS: i64 = 5 * 60_000;
pub const WAITS_MAX_MS: i64 = 6 * 60_000;

/// Whose calls ring for someone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RingsFrom {
    #[default]
    All,
    /// People they share a channel with. A direct conversation is none.
    Shared,
    Nobody,
}

/// Someone who is called, as it matters for ringing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is a choice or a state of its own"
)]
pub struct Called {
    /// They chose Do not disturb, which everyone sees.
    pub quiet: bool,
    /// They chose to appear offline. It rings as usual, so nobody can tell.
    pub hidden: bool,
    /// They are in another call.
    pub in_call: bool,
    pub from: RingsFrom,
    pub shares_channel: bool,
    /// They muted this conversation, or turned ringing off for it.
    pub muted: bool,
}

/// What the devices of someone who is called do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ringing {
    Loud,
    /// A small card and one soft sound.
    Soft,
    /// Nothing, and the caller must not learn that: it looks and lasts like `Loud`.
    Silent,
    /// Nothing, as the caller was told before.
    Quiet,
}

impl Called {
    pub const fn ringing(self) -> Ringing {
        let wanted = match self.from {
            RingsFrom::All => true,
            RingsFrom::Shared => self.shares_channel,
            RingsFrom::Nobody => false,
        };
        if self.quiet {
            Ringing::Quiet
        } else if !wanted || self.muted {
            Ringing::Silent
        } else if self.in_call {
            Ringing::Soft
        } else {
            Ringing::Loud
        }
    }

    /// Whether the caller is told that they are in another call: also by someone who is not rung,
    /// so it says nothing about that, but never about someone who appears offline.
    pub const fn told_in_call(self) -> bool {
        self.in_call && !self.hidden
    }
}

/// Whether a channel can have a call: a voice channel, and any conversation of two.
pub fn has_calls(kind: ChannelKind, voice: bool) -> bool {
    voice || kind == ChannelKind::Direct
}

/// Whether `actor` may ring `other`, who stands to the same channel as `theirs`: both read it.
/// Nothing here depends on what `other` chose.
pub fn can_ring(actor: &Actor, room: Room, other: &Actor, theirs: Room) -> bool {
    actor.user != other.user
        && can_call_people(actor, room)
        && other.status == MembershipStatus::Active
        && can_read_channel(other, theirs)
}

/// Until when the caller has to wait, by when they rang this person before, in any order; `None`
/// when they may ring at `now_ms`.
pub fn rings_again_at(before: &[i64], now_ms: i64) -> Option<i64> {
    let mut before = before.to_vec();
    before.sort_unstable();
    let last = before.last()?;
    let first = before.len().checked_sub(RINGS_MAX).map(|at| before[at])?;
    let again = last + RINGS_PAUSE_MS;
    (last - first < RINGS_WITHIN_MS && now_ms < again).then_some(again)
}

/// One line that says why someone cannot talk; empty for none.
pub fn short_answer(text: &str) -> Result<&str, DomainError> {
    crate::moderation::one_line(text, SHORT_ANSWER_MAX)
}

/// A call as it matters for whether it is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Going {
    /// Someone is in it, or lost the connection a moment ago.
    pub alive: bool,
    /// Someone was in it before.
    pub was_alive: bool,
    /// The caller stopped ringing.
    pub stopped: bool,
    pub began_ms: i64,
    /// When the last ring that nobody has answered ends.
    pub rings_until_ms: Option<i64>,
    /// When someone last accepted who has not come yet.
    pub accepted_ms: Option<i64>,
}

impl Going {
    /// Until when the call is kept without anybody in it; it is over once that is past. A call
    /// somebody is in has no such end.
    pub fn open_until(self) -> Option<i64> {
        if self.alive {
            return None;
        }
        let begins = (!self.was_alive && !self.stopped).then_some(self.began_ms + JOIN_MS);
        let joins = self.accepted_ms.map(|at| at + JOIN_MS);
        let until = [self.rings_until_ms, begins, joins].into_iter().flatten();
        Some(until.max().unwrap_or(self.began_ms))
    }
}

/// What the app does for someone who has been alone in a direct call since then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alone {
    Waits,
    /// It asks whether they want to stay.
    Asks,
    Leaves,
}

pub const fn alone(since_ms: i64, now_ms: i64) -> Alone {
    match now_ms.saturating_sub(since_ms) {
        ALONE_MAX_MS.. => Alone::Leaves,
        ALONE_ASKS_MS.. => Alone::Asks,
        _ => Alone::Waits,
    }
}

#[cfg(test)]
mod tests;
