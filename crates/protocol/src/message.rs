//! Messages per direction, so neither side can send the other's.
use domain::{IssueId, ProjectId, UserId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{ActivityRow, CommentRow, Mutation, ReactionRow, Report, Row};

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
    /// Comments, reactions and activity of an issue: loaded when it is opened.
    LoadHistory {
        issue: IssueId,
    },
    /// A project's Insights, or with `None` those of every project this viewer reads.
    LoadInsights {
        project: Option<ProjectId>,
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
    /// when older comments did not fit in one frame.
    History {
        issue: IssueId,
        comments: Vec<CommentRow>,
        reactions: Vec<ReactionRow>,
        activity: Vec<ActivityRow>,
        complete: bool,
    },
    /// The answer to `LoadInsights`; no report when nothing asked for is readable.
    Insights {
        project: Option<ProjectId>,
        report: Option<Box<Report>>,
    },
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
