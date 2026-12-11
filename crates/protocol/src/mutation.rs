//! Client write requests. The server validates, applies and acknowledges each one.
use domain::{
    IssueId, IssueType, Priority, ProjectId, SortKey, UserId, Visibility, WorkflowStateId,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// `id` is the client mutation id: retries with the same id apply once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mutation {
    pub id: Uuid,
    pub op: Op,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Op {
    CreateProject {
        id: ProjectId,
        key: String,
        name: String,
        color: String,
        visibility: Visibility,
    },
    /// The server assigns the issue number.
    CreateIssue {
        id: IssueId,
        project: ProjectId,
        title: String,
        description_md: String,
        state: WorkflowStateId,
        issue_type: IssueType,
        priority: Priority,
        assignee: Option<UserId>,
        sort_key: SortKey,
    },
    UpdateIssue {
        id: IssueId,
        patch: IssuePatch,
    },
    MoveIssue {
        id: IssueId,
        state: WorkflowStateId,
        sort_key: SortKey,
    },
    /// An operation from a newer client; the server rejects it.
    #[serde(other)]
    Unknown,
}

/// Changed fields only (per-field last-writer-wins). Absent = unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuePatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_md: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_type: Option<IssueType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee: Option<Assignee>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
}

/// New assignee in a patch: `Nobody` clears it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Assignee {
    Nobody,
    User(UserId),
}
