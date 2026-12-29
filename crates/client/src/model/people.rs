//! Members, their roles and the invitations as the UI reads them, and what a write to them shows
//! before the server answers.
use domain::{
    Action, Actor, Held, INVITE_DAYS, InvitationId, MembershipStatus, Permission, ProjectId,
    ProjectRole, Rights, RoleId, RoleKind, Target, UserId, can, project_role_for,
};
use protocol::{
    InvitationRow, InvitationState, MemberRow, Op, ProjectRow, RoleRow, Row, usual_week,
};

use super::{Entity, Model, Rows, keep, restore, restore_map, set_project_role};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Whether `rights` see every kind of money, as the server's `MemberRow::finance` says it.
fn finance(rights: &Rights) -> bool {
    rights.has(Permission::SeeBudgets) && rights.has(Permission::SeeRates)
}

impl Rows {
    /// The role `member` holds: its row, else what the workspace role stands for (an older
    /// server sends no roles).
    fn held(&self, member: &MemberRow) -> Held {
        match member.role_id.and_then(|id| self.roles.get(&id)) {
            Some(role) => Held {
                kind: role.kind,
                rights: role.rights,
            },
            None => Held::built_in(RoleKind::of(member.role)),
        }
    }

    /// `put` for members, roles and invitations.
    pub(super) fn put_person(&mut self, row: Row) -> Option<Entity> {
        match row {
            Row::Member(member) => {
                Some(Entity::Member(keep(&mut self.members, member.user, member)))
            }
            Row::Role(role) => Some(Entity::Role(keep(&mut self.roles, role.id, role))),
            Row::Invitation(row) => {
                Some(Entity::Invitation(keep(&mut self.invitations, row.id, row)))
            }
            Row::ProjectMember(member) => Some(set_project_role(&mut self.project_roles, &member)),
            _ => None,
        }
    }

    fn assign(&mut self, user: UserId, role: Option<RoleId>, new: Held) {
        let Some(member) = self.members.get(&user) else {
            return;
        };
        let from_role = finance(&self.held(member).rights);
        if let Some(member) = self.members.get_mut(&user) {
            member.role_id = role;
            member.role = new.kind.base();
            // Access from the old role goes with it; a switch turned on by hand stays.
            let kept = member.finance && !from_role && !new.kind.guest();
            member.finance = kept || finance(&new.rights);
        }
    }

    pub(super) fn apply_people_op(&mut self, me: UserId, op: &Op) {
        match op {
            Op::SetProfile {
                name,
                title,
                starts,
                ends,
            } => {
                if let Some(member) = self.members.get_mut(&me) {
                    name.trim().clone_into(&mut member.name);
                    title.trim().clone_into(&mut member.title);
                    (member.starts, member.ends) = (*starts, *ends);
                }
            }
            Op::SetWeekHours { user, minutes } => {
                if let Some(member) = self.members.get_mut(user) {
                    member.week_minutes = *minutes;
                }
            }
            Op::InviteMember {
                user,
                email,
                name,
                role,
            } => {
                // An invite never overwrites a member the server already confirmed.
                self.members.entry(*user).or_insert_with(|| MemberRow {
                    user: *user,
                    name: name.trim().to_owned(),
                    role: *role,
                    status: MembershipStatus::Active,
                    email: email.trim().to_lowercase(),
                    invited: true,
                    finance: finance(&RoleKind::of(*role).rights()),
                    role_id: None,
                    lead: None,
                    title: String::new(),
                    starts: None,
                    ends: None,
                    week_minutes: usual_week(),
                    picture: None,
                });
            }
            Op::SetMemberRole { user, role } => {
                let kind = RoleKind::of(*role);
                let row = self.roles.values().find(|row| row.kind == kind);
                self.assign(*user, row.map(|row| row.id), Held::built_in(kind));
            }
            Op::AssignRole { user, role } => {
                if let Some(row) = self.roles.get(role) {
                    let held = Held {
                        kind: row.kind,
                        rights: row.rights,
                    };
                    self.assign(*user, Some(*role), held);
                }
            }
            Op::SetLead { user, lead } => {
                if let Some(member) = self.members.get_mut(user) {
                    member.lead = *lead;
                }
            }
            Op::ArchiveMember { user, archived, .. } => {
                if let Some(member) = self.members.get_mut(user) {
                    member.status = if *archived {
                        MembershipStatus::Archived
                    } else {
                        MembershipStatus::Active
                    };
                }
            }
            Op::SetProjectRole {
                project,
                user,
                role,
            } => restore(&mut self.project_roles, (*project, *user), *role),
            Op::SaveRole { .. } => self.save_role(op),
            Op::Invite { .. } | Op::ResendInvitation { .. } | Op::CancelInvitation { .. } => {
                self.apply_invitation_op(op);
            }
            _ => {}
        }
    }

    fn save_role(&mut self, op: &Op) {
        let Op::SaveRole {
            id,
            copy_of,
            name,
            description,
            rights,
            known,
        } = op
        else {
            return;
        };
        let (kind, old) = match (self.roles.get(id), copy_of) {
            (Some(row), _) => (row.kind, row.rights),
            (None, Some(from)) => match self.roles.get(from) {
                Some(from) => (from.kind.copied(), from.rights),
                None => return,
            },
            (None, None) => return,
        };
        let row = RoleRow {
            id: *id,
            kind,
            name: name.trim().to_owned(),
            description: description.trim().to_owned(),
            rights: rights.as_known(known.unwrap_or(Permission::FIRST), &old),
        };
        self.roles.insert(*id, row);
    }

    fn apply_invitation_op(&mut self, op: &Op) {
        let expires_ms = crate::now_ms() + i64::from(INVITE_DAYS) * DAY_MS;
        match op {
            Op::Invite {
                id,
                email,
                role,
                projects,
            } => {
                self.invitations
                    .entry(*id)
                    .or_insert_with(|| InvitationRow {
                        id: *id,
                        email: email.trim().to_lowercase(),
                        role: *role,
                        projects: projects.clone(),
                        by: None,
                        expires_ms,
                        state: InvitationState::Waiting,
                    });
            }
            Op::ResendInvitation { id } => {
                if let Some(row) = self.invitations.get_mut(id) {
                    row.expires_ms = expires_ms;
                }
            }
            Op::CancelInvitation { id, cancelled } => {
                if let Some(row) = self.invitations.get_mut(id) {
                    row.state = if *cancelled {
                        InvitationState::Cancelled
                    } else {
                        InvitationState::Waiting
                    };
                }
            }
            _ => {}
        }
    }
}

impl Model {
    /// Shows a member, role or invitation as confirmed.
    pub(super) fn restore_person(&mut self, entity: Entity) {
        let (shown, confirmed) = (&mut self.shown, &self.confirmed);
        match entity {
            Entity::Member(id) => restore_map(&mut shown.members, &confirmed.members, id),
            Entity::Role(id) => restore_map(&mut shown.roles, &confirmed.roles, id),
            Entity::Invitation(id) => {
                restore_map(&mut shown.invitations, &confirmed.invitations, id);
            }
            Entity::ProjectMember(project, user) => {
                let key = (project, user);
                restore_map(&mut shown.project_roles, &confirmed.project_roles, key);
            }
            _ => {}
        }
    }

    pub fn members(&self) -> impl Iterator<Item = &MemberRow> {
        self.shown.members.values()
    }

    pub fn member(&self, user: UserId) -> Option<&MemberRow> {
        self.shown.members.get(&user)
    }

    /// The workspace's roles: the built-in ones from most to least access, then custom ones by
    /// name. None from a server older than roles.
    pub fn roles(&self) -> Vec<&RoleRow> {
        let mut roles: Vec<_> = self.shown.roles.values().collect();
        let place = |row: &RoleRow| {
            let built_in = RoleKind::BUILT_IN.iter().position(|kind| *kind == row.kind);
            built_in.unwrap_or(usize::MAX)
        };
        roles.sort_by(|a, b| {
            (place(a), a.name.to_lowercase(), a.id).cmp(&(place(b), b.name.to_lowercase(), b.id))
        });
        roles
    }

    pub fn role(&self, id: RoleId) -> Option<&RoleRow> {
        self.shown.roles.get(&id)
    }

    /// The row of the role `member` holds.
    pub fn role_of(&self, member: &MemberRow) -> Option<&RoleRow> {
        if let Some(id) = member.role_id {
            return self.role(id);
        }
        let kind = RoleKind::of(member.role);
        self.shown.roles.values().find(|row| row.kind == kind)
    }

    /// The role `member` holds, as the permission rules take it.
    pub fn held(&self, member: &MemberRow) -> Held {
        self.shown.held(member)
    }

    /// Invitations nobody accepted or cancelled yet, expired ones too, the last to expire first.
    pub fn invitations(&self) -> Vec<&InvitationRow> {
        let mut waiting: Vec<_> = (self.shown.invitations.values())
            .filter(|row| row.state == InvitationState::Waiting)
            .collect();
        waiting.sort_by_key(|row| (std::cmp::Reverse(row.expires_ms), row.id));
        waiting
    }

    pub fn invitation(&self, id: InvitationId) -> Option<&InvitationRow> {
        self.shown.invitations.get(&id)
    }

    /// Whether this user leads `user`'s team.
    pub fn leads(&self, user: UserId) -> bool {
        self.member(user).is_some_and(|m| m.lead == Some(self.me))
    }

    /// The role `user` holds in `project`, as the rules allow it now: a guest never leads, even
    /// before the server's demoted rows arrive.
    pub fn project_role(&self, project: ProjectId, user: UserId) -> Option<ProjectRole> {
        let role = self.shown.project_roles.get(&(project, user)).copied()?;
        Some(match self.member(user) {
            Some(member) => project_role_for(self.held(member).kind, role),
            None => role,
        })
    }

    /// This user as the permission rules see them, in `project` if given; `None` before their
    /// member row arrives.
    pub fn actor(&self, project: Option<ProjectId>) -> Option<Actor> {
        self.member(self.me).map(|me| self.acting(me, project))
    }

    /// The members who may open `project`.
    pub fn readers(&self, project: &ProjectRow) -> impl Iterator<Item = &MemberRow> {
        let target = Target {
            visibility: project.visibility,
            assignee: None,
        };
        self.members().filter(move |member| {
            let actor = self.acting(member, Some(project.id));
            can(&actor, Action::ViewProject, &target)
        })
    }

    pub(super) fn acting(&self, member: &MemberRow, project: Option<ProjectId>) -> Actor {
        let held = self.held(member);
        Actor {
            user: member.user,
            kind: held.kind,
            rights: held.rights.held(held.kind, member.finance),
            project_role: project.and_then(|project| self.project_role(project, member.user)),
            status: member.status,
            timed_out: self.time_out(member.user).is_some(),
        }
    }

    /// `inverse` for a member's role, team, profile or archived state, a role and an invitation.
    pub(super) fn people_inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::SetMemberRole { user, .. } => Some(Op::SetMemberRole {
                user: *user,
                role: self.member(*user)?.role,
            }),
            Op::AssignRole { user, .. } => Some(Op::AssignRole {
                user: *user,
                role: self.role_of(self.member(*user)?)?.id,
            }),
            Op::SetProfile { .. } => {
                let was = self.member(self.me)?;
                Some(Op::SetProfile {
                    name: was.name.clone(),
                    title: was.title.clone(),
                    starts: was.starts,
                    ends: was.ends,
                })
            }
            Op::SetWeekHours { user, .. } => Some(Op::SetWeekHours {
                user: *user,
                minutes: self.member(*user)?.week_minutes,
            }),
            Op::SetLead { user, .. } => Some(Op::SetLead {
                user: *user,
                lead: self.member(*user)?.lead,
            }),
            Op::SetProjectRole { project, user, .. } => Some(Op::SetProjectRole {
                project: *project,
                user: *user,
                // The stored role, not the one the rules show: undo puts the row back as it was.
                role: self.shown.project_roles.get(&(*project, *user)).copied(),
            }),
            Op::ArchiveMember { user, .. } => Some(Op::ArchiveMember {
                user: *user,
                archived: self.member(*user)?.status == MembershipStatus::Archived,
                reason: String::new(),
            }),
            Op::SaveRole { id, .. } => {
                let was = self.role(*id)?;
                Some(Op::SaveRole {
                    id: *id,
                    copy_of: None,
                    name: was.name.clone(),
                    description: was.description.clone(),
                    rights: was.rights,
                    known: Some(Permission::COUNT),
                })
            }
            Op::Invite { id, .. } => Some(Op::CancelInvitation {
                id: *id,
                cancelled: true,
            }),
            Op::CancelInvitation { id, .. } => Some(Op::CancelInvitation {
                id: *id,
                cancelled: self.invitation(*id)?.state == InvitationState::Cancelled,
            }),
            _ => None,
        }
    }
}
