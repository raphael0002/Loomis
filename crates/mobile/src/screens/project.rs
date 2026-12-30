//! A project's settings.
use domain::{
    Action, MembershipStatus, ProjectId, ProjectRole, UserId, Visibility, can_lead,
    can_set_project_role,
};
use protocol::MemberRow;

use super::{View, project_ref};
use crate::message::{Person, ProjectRef, SettingsData, Teammate};

impl View<'_> {
    /// Whether this person may change `project` itself, an archived one too: they can restore it.
    pub(crate) fn manages(&self, project: ProjectId) -> bool {
        // Whoever may give roles in a project manages it.
        let actor = self.model.actor(Some(project));
        actor.is_some_and(|me| {
            can_set_project_role(&me, domain::RoleKind::Member, Some(ProjectRole::Member))
        })
    }

    pub(super) fn settings(&self, id: ProjectId) -> Option<SettingsData> {
        let row = self.model.project(id)?;
        let active = |member: &&MemberRow| member.status == MembershipStatus::Active;
        let role = |member: &MemberRow| self.model.project_role(id, member.user);
        let leads = |member: &MemberRow| can_lead(self.model.held(member).kind, member.status);
        let mut inside: Vec<_> = self.model.members().filter(active).collect();
        inside.sort_unstable_by_key(|member| member.user);
        let team = inside.into_iter().filter_map(|member| {
            Some(Teammate {
                person: self.person(member.user)?,
                role: role(member)?,
                can_lead: leads(member),
            })
        });
        let members = || self.model.members().filter(active);
        Some(SettingsData {
            today: self.today,
            project: project_ref(row),
            private: row.visibility == Visibility::Private,
            archived: row.archived,
            lead: row.lead.and_then(|user| self.person(user)),
            leads: self.by_name(members().filter(|one| leads(one)).map(|one| one.user)),
            health: self.state_of_play(row).1,
            health_set: row.health.is_some(),
            start: row.start,
            target: row.target,
            team: team.collect(),
            others: self.by_name(
                members()
                    .filter(|one| role(one).is_none())
                    .map(|one| one.user),
            ),
            can_manage: self.manages(id),
            can_import: !row.archived && self.may(id, None, Action::CreateIssue),
        })
    }

    pub(super) fn by_name(&self, users: impl Iterator<Item = UserId>) -> Vec<Person> {
        let mut people: Vec<_> = users.filter_map(|user| self.person(user)).collect();
        people.sort_by_cached_key(|person| (person.name.to_lowercase(), person.id));
        people
    }

    /// The archived projects this person can bring back, by name.
    pub(super) fn restorable(&self) -> Vec<ProjectRef> {
        let archived = self.model.projects().filter(|row| row.archived);
        let mut found: Vec<_> = archived
            .filter(|row| self.manages(row.id))
            .map(project_ref)
            .collect();
        found.sort_by_cached_key(|project| (project.name.to_lowercase(), project.id));
        found
    }
}
