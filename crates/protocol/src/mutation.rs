//! Client write requests. The server validates, applies and acknowledges each one.
use domain::{
    CommentId, Filter, Grouping, IssueId, IssueType, Layout, NotificationId, Order, Priority,
    ProjectId, ProjectRole, Reaction, SortKey, UserId, ViewId, Visibility, WorkflowStateId,
    WorkspaceRole,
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
    /// Creates the caller's view or replaces it whole (last writer wins).
    SaveView {
        id: ViewId,
        project: ProjectId,
        name: String,
        filter: Filter,
        grouping: Grouping,
        order: Order,
        layout: Layout,
    },
    /// Deleting a view archives it, so Undo can bring it back.
    ArchiveView {
        id: ViewId,
        archived: bool,
    },
    /// Lets `email` sign in as a member. `user` is client-made; an email that already has an
    /// account keeps that account's id. `name` is shown until their first sign-in.
    InviteMember {
        user: UserId,
        email: String,
        name: String,
        role: WorkspaceRole,
    },
    SetMemberRole {
        user: UserId,
        role: WorkspaceRole,
    },
    /// Members are never deleted; archiving ends their access and keeps their history.
    ArchiveMember {
        user: UserId,
        archived: bool,
    },
    /// `None` takes the member out of the project.
    SetProjectRole {
        project: ProjectId,
        user: UserId,
        role: Option<ProjectRole>,
    },
    /// `parent` is a top-level comment on the same issue: replies nest one level.
    CreateComment {
        id: CommentId,
        issue: IssueId,
        parent: Option<CommentId>,
        body_md: String,
    },
    EditComment {
        id: CommentId,
        body_md: String,
    },
    /// Deleting a comment archives it; `archived: false` is its Undo.
    ArchiveComment {
        id: CommentId,
        archived: bool,
    },
    /// Adds (`on`) or removes the caller's `reaction`.
    React {
        comment: CommentId,
        reaction: Reaction,
        on: bool,
    },
    /// Marks the caller's own notifications read or unread.
    ReadNotifications {
        ids: Vec<NotificationId>,
        read: bool,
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
