//! The call of one channel, and what can be done with a person, there and elsewhere.
use domain::{ChannelId, Shows, UserId};
use protocol::VoicePass;
use serde::{Deserialize, Serialize};

use super::{Person, Status};

/// The way into a call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Door {
    Open(VoicePass),
    NoAccess,
    Full,
    /// The server has no calls, or they do not work now.
    Off,
    /// No answer from the server.
    Offline,
}

/// The call of a channel, also while nobody is in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceData {
    pub channel: ChannelId,
    /// The other person's in a direct one.
    pub name: String,
    pub direct: bool,
    /// Since when it goes on.
    pub began_ms: Option<i64>,
    /// What it is about; often empty.
    pub about: String,
    /// Most people in it at once.
    pub places: usize,
    /// Who is in it, the first one first.
    pub seats: Vec<Seat>,
    /// This person may speak, not only listen.
    pub may_speak: bool,
    /// This person may show a screen or a camera in it.
    pub may_show: bool,
    /// Who can be rung into it, those of the channel first; nobody into a direct one.
    pub invite: Vec<Invitee>,
    /// Someone moved this person from here to another call: join that one.
    pub moved: Option<MovedTo>,
    /// Alone in it for so long, this person is asked whether they are still there.
    pub alone_asks_ms: i64,
    /// Alone for so long, they leave.
    pub alone_leaves_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seat {
    pub person: Person,
    pub me: bool,
    /// Their own microphone and sound.
    pub muted: bool,
    pub sound_off: bool,
    /// First name of who muted them for everyone.
    pub muted_by: Option<String>,
    /// First name of who turned their sound off.
    pub sound_off_by: Option<String>,
    /// The screen and the camera the others can watch.
    pub shows: Shows,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitee {
    pub person: Person,
    pub status: Status,
    /// They are not in the channel yet: `SetChannelMember` first, then `Ring`.
    pub joins: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovedTo {
    pub channel: ChannelId,
    pub name: String,
    /// First name.
    pub by: String,
}

/// A person, as the sheet on them shows it, with what this person may do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "a yes or no for each row of the sheet"
)]
pub struct PersonData {
    pub person: Person,
    pub me: bool,
    /// Their title, or the name of their role.
    pub role: String,
    pub status: Status,
    /// The direct channel with them, whether it exists yet or not.
    pub direct: ChannelId,
    pub may_message: bool,
    pub may_call: bool,
    /// Someone is in the call with them already: it can be joined without asking.
    pub call_runs: bool,
    /// The channel the sheet is about.
    pub channel: Option<ChannelId>,
    /// In the call of that channel, and this person may act on them there.
    pub in_call: Option<InCallNow>,
    /// Whether they moderate that channel, for someone who may change that.
    pub manager: Option<bool>,
    pub may_remove: bool,
    pub may_ban: bool,
    pub may_time_out: bool,
    pub may_suspend: bool,
    pub may_ban_workspace: bool,
    /// They are timed out until then; only for whoever may end it.
    pub timed_out_until: Option<i64>,
    /// How long a time out can be.
    pub time_outs_ms: Vec<i64>,
    /// How many days of what they wrote a ban can delete.
    pub wipe_days: Vec<u8>,
    /// Most characters of a reason.
    pub reason_max: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InCallNow {
    /// Muted for everyone.
    pub muted: bool,
    /// Their sound was turned off.
    pub sound_off: bool,
    /// The calls they can be moved to.
    pub moves: Vec<MoveTo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveTo {
    pub channel: ChannelId,
    pub name: String,
    /// How many are in it.
    pub people: usize,
}

/// Keeping someone out, or letting them back in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all_fields = "camelCase")]
pub enum Keep {
    /// They read, but write, react and speak nowhere for so long; unset, it ends now.
    TimeOut {
        #[serde(default)]
        length_ms: Option<i64>,
    },
    /// Out of a channel. `wipe_days` of what they wrote there goes too.
    Channel {
        channel: ChannelId,
        #[serde(default)]
        wipe_days: Option<u8>,
    },
    Suspend,
    /// Out of the workspace, and their email with them.
    Workspace {
        #[serde(default)]
        wipe_days: Option<u8>,
    },
}

/// `Keep` for one person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeepOut {
    pub user: UserId,
    pub what: Keep,
    /// They read it; may be empty.
    #[serde(default)]
    pub reason: String,
}
