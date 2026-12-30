//! The workspace's own settings: its name, who may sign in to it and who starts projects.
use domain::{Level, Permission, RoleKind, can_save_role};
use protocol::Op;
use serde::{Deserialize, Serialize};

use super::{Model, Rows};

/// The roles whose right to create projects Settings sets at once.
const PLAIN: [RoleKind; 2] = [RoleKind::TeamLead, RoleKind::Member];

/// Who can create projects; admins always can.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Makers {
    Admins,
    Leads,
    Everyone,
}

impl Makers {
    pub const ALL: [Self; 3] = [Self::Admins, Self::Leads, Self::Everyone];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Admins => "Admins only",
            Self::Leads => "Admins and team leads",
            Self::Everyone => "Everyone except guests",
        }
    }

    const fn level(self, kind: RoleKind) -> Level {
        match (self, kind) {
            (Self::Everyone, _) | (Self::Leads, RoleKind::TeamLead) => Level::All,
            _ => Level::No,
        }
    }
}

impl Rows {
    pub(super) fn apply_workspace_op(&mut self, op: &Op) {
        let Some(workspace) = &mut self.workspace else {
            return;
        };
        match op {
            Op::RenameWorkspace { name } => name.trim().clone_into(&mut workspace.name),
            Op::SetSecurity {
                idle_days,
                providers,
            } => {
                workspace.idle_days = *idle_days;
                workspace.providers.clone_from(providers);
            }
            Op::SetEntryRules {
                email_domains,
                session_days,
                second_step,
            } => {
                workspace.email_domains.clone_from(email_domains);
                workspace.session_days = *session_days;
                workspace.second_step = *second_step;
            }
            _ => {}
        }
    }
}

impl Model {
    /// Who the roles let create projects now; `None` when Roles set it some other way.
    pub fn project_makers(&self) -> Option<Makers> {
        let makes = |kind: RoleKind| {
            let mut roles = self.roles().into_iter();
            roles.any(|role| role.kind == kind && role.rights.has(Permission::CreateProjects))
        };
        Makers::ALL.into_iter().find(|makers| {
            let fits = |kind: RoleKind| makes(kind) == (makers.level(kind) == Level::All);
            PLAIN.into_iter().all(fits)
        })
    }

    pub fn may_set_makers(&self) -> bool {
        self.actor(None).is_some_and(|actor| {
            let roles = self.roles().into_iter();
            let mut plain = roles.filter(|role| PLAIN.contains(&role.kind));
            plain.all(|role| {
                let new = role.rights.with(Permission::CreateProjects, Level::All);
                can_save_role(&actor.rights, role.kind, &role.rights, &new)
            })
        })
    }

    /// The changes of roles that let `makers` create projects.
    pub fn set_makers(&self, makers: Makers) -> Vec<Op> {
        let plain = self.roles().into_iter();
        plain
            .filter(|role| PLAIN.contains(&role.kind))
            .filter(|role| role.rights.level(Permission::CreateProjects) != makers.level(role.kind))
            .map(|role| Op::SaveRole {
                id: role.id,
                copy_of: None,
                name: role.name.clone(),
                description: role.description.clone(),
                rights: role
                    .rights
                    .with(Permission::CreateProjects, makers.level(role.kind)),
                known: Some(Permission::COUNT),
            })
            .collect()
    }

    /// `inverse` for the workspace's name and sign-in rules.
    pub(super) fn workspace_inverse(&self, op: &Op) -> Option<Op> {
        let was = self.workspace()?;
        match op {
            Op::RenameWorkspace { .. } => Some(Op::RenameWorkspace {
                name: was.name.clone(),
            }),
            Op::SetSecurity { .. } => Some(Op::SetSecurity {
                idle_days: was.idle_days,
                providers: was.providers.clone(),
            }),
            Op::SetEntryRules { .. } => Some(Op::SetEntryRules {
                email_domains: was.email_domains.clone(),
                session_days: was.session_days,
                second_step: was.second_step,
            }),
            _ => None,
        }
    }
}
