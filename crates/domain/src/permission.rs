//! The single permission check. A role's levels (`access.rs`) say how far each right reaches;
//! this says what that means for one project, task or person.
use crate::{
    Level, MembershipStatus, Permission, ProjectRole, Rights, RoleKind, UserId, Visibility,
};

/// Who is acting: their role with what it really gives them (`Rights::held`), and their role in
/// the target project, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Actor {
    pub user: UserId,
    pub kind: RoleKind,
    pub rights: Rights,
    pub project_role: Option<ProjectRole>,
    pub status: MembershipStatus,
    /// Until this ends they write, react, speak and ring nowhere; everything else goes on.
    pub timed_out: bool,
}

/// What is acted on: a project, and the issue's assignee for issue actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    /// Kept for older apps; who sees a project depends on their role and the project's people.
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
    /// Seeing a project's hours and money budgets.
    ViewBudget,
    ManageBudget,
    /// Seeing a project's rates, costs, expenses and profit.
    ViewFinancials,
    /// Logging expenses and setting how a project bills.
    ManageCosts,
    ManageRates,
}

/// Whether `actor` has a right that is a plain yes or no.
pub fn allowed(actor: &Actor, permission: Permission) -> bool {
    actor.status == MembershipStatus::Active && actor.rights.level(permission) == Level::All
}

/// Whether `actor`'s right reaches `person`; `leads` is whether `actor` leads them.
pub fn reaches(actor: &Actor, permission: Permission, person: UserId, leads: bool) -> bool {
    actor.status == MembershipStatus::Active
        && match actor.rights.level(permission) {
            Level::No => false,
            Level::Own => person == actor.user,
            Level::Team => person == actor.user || leads,
            Level::All => true,
        }
}

pub fn can_create_project(actor: &Actor) -> bool {
    allowed(actor, Permission::CreateProjects)
}

/// Purging deletes an archived issue for good: whoever runs the workspace.
pub fn can_purge(actor: &Actor) -> bool {
    can_run_workspace(actor) && allowed(actor, Permission::EditTasks)
}

/// The member directory (names and roles) is visible to every active member, guests included.
pub fn can_view_members(actor: &Actor) -> bool {
    actor.status == MembershipStatus::Active
}

/// Emails in the member directory; guests see names and roles only.
pub fn can_view_emails(actor: &Actor) -> bool {
    actor.status == MembershipStatus::Active && !actor.kind.guest()
}

/// Inviting and suspending people.
pub fn can_invite(actor: &Actor) -> bool {
    allowed(actor, Permission::ManageMembers)
}

/// The workspace's name, calendar, time zone, currency and sign-in rules.
pub fn can_run_workspace(actor: &Actor) -> bool {
    allowed(actor, Permission::ManageMembers)
}

/// Tracking time: whoever may see their own.
pub fn can_track_time(actor: &Actor) -> bool {
    reaches(actor, Permission::SeeTime, actor.user, false)
}

/// The role a member of `kind` may hold in a project: a guest never leads, so a lead who becomes
/// a guest stays in the project as a member.
pub fn project_role_for(kind: RoleKind, role: ProjectRole) -> ProjectRole {
    if kind.guest() && role == ProjectRole::Lead {
        ProjectRole::Member
    } else {
        role
    }
}

/// Whether a member may be a project's lead: active, and with rights to lead.
pub fn can_lead(kind: RoleKind, status: MembershipStatus) -> bool {
    status == MembershipStatus::Active
        && project_role_for(kind, ProjectRole::Lead) == ProjectRole::Lead
}

/// A role as someone holds it, without what a finance switch adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub kind: RoleKind,
    pub rights: Rights,
}

impl Held {
    pub fn built_in(kind: RoleKind) -> Self {
        Self {
            kind,
            rights: kind.rights(),
        }
    }

    /// Whether `actor` may moderate `person`, who holds this role: never themself, an owner, or
    /// someone with more rights.
    pub(crate) fn is_below(&self, actor: &Actor, person: UserId) -> bool {
        person != actor.user && self.kind != RoleKind::Owner && self.below(actor)
    }

    /// Whether `actor` is no less than this role: only then may they give it or act on its holder.
    fn below(&self, actor: &Actor) -> bool {
        self.rights.held(self.kind, false).within(&actor.rights)
            && (self.kind != RoleKind::Owner || actor.kind == RoleKind::Owner)
    }
}

/// Inviting someone as `role`.
pub fn can_invite_as(actor: &Actor, role: &Held) -> bool {
    can_invite(actor) && role.below(actor)
}

/// Suspending `target`, letting them back in or signing them out. Nobody acts on themself, so a
/// workspace always keeps an owner.
pub fn can_manage_member(actor: &Actor, current: &Held, target: UserId) -> bool {
    can_invite(actor) && target != actor.user && current.below(actor)
}

/// Setting the hours a week `target` agreed to, one's own too.
pub fn can_set_week_hours(actor: &Actor, current: &Held, target: UserId) -> bool {
    can_invite(actor) && (target == actor.user || can_manage_member(actor, current, target))
}

/// Giving `target` another role.
pub fn can_change_role(actor: &Actor, current: &Held, new: &Held, target: UserId) -> bool {
    allowed(actor, Permission::ManageRoles)
        && target != actor.user
        && current.below(actor)
        && new.below(actor)
}

/// Putting `user` in `lead`'s team, which may let `lead` see their hours and work: only someone
/// who sees everyone's and approves everyone's time, as a lead does both for their team. Guests
/// neither lead nor are led.
pub fn can_set_lead(actor: &Actor, user: (UserId, RoleKind), lead: (UserId, RoleKind)) -> bool {
    can_invite(actor)
        && [
            Permission::SeePeople,
            Permission::SeeTime,
            Permission::ApproveTime,
        ]
        .into_iter()
        .all(|permission| allowed(actor, permission))
        && user.0 != lead.0
        && !user.1.guest()
        && !lead.1.guest()
}

/// Why finance access cannot be given or taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinanceDenied {
    /// Only someone who changes roles and sees money themself.
    NotFinanceAdmin,
    /// Nobody changes their own.
    Own,
    /// Guests never see money.
    Guest,
    /// Their role has it already.
    Always,
}

/// Giving or taking finance access from `target`, who holds `role`: `None` when `actor` may.
pub fn finance_denied(actor: &Actor, role: &Held, target: UserId) -> Option<FinanceDenied> {
    let money = [Permission::SeeBudgets, Permission::SeeRates];
    if role.kind.guest() {
        Some(FinanceDenied::Guest)
    } else if money.iter().all(|&right| role.rights.has(right)) {
        Some(FinanceDenied::Always)
    } else if !allowed(actor, Permission::ManageRoles)
        || !money.iter().all(|&right| allowed(actor, right))
    {
        Some(FinanceDenied::NotFinanceAdmin)
    } else if target == actor.user {
        Some(FinanceDenied::Own)
    } else {
        None
    }
}

/// Giving a member of `kind` a role in a project (`None` removes it): whoever manages it; a guest
/// can never lead.
pub fn can_set_project_role(actor: &Actor, kind: RoleKind, role: Option<ProjectRole>) -> bool {
    let fits = role.is_none_or(|role| project_role_for(kind, role) == role);
    let target = Target {
        visibility: Visibility::Private,
        assignee: None,
    };
    fits && can(actor, Action::ManageProject, &target)
}

/// Whether `actor` may perform `action` on `target`. Every rule lives here.
pub fn can(actor: &Actor, action: Action, target: &Target) -> bool {
    let in_project = actor.project_role.is_some();
    let sees = actor.status == MembershipStatus::Active
        && match actor.rights.level(Permission::SeeProjects) {
            Level::No => false,
            Level::Own | Level::Team => in_project,
            Level::All => true,
        };
    if !sees {
        return false;
    }
    let edits = actor.rights.level(Permission::EditTasks);
    let everywhere = edits == Level::All;
    let member = !actor.kind.guest()
        && edits >= Level::Team
        && actor.project_role >= Some(ProjectRole::Member);
    let own = in_project && edits >= Level::Own && target.assignee == Some(actor.user);
    let manages = everywhere || (member && actor.project_role == Some(ProjectRole::Lead));
    let has = |permission| allowed(actor, permission);
    match action {
        Action::ViewProject => true,
        Action::Comment => everywhere || in_project,
        Action::CreateIssue => everywhere || member,
        Action::EditIssue => everywhere || member || own,
        Action::PlanTimeline => (everywhere || member || own) && has(Permission::PlanTimeline),
        Action::ManageProject => manages,
        Action::ViewBudget => has(Permission::SeeBudgets),
        Action::ManageBudget => has(Permission::SeeBudgets) && manages,
        Action::ViewFinancials => has(Permission::SeeRates),
        Action::ManageCosts => has(Permission::SeeRates) && manages,
        Action::ManageRates => has(Permission::SeeRates) && can_run_workspace(actor),
    }
}

/// Whether `actor` may rename a file, move it to the trash or bring it back: whoever may edit the
/// task or, for a document, its project's tasks; and whoever put it on a task, for as long as they
/// may write there.
pub fn can_change_file(actor: &Actor, on_task: bool, uploader: UserId, target: &Target) -> bool {
    can(actor, Action::EditIssue, target)
        || on_task && uploader == actor.user && can(actor, Action::Comment, target)
}

#[cfg(test)]
mod tests;
