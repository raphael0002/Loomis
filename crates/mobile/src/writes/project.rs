//! Changing a project itself, and who is in it.
use client::Model;
use domain::{ProjectId, ProjectRole, UserId, can_lead, can_set_project_role, project_name};
use protocol::{Assignee, Op, ProjectPatch, Set};

use super::{GONE, NOT_ALLOWED, UNEXPECTED, sentence};
use crate::{
    message::{Call, ProjectChange},
    screens::View,
};

pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    match call {
        Call::EditProject { id, change } => {
            let row = model.project(id).ok_or(GONE)?;
            let restores = change == ProjectChange::Archived { value: false };
            if row.archived && !restores {
                return Err(GONE.into());
            }
            if !view.manages(id) {
                return Err(format!("Only admins and the lead can change {}.", row.name));
            }
            edit(model, id, change)
        }
        Call::SetProjectRole {
            project,
            user,
            role,
        } => {
            let row = model.project(project).filter(|row| !row.archived);
            let member = model.member(user).ok_or(GONE)?;
            row.ok_or(GONE)?;
            let me = model.actor(Some(project)).ok_or(NOT_ALLOWED)?;
            if !can_set_project_role(&me, model.held(member).kind, role) {
                return Err(NOT_ALLOWED.into());
            }
            Ok(vec![Op::SetProjectRole {
                project,
                user,
                role,
            }])
        }
        _ => Err(UNEXPECTED.into()),
    }
}

fn edit(model: &Model, id: ProjectId, change: ProjectChange) -> Result<Vec<Op>, String> {
    let patch = match change {
        ProjectChange::Name { value } => ProjectPatch {
            name: Some(project_name(&value).map_err(sentence)?.to_owned()),
            ..ProjectPatch::default()
        },
        ProjectChange::Color { value } => ProjectPatch {
            color: Some(value),
            ..ProjectPatch::default()
        },
        ProjectChange::Lead { value } => return lead(model, id, value),
        ProjectChange::Health { value } => ProjectPatch {
            health: Some(Set::from_option(value)),
            ..ProjectPatch::default()
        },
        ProjectChange::Dates { start, target } => {
            if start
                .zip(target)
                .is_some_and(|(start, target)| target < start)
            {
                return Err("The target has to be on or after the start.".into());
            }
            return Ok(vec![Op::SetProjectDates {
                project: id,
                start,
                target,
            }]);
        }
        ProjectChange::Archived { value } => {
            return Ok(vec![Op::ArchiveProject {
                id,
                archived: value,
            }]);
        }
    };
    Ok(vec![Op::UpdateProject { id, patch }])
}

/// The Lead role in the project is part of the same step, so one Undo takes both back.
fn lead(model: &Model, id: ProjectId, lead: Option<UserId>) -> Result<Vec<Op>, String> {
    let mut ops = Vec::new();
    if let Some(user) = lead {
        let member = model.member(user).ok_or(GONE)?;
        if !can_lead(model.held(member).kind, member.status) {
            return Err(NOT_ALLOWED.into());
        }
        if model.project_role(id, user) != Some(ProjectRole::Lead) {
            ops.push(Op::SetProjectRole {
                project: id,
                user,
                role: Some(ProjectRole::Lead),
            });
        }
    }
    ops.push(Op::UpdateProject {
        id,
        patch: ProjectPatch {
            lead: Some(lead.map_or(Assignee::Nobody, Assignee::User)),
            ..ProjectPatch::default()
        },
    });
    Ok(ops)
}
