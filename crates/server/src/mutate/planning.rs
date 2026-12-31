//! Labels, milestones, sub-issues, estimates, attachments and purging. The rules come from
//! `domain`; this checks them against stored rows and writes.
use std::collections::HashMap;

use domain::{
    Action, AttachmentId, Day, FolderId, IssueId, LabelId, MilestoneId, MilestoneKind, PlanItem,
    ProjectId, SortKey, Target, UserId, can, can_change_file, can_purge, creates_cycle, estimate,
    file_name, issue_labels, label_color, label_name, milestone_about, milestone_name,
    minute_of_day,
};
use protocol::{
    AttachmentRow, DependencyRow, IssuePatch, IssueRow, LabelRow, MilestonePatch, MilestoneRow,
    PurgedRow, RejectCode, Row, Set,
};
use uuid::Uuid;

use super::{MutationError, Write, folders::tree, reject, visibility_only};
use crate::{
    audit::Kind,
    db::{self, AttachmentRecord, DbError, MilestoneRecord},
    files,
};

/// The planning half of an issue patch, checked and in column types; `None` = unchanged.
pub(super) struct Plan {
    pub(super) parent: Option<Set<Uuid>>,
    pub(super) milestone: Option<Set<Uuid>>,
    pub(super) release: Option<Set<Uuid>>,
    pub(super) labels: Option<Vec<LabelId>>,
    pub(super) due: Option<Set<i32>>,
    pub(super) due_minute: Option<Set<i16>>,
    pub(super) start: Option<Set<i32>>,
    pub(super) estimate: Option<Set<i16>>,
    pub(super) cycle: Option<Set<Uuid>>,
}

/// A file to attach, already received, and checked against the workspace's limits by the caller.
pub(crate) struct NewAttachment {
    pub(crate) id: AttachmentId,
    pub(crate) to: protocol::AttachTo,
    pub(crate) name: String,
    pub(crate) is: domain::FileType,
    pub(crate) content: files::Received,
}

impl Write {
    pub(super) async fn planning_op(&mut self, op: protocol::Op) -> Result<(), MutationError> {
        use protocol::Op;
        match op {
            Op::CreateLabel {
                id,
                project,
                name,
                color,
            } => self.create_label(id, project, &name, &color).await,
            Op::CreateMilestone {
                id,
                project,
                name,
                target,
                sort_key,
                description,
                kind,
            } => {
                let words = (name.as_str(), description.as_str());
                self.create_milestone((id, project), kind, words, target, sort_key)
                    .await
            }
            Op::SetMilestoneTarget { id, target } => {
                let patch = MilestonePatch {
                    target: Some(Set::from_option(target)),
                    ..MilestonePatch::default()
                };
                self.update_milestone(id, patch).await
            }
            Op::UpdateMilestone { id, patch } => self.update_milestone(id, patch).await,
            Op::ArchiveAttachment { id, archived } => self.archive_attachment(id, archived).await,
            Op::RenameAttachment { id, name } => self.rename_attachment(id, &name).await,
            Op::EraseAttachment { id } => self.erase_attachment(id).await,
            Op::PurgeIssue { id } => self.purge_issue(id).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    pub(super) async fn link_op(&mut self, op: protocol::Op) -> Result<(), MutationError> {
        use protocol::Op;
        match op {
            Op::AddDependency { blocker, blocked } => {
                self.set_dependency(blocker, blocked, true).await
            }
            Op::RemoveDependency { blocker, blocked } => {
                self.set_dependency(blocker, blocked, false).await
            }
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// Adds (`on`) or removes a dependency, both issues in one project the actor may edit. A
    /// dependency that would close a loop is refused.
    async fn set_dependency(
        &mut self,
        blocker: IssueId,
        waits: IssueId,
        on: bool,
    ) -> Result<(), MutationError> {
        if blocker == waits {
            return Err(reject(RejectCode::Invalid));
        }
        let (first, _) = self.editable(blocker).await?;
        let (second, _) = self.editable(waits).await?;
        if first.project != second.project {
            return Err(reject(RejectCode::Invalid));
        }
        let project = first.project;
        let (actor, visibility) = self.in_project(project).await?;
        if !can(&actor, Action::PlanTimeline, &visibility_only(visibility)) {
            return Err(reject(RejectCode::Forbidden));
        }
        if on {
            let plan = self.schedule(project, true).await?;
            if plan.loops(PlanItem::Issue(blocker), PlanItem::Issue(waits)) {
                return Err(reject(RejectCode::Conflict));
            }
        }
        let stored = sqlx::query!(
            r#"INSERT INTO issue_dependencies (workspace_id, project_id, blocker_id, blocked_id,
                   removed_at)
               VALUES ($1, $2, $3, $4, CASE WHEN $5 THEN NULL ELSE now() END)
               ON CONFLICT (blocker_id, blocked_id) DO UPDATE
                   SET removed_at = CASE WHEN $5 THEN NULL ELSE COALESCE(issue_dependencies.removed_at, now()) END
                   WHERE issue_dependencies.removed_at IS DISTINCT FROM
                         (CASE WHEN $5 THEN NULL::timestamptz ELSE now() END)
               RETURNING removed_at IS NOT NULL AS "removed!", rule, gap_days"#,
            self.workspace.as_uuid(),
            project.as_uuid(),
            blocker.as_uuid(),
            waits.as_uuid(),
            on
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::Conflict))?;
        let row = Row::Dependency(DependencyRow {
            project,
            blocker,
            blocked: waits,
            removed: stored.removed,
            rule: db::link_rule(&stored.rule)?,
            gap: stored.gap_days,
        });
        self.log(project, row, waits.as_uuid(), "update").await
    }

    /// The issue as it now streams; it must exist.
    pub(super) async fn reload(&mut self, id: IssueId) -> Result<IssueRow, MutationError> {
        db::issue(&mut self.tx, id)
            .await?
            .ok_or(reject(RejectCode::NotFound))
    }

    /// Checks the planning fields of `patch` against `issue` as it was.
    pub(super) async fn plan(
        &mut self,
        issue: &IssueRow,
        patch: &IssuePatch,
    ) -> Result<Plan, MutationError> {
        let parent = match patch.parent {
            Some(Set::To(parent)) => {
                self.require_parent(issue, parent).await?;
                Some(Set::To(parent.as_uuid()))
            }
            Some(Set::Clear) => Some(Set::Clear),
            None => None,
        };
        let milestone = self
            .planned_for(issue.project, MilestoneKind::Goal, patch.milestone)
            .await?;
        let release = self
            .planned_for(issue.project, MilestoneKind::Release, patch.release)
            .await?;
        let labels = match &patch.labels {
            Some(labels) => {
                let labels = issue_labels(labels).map_err(|_| reject(RejectCode::Invalid))?;
                self.require_labels(issue.project, &labels).await?;
                Some(labels)
            }
            None => None,
        };
        let estimate = match patch.estimate {
            Some(Set::To(points)) => {
                let points = estimate(points).map_err(|_| reject(RejectCode::Invalid))?;
                Some(Set::To(
                    i16::try_from(points).map_err(|_| reject(RejectCode::Invalid))?,
                ))
            }
            Some(Set::Clear) => Some(Set::Clear),
            None => None,
        };
        let cycle = match patch.cycle {
            Some(Set::To(cycle)) => {
                self.require_cycle(issue.project, cycle).await?;
                Some(Set::To(cycle.as_uuid()))
            }
            Some(Set::Clear) => Some(Set::Clear),
            None => None,
        };
        let due_minute = match patch.due_minute {
            Some(Set::To(minute)) => {
                let dated = match patch.due {
                    Some(due) => due.into_option().is_some(),
                    None => issue.due.is_some(),
                };
                let minute = minute_of_day(minute).filter(|_| dated);
                let minute = minute.and_then(|minute| i16::try_from(minute).ok());
                Some(Set::To(minute.ok_or(reject(RejectCode::Invalid))?))
            }
            Some(Set::Clear) => Some(Set::Clear),
            None => None,
        };
        Ok(Plan {
            due_minute,
            cycle,
            parent,
            milestone,
            release,
            labels,
            due: match patch.due {
                Some(Set::To(day)) => Some(Set::To(
                    day.checked()
                        .map_err(|_| reject(RejectCode::Invalid))?
                        .days(),
                )),
                Some(Set::Clear) => Some(Set::Clear),
                None => None,
            },
            start: match patch.start {
                Some(Set::To(day)) => Some(Set::To(
                    day.checked()
                        .map_err(|_| reject(RejectCode::Invalid))?
                        .days(),
                )),
                Some(Set::Clear) => Some(Set::Clear),
                None => None,
            },
            estimate,
        })
    }

    /// A parent is an open issue in the same project that is not `issue` or below it.
    async fn require_parent(
        &mut self,
        issue: &IssueRow,
        parent: IssueId,
    ) -> Result<(), MutationError> {
        // Ancestors of the new parent, itself first; UNION stops on a stored loop.
        let chain = sqlx::query!(
            r#"WITH RECURSIVE up (id, parent_id, project_id, archived) AS (
                   SELECT id, parent_id, project_id, archived_at IS NOT NULL FROM issues
                   WHERE id = $1
                   UNION
                   SELECT i.id, i.parent_id, i.project_id, i.archived_at IS NOT NULL
                   FROM issues i JOIN up ON i.id = up.parent_id
               )
               SELECT id AS "id!", parent_id, project_id AS "project_id!",
                   archived AS "archived!" FROM up"#,
            parent.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let Some(top) = chain.iter().find(|link| link.id == parent.as_uuid()) else {
            return Err(reject(RejectCode::Invalid));
        };
        if top.project_id != issue.project.as_uuid() || top.archived {
            return Err(reject(RejectCode::Invalid));
        }
        let parents: HashMap<IssueId, IssueId> = chain
            .iter()
            .filter_map(|link| {
                Some((
                    IssueId::from_uuid(link.id),
                    IssueId::from_uuid(link.parent_id?),
                ))
            })
            .collect();
        if creates_cycle(issue.id, parent, |id| parents.get(&id).copied()) {
            return Err(reject(RejectCode::Invalid));
        }
        Ok(())
    }

    /// When a live milestone should be reached, or none; project managers only, like creating it.
    /// Changes a milestone or release that project managers may still see; an archived one can only
    /// come back.
    async fn update_milestone(
        &mut self,
        id: MilestoneId,
        patch: MilestonePatch,
    ) -> Result<(), MutationError> {
        let invalid = |_| reject(RejectCode::Invalid);
        let row = sqlx::query!(
            r#"SELECT project_id, kind, archived_at IS NOT NULL AS "archived!"
               FROM milestones WHERE id = $1 FOR UPDATE"#,
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .filter(|row| !row.archived || patch.archived == Some(false))
        .ok_or(reject(RejectCode::NotFound))?;
        let (actor, visibility) = self
            .in_project(ProjectId::from_uuid(row.project_id))
            .await?;
        if !can(&actor, Action::ManageProject, &visibility_only(visibility)) {
            return Err(reject(RejectCode::Forbidden));
        }
        let release = row.kind == db::milestone_kind_sql(MilestoneKind::Release);
        if patch.released.is_some() && !release {
            return Err(reject(RejectCode::Invalid));
        }
        let name = patch.name.as_deref().map(milestone_name).transpose();
        let about = patch
            .description
            .as_deref()
            .map(milestone_about)
            .transpose();
        let day = |set: Option<Set<Day>>| {
            let day = set.and_then(Set::into_option).map(Day::checked).transpose();
            day.map(|day| day.map(Day::days)).map_err(invalid)
        };
        sqlx::query!(
            r#"UPDATE milestones SET
                   name = COALESCE($2, name),
                   description = COALESCE($3, description),
                   target_date = CASE WHEN $4 THEN DATE '1970-01-01' + $5::integer
                                      ELSE target_date END,
                   released_on = CASE WHEN $6 THEN DATE '1970-01-01' + $7::integer
                                      ELSE released_on END,
                   archived_at = CASE WHEN $8::boolean IS NULL THEN archived_at
                                      WHEN $8 THEN COALESCE(archived_at, now()) END
               WHERE id = $1"#,
            id.as_uuid(),
            name.map_err(invalid)?,
            about.map_err(invalid)?,
            patch.target.is_some(),
            day(patch.target)?,
            patch.released.is_some(),
            day(patch.released)?,
            patch.archived,
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_milestone(id).await
    }

    /// The milestone or release an issue of `project` is put in, checked to be a live one.
    async fn planned_for(
        &mut self,
        project: ProjectId,
        kind: MilestoneKind,
        set: Option<Set<MilestoneId>>,
    ) -> Result<Option<Set<Uuid>>, MutationError> {
        let Some(Set::To(id)) = set else {
            return Ok(set.map(|_| Set::Clear));
        };
        sqlx::query_scalar!(
            r#"SELECT 1 AS "one!" FROM milestones
               WHERE id = $1 AND project_id = $2 AND kind = $3 AND archived_at IS NULL"#,
            id.as_uuid(),
            project.as_uuid(),
            db::milestone_kind_sql(kind)
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::Invalid))?;
        Ok(Some(Set::To(id.as_uuid())))
    }

    /// Every label is live and in `project`.
    pub(super) async fn require_labels(
        &mut self,
        project: ProjectId,
        labels: &[LabelId],
    ) -> Result<(), MutationError> {
        let ids: Vec<Uuid> = labels.iter().map(|label| label.as_uuid()).collect();
        let found = sqlx::query_scalar!(
            r#"SELECT count(*) AS "found!" FROM labels
               WHERE id = ANY($1) AND project_id = $2 AND archived_at IS NULL"#,
            &ids,
            project.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if usize::try_from(found).ok() == Some(ids.len()) {
            Ok(())
        } else {
            Err(reject(RejectCode::Invalid))
        }
    }

    /// Makes the issue's labels exactly `labels`.
    pub(super) async fn set_labels(
        &mut self,
        issue: IssueId,
        project: ProjectId,
        labels: &[LabelId],
    ) -> Result<(), MutationError> {
        let ids: Vec<Uuid> = labels.iter().map(|label| label.as_uuid()).collect();
        sqlx::query!(
            "DELETE FROM issue_labels WHERE issue_id = $1 AND label_id <> ALL($2)",
            issue.as_uuid(),
            &ids
        )
        .execute(&mut *self.tx)
        .await?;
        sqlx::query!(
            "INSERT INTO issue_labels (issue_id, label_id, workspace_id, project_id) \
             SELECT $1, label, $3, $4 FROM unnest($2::uuid[]) AS label \
             ON CONFLICT DO NOTHING",
            issue.as_uuid(),
            &ids,
            self.workspace.as_uuid(),
            project.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Anyone who may create issues in the project may add a label to it.
    pub(super) async fn create_label(
        &mut self,
        id: LabelId,
        project: ProjectId,
        name: &str,
        color: &str,
    ) -> Result<(), MutationError> {
        let name = label_name(name).map_err(|_| reject(RejectCode::Invalid))?;
        let color = label_color(color).map_err(|_| reject(RejectCode::Invalid))?;
        let (actor, visibility) = self.in_project(project).await?;
        if !can(&actor, Action::CreateIssue, &visibility_only(visibility)) {
            return Err(reject(RejectCode::Forbidden));
        }
        sqlx::query!(
            "INSERT INTO labels (id, workspace_id, project_id, name, color) \
             VALUES ($1, $2, $3, $4, $5)",
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            name,
            color
        )
        .execute(&mut *self.tx)
        .await?;
        let row = Row::Label(LabelRow {
            id,
            project,
            name: name.to_owned(),
            color: color.to_owned(),
            archived: false,
        });
        self.log(project, row, id.as_uuid(), "insert").await
    }

    /// Milestones shape the project's plan: managers only.
    async fn create_milestone(
        &mut self,
        (id, project): (MilestoneId, ProjectId),
        kind: MilestoneKind,
        (name, about): (&str, &str),
        target: Option<Day>,
        sort_key: SortKey,
    ) -> Result<(), MutationError> {
        let name = milestone_name(name).map_err(|_| reject(RejectCode::Invalid))?;
        let about = milestone_about(about).map_err(|_| reject(RejectCode::Invalid))?;
        let target = target
            .map(Day::checked)
            .transpose()
            .map_err(|_| reject(RejectCode::Invalid))?;
        let (actor, visibility) = self.in_project(project).await?;
        if !can(&actor, Action::ManageProject, &visibility_only(visibility)) {
            return Err(reject(RejectCode::Forbidden));
        }
        let sort_key = if sort_key.needs_rebalance() {
            let known = sqlx::query_scalar!(
                "SELECT sort_key FROM milestones WHERE project_id = $1",
                project.as_uuid()
            )
            .fetch_all(&mut *self.tx)
            .await?;
            let known = known
                .into_iter()
                .filter_map(|key| SortKey::try_from(key).ok());
            let last = known.filter(|key| !key.needs_rebalance()).max();
            SortKey::after(last.as_ref())
        } else {
            sort_key
        };
        let record = sqlx::query_as!(
            MilestoneRecord,
            r#"INSERT INTO milestones (id, workspace_id, project_id, name, target_date, sort_key,
                   description, kind)
               VALUES ($1, $2, $3, $4, DATE '1970-01-01' + $5::integer, $6, $7, $8)
               RETURNING id, project_id, name, description,
                   target_date - DATE '1970-01-01' AS target, sort_key, false AS "archived!",
                   dates_locked, kind, released_on - DATE '1970-01-01' AS released"#,
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            name,
            target.map(Day::days),
            sort_key.as_str(),
            about,
            db::milestone_kind_sql(kind)
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = Row::Milestone(MilestoneRow::try_from(record)?);
        self.log(project, row, id.as_uuid(), "insert").await
    }

    /// Stores a file on an issue the actor may comment on, or as a document of a project whose
    /// issues the actor may edit.
    pub(super) async fn attach(&mut self, file: NewAttachment) -> Result<(), MutationError> {
        if domain::is_program(&file.name, &file.content.head) {
            return Err(reject(RejectCode::Invalid));
        }
        let mut folder = None;
        let (project, issue, assignee, action) = match file.to {
            protocol::AttachTo::Issue(issue) => {
                let (project, assignee) = self.issue_owner(issue).await?;
                (project, Some(issue), assignee, Action::Comment)
            }
            protocol::AttachTo::Project(project) => (project, None, None, Action::EditIssue),
            protocol::AttachTo::Folder(into) => {
                let project = self.folder_project(into).await?;
                // One that went to the trash while the file was on its way takes nothing: the file
                // would be gone without a word.
                let there = self.folders_of(project).await?;
                let there = tree(&there).is_there(Some(into)).is_ok();
                folder = there.then_some(into);
                (project, None, None, Action::EditIssue)
            }
            protocol::AttachTo::Channel(channel) => {
                return self.attach_to_channel(channel, &file).await;
            }
        };
        let (actor, visibility) = self.in_project(project).await?;
        let target = Target {
            visibility,
            assignee,
        };
        if !can(&actor, action, &target) {
            return Err(reject(RejectCode::Forbidden));
        }
        let content = self.enter_content(&file).await?;
        let record = sqlx::query_as!(
            AttachmentRecord,
            r#"INSERT INTO attachments (id, workspace_id, project_id, issue_id, filename, size,
                   mime, uploader_id, content, folder_id)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
               RETURNING id, issue_id, project_id AS "project_id!", filename, size, mime, uploader_id,
                   (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
                   false AS "archived!", folder_id"#,
            file.id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            issue.map(IssueId::as_uuid),
            file.name,
            file.content.size,
            file.is.mime,
            self.actor.user.as_uuid(),
            content.as_ref().map(|sha| &sha[..]),
            folder.map(FolderId::as_uuid)
        )
        .fetch_one(&mut *self.tx)
        .await?;
        self.store_bytes(&file).await?;
        let row = Row::Attachment(AttachmentRow::try_from(record)?);
        self.log(project, row, file.id.as_uuid(), "insert").await
    }

    /// Enters what is in the file, if it goes to the folder: before the row that refers to it.
    /// Returns what to refer to.
    pub(super) async fn enter_content(
        &mut self,
        file: &NewAttachment,
    ) -> Result<Option<files::Sha>, MutationError> {
        let files::Held::Disk(arrived) = &file.content.held else {
            return Ok(None);
        };
        let size = file.content.size;
        files::enter(&mut self.tx, self.workspace, &file.is, size, &arrived.sha).await?;
        Ok(Some(arrived.sha))
    }

    /// Puts what is in the file into the folder, or into the database if this server has none:
    /// after the row it belongs to, so a refused one leaves nothing on the disk.
    pub(super) async fn store_bytes(&mut self, file: &NewAttachment) -> Result<(), MutationError> {
        let bytes = match &file.content.held {
            files::Held::Memory(bytes) => bytes,
            files::Held::Disk(arrived) => {
                let settled = arrived.settle(self.workspace, file.content.size).await;
                return Ok(settled.map_err(DbError::Files)?);
            }
        };
        sqlx::query!(
            "INSERT INTO attachment_blobs (attachment_id, workspace_id, bytes) VALUES ($1, $2, $3)",
            file.id.as_uuid(),
            self.workspace.as_uuid(),
            &bytes[..]
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// A file of a task or project, if this person may change it: its project, and whether it is
    /// removed.
    pub(super) async fn changeable_file(
        &mut self,
        id: AttachmentId,
    ) -> Result<(ProjectId, bool), MutationError> {
        let found = sqlx::query!(
            r#"SELECT issue_id, project_id AS "project_id!", uploader_id,
                      archived_at IS NOT NULL AS "archived!"
               FROM attachments WHERE id = $1 AND project_id IS NOT NULL FOR UPDATE"#,
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let (project, assignee) = match found.issue_id {
            Some(issue) => self.issue_owner(IssueId::from_uuid(issue)).await?,
            None => (ProjectId::from_uuid(found.project_id), None),
        };
        let (actor, visibility) = self.in_project(project).await?;
        let target = Target {
            visibility,
            assignee,
        };
        let uploader = UserId::from_uuid(found.uploader_id);
        if !can_change_file(&actor, found.issue_id.is_some(), uploader, &target) {
            return Err(reject(RejectCode::Forbidden));
        }
        Ok((project, found.archived))
    }

    /// Moves a file to the trash, or brings it back: to the top when its folder is in the trash.
    pub(super) async fn archive_attachment(
        &mut self,
        id: AttachmentId,
        archived: bool,
    ) -> Result<(), MutationError> {
        let (project, _) = self.changeable_file(id).await?;
        let trashed = files::trashed_folders(&mut self.tx).await?;
        let record = sqlx::query_as!(
            AttachmentRecord,
            r#"UPDATE attachments
               SET archived_at = CASE WHEN $2 THEN COALESCE(archived_at, now()) END,
                   archived_by = CASE
                       WHEN $2 AND archived_at IS NULL THEN $3
                       WHEN $2 THEN archived_by
                   END,
                   folder_id = CASE WHEN $2 OR folder_id <> ALL($4) THEN folder_id END
               WHERE id = $1
               RETURNING id, issue_id, project_id AS "project_id!", filename, size, mime, uploader_id,
                   (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
                   archived_at IS NOT NULL AS "archived!", folder_id"#,
            id.as_uuid(),
            archived,
            self.actor.user.as_uuid(),
            &trashed
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = Row::Attachment(AttachmentRow::try_from(record)?);
        self.log(project, row, id.as_uuid(), "update").await
    }

    async fn rename_attachment(
        &mut self,
        id: AttachmentId,
        name: &str,
    ) -> Result<(), MutationError> {
        let name = file_name(name).map_err(|_| reject(RejectCode::Invalid))?;
        let (project, archived) = self.changeable_file(id).await?;
        if archived {
            return Err(reject(RejectCode::Conflict));
        }
        let record = sqlx::query_as!(
            AttachmentRecord,
            r#"UPDATE attachments SET filename = $2 WHERE id = $1
               RETURNING id, issue_id, project_id AS "project_id!", filename, size, mime, uploader_id,
                   (extract(epoch FROM created_at) * 1000)::bigint AS "created_ms!",
                   archived_at IS NOT NULL AS "archived!", folder_id"#,
            id.as_uuid(),
            name
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = Row::Attachment(AttachmentRow::try_from(record)?);
        self.log(project, row, id.as_uuid(), "update").await
    }

    /// Erases a file from the trash. Its contents go with the next tidying, unless another file
    /// has the same.
    async fn erase_attachment(&mut self, id: AttachmentId) -> Result<(), MutationError> {
        if !can_purge(&self.actor) {
            return Err(reject(RejectCode::Forbidden));
        }
        let (project, archived) = self.changeable_file(id).await?;
        if !archived && !self.lies_in_trash(id).await? {
            return Err(reject(RejectCode::Invalid));
        }
        let gone = files::Gone {
            files: vec![(id.as_uuid(), project)],
            ..files::Gone::default()
        };
        self.erase(&gone).await
    }

    /// Whether the file is in the trash with its folder.
    async fn lies_in_trash(&mut self, id: AttachmentId) -> Result<bool, MutationError> {
        let trashed = files::trashed_folders(&mut self.tx).await?;
        let lies = sqlx::query_scalar!(
            r#"SELECT COALESCE(folder_id = ANY($2), false) AS "lies!"
               FROM attachments WHERE id = $1"#,
            id.as_uuid(),
            &trashed
        );
        Ok(lies.fetch_one(&mut *self.tx).await?)
    }

    /// Erases files and folders and tells the apps.
    pub(super) async fn erase(&mut self, gone: &files::Gone) -> Result<(), MutationError> {
        let by = Some(self.actor.user);
        let changes = files::erase(&mut self.tx, self.workspace, by, gone).await?;
        self.changes.extend(changes);
        Ok(())
    }

    /// The issue's project and assignee.
    pub(super) async fn issue_owner(
        &mut self,
        issue: IssueId,
    ) -> Result<(ProjectId, Option<UserId>), MutationError> {
        let found = sqlx::query!(
            "SELECT project_id, assignee_id FROM issues WHERE id = $1",
            issue.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        Ok((
            ProjectId::from_uuid(found.project_id),
            found.assignee_id.map(UserId::from_uuid),
        ))
    }

    /// Deletes an archived issue and everything hanging off it, also what the log says of them. The
    /// `Purged` row makes every device end without the issue. Sub-issues stay, without a parent.
    pub(super) async fn purge_issue(&mut self, id: IssueId) -> Result<(), MutationError> {
        if !can_purge(&self.actor) {
            return Err(reject(RejectCode::Forbidden));
        }
        let found = sqlx::query!(
            r#"SELECT project_id, archived_at IS NOT NULL AS "archived!"
               FROM issues WHERE id = $1 FOR UPDATE"#,
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let project = ProjectId::from_uuid(found.project_id);
        self.in_project(project).await?;
        if !found.archived {
            return Err(reject(RejectCode::Invalid));
        }
        let children = sqlx::query_scalar!(
            "SELECT id FROM issues WHERE parent_id = $1 ORDER BY number FOR UPDATE",
            id.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        for child in children.into_iter().map(IssueId::from_uuid) {
            let before = self.reload(child).await?;
            sqlx::query!(
                "UPDATE issues SET parent_id = NULL WHERE id = $1",
                child.as_uuid()
            )
            .execute(&mut *self.tx)
            .await?;
            let after = self.reload(child).await?;
            self.record_activity(Some(&before), &after).await?;
            self.log(project, Row::Issue(after), child.as_uuid(), "update")
                .await?;
        }
        let gone = sqlx::query!(
            "SELECT p.key, i.number, i.title FROM issues i JOIN projects p ON p.id = i.project_id \
             WHERE i.id = $1",
            id.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let what = format!(
            "Deleted the task {}-{} for good: {}",
            gone.key, gone.number, gone.title
        );
        self.audit(Kind::Work, &what).await?;
        let parts = sqlx::query!(
            r#"SELECT 'comment' AS "entity!", id AS "id!" FROM comments WHERE issue_id = $1
               UNION ALL SELECT 'attachment', id FROM attachments WHERE issue_id = $1
               UNION ALL SELECT 'time_entry', id FROM time_entries WHERE issue_id = $1
               UNION ALL SELECT 'git_link', id FROM git_links WHERE issue_id = $1"#,
            id.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        for entity in ["comment", "attachment", "time_entry", "git_link"] {
            let ids: Vec<Uuid> = (parts.iter())
                .filter(|part| part.entity == entity)
                .map(|part| part.id)
                .collect();
            self.forget(project, entity, &ids).await?;
        }
        self.forget(project, "issue", &[id.as_uuid()]).await?;
        self.delete_issue(id).await?;
        let row = Row::Purged(PurgedRow { issue: id, project });
        self.log(project, row, id.as_uuid(), "insert").await?;
        // Its time went with it.
        self.cost_changed(project).await
    }

    /// Removes the issue and the rows that hang off it.
    async fn delete_issue(&mut self, id: IssueId) -> Result<(), MutationError> {
        let issue = id.as_uuid();
        sqlx::query!(
            "DELETE FROM comment_reactions WHERE comment_id IN \
             (SELECT id FROM comments WHERE issue_id = $1)",
            issue
        )
        .execute(&mut *self.tx)
        .await?;
        let gone = sqlx::query!(
            r#"DELETE FROM time_entries WHERE issue_id = $1
               RETURNING user_id, work_date - DATE '1970-01-01' AS "day!""#,
            issue
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let (users, days): (Vec<_>, Vec<_>) = gone.iter().map(|e| (e.user_id, e.day)).unzip();
        self.waiting_weeks_changed(&users, &days).await?;
        sqlx::query!("DELETE FROM notifications WHERE issue_id = $1", issue)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query!("DELETE FROM comments WHERE issue_id = $1", issue)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query!("DELETE FROM activity WHERE issue_id = $1", issue)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query!(
            "DELETE FROM attachment_blobs WHERE attachment_id IN \
             (SELECT id FROM attachments WHERE issue_id = $1)",
            issue
        )
        .execute(&mut *self.tx)
        .await?;
        sqlx::query!("DELETE FROM attachments WHERE issue_id = $1", issue)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query!("DELETE FROM git_links WHERE issue_id = $1", issue)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query!("DELETE FROM issue_labels WHERE issue_id = $1", issue)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query!(
            "DELETE FROM issue_dependencies WHERE blocker_id = $1 OR blocked_id = $1",
            issue
        )
        .execute(&mut *self.tx)
        .await?;
        sqlx::query!("DELETE FROM milestone_links WHERE issue_id = $1", issue)
            .execute(&mut *self.tx)
            .await?;
        // The same row of an export may then be imported again.
        sqlx::query!("DELETE FROM imported_issues WHERE issue_id = $1", issue)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query!("DELETE FROM issues WHERE id = $1", issue)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }
}
