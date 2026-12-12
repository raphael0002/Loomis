//! Entity rows streamed to clients. Archive is a field: rows are never deleted.
use domain::{
    Filter, Grouping, IssueId, IssueType, Layout, MembershipStatus, Order, Priority, ProjectId,
    ProjectRole, SortKey, StatusCategory, UserId, ViewId, Visibility, WorkflowStateId,
    WorkspaceRole,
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
