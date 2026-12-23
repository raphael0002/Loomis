//! What one connected member may read; every streamed row passes `View::shown`.
use std::collections::{HashMap, HashSet};

use domain::{
    Action, Actor, MembershipStatus, ProjectId, ProjectRole, Target, UserId, Visibility,
    WorkspaceRole, can, can_approve_week, can_view_emails, can_view_members,
};
use protocol::{BudgetKind, Change, Row};

use crate::db::{self, DbError, Tx};

/// Which parts of a project's Insights a member gets beyond the counts and hours.
#[derive(Clone, Copy)]
pub(crate) struct Shows {
    /// Cost against the money budget: finance members who see the project's money.
    pub(crate) money: bool,
    /// Hours per member: those who manage the project.
    pub(crate) by_member: bool,
}

pub(crate) struct View {
    actor: Actor,
    projects: HashMap<ProjectId, (Visibility, Option<ProjectRole>)>,
}

impl View {
    /// `None` when `user` is not an active member of the transaction's workspace.
    pub(crate) async fn load(tx: &mut Tx, user: UserId) -> Result<Option<Self>, DbError> {
        let Some(member) = sqlx::query!(
            "SELECT role, can_view_financials, status FROM memberships WHERE user_id = $1",
            user.as_uuid()
        )
        .fetch_optional(&mut **tx)
        .await?
        else {
            return Ok(None);
        };
        let status = db::membership_status(&member.status)?;
        if status != MembershipStatus::Active {
            return Ok(None);
        }
        let actor = Actor {
            user,
            workspace_role: db::workspace_role(&member.role)?,
            project_role: None,
            can_view_financials: member.can_view_financials,
            status,
        };
        let rows = sqlx::query!(
            r#"SELECT p.id, p.visibility, pm.role AS "role?" FROM projects p
               LEFT JOIN project_members pm ON pm.project_id = p.id AND pm.user_id = $1"#,
            user.as_uuid()
        )
        .fetch_all(&mut **tx)
        .await?;
        let mut projects = HashMap::with_capacity(rows.len());
        for row in rows {
            let role = row.role.as_deref().map(db::project_role).transpose()?;
            projects.insert(
                ProjectId::from_uuid(row.id),
                (db::visibility(&row.visibility)?, role),
            );
        }
        Ok(Some(Self { actor, projects }))
    }

    pub(crate) const fn user(&self) -> UserId {
        self.actor.user
    }

    /// `row` as this member may read it, or `None`: guests get colleagues' rows without email.
    pub(crate) fn shown(&self, mut row: Row) -> Option<Row> {
        if !self.sees(&row) {
            return None;
        }
        if let Row::Member(member) = &mut row
            && member.user != self.actor.user
            && !can_view_emails(&self.actor)
        {
            member.email.clear();
        }
        Some(row)
    }

    fn sees(&self, row: &Row) -> bool {
        match row {
            Row::Member(_) => can_view_members(&self.actor),
            Row::Project(project) => self.sees_project(project.id),
            Row::State(state) => self.sees_project(state.project),
            Row::Issue(issue) => self.sees_project(issue.project),
            // A saved view is private to its owner, and only while they can see its project.
            Row::View(view) => view.owner == self.actor.user && self.sees_project(view.project),
            Row::ProjectMember(member) => self.sees_project(member.project),
            Row::Comment(comment) => self.sees_project(comment.project),
            Row::Reaction(reaction) => self.sees_project(reaction.project),
            Row::Label(label) => self.sees_project(label.project),
            Row::Milestone(milestone) => self.sees_project(milestone.project),
            Row::Attachment(attachment) => self.sees_project(attachment.project),
            Row::Purged(purged) => self.sees_project(purged.project),
            Row::Repo(repo) => self.sees_project(repo.project),
            Row::GitLink(link) => self.sees_project(link.project),
            Row::Cycle(cycle) => self.sees_project(cycle.project),
            Row::Template(template) => self.sees_project(template.project),
            Row::Recurring(recurring) => self.sees_project(recurring.project),
            Row::Dependency(dependency) => self.sees_project(dependency.project),
            Row::MilestoneLink(link) => self.sees_project(link.project),
            // A webhook URL is a secret: only those who manage the project get it.
            Row::Webhook(hook) => self.may(hook.project, Action::ManageProject),
            // Private to the person who logged it (finance views come with rates).
            Row::TimeEntry(entry) => {
                entry.user == self.actor.user && self.sees_project(entry.project)
            }
            // Private to its person, and only while they can see the issue's project.
            Row::Notification(notification) => {
                notification.user == self.actor.user && self.sees_project(notification.project)
            }
            // Your own weeks; admins also see everyone's, to decide them.
            Row::WeekApproval(week) => {
                week.user == self.actor.user || can_approve_week(&self.actor, week.user)
            }
            // Money: finance members only, and per project only where they see it.
            Row::Rate(rate) => self.finance() && rate.project.is_none_or(|p| self.sees_money(p)),
            Row::Budget(budget) => match budget.kind {
                BudgetKind::Hours => self.sees_project(budget.project),
                BudgetKind::Money | BudgetKind::Unknown => self.sees_money(budget.project),
            },
            Row::ProjectCost(cost) => self.sees_money(cost.project),
            Row::Expense(expense) => self.sees_money(expense.project),
            Row::Billing(billing) => self.sees_money(billing.project),
            Row::ProjectProfit(profit) => self.sees_money(profit.project),
            Row::Currency(_) => self.finance(),
            Row::TimeZone(_) | Row::Calendar(_) => true,
            Row::Unknown => false,
        }
    }

    /// Whether `changes` may alter what this member sees: a project, or their own membership or
    /// project roles.
    pub(crate) fn outdated_by(&self, changes: &[Change]) -> bool {
        changes.iter().any(|change| match &change.row {
            Row::Project(_) => true,
            Row::Member(member) => member.user == self.actor.user,
            Row::ProjectMember(member) => member.user == self.actor.user,
            Row::State(_)
            | Row::Issue(_)
            | Row::View(_)
            | Row::Comment(_)
            | Row::Reaction(_)
            | Row::Notification(_)
            | Row::Label(_)
            | Row::Milestone(_)
            | Row::Attachment(_)
            | Row::Purged(_)
            | Row::TimeEntry(_)
            | Row::Rate(_)
            | Row::Budget(_)
            | Row::ProjectCost(_)
            | Row::Expense(_)
            | Row::Billing(_)
            | Row::ProjectProfit(_)
            | Row::Currency(_)
            | Row::Repo(_)
            | Row::GitLink(_)
            | Row::Cycle(_)
            | Row::TimeZone(_)
            | Row::WeekApproval(_)
            | Row::Template(_)
            | Row::Recurring(_)
            | Row::Dependency(_)
            | Row::MilestoneLink(_)
            | Row::Calendar(_)
            | Row::Webhook(_)
            | Row::Unknown => false,
        })
    }

    /// The projects this member may read.
    pub(crate) fn reach(&self) -> HashSet<ProjectId> {
        self.projects
            .keys()
            .copied()
            .filter(|&project| self.sees_project(project))
            .collect()
    }

    pub(crate) fn sees_project(&self, project: ProjectId) -> bool {
        self.may(project, Action::ViewProject)
    }

    /// Whether this member gets rates, costs and money budgets at all.
    pub(crate) fn finance(&self) -> bool {
        self.actor.can_view_financials && self.actor.workspace_role != WorkspaceRole::Guest
    }

    /// What `project`'s Insights show this member: `None` for nothing (guests only see issues
    /// given to them, so no project-wide figures).
    pub(crate) fn insights(&self, project: ProjectId) -> Option<Shows> {
        (self.actor.workspace_role != WorkspaceRole::Guest && self.sees_project(project)).then(
            || Shows {
                money: self.finance() && self.sees_money(project),
                by_member: self.may(project, Action::ManageProject),
            },
        )
    }

    fn sees_money(&self, project: ProjectId) -> bool {
        self.may(project, Action::ViewFinancials)
    }

    fn may(&self, project: ProjectId, action: Action) -> bool {
        self.projects
            .get(&project)
            .is_some_and(|&(visibility, role)| {
                let actor = Actor {
                    project_role: role,
                    ..self.actor
                };
                let target = Target {
                    visibility,
                    assignee: None,
                };
                can(&actor, action, &target)
            })
    }
}
