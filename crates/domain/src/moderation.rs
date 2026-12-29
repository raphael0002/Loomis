//! Moderation: who acts on whom in a channel, in its call and in the workspace, and for how long.
use serde::{Deserialize, Serialize};

use crate::{
    Actor, ChannelKind, DomainError, Held, Permission, RoleKind, Room, UserId, VOICE_MAX, allowed,
    can_manage_channel, can_manage_member, can_post, can_read_channel,
};

const MINUTE_MS: i64 = 60 * 1000;
const DAY_MS: i64 = 24 * 60 * MINUTE_MS;
/// The lengths a time out is offered in: 5 and 10 minutes, an hour, a day and a week.
pub const TIME_OUTS_MS: [i64; 5] = [
    5 * MINUTE_MS,
    10 * MINUTE_MS,
    60 * MINUTE_MS,
    DAY_MS,
    7 * DAY_MS,
];
/// How much of what someone wrote may be deleted with their ban, in days.
pub const WIPE_DAYS: [u8; 2] = [1, 7];
/// How far the clock of whoever sets an end may be ahead of the server's.
const CLOCK_SLACK_MS: i64 = 5 * MINUTE_MS;
/// Longest reason of a time out or a ban, in characters.
pub const REASON_MAX: usize = 200;
/// Longest line about what a call is about, in characters.
pub const CALL_ABOUT_MAX: usize = 80;
/// Fewest people a channel can limit its call to.
pub const CALL_PLACES_MIN: u8 = 2;

/// What someone may do to one other person. Taking back is the same power as doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "a yes or no for each entry of the menu on a person"
)]
pub struct Powers {
    /// Muting them, turning their sound off, moving and disconnecting them in this call.
    pub call: bool,
    /// Taking them out of the channel; they may come back.
    pub remove: bool,
    /// Banning them from the channel.
    pub ban: bool,
    pub time_out: bool,
    pub suspend: bool,
    pub ban_workspace: bool,
}

/// What `actor` may do to `person`, who holds the role `held`. `place` is the channel, as `actor`
/// stands to it, with whoever made it; without one only what is about the workspace is asked.
/// Nobody acts on themselves, on an owner, or on someone with more rights.
pub fn powers_over(
    actor: &Actor,
    place: Option<(Room, Option<UserId>)>,
    person: UserId,
    held: &Held,
) -> Powers {
    // An owner may suspend another one, as before there were bans.
    let suspend = can_manage_member(actor, held, person);
    if actor.kind.guest() || actor.timed_out || !held.is_below(actor, person) {
        let remove = place.is_some_and(|(room, creator)| {
            person != actor.user && can_manage_channel(actor, room, creator)
        });
        return Powers {
            remove,
            suspend,
            ..Powers::default()
        };
    }
    let moderates = |right| {
        place.is_some_and(|(room, creator)| {
            // A manager has the channel from whoever made it, and does not turn on them.
            let room = room.managed(room.manages && creator != Some(person));
            moderates_with(actor, room, right)
        })
    };
    let ban = moderates(Permission::ModeratePeople);
    Powers {
        call: moderates(Permission::ModerateCalls),
        remove: ban
            || place.is_some_and(|(room, creator)| can_manage_channel(actor, room, creator)),
        ban,
        time_out: allowed(actor, Permission::ModeratePeople),
        suspend,
        ban_workspace: suspend,
    }
}

/// Whether `actor` moderates the people and messages of a channel: through their role, or as
/// whoever made or manages it. [`powers_over`] says over whom.
pub fn can_moderate_channel(actor: &Actor, room: Room) -> bool {
    moderates_with(actor, room, Permission::ModeratePeople)
}

fn moderates_with(actor: &Actor, room: Room, right: Permission) -> bool {
    can_read_channel(actor, room)
        && room.kind != ChannelKind::Direct
        && !actor.kind.guest()
        && !actor.timed_out
        && (room.manages || allowed(actor, right))
}

/// Whether `actor` times people out, and so learns who is.
pub fn can_time_out(actor: &Actor) -> bool {
    allowed(actor, Permission::ModeratePeople)
}

/// Letting someone of `kind` moderate a channel too, or no longer.
pub fn can_name_manager(
    actor: &Actor,
    room: Room,
    creator: Option<UserId>,
    kind: RoleKind,
) -> bool {
    can_manage_channel(actor, room, creator) && !kind.guest()
}

/// Ringing the people of a channel. Whoever may not still answers.
pub fn can_call_people(actor: &Actor, room: Room) -> bool {
    can_read_channel(actor, room) && !actor.timed_out && allowed(actor, Permission::CallPeople)
}

/// Showing a screen or a camera in a call: whoever may speak there and has the right.
pub fn can_share_screen(actor: &Actor, room: Room) -> bool {
    can_post(actor, room) && allowed(actor, Permission::ShareScreen)
}

/// What someone shows in a call beside their voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Show {
    Screen,
    Camera,
}

impl Show {
    pub const ALL: [Self; 2] = [Self::Screen, Self::Camera];

    /// How many people show this at once in one call. The server passes each picture on to
    /// everyone in it.
    pub const fn most(self) -> usize {
        match self {
            Self::Screen => 2,
            Self::Camera => 9,
        }
    }

    /// Whether one more may show this in a call where `others` do.
    pub const fn has_room(self, others: usize) -> bool {
        others < self.most()
    }
}

/// Everything one person shows in a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Shows {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub screen: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub camera: bool,
}

impl Shows {
    pub const fn has(self, show: Show) -> bool {
        match show {
            Show::Screen => self.screen,
            Show::Camera => self.camera,
        }
    }

    #[must_use]
    pub const fn with(self, show: Show, on: bool) -> Self {
        match show {
            Show::Screen => Self { screen: on, ..self },
            Show::Camera => Self { camera: on, ..self },
        }
    }

    pub const fn is_empty(&self) -> bool {
        !self.screen && !self.camera
    }
}

/// Whether a time out may end at `until_ms`: later than now, and no more than the longest offered.
pub const fn can_time_out_until(until_ms: i64, now_ms: i64) -> bool {
    until_ms > now_ms && until_ms <= now_ms.saturating_add(TIME_OUTS_MS[4] + CLOCK_SLACK_MS)
}

/// Whether a ban may end then; `None` is a ban until someone lifts it.
pub const fn can_ban_until(until_ms: Option<i64>, now_ms: i64) -> bool {
    match until_ms {
        // Ten years, which every date the server keeps can hold.
        Some(until_ms) => until_ms > now_ms && until_ms <= now_ms.saturating_add(3_660 * DAY_MS),
        None => true,
    }
}

/// How many people fit into the call of a channel that is limited to `most`.
pub fn call_places(most: Option<u8>) -> usize {
    most.map_or(VOICE_MAX, |most| usize::from(most).min(VOICE_MAX))
}

/// Whether a call can be limited to `most` people.
pub fn can_limit_call(most: u8) -> bool {
    (CALL_PLACES_MIN..).contains(&most) && usize::from(most) <= VOICE_MAX
}

/// Why someone was timed out, banned or suspended; may be empty.
pub fn moderation_reason(raw: &str) -> Result<&str, DomainError> {
    one_line(raw, REASON_MAX)
}

/// What a call is about; empty for nothing.
pub fn call_about(raw: &str) -> Result<&str, DomainError> {
    one_line(raw, CALL_ABOUT_MAX)
}

pub(crate) fn one_line(raw: &str, most: usize) -> Result<&str, DomainError> {
    let line = raw.trim();
    if line.chars().any(char::is_control) {
        Err(DomainError::InvalidName)
    } else if line.chars().count() > most {
        Err(DomainError::NoteTooLong)
    } else {
        Ok(line)
    }
}

#[cfg(test)]
mod tests;
