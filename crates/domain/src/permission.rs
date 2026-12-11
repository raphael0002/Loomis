//! The single permission check (PLAN "Roles, permissions and security").
use crate::{MembershipStatus, ProjectRole, UserId, Visibility, WorkspaceRole};

/// Who is acting: their workspace membership and their role in the target project, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Actor {
    pub user: UserId,
    pub workspace_role: WorkspaceRole,
    pub project_role: Option<ProjectRole>,
    pub can_view_financials: bool,
    pub status: MembershipStatus,
}

/// What is acted on: a project, and the issue's assignee for issue actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub visibility: Visibility,
    pub assignee: Option<UserId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    ViewProject,
    Comment,
    CreateIssue,
    EditIssue,
    ManageProject,
    ManageMembers,
    ManageBudget,
    ViewFinancials,
    ManageRates,
}

/// Whether `actor` may perform `action` on `target`. Every rule lives here.
pub fn can(actor: &Actor, action: Action, target: &Target) -> bool {
    if actor.status == MembershipStatus::Archived {
        return false;
    }
    let guest = actor.workspace_role == WorkspaceRole::Guest;
    let admin = actor.workspace_role >= WorkspaceRole::Admin;
    let in_project = actor.project_role.is_some();
    let lead = !guest && actor.project_role == Some(ProjectRole::Lead);
    let editor = !guest && actor.project_role >= Some(ProjectRole::Member);
    let finance = !guest && actor.can_view_financials;
    let sees = admin || in_project || (!guest && target.visibility == Visibility::Public);
    match action {
        Action::ViewProject => sees,
        Action::Comment => admin || in_project,
        Action::CreateIssue => admin || editor,
        Action::EditIssue => admin || editor || (in_project && target.assignee == Some(actor.user)),
        Action::ManageProject => admin || lead,
        Action::ManageMembers => admin,
        Action::ManageBudget => finance && (admin || lead),
        Action::ViewFinancials => finance && sees,
        Action::ManageRates => finance && admin,
    }
}

#[cfg(test)]
mod tests;
