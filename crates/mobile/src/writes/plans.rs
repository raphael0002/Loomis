//! Making, changing, shipping and removing a project's milestones and releases.
use client::Model;
use domain::{Action, Day, MilestoneId, MilestoneKind, SortKey, milestone_about, milestone_name};
use protocol::{IssuePatch, MilestonePatch, MilestoneRow, Op, Set};
use uuid::Uuid;

use super::{GONE, NOT_ALLOWED, UNEXPECTED, sentence};

const ABOUT_LONG: &str = "Keep the description to 280 characters.";
use crate::{message::Call, screens::View};

/// The one `id` names, when this person may change it.
fn permit<'a>(
    model: &'a Model,
    view: &View,
    id: MilestoneId,
) -> Result<&'a MilestoneRow, &'static str> {
    let row = model
        .milestone(id)
        .filter(|row| !row.archived)
        .ok_or(GONE)?;
    if view.may(row.project, None, Action::ManageProject) {
        Ok(row)
    } else {
        Err(NOT_ALLOWED)
    }
}

pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    Ok(match call {
        Call::MakePlan {
            project,
            release,
            name,
            about,
            day,
        } => {
            if !view.may(project, None, Action::ManageProject) {
                return Err(NOT_ALLOWED.into());
            }
            let kind = if release {
                MilestoneKind::Release
            } else {
                MilestoneKind::Goal
            };
            let planned = model.planned(project, kind);
            let last = planned.last().map(|row| &row.sort_key);
            vec![Op::CreateMilestone {
                id: MilestoneId::from_uuid(Uuid::now_v7()),
                project,
                name: milestone_name(&name).map_err(sentence)?.to_owned(),
                target: day,
                sort_key: SortKey::between(last, None).map_err(sentence)?,
                description: milestone_about(&about).map_err(|_| ABOUT_LONG)?,
                kind,
            }]
        }
        Call::EditPlan {
            id,
            name,
            about,
            day,
        } => {
            let row = permit(model, view, id)?;
            let name = milestone_name(&name).map_err(sentence)?;
            let about = milestone_about(&about).map_err(|_| ABOUT_LONG)?;
            let patch = MilestonePatch {
                name: (name != row.name).then(|| name.to_owned()),
                description: (about != row.description).then_some(about),
                target: (day != row.target).then_some(Set::from_option(day)),
                ..MilestonePatch::default()
            };
            let changed = patch != MilestonePatch::default();
            changed
                .then_some(Op::UpdateMilestone { id, patch })
                .into_iter()
                .collect()
        }
        Call::RemovePlan { id } => {
            permit(model, view, id)?;
            vec![archive(id)]
        }
        Call::Ship { id, rest } => {
            let row = permit(model, view, id)?;
            let ships = |row: &MilestoneRow| {
                row.kind == MilestoneKind::Release && row.released.is_none() && !row.archived
            };
            let takes = |rest| {
                let to = model.milestone(rest);
                to.is_some_and(|to| to.project == row.project && ships(to))
            };
            if !ships(row) || !rest.is_none_or(takes) {
                return Err(GONE.into());
            }
            let mut ops = vec![released(id, Some(view.today))];
            if rest != Some(id) {
                let left = model.unfinished_of(row).into_iter();
                ops.extend(left.map(|id| Op::UpdateIssue {
                    id,
                    patch: IssuePatch {
                        release: Some(Set::from_option(rest)),
                        ..IssuePatch::default()
                    },
                }));
            }
            ops
        }
        Call::Unship { id } => {
            permit(model, view, id)?;
            vec![released(id, None)]
        }
        _ => return Err(UNEXPECTED.into()),
    })
}

/// Takes one out of the project's plans.
pub(super) fn archive(id: MilestoneId) -> Op {
    Op::UpdateMilestone {
        id,
        patch: MilestonePatch {
            archived: Some(true),
            ..MilestonePatch::default()
        },
    }
}

fn released(id: MilestoneId, day: Option<Day>) -> Op {
    Op::UpdateMilestone {
        id,
        patch: MilestonePatch {
            released: Some(Set::from_option(day)),
            ..MilestonePatch::default()
        },
    }
}
