//! Several tasks changed at once, and the views a person saves.
use client::{Engine, Model};
use domain::{
    Action, BulkMove, DomainError, Grouping, IssueId, SortKey, VIEW_NAME_MAX, VIEWS_MAX, ViewId,
    WorkflowStateId, bulk_target, view_name,
};
use protocol::{IssueRow, Op};
use uuid::Uuid;

use super::{GONE, NO_DATES, NOT_ALLOWED, UNEXPECTED, dates_allowed, patch, permit, sentence};
use crate::{
    message::{Call, GroupBy, TaskChange, TasksTo},
    screens::View,
};

pub(super) fn ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    Ok(match call {
        Call::EditTasks { ids, change } => {
            let mut rows = editable(model, view, &ids)?;
            rows.retain(|row| !is_so(row, &change));
            if rows.is_empty() {
                return Err("They are already like that.".into());
            }
            let patch = patch(change)?;
            rows.retain(|row| dates_allowed(view, row.project, &patch));
            if rows.is_empty() {
                return Err(NO_DATES.into());
            }
            let one = |row: &IssueRow| Op::UpdateIssue {
                id: row.id,
                patch: patch.clone(),
            };
            rows.into_iter().map(one).collect()
        }
        Call::MoveTasks { ids, to } => moves(model, view, &ids, to)?,
        Call::RemoveView { id } => {
            model.view(id).ok_or(GONE)?;
            vec![Op::ArchiveView { id, archived: true }]
        }
        _ => return Err(UNEXPECTED.into()),
    })
}

/// Whether `change` would leave a task as it is, of what is changed for several at once.
fn is_so(row: &IssueRow, change: &TaskChange) -> bool {
    match change {
        TaskChange::Priority { value } => row.priority == *value,
        TaskChange::Assignee { value } => row.assignee == *value,
        TaskChange::Due { value } => row.due == *value,
        TaskChange::Milestone { value } => row.milestone == *value,
        TaskChange::Sprint { value } => row.cycle == *value,
        TaskChange::Archived { value } => row.archived == *value,
        _ => false,
    }
}

/// Those of `ids` that this person may change; without any there is nothing to do.
fn editable<'a>(
    model: &'a Model,
    view: &View,
    ids: &[IssueId],
) -> Result<Vec<&'a IssueRow>, &'static str> {
    let may = |id: &IssueId| permit(model, view, *id, Action::EditIssue).ok();
    let rows: Vec<_> = ids.iter().filter_map(may).collect();
    if rows.is_empty() {
        return Err(NOT_ALLOWED);
    }
    Ok(rows)
}

/// Each goes to the end of its new column, in the order they were given.
fn moves(model: &Model, view: &View, ids: &[IssueId], to: TasksTo) -> Result<Vec<Op>, String> {
    let rows = editable(model, view, ids)?;
    let mut ends: Vec<(WorkflowStateId, SortKey)> = Vec::new();
    let mut ops = Vec::new();
    for row in rows {
        let board = view.board(row.project);
        let named = |of: BulkMove| {
            let states: Vec<_> = board
                .iter()
                .map(|it| (it.id, it.category, it.name.as_str()))
                .collect();
            bulk_target(&states, of)
        };
        let state = match to {
            TasksTo::State { id } => board.iter().any(|it| it.id == id).then_some(id),
            TasksTo::Done => named(BulkMove::Done),
            TasksTo::Review => named(BulkMove::Review),
        };
        let state = state.ok_or("This project has no status to move them to.")?;
        if state == row.state {
            continue;
        }
        let end = ends.iter().position(|(of, _)| *of == state);
        let last = match end {
            Some(at) => Some(ends.swap_remove(at).1),
            None => view.column(state).last().map(|row| row.sort_key.clone()),
        };
        let sort_key = SortKey::between(last.as_ref(), None).map_err(sentence)?;
        ends.push((state, sort_key.clone()));
        ops.push(Op::MoveIssue {
            id: row.id,
            state,
            sort_key,
        });
    }
    if ops.is_empty() {
        return Err(match to {
            TasksTo::Done => "They are already done.",
            TasksTo::Review => "They are already in review.",
            TasksTo::State { .. } => "They are already there.",
        }
        .into());
    }
    Ok(ops)
}

/// A view under a name of this person's, new or in the place of `id`, and its id.
pub(crate) fn save_view(engine: &Engine, call: Call) -> Result<(ViewId, Op), String> {
    let Call::SaveView {
        project,
        id,
        name,
        showing,
        layout,
    } = call
    else {
        return Err(UNEXPECTED.into());
    };
    let model = engine.model();
    let name = view_name(&name).map_err(|error| match error {
        DomainError::ViewNameTooLong => {
            format!("View names can be up to {VIEW_NAME_MAX} characters.")
        }
        _ => "Give the view a name first.".to_owned(),
    })?;
    if id.is_none() && model.views_full(project) {
        return Err(format!(
            "You keep {VIEWS_MAX} saved views in this project, the most allowed. Delete one first."
        ));
    }
    let id = id.unwrap_or_else(|| ViewId::from_uuid(Uuid::now_v7()));
    let op = Op::SaveView {
        id,
        project,
        name: name.to_owned(),
        filter: showing.filter,
        grouping: match showing.group {
            // Not kept in a view, on the desktop either.
            GroupBy::Status | GroupBy::Milestone | GroupBy::Release => Grouping::Status,
            GroupBy::Assignee => Grouping::Assignee,
            GroupBy::Priority => Grouping::Priority,
            GroupBy::None => Grouping::None,
        },
        order: showing.order,
        layout,
    };
    Ok((id, op))
}
