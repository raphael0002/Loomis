//! The workspace's own settings: its name and who may sign in to it.
use protocol::Op;

use super::{Model, Rows};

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
            _ => {}
        }
    }
}

impl Model {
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
            _ => None,
        }
    }
}
