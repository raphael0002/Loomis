//! Ringing on the wire. A device always gets all of what rings for its person and whom they ring,
//! so a message that is lost or comes twice changes nothing. Times are the server's, in
//! milliseconds since 1970.
use domain::{ChannelId, RingsFrom, UserId, WorkspaceId};
use serde::{Deserialize, Serialize};

/// `POST /calls/ring`: rings people into the call of a channel, which begins with it unless one
/// goes on. The answer is [`Rung`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingPeople {
    pub workspace: WorkspaceId,
    pub channel: ChannelId,
    /// At most `domain::RINGS_AT_ONCE`.
    pub users: Vec<UserId>,
    /// Makes a private voice channel of this name for the caller and `users` first, with the id in
    /// `channel`; sent again, it is made once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rung {
    pub rings: Rings,
    /// Whom nothing was tried for, and why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<NotRung>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotRung {
    pub user: UserId,
    pub why: WhyNotRung,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum WhyNotRung {
    /// The caller rang them too often and may again then.
    TooOften { again_ms: i64 },
    /// They do not read the channel, or left the workspace.
    NotInChannel,
    /// They are in this call already, or called the caller at the same moment.
    InThisCall,
    #[serde(other)]
    Unknown,
}

/// `POST /calls/stop`: the caller stops ringing one person, or all they ring into this channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopRing {
    pub workspace: WorkspaceId,
    pub channel: ChannelId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<UserId>,
}

/// `POST /calls/answer`: this person takes or declines whatever rings for them in a channel, on
/// all their devices. Whoever takes it then asks for a pass as for any call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerRing {
    pub workspace: WorkspaceId,
    pub channel: ChannelId,
    pub accept: bool,
    /// Goes with a decline: told to the caller, and written into the conversation. As
    /// `domain::short_answer`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub said: String,
}

/// What rings for this person and whom they ring. Sent after connecting and at each change.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rings {
    /// The server's clock as it sent this.
    pub now_ms: i64,
    /// One for each channel, the first to ring first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coming: Vec<RingComing>,
    /// The last ring to each person into each call that goes on, and those that ended a moment ago.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub going: Vec<RingGoing>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingComing {
    pub channel: ChannelId,
    pub by: UserId,
    /// The device ends it then by itself.
    pub until_ms: i64,
    /// This person is in another call: a small card and one soft sound.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub soft: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingGoing {
    pub channel: ChannelId,
    pub user: UserId,
    /// While `state` still says `Ringing`, it is `NoAnswer` from then on.
    pub until_ms: i64,
    pub state: RingState,
    /// They were in another call when it began.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_call: bool,
}

/// How a ring stands, as the caller may know it. That somebody appears offline, cannot be reached
/// or silenced the caller all look like `Ringing` and then `NoAnswer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum RingState {
    Ringing,
    Accepted,
    Declined {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        said: String,
    },
    NoAnswer,
    /// They chose Do not disturb, until then if they said when: nothing rang.
    Quiet {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until_ms: Option<i64>,
    },
    #[serde(other)]
    Unknown,
}

/// Whose calls ring for this person; only they get it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingsFromRow {
    pub user: UserId,
    pub from: RingsFrom,
}

/// The call behind a line of a channel. Its people are complete once it is over; until then the
/// live state says who is in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallRecord {
    pub state: CallState,
    pub began_ms: i64,
    /// Since when there were two in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub met_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<i64>,
    /// Who was in it, in the order they came.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<UserId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallState {
    Runs,
    Over,
    /// Nobody came.
    Missed,
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests;
