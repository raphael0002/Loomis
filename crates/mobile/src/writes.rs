//! The writes a call turns into, after the checks that need no server: what it would refuse is
//! refused here at once, in words.
use client::{Engine, Model};
use domain::{
    Action, Approval, CommentId, DEFAULT_STATES, Day, DomainError, IssueId, IssueType, MilestoneId,
    PlanItem, Priority, ProjectId, READ_BATCH_MAX, SortKey, Span, Visibility, WorkflowStateId,
    comment_body, estimate, issue_labels, issue_title, project_name, start_state, suggest_key,
    valid_key,
};
use protocol::{Assignee, IssuePatch, IssueRow, Op, Set};
use uuid::Uuid;

use crate::{
    message::{Call, TaskChange},
    screens::View,
};

mod channel;
mod chat;
mod documents;
mod extras;
mod files;
mod github;
mod listing;
mod money;
mod people;
mod plans;
mod project;
mod schedule;
mod setup;
mod shelves;
mod sprints;
mod subscriptions;
mod tasks;
mod team;
mod time;
mod triage;

pub(crate) use channel::call_name;
pub(crate) use chat::{
    belong, create_channel, draft, open_direct, read_chat, save_draft, task_from_message,
};
pub(crate) use documents::{clash, erase};
pub(crate) use extras::{extra_op, waiting_words};
pub(crate) use files::{file_message, may_upload};
pub(crate) use github::{
    branch_in, connect_repo, disconnect_repo, found_at, link_git, may_connect, task_repos,
    unlink_git,
};
pub(crate) use listing::save_view;
pub(crate) use schedule::schedule_op;
pub(crate) use setup::{checked_name, setup_ops};
pub(crate) use tasks::{make_label, ties};
pub(crate) use team::save_role;
pub(crate) use triage::triage_ops;

pub(crate) const NOT_ALLOWED: &str = "You're not allowed to do that here.";
const NO_DATES: &str = "You can't change dates in this project.";
pub(crate) const GONE: &str = "That item no longer exists.";
pub(crate) const UNEXPECTED: &str = "Loomis did not expect that here.";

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
#[expect(clippy::too_many_lines, reason = "one line for each call there is")]
pub(crate) fn ops(engine: &Engine, call: Call) -> Result<Vec<Op>, String> {
    let model = engine.model();
    let view = View::new(&model);
    let issue = |id, action| permit(&model, &view, id, action);
    Ok(match call {
        Call::EditTask { id, change } => tasks::edited(&model, &view, id, change)?,
        call @ (Call::MoveTask { .. } | Call::ToggleDone { .. }) => {
            tasks::moved(&model, &view, &call)?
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
        Call::ReadInbox { ids, read } => ids
            .chunks(READ_BATCH_MAX)
            .map(|ids| Op::ReadNotifications {
                ids: ids.to_vec(),
                read,
            })
            .collect(),
        Call::MoveMilestone { id, day } => {
            vec![move_milestone(&model, &view, id, day)?]
        }
        call @ (Call::SendMessage { .. }
        | Call::EditMessage { .. }
        | Call::DeleteMessage { .. }
        | Call::ReactMessage { .. }
        | Call::DecideMessage { .. }
        | Call::PinMessage { .. }
        | Call::SaveMessage { .. }
        | Call::UnreadFrom { .. }
        | Call::ForwardMessage { .. }
        | Call::MuteChat { .. }
        | Call::SetChatRings { .. }
        | Call::SetRingsFrom { .. }
        | Call::SetWriters { .. }
        | Call::NotifyChat { .. }) => chat::ops(&model, &view, call)?,
        call @ (Call::SetChannelMember { .. }
        | Call::SetManager { .. }
        | Call::KeepOut(_)
        | Call::LetIn { .. }) => people::ops(&model, &view, call)?,
        call @ (Call::EditComment { .. } | Call::DeleteComment { .. } | Call::WaitFor { .. }) => {
            tasks::ops(&model, &view, call)?
        }
        call @ (Call::EditChannel { .. } | Call::ArchiveChannel { .. }) => {
            channel::ops(&model, call)?
        }
        call @ (Call::EditTasks { .. } | Call::MoveTasks { .. } | Call::RemoveView { .. }) => {
            listing::ops(&model, &view, call)?
        }
        call @ (Call::RenameFile { .. } | Call::TrashFile { .. }) => {
            files::ops(&model, &view, call)?
        }
        call @ (Call::MakeFolder { .. }
        | Call::RenameFolder { .. }
        | Call::MoveDocuments { .. }
        | Call::TrashDocuments { .. }) => documents::ops(&model, &view, call)?,
        call @ (Call::MakePlan { .. }
        | Call::EditPlan { .. }
        | Call::RemovePlan { .. }
        | Call::Ship { .. }
        | Call::Unship { .. }) => plans::ops(&model, &view, call)?,
        call @ (Call::SetRole { .. }
        | Call::SetTeamLead { .. }
        | Call::SetFinance { .. }
        | Call::SignOutMember { .. }
        | Call::ResetSecondStep { .. }
        | Call::Invite { .. }
        | Call::ResendInvitation { .. }
        | Call::CancelInvitation { .. }) => team::ops(&model, &view, call)?,
        call @ (Call::EditProject { .. } | Call::SetProjectRole { .. }) => {
            project::ops(&model, &view, call)?
        }
        call @ (Call::MakeSprint { .. }
        | Call::StartSprint { .. }
        | Call::EditSprint { .. }
        | Call::CompleteSprint { .. }
        | Call::RemoveSprint { .. }) => sprints::ops(&model, &view, call)?,
        call @ (Call::SetBudget { .. }
        | Call::SaveExpense { .. }
        | Call::RemoveExpense { .. }
        | Call::SaveRate { .. }
        | Call::RemoveRate { .. }) => money::ops(&model, &view, call)?,
        call @ (Call::SaveSubscription { .. }
        | Call::TurnSubscription { .. }
        | Call::ArchiveSubscription { .. }
        | Call::RenewSubscription { .. }) => subscriptions::ops(&model, &view, call)?,
        other => time::ops(&model, &view, other)?,
    })
}

fn move_milestone(model: &Model, view: &View, id: MilestoneId, day: Day) -> Result<Op, String> {
    let row = model.milestone(id).filter(|row| !row.archived);
    if !view.may(row.ok_or(GONE)?.project, None, Action::PlanTimeline) {
        return Err(NOT_ALLOWED.into());
    }
    let to = Span {
        start: day,
        end: day,
    };
    Ok(Op::Reschedule {
        item: PlanItem::Milestone(id),
        to: to.checked().map_err(sentence)?,
        skip_days_off: true,
    })
}

/// Whether this person may make the change `patch` as far as dates go, as the server has it.
fn dates_allowed(view: &View, project: ProjectId, patch: &IssuePatch) -> bool {
    let dates = patch.due.is_some() || patch.due_minute.is_some() || patch.start.is_some();
    !dates || view.may(project, None, Action::PlanTimeline)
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
        TaskChange::Labels { value } => {
            patch.labels = Some(issue_labels(&value).map_err(sentence)?);
        }
        TaskChange::Kind { value } => patch.issue_type = Some(value),
        TaskChange::Due { value } => patch.due = Some(Set::from_option(value)),
        TaskChange::DueAt { day, minute } => {
            patch.due = Some(Set::To(day));
            patch.due_minute = Some(Set::from_option(minute));
        }
        TaskChange::Start { value } => patch.start = Some(Set::from_option(value)),
        TaskChange::Estimate { value } => {
            let value = value.map(estimate).transpose().map_err(sentence)?;
            patch.estimate = Some(Set::from_option(value));
        }
        TaskChange::Archived { value } => patch.archived = Some(value),
        TaskChange::Milestone { value } => patch.milestone = Some(Set::from_option(value)),
        TaskChange::Sprint { value } => patch.cycle = Some(Set::from_option(value)),
        TaskChange::Release { value } => patch.release = Some(Set::from_option(value)),
        TaskChange::Parent { value } => patch.parent = Some(Set::from_option(value)),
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
        due_minute,
        parent,
    } = call
    else {
        return Err(UNEXPECTED.into());
    };
    let model = engine.model();
    let view = View::new(&model);
    let (id, mut op) = new_task(&view, project, &title, description, state)?;
    if let Op::CreateIssue {
        priority: urgency,
        assignee: worker,
        ..
    } = &mut op
    {
        *urgency = priority.unwrap_or(Priority::None);
        *worker = assignee;
    }
    let patch = IssuePatch {
        labels: (!labels.is_empty()).then_some(labels),
        due: due.map(Set::To),
        due_minute: due.and(due_minute).map(Set::To),
        parent: parent.map(Set::To),
        ..IssuePatch::default()
    };
    if !dates_allowed(&view, project, &patch) {
        return Err(NO_DATES.into());
    }
    let mut ops = vec![op];
    if patch != IssuePatch::default() {
        ops.push(Op::UpdateIssue { id, patch });
    }
    Ok((id, ops))
}

/// A task at the end of `state`, or of the project's first to-do status.
fn new_task(
    view: &View,
    project: ProjectId,
    title: &str,
    description_md: String,
    state: Option<WorkflowStateId>,
) -> Result<(IssueId, Op), String> {
    if !view.may(project, None, Action::CreateIssue) {
        return Err(NOT_ALLOWED.into());
    }
    let title = issue_title(title).map_err(sentence)?.to_owned();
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
    let op = Op::CreateIssue {
        id,
        project,
        title,
        description_md,
        state,
        issue_type: IssueType::Task,
        priority: Priority::None,
        assignee: None,
        sort_key: end_of(view, state),
    };
    Ok((id, op))
}

/// What takes back a write that the model has no inverse for. A week that was sent back and is
/// sent again stays sent: taking it back would lose the note about it.
pub(crate) fn back(model: &Model, op: &Op) -> Option<Op> {
    match op {
        Op::SubmitWeek { week_start, .. }
            if model
                .week_approval(model.me(), *week_start)
                .is_some_and(|week| week.status == Approval::Rejected) =>
        {
            None
        }
        Op::LogTime { id, .. } => Some(time::archive(*id)),
        Op::CreateMilestone { id, .. } => Some(plans::archive(*id)),
        Op::SubmitWeek { week_start, .. } => Some(Op::WithdrawWeek {
            week_start: *week_start,
        }),
        _ => None,
    }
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
fn end_of(view: &View, state: WorkflowStateId) -> SortKey {
    let last = view.column(state).last().map(|issue| &issue.sort_key);
    SortKey::after(last)
}

/// `error` as a person reads it: a capital first, a full stop last.
fn sentence(error: DomainError) -> String {
    let text = error.to_string();
    let mut chars = text.chars();
    let first = chars.next().map(char::to_uppercase);
    let first = first.into_iter().flatten().collect::<String>();
    format!("{first}{}.", chars.as_str())
}
