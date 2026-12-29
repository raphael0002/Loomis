//! Chat on the wire: channels, their people, messages, and what is only live.
use domain::{
    AttachmentId, ChannelId, ChannelKind, IssueId, MessageId, NotificationId, Notify, Shout,
    UserId, WorkspaceId, Writers,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{CallRecord, Secret};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelRow {
    pub id: ChannelId,
    pub kind: ChannelKind,
    /// Empty for a direct channel, which goes by the other person.
    pub name: String,
    #[serde(default)]
    pub topic: String,
    pub creator: Option<UserId>,
    /// Server time, milliseconds since 1970.
    pub created_ms: i64,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub writers: Writers,
    /// People talk in it. It holds messages as any other, which is all an older app shows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub voice: bool,
    /// Most people in its call, where that is fewer than `domain::VOICE_MAX`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_places: Option<u8>,
}

/// `POST /voice/join`: a pass into a voice channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinVoice {
    pub workspace: WorkspaceId,
    pub channel: ChannelId,
}

/// Where the call is and what lets this person in, for one minute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoicePass {
    pub url: String,
    pub pass: Secret,
}

/// Someone in a channel; everyone who reads the channel gets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelMemberRow {
    pub channel: ChannelId,
    pub user: UserId,
    #[serde(default)]
    pub removed: bool,
    /// Chosen to write where [`Writers::Chosen`] do.
    #[serde(default)]
    pub writes: bool,
    /// Named to moderate the channel and its calls, as whoever made it does without this.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manager: bool,
}

/// How far someone has read; only they get it, and in a direct channel the other person too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelReadRow {
    pub channel: ChannelId,
    pub user: UserId,
    /// The number of the last message they read; 0 for none.
    pub up_to: i64,
    /// They marked it unread from there: it counts although it is lower than before.
    #[serde(default)]
    pub back: bool,
}

/// What someone hears about a channel; only they get it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelNotifyRow {
    pub channel: ChannelId,
    pub user: UserId,
    pub notify: Notify,
    /// Until then they hear nothing about it. Server time, milliseconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted_until_ms: Option<i64>,
    /// Calls into it do not ring.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rings_off: bool,
}

/// A message with everything on it, so one row always shows it as it is now. A deleted one keeps
/// its place and its answers and nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageRow {
    pub id: MessageId,
    pub channel: ChannelId,
    pub author: UserId,
    /// The server's number, which orders a channel's messages and answers; 0 until it has one.
    pub number: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The message this one answers, itself not an answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<MessageId>,
    /// The message it replies to: in the same channel, and in the same thread if it is in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<MessageId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shout: Option<Shout>,
    /// What happened, for a line that nobody wrote; `text` says it for apps that do not know it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<MessageEvent>,
    /// The call that a [`MessageEvent::Call`] is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<Box<CallRecord>>,
    /// What it asks everyone; `text` is the question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll: Option<Box<Poll>>,
    /// Server time, milliseconds since 1970.
    pub created_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    /// The people it mentions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<UserId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<MessageFile>,
    /// The task whose card it shows; someone who cannot see that task has no row for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<IssueId>,
    /// The message it passes on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<SharedMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<Mark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided: Option<Mark>,
    /// In the order they first came.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<MessageReaction>,
    /// How many answers it has, who wrote them (the first few people) and when the last one came.
    #[serde(default, skip_serializing_if = "zero")]
    pub replies: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repliers: Vec<UserId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reply_ms: Option<i64>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
const fn zero(count: &u32) -> bool {
    *count == 0
}

impl MessageRow {
    /// Takes away everything a deleted message no longer shows.
    #[must_use]
    pub fn emptied(self) -> Self {
        Self {
            text: String::new(),
            edited_ms: None,
            deleted: true,
            reply_to: None,
            shout: None,
            call: None,
            poll: None,
            mentions: Vec::new(),
            files: Vec::new(),
            card: None,
            shared: None,
            pinned: None,
            decided: None,
            reactions: Vec::new(),
            ..self
        }
    }
}

/// Something that happened in a channel. It tells nobody and counts as nothing unread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageEvent {
    /// The author pinned the message in `reply_to`.
    Pin,
    /// The author began the call in [`MessageRow::call`].
    Call,
    /// An event from a newer server.
    #[serde(other)]
    Unknown,
}

/// A file on a message (metadata only; bytes come through a signed link).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageFile {
    pub id: AttachmentId,
    pub name: String,
    pub size: u64,
    pub mime: String,
    /// It is a spoken message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<VoiceNote>,
}

/// What is shown of a spoken message before it is heard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceNote {
    pub ms: u32,
    /// How loud each part of it is, from 0 to 100.
    pub bars: Vec<u8>,
}

/// Who pinned a message or marked it as a decision, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub by: UserId,
    pub at_ms: i64,
}

/// Everyone who answered a message with one emoji.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageReaction {
    /// One `domain::message_emoji` knows.
    pub emoji: String,
    pub users: Vec<UserId>,
}

/// A message passed on into another channel, as it reads now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedMessage {
    pub id: MessageId,
    /// The nil id for whoever does not read that channel: they learn who said it, not where.
    pub channel: ChannelId,
    pub author: UserId,
    /// What it said when it was passed on.
    pub text: String,
    /// When it was written. Server time, milliseconds since 1970; `None` from an older server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_ms: Option<i64>,
    /// Its files; whoever reads the message that passes it on may open them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<MessageFile>,
}

/// A question to everyone in a channel, with how it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Poll {
    pub options: Vec<PollOption>,
    /// Whether one person may choose several.
    #[serde(default)]
    pub many: bool,
    /// Whether nobody sees who chose what.
    #[serde(default)]
    pub secret: bool,
    /// Server time, milliseconds since 1970.
    #[serde(default)]
    pub ends_ms: Option<i64>,
    /// Someone ended it before its time.
    #[serde(default)]
    pub closed: bool,
    /// How many people voted.
    #[serde(default)]
    pub voters: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollOption {
    pub text: String,
    #[serde(default)]
    pub votes: u32,
    /// Who chose it, in the order they did. In a secret poll the reader alone, if they did.
    #[serde(default)]
    pub users: Vec<UserId>,
}

/// A message that is sent later, for its author alone; the message will have the same id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledMessageRow {
    pub id: MessageId,
    pub user: UserId,
    pub channel: ChannelId,
    #[serde(default)]
    pub thread: Option<MessageId>,
    pub text: String,
    #[serde(default)]
    pub mentions: Vec<UserId>,
    /// Server time, milliseconds since 1970.
    pub send_ms: i64,
    /// Its time came and it could not be sent.
    #[serde(default)]
    pub failed: bool,
    /// Sent, or taken back.
    #[serde(default)]
    pub removed: bool,
}

/// When someone wants to be told of a message again; only they get it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderRow {
    pub message: MessageId,
    pub channel: ChannelId,
    pub user: UserId,
    /// Server time, milliseconds since 1970.
    pub at_ms: i64,
    /// It came, or was taken back.
    #[serde(default)]
    pub removed: bool,
}

/// How someone sorts their channels. One in neither stands where it would without.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelLayout {
    #[serde(default)]
    pub favourites: Vec<ChannelId>,
    #[serde(default)]
    pub groups: Vec<ChannelGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelGroup {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub channels: Vec<ChannelId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelLayoutRow {
    /// Whose it is; only they get it.
    pub user: UserId,
    pub layout: ChannelLayout,
}

/// A message someone keeps for later; only they get it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedMessageRow {
    pub message: MessageId,
    pub channel: ChannelId,
    pub user: UserId,
    /// Server time, milliseconds since 1970.
    pub saved_ms: i64,
    #[serde(default)]
    pub removed: bool,
}

/// Why a message is in someone's Activity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChatNoticeKind {
    Mention,
    /// It answers their message.
    Reply,
    /// It tells everyone in the channel, or those who are online.
    Shout,
    /// Their call was not taken; the message is the line about the call.
    MissedCall,
    /// They asked to be told of it again.
    Reminder,
    /// A kind from a newer server.
    #[serde(other)]
    Unknown,
}

/// An Activity entry about a message: read and unread through `Op::ReadNotifications`, like the
/// ones about tasks. Its own row, as older apps know only entries that name a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatNoticeRow {
    pub id: NotificationId,
    /// Who it is for; only they get it.
    pub user: UserId,
    pub kind: ChatNoticeKind,
    pub channel: ChannelId,
    pub message: MessageId,
    /// The message's number: read once the channel was read up to it.
    pub number: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<MessageId>,
    pub actor: UserId,
    /// Server time, milliseconds since 1970.
    pub created_ms: i64,
    pub read: bool,
}

/// Which messages a client asks for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum MessageScope {
    /// A channel's own messages, without answers.
    Channel { channel: ChannelId },
    /// The answers to a message.
    Thread { root: MessageId },
    /// A channel's pinned messages, decisions, and messages with a file or a task.
    Details { channel: ChannelId },
    /// The messages marked as decisions in every channel the reader may read.
    Decisions,
    /// These messages, wherever they are: what someone saved or was told about.
    Exactly { ids: Vec<MessageId> },
    #[serde(other)]
    Unknown,
}

/// `POST /workspaces/{id}/message-search`: messages with these words, or by someone or with files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageSearch {
    pub text: String,
    #[serde(default)]
    pub channel: Option<ChannelId>,
    #[serde(default)]
    pub from: Option<UserId>,
    /// Only messages that have files.
    #[serde(default)]
    pub files: bool,
    /// Written before this time, milliseconds since 1970.
    #[serde(default)]
    pub before_ms: Option<i64>,
    /// As many of the newest are left out.
    #[serde(default)]
    pub skip: u32,
}

/// The newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessagesFound {
    pub messages: Vec<MessageRow>,
    /// There are older ones.
    pub more: bool,
}

#[cfg(test)]
mod tests;
