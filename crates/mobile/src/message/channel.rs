//! What a channel is and what is kept in it, and what was decided anywhere.
use domain::UserId;
use serde::{Deserialize, Serialize};

use super::{Chat, Colleague, Message, Person, Place, Task, TaskFile, WhoWrites};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelData {
    pub chat: Chat,
    /// Whoever made it, where that is known and they are still here.
    pub made_by: Option<Person>,
    pub made_ms: i64,
    /// How many fit in its call, where that is limited, and how many without a limit.
    pub places: Option<u8>,
    pub places_max: usize,
    pub pins: usize,
    /// The last decided first.
    pub decisions: Vec<Decision>,
    /// The tasks on and in its newest messages, the last named first.
    pub tasks: Vec<Task>,
    /// Newest first.
    pub files: Vec<TaskFile>,
    /// This person first, then by name.
    pub people: Vec<Seated>,
    /// For whoever may let them back in; the last banned first.
    pub banned: Vec<Banned>,
    /// Change its name, its topic and how many fit in its call, and archive it.
    pub can_manage: bool,
    /// Who can be added; empty for someone who may not.
    pub others: Vec<Person>,
    pub can_leave: bool,
    /// Only chosen people write here, and who does for someone who may change that.
    pub chosen: bool,
    pub writers: Option<WhoWrites>,
}

/// Someone in a channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seated {
    #[serde(flatten)]
    pub who: Colleague,
    /// Moderates the channel.
    pub moderates: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Banned {
    pub user: UserId,
    /// Unset once they left the workspace.
    pub person: Option<Person>,
    pub by: Option<Person>,
    pub at_ms: i64,
    /// May be empty.
    pub reason: String,
}

/// Decisions of every channel this person sees, the last decided first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionsData {
    pub items: Vec<Decision>,
    /// False until the server sent them: some may be missing.
    pub loaded: bool,
    /// The server has older ones than it sent.
    pub older: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub message: Message,
    pub place: Place,
    /// Who said that it is one, and when.
    pub by: Option<Person>,
    pub at_ms: i64,
}
