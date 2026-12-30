//! Labels, milestones, cycles, sub-issues and attachments as the UI reads them, and the optimistic
//! effect of writing them.
use std::collections::{HashMap, HashSet};

use domain::{
    AttachmentId, CountBy, CycleId, CyclePhase, Dated, Day, IssueId, LabelId, LinkRule,
    MilestoneId, MilestoneKind, Period, ProjectId, RecurringId, SortKey, StatusCategory, held_days,
    issue_labels, milestone_about, milestone_name, overlaps, phase, progress_step, running_since,
    unfinished,
};
use protocol::{
    Assignee, AttachmentRow, CyclePatch, CycleRow, DependencyRow, IssuePatch, IssueRow, LabelRow,
    MilestonePatch, MilestoneRow, Op, ProjectPatch, ProjectRow, RecurringRow, Set, TemplateRow,
    TriageAction,
};
use uuid::Uuid;

use super::{Model, Rows};
use crate::now_ms;

/// The host of a webhook's address: the rest of it is what lets Loomis post there, so it stays
/// unshown.
pub fn hook_host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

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

    /// The write that makes a task from `template` at the end of the project's first To do, and the
    /// task's id. `None` while the project has no such status.
    pub fn from_template(&self, template: &TemplateRow) -> Option<(IssueId, Op)> {
        let state = self
            .states()
            .filter(|state| {
                state.project == template.project && state.category == StatusCategory::Todo
            })
            .min_by(|a, b| a.sort_key.cmp(&b.sort_key))?
            .id;
        let live = self
            .issues()
            .filter(|issue| issue.state == state && !issue.archived);
        let last = live.map(|issue| &issue.sort_key).max();
        let id = IssueId::from_uuid(Uuid::now_v7());
        let op = Op::CreateIssueFromTemplate {
            id,
            template: template.id,
            state,
            sort_key: SortKey::between(last, None).ok()?,
        };
        Some((id, op))
    }

    /// The writes that repeat `template` from the day `starts`. The server makes the tasks at
    /// night, so one that is due `today` is made at once and the server goes on with the next.
    pub fn repeat(
        &self,
        template: &TemplateRow,
        every_days: u32,
        starts: Day,
        today: Day,
    ) -> Vec<Op> {
        let first = (starts == today).then(|| self.from_template(template));
        let first = first.flatten().map(|(_, op)| op);
        let step = i32::try_from(every_days).unwrap_or(i32::MAX);
        let starts_on = if first.is_some() {
            starts.plus(step)
        } else {
            starts
        };
        let mut ops = vec![Op::CreateRecurring {
            id: RecurringId::from_uuid(Uuid::now_v7()),
            project: template.project,
            template: template.id,
            starts_on,
            every_days,
        }];
        ops.extend(first);
        ops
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

    /// The project's live milestones, in plan order; releases are not among them.
    pub fn milestones(&self, project: ProjectId) -> Vec<&MilestoneRow> {
        self.planned(project, MilestoneKind::Goal)
    }

    /// The project's live milestones or releases, in plan order.
    pub fn planned(&self, project: ProjectId, kind: MilestoneKind) -> Vec<&MilestoneRow> {
        let mut milestones: Vec<_> = self
            .shown
            .milestones
            .values()
            .filter(|m| m.project == project && m.kind == kind && !m.archived)
            .collect();
        milestones.sort_by(|a, b| a.sort_key.cmp(&b.sort_key).then(a.id.cmp(&b.id)));
        milestones
    }

    pub fn milestone(&self, id: MilestoneId) -> Option<&MilestoneRow> {
        self.shown.milestones.get(&id)
    }

    /// The live tasks that are in a milestone or release, each with the one it is in.
    fn planned_tasks(&self, kind: MilestoneKind) -> impl Iterator<Item = (MilestoneId, &IssueRow)> {
        let live = (self.shown.issues.values()).filter(|issue| !issue.archived && !issue.triage);
        live.filter_map(move |issue| {
            let inside = match kind {
                MilestoneKind::Goal => issue.milestone,
                MilestoneKind::Release => issue.release,
            };
            Some((inside?, issue))
        })
    }

    /// The tasks of each milestone or release, by number, read in one pass.
    pub fn tasks_by(&self, kind: MilestoneKind) -> HashMap<MilestoneId, Vec<&IssueRow>> {
        let mut inside: HashMap<_, Vec<_>> = HashMap::new();
        for (id, issue) in self.planned_tasks(kind) {
            inside.entry(id).or_default().push(issue);
        }
        for tasks in inside.values_mut() {
            tasks.sort_by_key(|issue| issue.number);
        }
        inside
    }

    /// The tasks in a milestone or release, by number.
    pub fn tasks_of(&self, milestone: &MilestoneRow) -> Vec<&IssueRow> {
        let mut tasks: Vec<_> = self
            .planned_tasks(milestone.kind)
            .filter(|(id, _)| *id == milestone.id)
            .map(|(_, issue)| issue)
            .collect();
        tasks.sort_by_key(|issue| issue.number);
        tasks
    }

    /// The tasks in a milestone or release that are neither done nor canceled.
    pub fn unfinished_of(&self, milestone: &MilestoneRow) -> Vec<IssueId> {
        let tasks = self.tasks_of(milestone).into_iter();
        tasks
            .filter(|issue| {
                let state = self.shown.states.get(&issue.state);
                state.is_none_or(|state| unfinished(state.category))
            })
            .map(|issue| issue.id)
            .collect()
    }

    /// The project's tasks that belong in `period`, and those with a sub-task that does: a
    /// sub-task shows inside its parent.
    pub fn tasks_in(&self, project: ProjectId, period: Period, by: CountBy) -> HashSet<IssueId> {
        let today = self.today();
        let made = |issue: &IssueRow| {
            let ms = issue.id.made_ms().unwrap_or_default();
            self.moment_at(ms).0
        };
        self.issues()
            .filter(|issue| issue.project == project)
            .filter(|issue| {
                let state = self.shown.states.get(&issue.state);
                let task = Dated {
                    start: issue.start,
                    due: issue.due,
                    made: made(issue),
                    unfinished: state.is_none_or(|state| unfinished(state.category)),
                };
                period.shows(&task, by, today)
            })
            .flat_map(|issue| [Some(issue.id), issue.parent])
            .flatten()
            .collect()
    }

    /// How many of `tasks` are done, and of how many; canceled ones do not count.
    pub fn progress_of(&self, tasks: &[&IssueRow]) -> (u32, u32) {
        tasks
            .iter()
            .filter_map(|issue| self.shown.states.get(&issue.state))
            .map(|state| progress_step(state.category))
            .fold((0, 0), |sum, step| (sum.0 + step.0, sum.1 + step.1))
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

    /// Where `cycle` stands on `today`, beside the others of its project.
    pub fn cycle_phase(&self, cycle: &CycleRow, today: Day) -> CyclePhase {
        let all = self.shown.cycles.values();
        let mates = all.filter(|other| other.project == cycle.project && !other.archived);
        let running = running_since(mates.map(|c| (c.starts, c.completed)), today);
        phase(cycle.starts, cycle.completed, running)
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

    /// A file of a task or project, removed or not.
    pub fn attachment(&self, id: AttachmentId) -> Option<&AttachmentRow> {
        self.shown.attachments.get(&id)
    }

    /// The files in the trash of a project, or of one of its tasks, by name.
    pub fn trashed(&self, project: ProjectId, issue: Option<IssueId>) -> Vec<&AttachmentRow> {
        let files = self.shown.attachments.values();
        let mut files: Vec<_> = files
            .filter(|a| a.archived && a.project == project && a.issue == issue)
            .collect();
        files.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
        files
    }

    /// All files the issue ever had and that are not erased.
    pub(crate) fn files_of(&self, issue: IssueId) -> Vec<AttachmentId> {
        let files = self.shown.attachments.values();
        files
            .filter(|file| file.issue == Some(issue))
            .map(|file| file.id)
            .collect()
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
}

/// The planning fields of an issue patch, as the server will store them.
pub(super) fn apply_patch(issue: &mut IssueRow, patch: &IssuePatch) {
    if let Some(parent) = patch.parent {
        issue.parent = parent.into_option();
    }
    if let Some(milestone) = patch.milestone {
        issue.milestone = milestone.into_option();
    }
    if let Some(release) = patch.release {
        issue.release = release.into_option();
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
    if let Some(minute) = patch.due_minute {
        issue.due_minute = minute.into_option();
    }
    if issue.due.is_none() {
        issue.due_minute = None;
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

fn update_milestone(rows: &mut Rows, id: MilestoneId, patch: &MilestonePatch) {
    let Some(row) = rows.milestones.get_mut(&id) else {
        return;
    };
    if let Some(Ok(name)) = patch.name.as_deref().map(milestone_name) {
        name.clone_into(&mut row.name);
    }
    if let Some(Ok(about)) = patch.description.as_deref().map(milestone_about) {
        row.description = about;
    }
    if let Some(target) = patch.target {
        row.target = target.into_option();
    }
    if let Some(released) = patch.released {
        row.released = released.into_option();
    }
    if let Some(archived) = patch.archived {
        row.archived = archived;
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
        Op::SetMilestoneTarget { id, target } => {
            let patch = MilestonePatch {
                target: Some(Set::from_option(*target)),
                ..MilestonePatch::default()
            };
            update_milestone(rows, *id, &patch);
        }
        Op::UpdateMilestone { id, patch } => update_milestone(rows, *id, patch),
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
            description,
            kind,
        } => {
            rows.milestones.entry(*id).or_insert_with(|| MilestoneRow {
                id: *id,
                project: *project,
                name: name.trim().to_owned(),
                description: milestone_about(description).unwrap_or_default(),
                target: *target,
                sort_key: sort_key.clone(),
                archived: false,
                dates_locked: false,
                kind: *kind,
                released: None,
            });
        }
        Op::CreateCycle { .. }
        | Op::ArchiveCycle { .. }
        | Op::UpdateCycle { .. }
        | Op::CompleteCycle { .. } => {
            change_cycle(rows, op);
        }
        // Only the issue goes: its comments, files and notifications go with the server's row.
        Op::PurgeIssue { id } => purge(rows, *id),
        _ => {}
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
                    release: None,
                    cycle: None,
                    labels: shape.labels.clone(),
                    due: None,
                    due_minute: None,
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
