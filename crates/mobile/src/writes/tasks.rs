//! What a task is tied to, the labels of its project, and one's own words under it.
use client::{Engine, Hit, Model};
use domain::{
    Action, CommentId, IssueId, LabelId, PlanItem, can_delete_comment, can_edit_comment,
    comment_body, creates_cycle, done_toggle, label_color, label_name, place,
};
use protocol::{CommentRow, IssueRow, Op};
use uuid::Uuid;

use super::{
    GONE, NO_DATES, NOT_ALLOWED, UNEXPECTED, dates_allowed, end_of, patch, permit, sentence,
};
use crate::{
    message::{Call, Task, TaskChange, Tie},
    screens::View,
};

/// How many tasks there are to choose from at once.
const OFFERED: usize = 50;
/// How many the search looks through for them: it knows nothing of who fits.
const LOOKED_AT: usize = 1_000;

/// A task to another status, or to another place in its own.
pub(super) fn moved(model: &Model, view: &View, call: &Call) -> Result<Vec<Op>, String> {
    let issue = |id| permit(model, view, id, Action::EditIssue);
    Ok(match *call {
        Call::MoveTask { id, state, before } => {
            let project = issue(id)?.project;
            if !view.board(project).iter().any(|row| row.id == state) {
                return Err(GONE.into());
            }
            let column = view.column(state);
            let keys: Vec<_> = column.iter().map(|row| (row.id, &row.sort_key)).collect();
            let slot = before.and_then(|before| keys.iter().position(|(id, _)| *id == before));
            place(&keys, id, slot.unwrap_or(keys.len()))
                .map(|sort_key| Op::MoveIssue {
                    id,
                    state,
                    sort_key,
                })
                .into_iter()
                .collect()
        }
        Call::ToggleDone { id } => {
            let row = issue(id)?;
            let board = view.board(row.project);
            let states: Vec<_> = board.iter().map(|it| (it.id, it.category)).collect();
            let state = done_toggle(&states, row.state)
                .ok_or("This project has no status to move it to.")?;
            vec![Op::MoveIssue {
                id,
                state,
                sort_key: end_of(view, state),
            }]
        }
        _ => return Err(UNEXPECTED.into()),
    })
}

pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    Ok(match call {
        Call::EditComment { id, body } => {
            own_words(model, view, id, can_edit_comment)?;
            vec![Op::EditComment {
                id,
                body_md: comment_body(&body).map_err(sentence)?.to_owned(),
            }]
        }
        Call::DeleteComment { id } => {
            own_words(model, view, id, can_delete_comment)?;
            vec![Op::ArchiveComment { id, archived: true }]
        }
        Call::WaitFor { task, other, on } => {
            let waits = permit(model, view, task, Action::PlanTimeline)?;
            let first = permit(model, view, other, Action::PlanTimeline)?;
            if on == model.blockers(task).contains(&other) {
                return Ok(Vec::new());
            }
            if !on {
                return Ok(vec![Op::RemoveDependency {
                    blocker: other,
                    blocked: task,
                }]);
            }
            if first.project != waits.project {
                return Err("Only tasks of one project can wait for each other.".into());
            }
            if task == other || loops(model, first, task) {
                return Err("These two would wait for each other.".into());
            }
            vec![Op::AddDependency {
                blocker: other,
                blocked: task,
            }]
        }
        _ => return Err(UNEXPECTED.into()),
    })
}

/// The comment `id`, when `rule` lets this person touch what its author wrote.
fn own_words(
    model: &Model,
    view: &View,
    id: CommentId,
    rule: fn(&domain::Actor, domain::UserId) -> bool,
) -> Result<(), &'static str> {
    let row: &CommentRow = model.comment(id).filter(|row| !row.archived).ok_or(GONE)?;
    permit(model, view, row.issue, Action::Comment)?;
    if model.actor(None).is_some_and(|me| rule(&me, row.author)) {
        Ok(())
    } else {
        Err(NOT_ALLOWED)
    }
}

fn loops(model: &Model, first: &IssueRow, then: IssueId) -> bool {
    model
        .schedule(first.project, true)
        .loops(PlanItem::Issue(first.id), PlanItem::Issue(then))
}

/// One thing of a task changed.
pub(super) fn edited(
    model: &Model,
    view: &View<'_>,
    id: IssueId,
    change: TaskChange,
) -> Result<Vec<Op>, String> {
    let row = permit(model, view, id, Action::EditIssue)?;
    if let TaskChange::Parent {
        value: Some(parent),
    } = change
    {
        check_parent(model, id, parent)?;
    }
    let patch = patch(change)?;
    if !dates_allowed(view, row.project, &patch) {
        return Err(NO_DATES.into());
    }
    Ok(vec![Op::UpdateIssue { id, patch }])
}

/// Checks that `task` can be a step of `parent`.
fn check_parent(model: &Model, task: IssueId, parent: IssueId) -> Result<(), String> {
    let over = model.issue(parent).ok_or(GONE)?;
    if model.issue(task).ok_or(GONE)?.project != over.project {
        return Err("A task and its steps belong to one project.".into());
    }
    if creates_cycle(task, parent, |id| model.issue(id)?.parent) {
        return Err("That task is a step of this one.".into());
    }
    Ok(())
}

/// A label new in its project, and its id.
pub(crate) fn make_label(engine: &Engine, call: Call) -> Result<(LabelId, Op), String> {
    let Call::MakeLabel {
        project,
        name,
        color,
    } = call
    else {
        return Err(UNEXPECTED.into());
    };
    let model = engine.model();
    if !View::new(&model).may(project, None, Action::CreateIssue) {
        return Err(NOT_ALLOWED.into());
    }
    let name = label_name(&name).map_err(sentence)?;
    let there = model.labels(project);
    let same = |label: &&&protocol::LabelRow| label.name.to_lowercase() == name.to_lowercase();
    if let Some(label) = there.iter().find(same) {
        return Err(format!("There is a label “{}” already.", label.name));
    }
    let id = LabelId::from_uuid(Uuid::now_v7());
    let op = Op::CreateLabel {
        id,
        project,
        name: name.to_owned(),
        color: label_color(&color).map_err(sentence)?.to_owned(),
    };
    Ok((id, op))
}

/// The tasks that `task` can be tied to that way: those that `query` finds, or the newest.
pub(crate) fn ties(engine: &Engine, task: IssueId, tie: Tie, query: &str) -> Vec<Task> {
    let model = engine.model();
    let Some(row) = model.issue(task) else {
        return Vec::new();
    };
    let view = View::new(&model);
    let schedule = model.schedule(row.project, true);
    let (blockers, blocking) = (model.blockers(task), model.blocking(task));
    let fits = |other: &IssueRow| {
        let (this, that) = (PlanItem::Issue(task), PlanItem::Issue(other.id));
        let live = other.project == row.project && !other.archived && !other.triage;
        let free = !blockers.contains(&other.id) && !blocking.contains(&other.id);
        let editable = || view.may(other.project, other.assignee, Action::EditIssue);
        live && other.id != task
            && match tie {
                Tie::Parent => {
                    row.parent != Some(other.id)
                        && !creates_cycle(task, other.id, |id| model.issue(id)?.parent)
                }
                Tie::WaitsFor => free && editable() && !schedule.loops(that, this),
                Tie::Blocks => free && editable() && !schedule.loops(this, that),
            }
    };
    let mut found: Vec<&IssueRow> = if query.trim().is_empty() {
        let mut all: Vec<_> = model.issues().filter(|other| fits(other)).collect();
        all.sort_by_key(|other| std::cmp::Reverse((other.number, other.id)));
        all
    } else {
        let hits = model.search(query, LOOKED_AT).into_iter();
        hits.filter_map(|hit| match hit {
            Hit::Issue(id) => model.issue(id).filter(|other| fits(other)),
            Hit::Project(_) | Hit::View(_) => None,
        })
        .collect()
    };
    found.truncate(OFFERED);
    found.into_iter().filter_map(|row| view.task(row)).collect()
}
