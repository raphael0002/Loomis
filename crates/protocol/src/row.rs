//! Entity rows streamed to clients. Archive is a field: rows are never deleted.
use domain::{
    CommentId, Filter, Grouping, IssueId, IssueType, Layout, MembershipStatus, NotificationId,
    Order, Priority, ProjectId, ProjectRole, Reaction, SortKey, StatusCategory, UserId, ViewId,
    Visibility, WorkflowStateId, WorkspaceRole,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Row {
    Project(ProjectRow),
    State(StateRow),
    Issue(IssueRow),
    Member(MemberRow),
    /// A saved view; only its owner receives it.
    View(ViewRow),
    /// A member's role in a project; streamed with the project.
    ProjectMember(ProjectMemberRow),
    /// Streamed with its project; clients keep only the threads they opened.
    Comment(CommentRow),
    /// One member's reaction on a comment; `on: false` once removed.
    Reaction(ReactionRow),
    /// An Inbox entry; only the person it is for receives it.
    Notification(NotificationRow),
    /// A row type from a newer server; clients skip it.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRow {
    pub id: ProjectId,
    pub key: String,
    pub name: String,
    pub color: String,
    pub lead: Option<UserId>,
    pub visibility: Visibility,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateRow {
    pub id: WorkflowStateId,
    pub project: ProjectId,
    pub name: String,
    pub category: StatusCategory,
    pub sort_key: SortKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueRow {
    pub id: IssueId,
    pub project: ProjectId,
    pub number: u32,
    pub title: String,
    pub description_md: String,
    pub state: WorkflowStateId,
    pub issue_type: IssueType,
    pub priority: Priority,
    pub assignee: Option<UserId>,
    pub sort_key: SortKey,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberRow {
    pub user: UserId,
    pub name: String,
    pub role: WorkspaceRole,
    pub status: MembershipStatus,
    #[serde(default)]
    pub email: String,
    /// Invited and not signed in yet.
    #[serde(default)]
    pub invited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectMemberRow {
    pub project: ProjectId,
    pub user: UserId,
    /// `None` once the member left the project; rows are never deleted.
    pub role: Option<ProjectRole>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewRow {
    pub id: ViewId,
    pub project: ProjectId,
    pub owner: UserId,
    pub name: String,
    pub filter: Filter,
    pub grouping: Grouping,
    pub order: Order,
    pub layout: Layout,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentRow {
    pub id: CommentId,
    pub issue: IssueId,
    pub project: ProjectId,
    pub author: UserId,
    pub parent: Option<CommentId>,
    /// Empty once archived.
    pub body_md: String,
    /// Unix time in milliseconds.
    pub created_ms: i64,
    #[serde(default)]
    pub edited: bool,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionRow {
    pub comment: CommentId,
    pub issue: IssueId,
    pub project: ProjectId,
    pub user: UserId,
    pub reaction: Reaction,
    pub on: bool,
}

/// Why someone was notified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationKind {
    /// Named with `@handle` in a comment.
    Mention,
    /// Made an issue's assignee by someone else.
    Assigned,
    /// A kind from a newer server; clients skip it.
    #[serde(other)]
    Unknown,
}

/// Ids only: what it points at is read from rows the person may see, so nothing outlives a
/// deleted comment or a lost project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationRow {
    pub id: NotificationId,
    /// Who is notified; only they ever receive the row.
    pub user: UserId,
    pub kind: NotificationKind,
    pub issue: IssueId,
    /// The issue's project, so visibility checks need no issue lookup.
    pub project: ProjectId,
    /// The comment that mentions them; `None` for an assignment.
    pub comment: Option<CommentId>,
    /// `None` for an integration.
    pub actor: Option<UserId>,
    /// Server time, milliseconds since 1970.
    pub created_ms: i64,
    pub read: bool,
}

/// What an activity row records. Values are text: ids, numbers or the new title.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityField {
    Created,
    Title,
    /// Old and new descriptions are not kept: only that it changed.
    Description,
    State,
    Priority,
    Type,
    Assignee,
    Archived,
    #[serde(other)]
    Unknown,
}

/// One field change on an issue; part of its history, never streamed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityRow {
    /// `None` for changes made by an integration.
    pub actor: Option<UserId>,
    pub field: ActivityField,
    pub old: Option<String>,
    pub new: Option<String>,
    /// Unix time in milliseconds.
    pub at_ms: i64,
}
