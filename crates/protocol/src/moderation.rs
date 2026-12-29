//! Moderation on the wire: time outs, bans, how each person is in a call, and what others do to
//! them there.
use domain::{ChannelId, Show, Shows, UserId, WorkspaceId};
use serde::{Deserialize, Serialize};

/// Someone who may not write, react, speak or ring for a while. They get it, and whoever may time
/// people out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeOutRow {
    pub user: UserId,
    /// It ends by itself then, on the server's clock, without another row. Milliseconds since
    /// 1970; `None` once it was lifted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<i64>,
    pub by: UserId,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// Someone who may not read or join a channel until the ban is lifted. They get it, and whoever
/// moderates the channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelBanRow {
    pub channel: ChannelId,
    pub user: UserId,
    /// The channel's name when it happened: the banned person has no row of the channel any more.
    pub name: String,
    pub by: UserId,
    /// Server time, milliseconds since 1970.
    pub at_ms: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lifted: bool,
}

/// Someone who is suspended and whose email cannot be invited again. Only for whoever manages
/// members.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceBanRow {
    pub user: UserId,
    pub email: String,
    pub by: UserId,
    /// Server time, milliseconds since 1970.
    pub at_ms: i64,
    /// The server lifts it then; `None` until someone does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lifted: bool,
}

/// How someone is in a call: live, for everyone who may read its channel. That they are in it, and
/// that they left, `ServerMessage::Voice` says, which comes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InCall {
    pub user: UserId,
    pub channel: ChannelId,
    /// When they came in. Server time, milliseconds since 1970.
    pub since_ms: i64,
    /// Their own microphone and sound, as their app says it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sound_off: bool,
    /// Who muted them for everyone: they cannot turn their microphone on until that is lifted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted_by: Option<UserId>,
    /// Who turned their sound off: they hear nobody until that is lifted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_off_by: Option<UserId>,
    /// What they show, as the server lets them.
    #[serde(default, skip_serializing_if = "Shows::is_empty")]
    pub shows: Shows,
}

/// The call of a channel as a whole: live, for everyone who may read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallNow {
    pub channel: ChannelId,
    /// When it began. Server time, milliseconds since 1970; `None` once it is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub began_ms: Option<i64>,
    /// What it is about; empty when nobody said.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
}

/// `POST /voice/show`: before this person shows a screen or their camera in the call they are in,
/// and once they no longer do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowInCall {
    pub workspace: WorkspaceId,
    pub channel: ChannelId,
    pub show: Show,
    pub on: bool,
}

/// `POST /voice/moderate`: something done to someone in a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModerateCall {
    pub workspace: WorkspaceId,
    pub channel: ChannelId,
    pub user: UserId,
    pub action: CallAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum CallAction {
    /// Takes their microphone away for everyone, or gives it back; it stays off until they turn it
    /// on. Holds until it is lifted or the call is over, also when they leave and come back.
    Mute { on: bool },
    /// The same for what they hear.
    SoundOff { on: bool },
    /// Into the call of another channel that they may join.
    Move { to: ChannelId },
    /// Out of the call; they may come back.
    Disconnect,
    /// An action from a newer app; the server refuses it.
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests;
