//! The people of a workspace, their roles, and who is asked to join.
use domain::{
    Actor, FinanceDenied, Held, MembershipStatus, Permission, ProjectRole, Rights, RoleId,
    RoleKind, UserId, allowed, can_change_role, can_invite, can_invite_as, can_lead,
    can_manage_member, can_reset_second_step, can_save_role, can_set_lead, can_set_project_role,
    company_domain, finance_denied, invite_email,
};
use protocol::{MemberRow, RoleRow};

use super::{View, project_ref};
use crate::message::{
    Addressed, InProject, Invited, Inviting, Member, MemberData, PeopleData, ProjectRef, Right,
    Role, RoleOffer, RolesData,
};

fn held(role: &RoleRow) -> Held {
    Held {
        kind: role.kind,
        rights: role.rights,
    }
}

fn everywhere(rights: &Rights) -> bool {
    rights.level(Permission::SeeProjects) == domain::Level::All
}

fn offer(role: &RoleRow) -> RoleOffer {
    RoleOffer {
        id: role.id,
        name: role.name.clone(),
        about: role.description.clone(),
        guest: role.kind.guest(),
        everywhere: everywhere(&role.rights),
    }
}

/// The addresses in a typed or pasted text: "Mina Tamang <mina@acme.studio>" holds one and a name.
fn addresses(text: &str) -> Vec<String> {
    let between = |c: char| c.is_whitespace() || matches!(c, ',' | ';' | '<' | '>');
    let named = text.contains('<');
    let mut found = Vec::new();
    for word in text.split(between) {
        let email = word.to_lowercase();
        if !email.is_empty() && (!named || email.contains('@')) && !found.contains(&email) {
            found.push(email);
        }
    }
    found
}

impl View<'_> {
    /// Whoever looks after the people or the roles also sees who has finance access and who is out.
    fn runs_people(&self) -> bool {
        let me = self.model.actor(None);
        me.is_some_and(|me| can_invite(&me) || allowed(&me, Permission::ManageRoles))
    }

    fn member(&self, row: &MemberRow) -> Option<Member> {
        let role = self.model.role_of(row);
        let runs = self.runs_people();
        let live = self.live().into_iter();
        let theirs = live.filter(|project| self.model.project_role(project.id, row.user).is_some());
        Some(Member {
            person: self.person(row.user)?,
            me: row.user == self.model.me(),
            email: row.email.clone(),
            title: row.title.clone(),
            role: role.map_or_default(|role| role.name.clone()),
            everywhere: everywhere(&self.model.held(row).rights),
            projects: theirs.count(),
            lead: row.lead.and_then(|lead| self.person(lead)),
            finance: runs.then_some(row.finance),
            banned: runs && (self.model.workspace_bans().iter()).any(|ban| ban.user == row.user),
        })
    }

    pub(super) fn everyone(&self) -> PeopleData {
        let with = |status: MembershipStatus| {
            let rows = self.model.members().filter(|row| row.status == status);
            let mut members: Vec<_> = rows.filter_map(|row| self.member(row)).collect();
            members.sort_by_cached_key(|one| (one.person.name.to_lowercase(), one.person.id));
            members
        };
        let invited = self.model.invitations().into_iter().map(|row| Invited {
            id: row.id,
            email: row.email.clone(),
            role: (self.model.role(row.role)).map_or_else(String::new, |role| role.name.clone()),
            by: row.by.and_then(|user| self.person(user)),
            expires_ms: row.expires_ms,
            can_change: self.may_give(row.role),
        });
        PeopleData {
            members: with(MembershipStatus::Active),
            suspended: if self.runs_people() {
                with(MembershipStatus::Archived)
            } else {
                Vec::new()
            },
            invitations: invited.collect(),
            inviting: self.inviting(),
        }
    }

    fn may_give(&self, role: RoleId) -> bool {
        let (me, role) = (self.model.actor(None), self.model.role(role));
        (me.zip(role)).is_some_and(|(me, role)| can_invite_as(&me, &held(role)))
    }

    fn inviting(&self) -> Option<Inviting> {
        let me = self.model.actor(None).filter(can_invite)?;
        let roles: Vec<_> = self.model.roles();
        let linked = roles.iter().find(|role| role.kind == RoleKind::Member);
        let by_link = linked.map_or_default(|role| role.name.clone());
        // A workspace is handed over in its roles, never by an invitation.
        let given =
            |role: &&RoleRow| role.kind != RoleKind::Owner && can_invite_as(&me, &held(role));
        let offered: Vec<_> = roles.into_iter().filter(given).collect();
        // Most people who join are plain members.
        let plain = offered.iter().find(|role| role.kind == RoleKind::Member);
        let usual = plain.or(offered.last())?.id;
        let live = self.live().into_iter();
        let mut projects: Vec<ProjectRef> = live
            .filter(|row| self.manages(row.id))
            .map(project_ref)
            .collect();
        projects.sort_by_cached_key(|project| (project.name.to_lowercase(), project.id));
        Some(Inviting {
            roles: offered.into_iter().map(offer).collect(),
            usual,
            by_link,
            projects,
        })
    }

    pub(super) fn member_data(&self, user: UserId) -> Option<MemberData> {
        let row = self.model.member(user)?;
        let me = self.model.actor(None)?;
        let now = self.model.held(row);
        let roles = self.model.roles().into_iter();
        let leads = self.model.members().filter(|lead| {
            let kind = self.model.held(lead).kind;
            can_lead(kind, lead.status) && can_set_lead(&me, (user, now.kind), (lead.user, kind))
        });
        Some(MemberData {
            member: self.member(row)?,
            role: self.model.role_of(row).map(|role| role.id),
            roles: roles
                .filter(|role| can_change_role(&me, &now, &held(role), user))
                .map(offer)
                .collect(),
            leads: self.by_name(leads.map(|lead| lead.user)),
            projects: self.projects_of(user, now.kind),
            finance_fixed: self.finance_fixed(&me, row),
            suspended: row.status == MembershipStatus::Archived,
            can_manage: can_manage_member(&me, &now, user),
            can_reset_step: self.resets_step(row),
        })
    }

    /// Whether this person may take the member's second step away. Only the server knows whether it
    /// counts in another workspace too, where it stays.
    pub(crate) fn resets_step(&self, member: &MemberRow) -> bool {
        let asked = self.model.workspace().is_some_and(|row| row.second_step);
        self.model.actor(None).is_some_and(|me| {
            can_manage_member(&me, &self.model.held(member), member.user)
                && can_reset_second_step(&me, member.user == self.model.me(), asked, false)
        })
    }

    fn projects_of(&self, user: UserId, kind: RoleKind) -> Vec<InProject> {
        let live = self.live().into_iter();
        let mut found: Vec<_> = live
            .map(|project| {
                let me = self.model.actor(Some(project.id));
                let gives = |role: ProjectRole| {
                    (me.as_ref()).is_some_and(|me| can_set_project_role(me, kind, Some(role)))
                };
                InProject {
                    project: project_ref(project),
                    role: self.model.project_role(project.id, user),
                    can_change: gives(ProjectRole::Member),
                    can_lead: gives(ProjectRole::Lead),
                }
            })
            .filter(|one| one.role.is_some() || one.can_change)
            .collect();
        found.sort_by_cached_key(|one| (one.project.name.to_lowercase(), one.project.id));
        found
    }

    fn finance_fixed(&self, me: &Actor, row: &MemberRow) -> Option<String> {
        let denied = finance_denied(me, &self.model.held(row), row.user)?;
        Some(match denied {
            FinanceDenied::NotFinanceAdmin => {
                "Only admins with finance access give or take it.".into()
            }
            FinanceDenied::Own => "You can\u{2019}t change your own finance access.".into(),
            FinanceDenied::Guest => "Guests can never see money.".into(),
            FinanceDenied::Always => {
                let role = self.model.role_of(row);
                let name = role.map_or_default(|role| role.name.as_str());
                format!("The {name} role always has finance access.")
            }
        })
    }

    pub(super) fn roles(&self) -> RolesData {
        let own = self.model.actor(None).map(|me| me.rights);
        let own = own.unwrap_or_default();
        let roles = self.model.roles().into_iter();
        RolesData {
            roles: roles.map(|role| self.role(role, &own)).collect(),
        }
    }

    fn role(&self, row: &RoleRow, own: &Rights) -> Role {
        let (kind, none) = (row.kind.copied(), Rights::default());
        let right = |permission: Permission| Right {
            permission,
            level: row.rights.level(permission),
            levels: (permission.levels().iter().copied())
                .filter(|&level| can_save_role(own, kind, &none, &none.with(permission, level)))
                .collect(),
            not_for_guests: permission.never_for_guests(),
        };
        let holders = self.model.members().filter(|member| {
            member.status == MembershipStatus::Active
                && self
                    .model
                    .role_of(member)
                    .is_some_and(|has| has.id == row.id)
        });
        Role {
            id: row.id,
            name: row.name.clone(),
            about: row.description.clone(),
            guest: row.kind.guest(),
            custom: row.kind.custom(),
            rights: Permission::ALL.map(right).into(),
            holders: self.by_name(holders.map(|member| member.user)),
            can_edit: can_save_role(own, row.kind, &row.rights, &row.rights),
            can_copy: can_save_role(own, kind, &none, &row.rights),
        }
    }

    /// What was typed as the addresses to invite, and what is wrong with it.
    pub(crate) fn addressed(&self, text: &str) -> Addressed {
        let emails = addresses(text);
        let mine = self.model.member(self.model.me());
        let company = mine.and_then(|me| company_domain(&me.email));
        let outside = emails.iter().filter(|email| {
            let domain = email.rsplit_once('@').map(|(_, domain)| domain);
            company.is_some() && invite_email(email).is_ok() && domain != company
        });
        Addressed {
            outside: outside.cloned().collect(),
            wrong: (emails.iter())
                .filter_map(|email| self.address_error(email))
                .collect(),
            emails,
        }
    }

    pub(crate) fn address_error(&self, email: &str) -> Option<String> {
        if invite_email(email).is_err() {
            return Some(format!("{email} isn\u{2019}t a complete email address."));
        }
        if self.model.banned_email(email).is_some() {
            return Some(format!("{email} is banned. Lift the ban first."));
        }
        if let Some(member) = self.model.members().find(|member| member.email == email) {
            let name = &member.name;
            return Some(match member.status {
                MembershipStatus::Active => format!("{name} is already here."),
                MembershipStatus::Archived => {
                    format!("{name} is suspended. Let them back in instead.")
                }
            });
        }
        let now = client::now_ms();
        let mut open = self.model.invitations().into_iter();
        open.any(|row| row.expires_ms > now && row.email == email)
            .then(|| format!("{email} already has an invitation. Send it again instead."))
    }
}
