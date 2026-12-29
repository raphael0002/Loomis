//! What came to the chats later: searching them, and more.
use domain::{AttachmentId, ChannelId, MessageId, PictureId, UserId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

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
    /// Asks everyone in a chat to choose.
    PostPoll(NewPoll),
    /// Chooses an option by its place, or takes the choice back.
    Vote {
        id: MessageId,
        option: u8,
    },
    /// Nobody can vote any more.
    ClosePoll {
        id: MessageId,
    },
    /// Sends words when their time comes.
    SendLater {
        channel: ChannelId,
        #[serde(default)]
        thread: Option<MessageId>,
        text: String,
        #[serde(default)]
        mentions: Vec<UserId>,
        at_ms: i64,
    },
    /// Gives a message that waits another time.
    MoveLater {
        id: MessageId,
        at_ms: i64,
    },
    /// Sends a message that waits at once.
    SendWaiting {
        id: MessageId,
    },
    /// Does not send it. Replies with its words as a `Draft`, to change them.
    DropLater {
        id: MessageId,
    },
    /// Tells this person of a message again then, or no longer.
    Remind {
        id: MessageId,
        #[serde(default)]
        at_ms: Option<i64>,
    },
    /// Makes a file of what the microphone gave: 16-bit samples of one channel, 16 000 in a
    /// second. They go. Replies with `VoiceMade`.
    FinishVoice {
        path: String,
    },
    /// Sends a file that `FinishVoice` made.
    SendVoice {
        channel: ChannelId,
        #[serde(default)]
        thread: Option<MessageId>,
        path: String,
        #[serde(default)]
        reply_to: Option<MessageId>,
        #[serde(default)]
        quiet: bool,
    },
    /// Replies with the path of a spoken message on this phone.
    HearVoice {
        id: AttachmentId,
    },
    /// Keeps a chat among this person's favourites, or no longer.
    Favour {
        channel: ChannelId,
        on: bool,
    },
    /// Keeps a chat in a group, or without one in none.
    MoveToGroup {
        channel: ChannelId,
        #[serde(default)]
        group: Option<Uuid>,
    },
    /// Moves a chat past its neighbour in its group or among the favourites.
    MoveInGroup {
        channel: ChannelId,
        up: bool,
    },
    /// Makes a group, with a chat in it if one is given.
    MakeGroup {
        name: String,
        #[serde(default)]
        channel: Option<ChannelId>,
    },
    NameGroup {
        id: Uuid,
        name: String,
    },
    /// Its chats go back among the others.
    RemoveGroup {
        id: Uuid,
    },
    /// Adds an emoji of the workspace's own: the picture in the file at `path`.
    AddEmoji {
        name: String,
        path: String,
    },
    RemoveEmoji {
        name: String,
    },
}

/// One of the workspace's own emoji, which a text carries as ":name:".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnEmoji {
    pub name: String,
    pub picture: PictureId,
    /// Who added it, unless they left.
    pub by: Option<String>,
}

/// Chats that this person keeps together: in a group, or without an `id` as favourites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kin {
    pub id: Option<Uuid>,
    pub name: String,
    pub chats: Vec<ChannelId>,
}

/// How long a spoken message is, and how loud each part of it, from 0 to 100.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Voice {
    pub ms: u32,
    pub bars: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceMade {
    pub path: String,
    #[serde(flatten)]
    pub voice: Voice,
}

/// A message that waits for its time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    pub id: MessageId,
    /// Where it goes; without a message.
    pub place: Place,
    /// In one line.
    pub said: String,
    pub at_ms: i64,
    /// Its time came and it could not be sent.
    pub failed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewPoll {
    pub channel: ChannelId,
    #[serde(default)]
    pub thread: Option<MessageId>,
    pub question: String,
    /// Empty ones are left out.
    pub options: Vec<String>,
    /// One person may choose several.
    #[serde(default)]
    pub many: bool,
    /// Nobody sees who chose what.
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub ends_ms: Option<i64>,
}

/// A poll under its question, as it stands for this person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "separate facts the app draws"
)]
pub struct Poll {
    pub choices: Vec<PollChoice>,
    pub many: bool,
    pub secret: bool,
    /// How many people voted.
    pub voters: u32,
    /// It has not ended; at `ends_ms` it does by itself.
    pub open: bool,
    pub ends_ms: Option<i64>,
    pub can_vote: bool,
    pub can_end: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PollChoice {
    pub text: String,
    pub votes: u32,
    pub mine: bool,
    /// Who chose it, by first name and "You"; nobody when that is hidden.
    pub names: Vec<String>,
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
