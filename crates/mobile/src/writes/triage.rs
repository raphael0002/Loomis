//! Triage, templates and tasks that repeat.
use client::{Engine, Model};
use domain::{
    Action, IssueId, RECURRENCE_EVERY_MAX, RecurringId, StatusCategory, TEMPLATE_NAME_MAX,
    TemplateId, WorkflowStateId, template_name,
};
use protocol::{Op, TemplateRow, TriageAction};
use uuid::Uuid;

use super::{GONE, NOT_ALLOWED, UNEXPECTED, end_of, permit, sentence};
use crate::{message::Triage, screens::View};

/// Accepted tasks and those from a template start there, as the server has it.
fn to_do(view: &View, project: domain::ProjectId) -> Result<WorkflowStateId, &'static str> {
    let board = view.board(project).into_iter();
    board
        .filter(|state| state.category == StatusCategory::Todo)
        .map(|state| state.id)
        .next()
        .ok_or("This project has no Todo status yet.")
}

/// The template `id`, when this person may do `action` in its project.
fn template<'a>(
    model: &'a Model,
    view: &View,
    id: TemplateId,
    action: Action,
) -> Result<&'a TemplateRow, &'static str> {
    let row = model.template(id).filter(|row| !row.archived);
    let row = row.ok_or(GONE)?;
    if view.may(row.project, None, action) {
        Ok(row)
    } else {
        Err(NOT_ALLOWED)
    }
}

/// The write that carries out `call`, and the task it makes if it makes one.
pub(crate) fn triage_ops(engine: &Engine, call: Triage) -> Result<(Op, Option<IssueId>), String> {
    let model = engine.model();
    let view = View::new(&model);
    let op = match call {
        Triage::TriageTask { task, action } => {
            let row = permit(&model, &view, task, Action::EditIssue)?;
            if row.archived {
                return Err(GONE.into());
            }
            if row.triage == (action == TriageAction::Send) {
                return Err("Someone was quicker: that is done already.".into());
            }
            match action {
                TriageAction::Accept => drop(to_do(&view, row.project)?),
                TriageAction::Unknown => return Err(UNEXPECTED.into()),
                TriageAction::Send | TriageAction::Decline => {}
            }
            Op::TriageIssue { id: task, action }
        }
        Triage::SaveTemplate { task } => {
            let row = permit(&model, &view, task, Action::ViewProject)?;
            if !view.may(row.project, None, Action::CreateIssue) {
                return Err(NOT_ALLOWED.into());
            }
            let name: String = row.title.chars().take(TEMPLATE_NAME_MAX).collect();
            Op::CreateTemplate {
                id: TemplateId::from_uuid(Uuid::now_v7()),
                project: row.project,
                name: template_name(&name).map_err(sentence)?.to_owned(),
                title: row.title.clone(),
                description_md: row.description_md.clone(),
                issue_type: row.issue_type,
                priority: row.priority,
                labels: row.labels.clone(),
                estimate: row.estimate,
            }
        }
        Triage::RemoveTemplate { id } => {
            template(&model, &view, id, Action::CreateIssue)?;
            Op::ArchiveTemplate { id, archived: true }
        }
        Triage::StartTemplate { id: from } => {
            let row = template(&model, &view, from, Action::CreateIssue)?;
            let state = to_do(&view, row.project)?;
            let id = IssueId::from_uuid(Uuid::now_v7());
            let op = Op::CreateIssueFromTemplate {
                id,
                template: from,
                state,
                sort_key: end_of(&view, state)?,
            };
            return Ok((op, Some(id)));
        }
        Triage::RepeatTemplate {
            id,
            every_days,
            starts,
        } => {
            let row = template(&model, &view, id, Action::ManageProject)?;
            if !(1..=RECURRENCE_EVERY_MAX).contains(&every_days) {
                return Err(format!(
                    "Choose a number of days, 1 to {RECURRENCE_EVERY_MAX}."
                ));
            }
            // The server makes one task for every day that was missed.
            if starts < view.today {
                return Err("Choose today or a later day.".into());
            }
            Op::CreateRecurring {
                id: RecurringId::from_uuid(Uuid::now_v7()),
                project: row.project,
                template: id,
                starts_on: starts.checked().map_err(sentence)?,
                every_days,
            }
        }
        Triage::StopRepeat { id } => {
            let row = model.recurring_row(id).filter(|row| !row.archived);
            if !view.may(row.ok_or(GONE)?.project, None, Action::ManageProject) {
                return Err(NOT_ALLOWED.into());
            }
            Op::ArchiveRecurring { id, archived: true }
        }
    };
    Ok((op, None))
}
