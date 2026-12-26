//! The writes a call turns into, after the checks that need no server: what it would refuse is
//! refused here at once, in words.
use client::{Engine, Model};
use domain::{
    Action, CommentId, DEFAULT_STATES, DomainError, IssueId, IssueType, Priority, ProjectId,
    SortKey, TimeEntryId, Visibility, WorkflowStateId, comment_body, done_toggle, issue_title,
    parse_worklog, place, project_name, start_state, suggest_key, valid_key,
};
use protocol::{Assignee, IssuePatch, IssueRow, Op, Set};
use uuid::Uuid;

use crate::{
    message::{Call, TaskChange},
    screens::View,
};

const NOT_ALLOWED: &str = "You're not allowed to do that here.";
const GONE: &str = "That item no longer exists.";

/// The task `id`, when this person may do `action` on it.
fn permit<'a>(
    model: &'a Model,
    view: &View,
    id: IssueId,
    action: Action,
) -> Result<&'a IssueRow, &'static str> {
    let issue = model.issue(id).ok_or(GONE)?;
    if view.may(issue.project, issue.assignee, action) {
        Ok(issue)
    } else {
        Err(NOT_ALLOWED)
    }
}

/// The writes that carry out `call`; none when nothing would change.
pub(crate) fn ops(engine: &Engine, call: Call) -> Result<Vec<Op>, String> {
    let model = engine.model();
    let view = View::new(&model);
    let issue = |id, action| permit(&model, &view, id, action);
    Ok(match call {
        Call::EditTask { id, change } => {
            issue(id, Action::EditIssue)?;
            vec![Op::UpdateIssue {
                id,
                patch: patch(change)?,
            }]
        }
        Call::MoveTask { id, state, before } => {
            let project = issue(id, Action::EditIssue)?.project;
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
            let row = issue(id, Action::EditIssue)?;
            let states: Vec<_> = view
                .board(row.project)
                .iter()
                .map(|state| (state.id, state.category))
                .collect();
            let state = done_toggle(&states, row.state)
                .ok_or("This project has no status to move it to.")?;
            vec![Op::MoveIssue {
                id,
                state,
                sort_key: end_of(&view, state)?,
            }]
        }
        Call::Comment { task, body, parent } => {
            issue(task, Action::Comment)?;
            vec![Op::CreateComment {
                id: CommentId::from_uuid(Uuid::now_v7()),
                issue: task,
                parent,
                body_md: comment_body(&body).map_err(sentence)?.to_owned(),
            }]
        }
        Call::React {
            comment,
            reaction,
            on,
        } => {
            issue(model.comment(comment).ok_or(GONE)?.issue, Action::Comment)?;
            vec![Op::React {
                comment,
                reaction,
                on,
            }]
        }
        Call::ReadInbox { ids, read } => vec![Op::ReadNotifications { ids, read }],
        other => return time_ops(&model, &view, other),
    })
}

/// As `ops`, for timers and logged time.
fn time_ops(model: &Model, view: &View, call: Call) -> Result<Vec<Op>, String> {
    if !view.tracks() {
        return Err(NOT_ALLOWED.into());
    }
    Ok(match call {
        Call::StartTimer { task } => {
            permit(model, view, task, Action::EditIssue)?;
            vec![Op::StartTimer {
                id: TimeEntryId::from_uuid(Uuid::now_v7()),
                issue: task,
                day: view.today,
            }]
        }
        Call::StopTimer => {
            let entry = model.running_timer().ok_or("No timer is running.")?;
            vec![Op::StopTimer { id: entry.id }]
        }
        Call::LogTime { task, text } => {
            permit(model, view, task, Action::EditIssue)?;
            let log = parse_worklog(&text, view.today).map_err(sentence)?;
            if model.week_locked(log.day) {
                return Err("That week was sent for approval, so its time stands.".into());
            }
            let op = Op::LogTime {
                id: TimeEntryId::from_uuid(Uuid::now_v7()),
                issue: task,
                day: log.day,
                minutes: log.minutes,
                note: log.note,
                billable: true,
                started_ms: None,
            };
            if !model.day_holds(&op) {
                return Err("A day holds 24 hours at most.".into());
            }
            vec![op]
        }
        Call::DeleteEntry { id } => {
            let entry = model.time_entry(id).ok_or(GONE)?;
            if model.week_locked(entry.day) {
                return Err("That week was sent for approval, so its time stands.".into());
            }
            vec![Op::UpdateTimeEntry {
                id,
                billable: None,
                minutes: None,
                archived: Some(true),
                note: None,
                started_ms: None,
                day: None,
            }]
        }
        _ => return Err("Loomis did not expect that here.".into()),
    })
}

fn patch(change: TaskChange) -> Result<IssuePatch, String> {
    let mut patch = IssuePatch::default();
    match change {
        TaskChange::Title { value } => {
            patch.title = Some(issue_title(&value).map_err(sentence)?.to_owned());
        }
        TaskChange::Description { value } => patch.description_md = Some(value),
        TaskChange::Priority { value } => patch.priority = Some(value),
        TaskChange::Assignee { value } => {
            patch.assignee = Some(value.map_or(Assignee::Nobody, Assignee::User));
        }
        TaskChange::Labels { value } => patch.labels = Some(value),
        TaskChange::Due { value } => patch.due = Some(Set::from_option(value)),
        TaskChange::Start { value } => patch.start = Some(Set::from_option(value)),
        TaskChange::Estimate { value } => patch.estimate = Some(Set::from_option(value)),
        TaskChange::Archived { value } => patch.archived = Some(value),
    }
    Ok(patch)
}

/// The writes that make a task: the task itself, then what a new one cannot carry.
pub(crate) fn create_task(engine: &Engine, call: Call) -> Result<(IssueId, Vec<Op>), String> {
    let Call::CreateTask {
        project,
        title,
        description,
        state,
        priority,
        assignee,
        labels,
        due,
        parent,
    } = call
    else {
        return Err("Loomis did not expect that here.".into());
    };
    let model = engine.model();
    let view = View::new(&model);
    if !view.may(project, None, Action::CreateIssue) {
        return Err(NOT_ALLOWED.into());
    }
    let title = issue_title(&title).map_err(sentence)?.to_owned();
    let states: Vec<_> = view
        .board(project)
        .iter()
        .map(|state| (state.id, state.category))
        .collect();
    let state = state
        .filter(|state| states.iter().any(|(id, _)| id == state))
        .or_else(|| start_state(&states))
        .ok_or("This project is still loading. Try again in a moment.")?;
    let id = IssueId::from_uuid(Uuid::now_v7());
    let mut ops = vec![Op::CreateIssue {
        id,
        project,
        title,
        description_md: description,
        state,
        issue_type: IssueType::Task,
        priority: priority.unwrap_or(Priority::None),
        assignee,
        sort_key: end_of(&view, state)?,
    }];
    if !labels.is_empty() || due.is_some() || parent.is_some() {
        ops.push(Op::UpdateIssue {
            id,
            patch: IssuePatch {
                labels: (!labels.is_empty()).then_some(labels),
                due: due.map(Set::To),
                parent: parent.map(Set::To),
                ..IssuePatch::default()
            },
        });
    }
    Ok((id, ops))
}

pub(crate) fn create_project(
    engine: &Engine,
    name: &str,
    key: Option<String>,
    color: String,
) -> Result<(ProjectId, Op), String> {
    let model = engine.model();
    let allowed = model
        .actor(None)
        .is_some_and(|me| domain::can_create_project(&me));
    if !allowed {
        return Err(NOT_ALLOWED.into());
    }
    let name = project_name(name).map_err(sentence)?.to_owned();
    let key = key
        .or_else(|| suggest_key(&name))
        .filter(|key| valid_key(key))
        .ok_or("Give the project a short key, such as WEB.")?;
    if model.projects().any(|project| project.key == key) {
        return Err(format!(
            "Another project uses the key {key}. Choose another."
        ));
    }
    let id = ProjectId::from_uuid(Uuid::now_v7());
    let states = DEFAULT_STATES.iter();
    let op = Op::CreateProject {
        id,
        key,
        name,
        color,
        visibility: Visibility::Public,
        states: states
            .map(|_| WorkflowStateId::from_uuid(Uuid::now_v7()))
            .collect(),
    };
    Ok((id, op))
}

/// Where a task goes that joins `state` last.
fn end_of(view: &View, state: WorkflowStateId) -> Result<SortKey, String> {
    let last = view.column(state).last().map(|issue| &issue.sort_key);
    SortKey::between(last, None).map_err(sentence)
}

/// `error` as a person reads it: a capital first, a full stop last.
fn sentence(error: DomainError) -> String {
    let text = error.to_string();
    let mut chars = text.chars();
    let first = chars.next().map(char::to_uppercase);
    let first = first.into_iter().flatten().collect::<String>();
    format!("{first}{}.", chars.as_str())
}
