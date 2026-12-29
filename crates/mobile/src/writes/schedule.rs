//! Moving, linking and locking what a project's plan holds.
use client::{Engine, Model};
use domain::{Action, IssueId, Link, MilestoneId, PlanItem, ProjectId, Span};
use protocol::Op;
use uuid::Uuid;

use super::{GONE, NOT_ALLOWED, sentence};
use crate::{message::Schedule, screens::View};

/// The task or milestone `id` and its project, when this person may plan there.
fn plannable(model: &Model, view: &View, id: Uuid) -> Result<(PlanItem, ProjectId), &'static str> {
    let task = model
        .issue(IssueId::from_uuid(id))
        .filter(|row| !row.archived)
        .map(|row| (PlanItem::Issue(row.id), row.project));
    let milestone = || {
        let row = model.milestone(MilestoneId::from_uuid(id));
        row.filter(|row| !row.archived)
            .map(|row| (PlanItem::Milestone(row.id), row.project))
    };
    let (item, project) = task.or_else(milestone).ok_or(GONE)?;
    if view.may(project, None, Action::PlanTimeline) {
        Ok((item, project))
    } else {
        Err(NOT_ALLOWED)
    }
}

/// The write that carries out `call`, and how many others move with it.
pub(crate) fn schedule_op(engine: &Engine, call: Schedule) -> Result<(Op, usize), String> {
    let model = engine.model();
    let view = View::new(&model);
    let item = |id| plannable(&model, &view, id);
    let others = |of: PlanItem, moved: Vec<(PlanItem, Span)>| {
        moved.iter().filter(|(moved, _)| *moved != of).count()
    };
    Ok(match call {
        Schedule::LinkPlan {
            before,
            after,
            rule,
            gap,
        } => {
            let ((before, project), (after, its)) = (item(before)?, item(after)?);
            if project != its {
                return Err("Only tasks of one project can wait for each other.".into());
            }
            if matches!(
                (before, after),
                (PlanItem::Milestone(_), PlanItem::Milestone(_))
            ) {
                return Err("A milestone waits for tasks, never for another milestone.".into());
            }
            let link = Link {
                before,
                after,
                rule,
                gap,
            };
            let link = link.checked().map_err(sentence)?;
            let moved = model
                .schedule(project, true)
                .with_link(link)
                .ok_or("These two would wait for each other.")?;
            let op = Op::LinkTasks {
                link,
                skip_days_off: true,
            };
            (op, moved.len())
        }
        Schedule::UnlinkPlan { before, after } => {
            let ((before, project), (after, _)) = (item(before)?, item(after)?);
            let links = model.schedule(project, true).links;
            if !links
                .iter()
                .any(|link| (link.before, link.after) == (before, after))
            {
                return Err(GONE.into());
            }
            (Op::UnlinkTasks { before, after }, 0)
        }
        Schedule::LockPlan { id, locked } => {
            let (item, _) = item(id)?;
            (Op::LockDates { item, locked }, 0)
        }
        Schedule::MovePlan { id, start, end } => {
            let (item, project) = item(id)?;
            let to = Span { start, end }.checked().map_err(sentence)?;
            let moved = model.schedule(project, true).reschedule(item, to);
            let op = Op::Reschedule {
                item,
                to,
                skip_days_off: true,
            };
            (op, others(item, moved))
        }
    })
}
