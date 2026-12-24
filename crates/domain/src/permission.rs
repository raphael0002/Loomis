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
    /// Moving dates and changing links on the timeline.
    PlanTimeline,
    ManageProject,
    ManageMembers,
    ManageBudget,
    ViewFinancials,
    ManageRates,
}

/// Workspace setting `members_can_create_projects` when unset: members may create projects.
pub const MEMBERS_CREATE_PROJECTS_BY_DEFAULT: bool = true;

/// Creating a project is a workspace right: admins always, members when the workspace setting
/// allows it (`None` = unset, see the default above), guests never (PLAN roles).
pub fn can_create_project(actor: &Actor, members_may_create: Option<bool>) -> bool {
    if actor.status == MembershipStatus::Archived {
        return false;
    }
    match actor.workspace_role {
        WorkspaceRole::Guest => false,
        WorkspaceRole::Member => members_may_create.unwrap_or(MEMBERS_CREATE_PROJECTS_BY_DEFAULT),
        WorkspaceRole::Admin | WorkspaceRole::Owner => true,
    }
}

/// Purging deletes an archived issue for good: active admins and owners only.
pub fn can_purge(actor: &Actor) -> bool {
    actor.status == MembershipStatus::Active
        && matches!(
            actor.workspace_role,
            WorkspaceRole::Admin | WorkspaceRole::Owner
        )
}

/// The member directory (names and roles) is visible to every active member, guests included.
pub fn can_view_members(actor: &Actor) -> bool {
    actor.status == MembershipStatus::Active
}

/// Emails in the member directory: active members and admins; guests see names and roles only.
pub fn can_view_emails(actor: &Actor) -> bool {
    actor.status == MembershipStatus::Active && actor.workspace_role != WorkspaceRole::Guest
}

/// Inviting people at all: active admins and owners.
pub fn can_invite(actor: &Actor) -> bool {
    actor.status == MembershipStatus::Active && actor.workspace_role >= WorkspaceRole::Admin
}

/// The workspace time zone and calendar set the days every chart and plan counts in: active admins
/// and owners.
pub fn can_set_time_zone(actor: &Actor) -> bool {
    actor.status == MembershipStatus::Active && actor.workspace_role >= WorkspaceRole::Admin
}

/// The role a member with `member` rights may hold in a project: a guest never leads, so a
/// lead who becomes a guest stays in the project as a member.
pub fn project_role_for(member: WorkspaceRole, role: ProjectRole) -> ProjectRole {
    if member == WorkspaceRole::Guest && role == ProjectRole::Lead {
        ProjectRole::Member
    } else {
        role
    }
}

/// Whether a member may be a project's lead: active, and with rights to lead.
pub fn can_lead(member: WorkspaceRole, status: MembershipStatus) -> bool {
    status == MembershipStatus::Active
        && project_role_for(member, ProjectRole::Lead) == ProjectRole::Lead
}

/// Inviting (`current` = `None`), re-roling or archiving a member as `new`: admins do it, only
/// owners touch owners, and nobody acts on themself, so a workspace always keeps an owner.
pub fn can_manage_member(
    actor: &Actor,
    current: Option<WorkspaceRole>,
    new: WorkspaceRole,
    target: UserId,
) -> bool {
    let owner_touched = current == Some(WorkspaceRole::Owner) || new == WorkspaceRole::Owner;
    can_invite(actor)
        && target != actor.user
        && (!owner_touched || actor.workspace_role == WorkspaceRole::Owner)
}

/// Why finance access cannot be given or taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinanceDenied {
    /// Only active admins with finance access change it.
    NotFinanceAdmin,
    /// Nobody changes their own, so one finance admin always remains.
    Own,
    /// Guests never see money.
    Guest,
    /// Only owners change an owner's.
    Owner,
}

/// Giving or taking finance access from `target`, whose workspace role is `member`: `None`
/// when `actor` may.
pub fn finance_denied(
    actor: &Actor,
    member: WorkspaceRole,
    target: UserId,
    on: bool,
) -> Option<FinanceDenied> {
    if actor.status != MembershipStatus::Active
        || actor.workspace_role < WorkspaceRole::Admin
        || !actor.can_view_financials
    {
        Some(FinanceDenied::NotFinanceAdmin)
    } else if target == actor.user {
        Some(FinanceDenied::Own)
    } else if on && member == WorkspaceRole::Guest {
        Some(FinanceDenied::Guest)
    } else if member == WorkspaceRole::Owner && actor.workspace_role != WorkspaceRole::Owner {
        Some(FinanceDenied::Owner)
    } else {
        None
    }
}

/// `finance_denied` as a yes or no.
pub fn can_set_finance(actor: &Actor, member: WorkspaceRole, target: UserId, on: bool) -> bool {
    finance_denied(actor, member, target, on).is_none()
}

/// Giving a `member` a role in a project (`None` removes it): admins or the project's lead;
/// a guest can never lead.
pub fn can_set_project_role(
    actor: &Actor,
    member: WorkspaceRole,
    role: Option<ProjectRole>,
) -> bool {
    let fits = role.is_none_or(|role| project_role_for(member, role) == role);
    // `ManageProject` does not depend on visibility: admins or the project's lead, either way.
    let target = Target {
        visibility: Visibility::Private,
        assignee: None,
    };
    fits && can(actor, Action::ManageProject, &target)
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
        Action::CreateIssue | Action::PlanTimeline => admin || editor,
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
