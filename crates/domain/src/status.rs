//! A person's status: what they chose, which rule wins, and what others are told (ADR 0015).
use serde::{Deserialize, Serialize};

use crate::{DomainError, Online, Shout};

/// The longest status text, in letters.
pub const STATUS_TEXT_MAX: usize = 80;
/// How far ahead a status can end: a year.
pub const STATUS_MAX_MS: i64 = 366 * 24 * 60 * 60 * 1000;
/// Nobody touched keyboard or mouse for this long: away.
pub const IDLE_AWAY_S: u32 = 5 * 60;
/// A device that lost its connection still counts for this long, so nobody sees a short break.
pub const OFFLINE_AFTER_MS: i64 = 20 * 1000;
/// An app put in the background on a phone counts as closed after this many seconds.
pub const POCKET_GONE_S: u32 = 60;

/// Texts to pick from, and for how many minutes each stands; none is until the day is over.
pub const QUICK_STATUS: [(&str, Option<u32>); 4] = [
    ("In a meeting", Some(60)),
    ("Lunch", Some(60)),
    ("Travelling", None),
    ("Off today", None),
];

/// What a person set their status to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Choice {
    /// As their devices say.
    #[default]
    Automatic,
    Away,
    DoNotDisturb,
    AppearOffline,
}

/// All a person chose about their status. Theirs alone: others get [`Shown`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ChosenStatus {
    pub choice: Choice,
    /// When the choice is over; do not disturb always ends.
    pub until_ms: Option<i64>,
    pub text: String,
    pub text_until_ms: Option<i64>,
    /// Nobody is told when they were last here, admins neither.
    pub hides_last_seen: bool,
}

/// What a person's devices say of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Whereabouts {
    /// As on the device where they are most.
    pub at: Online,
    pub in_call: bool,
    /// When they were last active, once no device is left.
    pub last_seen_ms: Option<i64>,
}

impl Whereabouts {
    /// Whether they are at any device, or in a call.
    pub fn is_there(&self) -> bool {
        self.in_call || self.at != Online::Offline
    }
}

/// A status as people see it, the least present first.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord, Serialize, Deserialize,
)]
pub enum Presence {
    #[default]
    Offline,
    Away,
    DoNotDisturb,
    InCall,
    Online,
}

impl Presence {
    /// Every one of them, the most present first.
    pub const ALL: [Self; 5] = [
        Self::Online,
        Self::Away,
        Self::InCall,
        Self::DoNotDisturb,
        Self::Offline,
    ];

    /// What an app of version 0.2 is told, which knows three.
    pub const fn plain(self) -> Online {
        match self {
            Self::Online | Self::InCall | Self::DoNotDisturb => Online::Active,
            Self::Away => Online::Away,
            Self::Offline => Online::Offline,
        }
    }
}

impl From<Online> for Presence {
    fn from(online: Online) -> Self {
        match online {
            Online::Active => Self::Online,
            Online::Away => Self::Away,
            Online::Offline => Self::Offline,
        }
    }
}

/// What everyone who may see a person's status is told of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Shown {
    pub presence: Presence,
    /// When do not disturb is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Only for someone offline who does not hide it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_ms: Option<i64>,
}

impl From<Presence> for Shown {
    fn from(presence: Presence) -> Self {
        Self {
            presence,
            ..Self::default()
        }
    }
}

impl ChosenStatus {
    /// The status as it is kept, or why it cannot be. What is over already is left out.
    pub fn checked(self, now_ms: i64) -> Result<Self, DomainError> {
        let text = self.text.trim();
        if text.chars().any(char::is_control) {
            return Err(DomainError::InvalidName);
        }
        if text.chars().count() > STATUS_TEXT_MAX {
            return Err(DomainError::NoteTooLong);
        }
        let ends = [self.until_ms, self.text_until_ms];
        let latest = now_ms.saturating_add(STATUS_MAX_MS);
        if ends.into_iter().flatten().any(|end| end > latest)
            || (self.choice == Choice::DoNotDisturb && self.until_ms.is_none())
        {
            return Err(DomainError::InvalidDate);
        }
        let text = text.to_owned();
        Ok(Self { text, ..self }.at(now_ms))
    }

    /// What of it still stands at `now_ms`.
    #[must_use]
    pub fn at(mut self, now_ms: i64) -> Self {
        if over(self.until_ms, now_ms) {
            self.choice = Choice::Automatic;
        }
        if self.choice == Choice::Automatic {
            self.until_ms = None;
        }
        if over(self.text_until_ms, now_ms) {
            self.text.clear();
        }
        if self.text.is_empty() {
            self.text_until_ms = None;
        }
        self
    }

    /// What was chosen, unless it is over by `now_ms`.
    fn choice_at(&self, now_ms: i64) -> Choice {
        if over(self.until_ms, now_ms) {
            Choice::Automatic
        } else {
            self.choice
        }
    }

    /// Whether the choice itself is over, whatever becomes of the text.
    pub fn is_over(&self, now_ms: i64) -> bool {
        over(self.until_ms, now_ms)
    }

    /// When the next part of it is over.
    pub fn next_end(&self) -> Option<i64> {
        [self.until_ms, self.text_until_ms]
            .into_iter()
            .flatten()
            .min()
    }

    /// Whether nothing may sound, pop up or ring for this person, a call or a new version of Loomis
    /// neither. All of it still arrives in the Inbox, and the version in About.
    pub fn quiet(&self, now_ms: i64) -> bool {
        self.choice_at(now_ms) == Choice::DoNotDisturb
    }

    /// Whether others must take this person for offline.
    pub fn hidden(&self, now_ms: i64) -> bool {
        self.choice_at(now_ms) == Choice::AppearOffline
    }

    /// Whether their phone rings, or an email goes to them, for something new; `at` is how present
    /// they are on the devices connected now.
    pub fn rings_phone(&self, at: Online, now_ms: i64) -> bool {
        match self.choice_at(now_ms) {
            Choice::DoNotDisturb => false,
            Choice::Away => true,
            Choice::Automatic | Choice::AppearOffline => at != Online::Active,
        }
    }

    /// Whether telling those who are here reaches them: do not disturb does not say they are.
    pub fn is_here(&self, whereabouts: Whereabouts, now_ms: i64) -> bool {
        whereabouts.is_there() && Shout::Here.reaches(self.shown(whereabouts, now_ms).presence)
    }

    /// What of this new choice others may see, who saw `before`: whoever appears offline changes
    /// their text as little as someone who is gone.
    #[must_use]
    pub fn outward(&self, before: Self, now_ms: i64) -> Self {
        if self.hidden(now_ms) {
            Self {
                choice: self.choice,
                until_ms: self.until_ms,
                ..before
            }
        } else {
            self.clone()
        }
    }

    /// What others are told: appear offline wins over do not disturb, that over away by hand, that
    /// over a call, and a call over what the devices say. Away by hand ends with the last device, as
    /// nobody is away who is gone; do not disturb stands, as it says what a message will not do.
    pub fn shown(&self, whereabouts: Whereabouts, now_ms: i64) -> Shown {
        let there = whereabouts.is_there();
        let Whereabouts {
            at,
            in_call,
            last_seen_ms,
        } = whereabouts;
        let presence = match self.choice_at(now_ms) {
            Choice::AppearOffline => Presence::Offline,
            Choice::DoNotDisturb => Presence::DoNotDisturb,
            Choice::Away if there => Presence::Away,
            Choice::Away | Choice::Automatic if in_call => Presence::InCall,
            Choice::Away | Choice::Automatic => at.into(),
        };
        let seen = last_seen_ms.filter(|_| presence == Presence::Offline && !self.hides_last_seen);
        Shown {
            presence,
            until_ms: self.until_ms.filter(|_| presence == Presence::DoNotDisturb),
            text: if over(self.text_until_ms, now_ms) {
                String::new()
            } else {
                self.text.clone()
            },
            last_seen_ms: seen,
        }
    }
}

/// Whether something that ends at `end_ms` is over.
fn over(end_ms: Option<i64>, now_ms: i64) -> bool {
    end_ms.is_some_and(|end| end <= now_ms)
}

#[cfg(test)]
mod tests;
