//! Labels, milestones, cycles, sub-issues and attachments as the UI reads them, and the optimistic
//! effect of writing them.
use domain::{
    AttachmentId, CycleId, Day, IssueId, LabelId, LinkRule, MilestoneId, ProjectId, held_days,
    issue_labels, overlaps, unfinished,
};
use protocol::{
    Assignee, AttachmentRow, CyclePatch, CycleRow, DependencyRow, IssuePatch, IssueRow, LabelRow,
    MilestoneRow, Op, ProjectPatch, ProjectRow, RecurringRow, TemplateRow, TriageAction,
};
use uuid::Uuid;

use super::{Model, Rows};
use crate::now_ms;

impl Model {
    /// `project`'s live templates, by name.
    pub fn templates(&self, project: ProjectId) -> Vec<&TemplateRow> {
        let mut templates: Vec<&TemplateRow> = self
            .shown
            .templates
            .values()
            .filter(|template| template.project == project && !template.archived)
            .collect();
        templates.sort_by(|a, b| a.name.cmp(&b.name));
        templates
    }

    pub fn template(&self, id: domain::TemplateId) -> Option<&TemplateRow> {
        self.shown.templates.get(&id)
    }

    /// `project`'s live recurring issues, by next day.
    pub fn recurring(&self, project: ProjectId) -> Vec<&RecurringRow> {
        let mut repeats: Vec<&RecurringRow> = self
            .shown
            .recurring
            .values()
            .filter(|repeat| repeat.project == project && !repeat.archived)
            .collect();
        repeats.sort_by_key(|repeat| repeat.next_on);
        repeats
    }

    pub fn recurring_row(&self, id: domain::RecurringId) -> Option<&RecurringRow> {
        self.shown.recurring.get(&id)
    }

    /// Issues `issue` waits on, live ones only.
    pub fn blockers(&self, issue: IssueId) -> Vec<IssueId> {
        let mut ids: Vec<IssueId> = self
            .shown
            .dependencies
            .values()
            .filter(|edge| edge.blocked == issue && !edge.removed)
            .map(|edge| edge.blocker)
            .collect();
        ids.sort();
        ids
    }

    /// Issues waiting on `issue`, live ones only.
    pub fn blocking(&self, issue: IssueId) -> Vec<IssueId> {
        let mut ids: Vec<IssueId> = self
            .shown
            .dependencies
            .values()
            .filter(|edge| edge.blocker == issue && !edge.removed)
            .map(|edge| edge.blocked)
            .collect();
        ids.sort();
        ids
    }

    /// project's live outgoing webhooks.
    pub fn webhooks(&self, project: ProjectId) -> Vec<&protocol::WebhookRow> {
        let mut hooks: Vec<&protocol::WebhookRow> = self
            .shown
            .webhooks
            .values()
            .filter(|hook| hook.project == project && !hook.archived)
            .collect();
        hooks.sort_by_key(|hook| hook.id);
        hooks
    }

    pub fn webhook(&self, id: domain::WebhookId) -> Option<&protocol::WebhookRow> {
        self.shown.webhooks.get(&id)
    }

    /// Issues waiting on Triage, oldest first.
    pub fn triaged(&self) -> impl Iterator<Item = &IssueRow> {
        let mut waiting: Vec<&IssueRow> = self
            .shown
            .issues
            .values()
            .filter(|issue| issue.triage && !issue.archived)
            .collect();
        waiting.sort_by_key(|issue| issue.id);
        waiting.into_iter()
    }
}

impl Rows {
    /// An issue whose status has not synced yet counts as unfinished.
    fn unfinished_in(&self, id: CycleId) -> Vec<IssueId> {
        self.issues
            .values()
            .filter(|issue| issue.cycle == Some(id) && !issue.archived)
            .filter(|issue| {
                let state = self.states.get(&issue.state);
                state.is_none_or(|state| unfinished(state.category))
            })
            .map(|issue| issue.id)
            .collect()
    }

    /// Drops a purged issue and everything this client holds about it.
    pub(super) fn forget(&mut self, issue: IssueId) {
        self.issues.remove(&issue);
        self.dependencies
            .retain(|(before, after), _| *before != issue && *after != issue);
        self.milestone_links
            .retain(|(_, linked), _| *linked != issue);
        for id in self.git_by_issue.remove(&issue).unwrap_or_default() {
            if let Some(link) = self.git_links.remove(&id)
                && let Some(list) = self.git_by_repo.get_mut(&link.repo)
            {
                list.retain(|kept| *kept != id);
            }
        }
        self.notifications.retain(|_, n| n.issue != issue);
        self.attachments.retain(|_, a| a.issue != Some(issue));
        self.time_entries.retain(|_, e| e.issue != issue);
        let gone: Vec<_> = self
            .comments
            .values()
            .filter(|c| c.issue == issue)
            .map(|c| c.id)
            .collect();
        for comment in &gone {
            self.comments.remove(comment);
        }
        self.reactions
            .retain(|(comment, ..)| !gone.contains(comment));
    }
}

impl Model {
    /// The project's live labels, by name.
    pub fn labels(&self, project: ProjectId) -> Vec<&LabelRow> {
        let mut labels: Vec<_> = self
            .shown
            .labels
            .values()
            .filter(|l| l.project == project && !l.archived)
            .collect();
        labels.sort_by_cached_key(|l| (l.name.to_lowercase(), l.id));
        labels
    }

    pub fn label(&self, id: LabelId) -> Option<&LabelRow> {
        self.shown.labels.get(&id)
    }

    /// The project's live milestones, in plan order.
    pub fn milestones(&self, project: ProjectId) -> Vec<&MilestoneRow> {
        let mut milestones: Vec<_> = self
            .shown
            .milestones
            .values()
            .filter(|m| m.project == project && !m.archived)
            .collect();
        milestones.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.cmp(&b.id)));
        milestones
    }

    pub fn milestone(&self, id: MilestoneId) -> Option<&MilestoneRow> {
        self.shown.milestones.get(&id)
    }

    /// The project's live cycles, by first day.
    pub fn cycles(&self, project: ProjectId) -> Vec<&CycleRow> {
        let mut cycles: Vec<_> = self
            .shown
            .cycles
            .values()
            .filter(|c| c.project == project && !c.archived)
            .collect();
        cycles.sort_by_key(|c| (c.starts, c.id));
        cycles
    }

    pub fn cycle(&self, id: CycleId) -> Option<&CycleRow> {
        self.shown.cycles.get(&id)
    }

    /// The live cycle of `project`, other than `except`, that holds one of `days`.
    pub fn cycle_on(
        &self,
        project: ProjectId,
        except: Option<CycleId>,
        days: (Day, Day),
    ) -> Option<&CycleRow> {
        self.cycles(project).into_iter().find(|cycle| {
            Some(cycle.id) != except
                && held_days(cycle.starts, cycle.ends, cycle.completed)
                    .is_some_and(|held| overlaps(held, days))
        })
    }

    /// The issues completing cycle `id` moves on.
    pub fn unfinished_in(&self, id: CycleId) -> Vec<IssueId> {
        self.shown.unfinished_in(id)
    }

    /// `inverse` for a write to a cycle that is already there.
    pub(super) fn cycle_inverse(&self, op: &Op) -> Option<Op> {
        match op {
            // A cycle made by mistake goes by archiving it.
            Op::CreateCycle { id, .. } => Some(Op::ArchiveCycle {
                id: *id,
                archived: true,
            }),
            Op::ArchiveCycle { id, .. } => Some(Op::ArchiveCycle {
                id: *id,
                archived: self.cycle(*id)?.archived,
            }),
            Op::UpdateCycle { id, patch } => {
                let was = self.cycle(*id)?;
                Some(Op::UpdateCycle {
                    id: *id,
                    patch: CyclePatch {
                        name: patch.name.as_ref().map(|_| was.name.clone()),
                        goal: patch.goal.as_ref().map(|_| was.goal.clone()),
                        starts: patch.starts.map(|_| was.starts),
                        ends: patch.ends.map(|_| was.ends),
                    },
                })
            }
            Op::CompleteCycle { id, to, undo: None } => Some(Op::CompleteCycle {
                id: *id,
                to: *to,
                undo: Some(self.unfinished_in(*id)),
            }),
            _ => None,
        }
    }

    /// The issue's sub-issues, by number.
    pub fn sub_issues(&self, parent: IssueId) -> Vec<&IssueRow> {
        let mut children: Vec<_> = self
            .issues()
            .filter(|issue| issue.parent == Some(parent))
            .collect();
        children.sort_by_key(|issue| issue.number);
        children
    }

    /// The issue's attachments that are not removed, oldest first.
    pub fn attachments(&self, issue: IssueId) -> Vec<&AttachmentRow> {
        let mut files: Vec<_> = self
            .shown
            .attachments
            .values()
            .filter(|a| a.issue == Some(issue) && !a.archived)
            .collect();
        files.sort_by_key(|a| (a.created_ms, a.id));
        files
    }

    /// The project's own documents that are not removed, newest first.
    pub fn documents(&self, project: ProjectId) -> Vec<&AttachmentRow> {
        let mut files: Vec<_> = self
            .shown
            .attachments
            .values()
            .filter(|a| a.project == project && a.issue.is_none() && !a.archived)
            .collect();
        files.sort_by_key(|a| std::cmp::Reverse((a.created_ms, a.id)));
        files
    }
}

/// The planning fields of an issue patch, as the server will store them.
pub(super) fn apply_patch(issue: &mut IssueRow, patch: &IssuePatch) {
    if let Some(parent) = patch.parent {
        issue.parent = parent.into_option();
    }
    if let Some(milestone) = patch.milestone {
        issue.milestone = milestone.into_option();
    }
    if let Some(cycle) = patch.cycle {
        issue.cycle = cycle.into_option();
    }
    if let Some(labels) = &patch.labels
        && let Ok(labels) = issue_labels(labels)
    {
        issue.labels = labels;
    }
    if (patch.due.is_some() || patch.start.is_some())
        && issue.first_start.is_none()
        && issue.first_due.is_none()
    {
        (issue.first_start, issue.first_due) = (issue.start, issue.due);
    }
    if let Some(color) = &patch.color {
        issue.color = color.clone().into_option();
    }
    if let Some(due) = patch.due {
        issue.due = due.into_option();
    }
    if let Some(start) = patch.start {
        issue.start = start.into_option();
    }
    if let Some(estimate) = patch.estimate {
        issue.estimate = estimate.into_option();
    }
}

fn purge(rows: &mut Rows, id: IssueId) {
    rows.issues.remove(&id);
}

/// The optimistic effect of a project's dates, patch or archiving.
fn apply_project_op(rows: &mut Rows, op: &Op) {
    match op {
        Op::SetProjectDates {
            project,
            start,
            target,
        } => {
            if let Some(row) = rows.projects.get_mut(project) {
                row.start = *start;
                row.target = *target;
            }
        }
        Op::UpdateProject { id, patch } => {
            if let Some(row) = rows.projects.get_mut(id) {
                patch_project(row, patch);
            }
        }
        Op::ArchiveProject { id, archived } => {
            if let Some(row) = rows.projects.get_mut(id) {
                row.archived = *archived;
            }
        }
        _ => {}
    }
}

/// Writes the patched fields only. A new lead's role in the project comes with the server's row.
fn patch_project(row: &mut ProjectRow, patch: &ProjectPatch) {
    if let Some(name) = &patch.name {
        name.trim().clone_into(&mut row.name);
    }
    if let Some(color) = &patch.color {
        row.color.clone_from(color);
    }
    if let Some(lead) = patch.lead {
        row.lead = match lead {
            Assignee::Nobody => None,
            Assignee::User(user) => Some(user),
        };
    }
    if let Some(health) = patch.health {
        row.health = health.into_option();
    }
    if let Some(moves) = patch.linked_moves {
        row.linked_moves = moves;
    }
}

fn set_milestone_target(rows: &mut Rows, id: MilestoneId, target: Option<Day>) {
    if let Some(row) = rows.milestones.get_mut(&id) {
        row.target = target;
    }
}

fn archive_attachment(rows: &mut Rows, id: AttachmentId, archived: bool) {
    if let Some(attachment) = rows.attachments.get_mut(&id) {
        attachment.archived = archived;
    }
}

/// The optimistic effect of making, changing, completing or reopening a cycle.
fn change_cycle(rows: &mut Rows, op: &Op) {
    match op {
        Op::CreateCycle {
            id,
            project,
            starts,
            ends,
        } => {
            rows.cycles.entry(*id).or_insert_with(|| CycleRow {
                id: *id,
                project: *project,
                number: 0,
                starts: *starts,
                ends: *ends,
                archived: false,
                name: String::new(),
                goal: String::new(),
                completed: None,
            });
        }
        Op::ArchiveCycle { id, archived } => {
            if let Some(cycle) = rows.cycles.get_mut(id) {
                cycle.archived = *archived;
            }
        }
        Op::UpdateCycle { id, patch } => {
            if let Some(cycle) = rows.cycles.get_mut(id) {
                if let Some(name) = &patch.name {
                    name.trim().clone_into(&mut cycle.name);
                }
                if let Some(goal) = &patch.goal {
                    goal.trim().clone_into(&mut cycle.goal);
                }
                cycle.starts = patch.starts.unwrap_or(cycle.starts);
                cycle.ends = patch.ends.unwrap_or(cycle.ends);
            }
        }
        Op::CompleteCycle { id, to, undo } => {
            let (moved, from, to) = match undo {
                None => (rows.unfinished_in(*id), Some(*id), *to),
                Some(issues) => (issues.clone(), *to, Some(*id)),
            };
            if let Some(cycle) = rows.cycles.get_mut(id) {
                // This UTC day until the server answers with the workspace's.
                cycle.completed = undo.is_none().then(|| Day::from_ms(now_ms()));
            }
            for issue in moved {
                if let Some(issue) = rows.issues.get_mut(&issue)
                    && issue.cycle == from
                    && !issue.archived
                {
                    issue.cycle = to;
                }
            }
        }
        _ => {}
    }
}

/// A create never overwrites a row the server already confirmed.
pub(super) fn apply_op(rows: &mut Rows, op: &Op) {
    match op {
        Op::SetProjectDates { .. } | Op::UpdateProject { .. } | Op::ArchiveProject { .. } => {
            apply_project_op(rows, op);
        }
        Op::SetMilestoneTarget { id, target } => set_milestone_target(rows, *id, *target),
        Op::CreateTemplate { .. }
        | Op::ArchiveTemplate { .. }
        | Op::CreateRecurring { .. }
        | Op::ArchiveRecurring { .. }
        | Op::CreateIssueFromTemplate { .. }
        | Op::TriageIssue { .. } => apply_template_op(rows, op),
        Op::AddDependency { .. } | Op::RemoveDependency { .. } => apply_dependency_op(rows, op),
        Op::CreateLabel {
            id,
            project,
            name,
            color,
        } => {
            rows.labels.entry(*id).or_insert_with(|| LabelRow {
                id: *id,
                project: *project,
                name: name.trim().to_owned(),
                color: color.clone(),
                archived: false,
            });
        }
        Op::CreateMilestone {
            id,
            project,
            name,
            target,
            sort_key,
        } => {
            rows.milestones.entry(*id).or_insert_with(|| MilestoneRow {
                id: *id,
                project: *project,
                name: name.trim().to_owned(),
                description: String::new(),
                target: *target,
                sort_key: sort_key.clone(),
                archived: false,
                dates_locked: false,
            });
        }
        Op::CreateCycle { .. }
        | Op::ArchiveCycle { .. }
        | Op::UpdateCycle { .. }
        | Op::CompleteCycle { .. } => {
            change_cycle(rows, op);
        }
        Op::ArchiveAttachment { id, archived } => archive_attachment(rows, *id, *archived),
        // Only the issue goes: its comments, files and notifications go with the server's row.
        Op::PurgeIssue { id } => purge(rows, *id),
        Op::CreateProject { .. }
        | Op::CreateIssue { .. }
        | Op::UpdateIssue { .. }
        | Op::MoveIssue { .. }
        | Op::SaveView { .. }
        | Op::ArchiveView { .. }
        | Op::InviteMember { .. }
        | Op::SetMemberRole { .. }
        | Op::ArchiveMember { .. }
        | Op::SetProjectRole { .. }
        | Op::CreateComment { .. }
        | Op::EditComment { .. }
        | Op::ArchiveComment { .. }
        | Op::React { .. }
        | Op::ReadNotifications { .. }
        | Op::StartTimer { .. }
        | Op::StopTimer { .. }
        | Op::LogTime { .. }
        | Op::UpdateTimeEntry { .. }
        | Op::SetRate { .. }
        | Op::ArchiveRate { .. }
        | Op::SetBudget { .. }
        | Op::SetFinanceAccess { .. }
        | Op::AddExpense { .. }
        | Op::UpdateExpense { .. }
        | Op::SetBilling { .. }
        | Op::SetCurrency { .. }
        | Op::SetTimeZone { .. }
        | Op::Reschedule { .. }
        | Op::LinkTasks { .. }
        | Op::UnlinkTasks { .. }
        | Op::RestorePlan { .. }
        | Op::LockDates { .. }
        | Op::SetWorkWeek { .. }
        | Op::SetDayOff { .. }
        | Op::SubmitWeek { .. }
        | Op::WithdrawWeek { .. }
        | Op::DecideWeek { .. }
        | Op::ConnectRepo { .. }
        | Op::ArchiveRepo { .. }
        | Op::ConnectWebhook { .. }
        | Op::ArchiveWebhook { .. }
        | Op::Unknown => {}
    }
}

/// The optimistic effect of a template, repeat, Triage or dependency write.
fn apply_template_op(rows: &mut Rows, op: &Op) {
    match op {
        Op::CreateTemplate {
            id,
            project,
            name,
            title,
            description_md,
            issue_type,
            priority,
            labels,
            estimate,
        } => {
            rows.templates.entry(*id).or_insert_with(|| TemplateRow {
                id: *id,
                project: *project,
                name: name.trim().to_owned(),
                title: title.clone(),
                description_md: description_md.clone(),
                issue_type: *issue_type,
                priority: *priority,
                labels: labels.clone(),
                estimate: *estimate,
                archived: false,
            });
        }
        Op::ArchiveTemplate { id, archived } => {
            if let Some(template) = rows.templates.get_mut(id) {
                template.archived = *archived;
            }
        }
        Op::CreateRecurring {
            id,
            project,
            template,
            starts_on,
            every_days,
        } => {
            rows.recurring.entry(*id).or_insert_with(|| RecurringRow {
                id: *id,
                project: *project,
                template: *template,
                every_days: *every_days,
                next_on: *starts_on,
                archived: false,
            });
        }
        Op::ArchiveRecurring { id, archived } => {
            if let Some(repeat) = rows.recurring.get_mut(id) {
                repeat.archived = *archived;
            }
        }
        Op::CreateIssueFromTemplate {
            id,
            template,
            state,
            sort_key,
        } => {
            if let Some(shape) = rows.templates.get(template) {
                rows.issues.entry(*id).or_insert_with(|| IssueRow {
                    id: *id,
                    project: shape.project,
                    number: 0,
                    title: shape.title.clone(),
                    description_md: shape.description_md.clone(),
                    state: *state,
                    issue_type: shape.issue_type,
                    priority: shape.priority,
                    assignee: None,
                    sort_key: sort_key.clone(),
                    archived: false,
                    parent: None,
                    milestone: None,
                    cycle: None,
                    labels: shape.labels.clone(),
                    due: None,
                    start: None,
                    estimate: shape.estimate,
                    logged_minutes: 0,
                    triage: false,
                    dates_locked: false,
                    first_start: None,
                    first_due: None,
                    color: None,
                });
            }
        }
        Op::TriageIssue { id, action } => {
            if let Some(issue) = rows.issues.get_mut(id) {
                match action {
                    TriageAction::Send => issue.triage = true,
                    TriageAction::Accept => issue.triage = false,
                    TriageAction::Decline => issue.archived = true,
                    TriageAction::Unknown => {}
                }
            }
        }
        _ => {}
    }
}

/// The optimistic effect of a dependency write.
fn apply_dependency_op(rows: &mut Rows, op: &Op) {
    match op {
        Op::AddDependency { blocker, blocked } => {
            if let Some(edge) = rows.dependencies.get_mut(&(*blocker, *blocked)) {
                edge.removed = false;
            } else {
                rows.dependencies.insert(
                    (*blocker, *blocked),
                    DependencyRow {
                        project: rows
                            .issues
                            .get(blocker)
                            .map_or(domain::ProjectId::from_uuid(Uuid::nil()), |issue| {
                                issue.project
                            }),
                        blocker: *blocker,
                        blocked: *blocked,
                        removed: false,
                        rule: LinkRule::default(),
                        gap: 0,
                    },
                );
            }
        }
        Op::RemoveDependency { blocker, blocked } => {
            if let Some(edge) = rows.dependencies.get_mut(&(*blocker, *blocked)) {
                edge.removed = true;
            }
        }
        _ => {}
    }
}
