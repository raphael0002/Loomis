//! Messages per direction, so neither side can send the other's.
use domain::{ChannelId, CommentId, IssueId, MessageId, Online, ProjectId, UserId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    ActivityRow, CallNow, CommentRow, InCall, MessageRow, MessageScope, Mutation, ReactionRow,
    Report, Rings, Row,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum ClientMessage {
    /// First message on a socket: resume after `last_sync_id` (0 = never synced).
    Hello {
        last_sync_id: i64,
    },
    Mutate(Mutation),
    /// Which issue this user is looking at; in memory only.
    Presence {
        viewing: Option<IssueId>,
    },
    /// Comments, reactions and activity of an issue: loaded when it is opened. With `before`, only
    /// the comments older than that one and their reactions.
    LoadHistory {
        issue: IssueId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<CommentId>,
    },
    /// A project's Insights, or with `None` those of every project this viewer reads.
    LoadInsights {
        project: Option<ProjectId>,
    },
    /// A page of messages, newest first when `before` is unset, else those numbered below it.
    LoadMessages {
        scope: MessageScope,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<i64>,
    },
    /// This person is writing in a channel, or in a thread of it. Sent every few seconds while
    /// they do; in memory only.
    Typing {
        channel: ChannelId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<MessageId>,
    },
    /// Whether this person is at this device; in memory only.
    Here {
        away: bool,
    },
    /// The voice channel this person talks in on this device, or that they left; in memory only.
    /// Said again after each reconnect while the call goes on.
    Voice {
        channel: Option<ChannelId>,
    },
    /// How this person is in the call that `Voice` named, right after it and at each change; in
    /// memory only. An app that sends it also follows `ServerMessage::Moved`.
    CallState {
        muted: bool,
        sound_off: bool,
    },
    /// What the call in this channel is about, from whoever may speak there; empty takes it away.
    /// In memory only, and gone when the call is over.
    CallAbout {
        channel: ChannelId,
        about: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum ServerMessage {
    Ack {
        mutation: Uuid,
        sync_id: i64,
    },
    Reject {
        mutation: Uuid,
        code: RejectCode,
    },
    /// Changes after the client's position, in `sync_id` order.
    Delta {
        changes: Vec<Change>,
        up_to: i64,
    },
    /// Full state in chunks when the client is too far behind; `last` ends it.
    Snapshot {
        rows: Vec<Row>,
        up_to: i64,
        last: bool,
    },
    Presence {
        user: UserId,
        viewing: Option<IssueId>,
    },
    /// The answer to `LoadHistory`; empty when the issue is not readable. `complete` is false
    /// when something did not fit in one frame.
    History {
        issue: IssueId,
        /// Oldest first.
        comments: Vec<CommentRow>,
        reactions: Vec<ReactionRow>,
        activity: Vec<ActivityRow>,
        complete: bool,
        /// The `before` asked for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<CommentId>,
        /// Ask again with this as `before` for older comments; `None` when these are the first.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        older: Option<CommentId>,
        /// Activity or reactions did not fit.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cut: bool,
    },
    /// The answer to `LoadInsights`; no report when nothing asked for is readable.
    Insights {
        project: Option<ProjectId>,
        report: Option<Box<Report>>,
    },
    /// The answer to `LoadMessages`, oldest first.
    Messages {
        scope: MessageScope,
        /// The `before` asked for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<i64>,
        rows: Vec<MessageRow>,
        /// Ask again with this as `before` for older ones; `None` when these are the first.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        older: Option<i64>,
    },
    Typing {
        channel: ChannelId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<MessageId>,
        user: UserId,
    },
    /// Someone came online, left, or went away from their desk. After connecting, one for each
    /// person who is not offline.
    Online {
        user: UserId,
        online: Online,
    },
    /// This server has voice channels. Sent after connecting.
    VoiceOffered,
    /// Which voice channel someone is in, this person too; none once they left. After connecting,
    /// one for each person in a channel this one reads.
    Voice {
        user: UserId,
        channel: Option<ChannelId>,
    },
    /// How someone is in their call, this person too: when they come in and at each change.
    InCall(InCall),
    /// When a call begins, when it changes what it is about, and when it is over. After
    /// connecting, one for each call in a channel this person reads.
    Call(CallNow),
    /// Someone moved this person: ask for a pass into `to` and join it. Whoever does not within a
    /// few seconds is only disconnected.
    Moved {
        from: ChannelId,
        to: ChannelId,
        by: UserId,
    },
    Rings(Rings),
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub sync_id: i64,
    pub row: Row,
}

/// Closed set; the client maps each to a localized message (ADR 0006).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum RejectCode {
    Forbidden,
    NotFound,
    Conflict,
    Invalid,
    VersionTooOld,
    #[serde(other)]
    Unknown,
}
