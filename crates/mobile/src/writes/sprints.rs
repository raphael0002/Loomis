//! Making, starting, changing, completing and removing a project's sprints.
use client::Model;
use domain::{
    Action, CYCLE_DAYS_MAX, CYCLE_GOAL_MAX, CYCLE_NAME_MAX, CycleId, CyclePhase, Day, ProjectId,
    can_complete, cycle_dates, cycle_goal, cycle_name,
};
use protocol::{CyclePatch, CycleRow, Op};
use uuid::Uuid;

use super::{GONE, NOT_ALLOWED, UNEXPECTED};
use crate::{
    message::{Call, SprintTo},
    screens::{View, sprint_name},
};

/// The one `id` names, when this person may change it.
fn permit<'a>(model: &'a Model, view: &View, id: CycleId) -> Result<&'a CycleRow, &'static str> {
    let row = model.cycle(id).filter(|row| !row.archived).ok_or(GONE)?;
    if view.may(row.project, None, Action::ManageProject) {
        Ok(row)
    } else {
        Err(NOT_ALLOWED)
    }
}

pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    Ok(match call {
        Call::MakeSprint { project } => {
            if !view.may(project, None, Action::ManageProject) {
                return Err(NOT_ALLOWED.into());
            }
            vec![next(view, project).1]
        }
        Call::StartSprint {
            id,
            name,
            goal,
            ends,
        } => {
            let row = permit(model, view, id)?;
            let mut others = model.cycles(row.project).into_iter();
            if others.any(|one| one.id != id && view.phase(one) == CyclePhase::Current) {
                return Err(
                    "A sprint is running. Complete it before the next one starts.".to_owned(),
                );
            }
            change(model, row, &name, &goal, (view.today, ends))?
        }
        Call::EditSprint {
            id,
            name,
            goal,
            starts,
            ends,
        } => change(
            model,
            permit(model, view, id)?,
            &name,
            &goal,
            (starts, ends),
        )?,
        Call::CompleteSprint { id, to } => {
            let row = permit(model, view, id)?;
            if !can_complete(row.starts, row.completed, view.today) {
                return Err(GONE.into());
            }
            let mut ops = Vec::new();
            let to = match to {
                SprintTo::Sprint { id: to } => {
                    let takes = |one: &&CycleRow| {
                        one.project == row.project
                            && one.id != id
                            && !one.archived
                            && one.completed.is_none()
                    };
                    Some(model.cycle(to).filter(takes).ok_or(GONE)?.id)
                }
                SprintTo::New if !model.unfinished_in(id).is_empty() => {
                    let (new, op) = next(view, row.project);
                    ops.push(op);
                    Some(new)
                }
                SprintTo::New | SprintTo::Backlog => None,
            };
            ops.push(Op::CompleteCycle { id, to, undo: None });
            ops
        }
        Call::RemoveSprint { id } => {
            permit(model, view, id)?;
            vec![Op::ArchiveCycle { id, archived: true }]
        }
        _ => return Err(UNEXPECTED.into()),
    })
}

fn next(view: &View, project: ProjectId) -> (CycleId, Op) {
    let id = CycleId::from_uuid(Uuid::now_v7());
    let (starts, ends) = view.next_sprint(project);
    let op = Op::CreateCycle {
        id,
        project,
        starts,
        ends,
    };
    (id, op)
}

/// None when nothing would change.
fn change(
    model: &Model,
    row: &CycleRow,
    name: &str,
    goal: &str,
    (starts, ends): (Day, Day),
) -> Result<Vec<Op>, String> {
    let name =
        cycle_name(name).map_err(|_| format!("Keep the name to {CYCLE_NAME_MAX} characters."))?;
    let goal =
        cycle_goal(goal).map_err(|_| format!("Keep the goal to {CYCLE_GOAL_MAX} characters."))?;
    let moved = (starts, ends) != (row.starts, row.ends);
    if moved {
        cycle_dates(starts, ends)
            .map_err(|_| format!("A sprint runs 1 to {CYCLE_DAYS_MAX} days."))?;
        if let Some(other) = model.cycle_on(row.project, Some(row.id), (starts, ends)) {
            return Err(format!("Those days overlap {}.", sprint_name(other)));
        }
    }
    let patch = CyclePatch {
        name: (name != row.name).then(|| name.to_owned()),
        goal: (goal != row.goal).then(|| goal.to_owned()),
        starts: (starts != row.starts).then_some(starts),
        ends: (ends != row.ends).then_some(ends),
    };
    let changed = patch != CyclePatch::default();
    let op = changed.then_some(Op::UpdateCycle { id: row.id, patch });
    Ok(op.into_iter().collect())
}
