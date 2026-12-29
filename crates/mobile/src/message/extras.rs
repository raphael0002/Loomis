//! What came to the chats later: searching them, and more.
use domain::{ChannelId, UserId};
use serde::{Deserialize, Serialize};

use super::{Person, Place};

/// More calls, told apart by the same tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all_fields = "camelCase")]
pub enum Extra {
    /// Looks through every message this person may read, the newest first; replies with
    /// `FoundMessages`. `skip` are there already.
    SearchMessages {
        #[serde(default)]
        text: String,
        #[serde(default)]
        channel: Option<ChannelId>,
        #[serde(default)]
        from: Option<UserId>,
        /// Only messages with files.
        #[serde(default)]
        files: bool,
        #[serde(default)]
        before_ms: Option<i64>,
        #[serde(default)]
        skip: u32,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundMessages {
    pub items: Vec<FoundMessage>,
    pub more: bool,
    /// The server did not answer: these are only the messages on this phone.
    pub offline: bool,
    /// Too little was asked for to look.
    pub idle: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundMessage {
    pub place: Place,
    pub author: Option<Person>,
    /// Its text from a little before the first word that was looked for.
    pub text: Vec<Piece>,
    pub created_ms: i64,
}

/// A part of a found text; `hit` when it is a word that was looked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    pub text: String,
    #[serde(default)]
    pub hit: bool,
}
