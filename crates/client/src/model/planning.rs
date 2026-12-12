//! Labels, milestones, sub-issues and attachments as the UI reads them, and the optimistic
//! effect of writing them.
use domain::{IssueId, LabelId, MilestoneId, ProjectId, issue_labels};
use protocol::{AttachmentRow, IssuePatch, IssueRow, LabelRow, MilestoneRow, Op};

use super::{Model, Rows};

impl Rows {
    /// Drops a purged issue and everything this client holds about it.
    pub(super) fn forget(&mut self, issue: IssueId) {
        self.issues.remove(&issue);
        self.notifications.retain(|_, n| n.issue != issue);
        self.attachments.retain(|_, a| a.issue != issue);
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
            .filter(|a| a.issue == issue && !a.archived)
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
    if let Some(labels) = &patch.labels
        && let Ok(labels) = issue_labels(labels)
    {
        issue.labels = labels;
    }
    if let Some(due) = patch.due {
        issue.due = due.into_option();
    }
    if let Some(estimate) = patch.estimate {
        issue.estimate = estimate.into_option();
    }
}

/// A create never overwrites a row the server already confirmed.
pub(super) fn apply_op(rows: &mut Rows, op: &Op) {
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
                target: *target,
                sort_key: sort_key.clone(),
                archived: false,
            });
        }
        Op::ArchiveAttachment { id, archived } => {
            if let Some(attachment) = rows.attachments.get_mut(id) {
                attachment.archived = *archived;
            }
        }
        // Only the issue goes now: a rejected purge brings it back with nothing else to restore,
        // and the server's Purged row clears its comments, files and notifications.
        Op::PurgeIssue { id } => {
            rows.issues.remove(id);
        }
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
        | Op::SetCurrency { .. }
        | Op::ConnectRepo { .. }
        | Op::ArchiveRepo { .. }
        | Op::Unknown => {}
    }
}
