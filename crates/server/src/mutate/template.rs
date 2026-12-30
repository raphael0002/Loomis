//! Issue templates, recurring issues and the Triage queue. Every rule comes from `domain`; this
//! checks them against stored rows and writes.
use domain::{
    Action, DESCRIPTION_MAX, Day, ESTIMATE_MAX, IssueId, IssueType, Priority, ProjectId,
    RECURRENCE_EVERY_MAX, RecurringId, SortKey, Target, TemplateId, can, issue_labels,
    template_name,
};
use protocol::{IssuePatch, Op, RejectCode, Row, Set, TriageAction};

use super::{MutationError, Write, reject};
use crate::db::{self, DbError};

impl Write {
    pub(super) async fn template_op(&mut self, op: Op) -> Result<(), MutationError> {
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
                self.create_template(
                    id,
                    project,
                    &name,
                    title,
                    description_md,
                    issue_type,
                    priority,
                    labels,
                    estimate,
                )
                .await
            }
            Op::ArchiveTemplate { id, archived } => self.archive_template(id, archived).await,
            Op::CreateIssueFromTemplate {
                id,
                template,
                state,
                sort_key,
            } => {
                self.create_issue_from_template(id, template, state, sort_key)
                    .await
            }
            Op::TriageIssue { id, action } => self.triage(id, action).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// The issues that come back: made, archived or brought back.
    pub(super) async fn repeat_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::CreateRecurring {
                id,
                project,
                template,
                starts_on,
                every_days,
            } => {
                self.create_recurring(id, project, template, starts_on, every_days)
                    .await
            }
            Op::ArchiveRecurring { id, archived } => self.archive_recurring(id, archived).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// Whether the actor may create issues in `project`, for templates.
    async fn may_plan(&mut self, project: ProjectId) -> Result<(), MutationError> {
        let (actor, visibility) = self.in_project(project).await?;
        let target = Target {
            visibility,
            assignee: None,
        };
        if can(&actor, Action::CreateIssue, &target) {
            Ok(())
        } else {
            Err(reject(RejectCode::Forbidden))
        }
    }

    /// Whether the actor manages `project`, for recurring issues.
    async fn may_manage(&mut self, project: ProjectId) -> Result<(), MutationError> {
        let (actor, visibility) = self.in_project(project).await?;
        let target = Target {
            visibility,
            assignee: None,
        };
        if can(&actor, Action::ManageProject, &target) {
            Ok(())
        } else {
            Err(reject(RejectCode::Forbidden))
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn create_template(
        &mut self,
        id: TemplateId,
        project: ProjectId,
        name: &str,
        title: String,
        description_md: String,
        issue_type: IssueType,
        priority: Priority,
        labels: Vec<domain::LabelId>,
        estimate: Option<u16>,
    ) -> Result<(), MutationError> {
        self.may_plan(project).await?;
        let name = template_name(name)
            .map_err(|_| reject(RejectCode::Invalid))?
            .to_owned();
        let labels = issue_labels(&labels).map_err(|_| reject(RejectCode::Invalid))?;
        self.require_labels(project, &labels).await?;
        if estimate.is_some_and(|points| points > ESTIMATE_MAX)
            || description_md.chars().count() > DESCRIPTION_MAX
        {
            return Err(reject(RejectCode::Invalid));
        }
        let record = sqlx::query_as!(
            db::TemplateRecord,
            r#"INSERT INTO issue_templates (id, workspace_id, project_id, name, title,
                   description_md, issue_type, priority, labels, estimate, created_by)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
               RETURNING id, project_id, name, title, description_md, issue_type, priority,
                   labels, estimate, false AS "archived!""#,
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            name,
            title,
            description_md,
            db::issue_type_sql(issue_type),
            i16::from(priority.as_u8()),
            &labels
                .iter()
                .map(|label| label.as_uuid())
                .collect::<Vec<_>>(),
            estimate
                .map(i16::try_from)
                .transpose()
                .map_err(|_| reject(RejectCode::Invalid))?,
            self.actor.user.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await
        .map_err(DbError::from)?;
        let row = protocol::TemplateRow::try_from(record)?;
        self.log(project, Row::Template(row), id.as_uuid(), "insert")
            .await
    }

    async fn archive_template(
        &mut self,
        id: TemplateId,
        archived: bool,
    ) -> Result<(), MutationError> {
        let project = sqlx::query_scalar!(
            "SELECT project_id FROM issue_templates WHERE id = $1",
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let project = ProjectId::from_uuid(project);
        self.may_plan(project).await?;
        let record = sqlx::query_as!(
            db::TemplateRecord,
            r#"UPDATE issue_templates SET archived_at = CASE WHEN $2 THEN now() END
               WHERE id = $1
               RETURNING id, project_id, name, title, description_md, issue_type, priority,
                   labels, estimate, archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            archived
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = protocol::TemplateRow::try_from(record)?;
        self.log(project, Row::Template(row), id.as_uuid(), "update")
            .await
    }

    async fn create_issue_from_template(
        &mut self,
        id: IssueId,
        template: TemplateId,
        state: domain::WorkflowStateId,
        sort_key: SortKey,
    ) -> Result<(), MutationError> {
        let found = sqlx::query!(
            r#"SELECT project_id, name, title, description_md, issue_type, priority,
                   labels, estimate
               FROM issue_templates WHERE id = $1 AND archived_at IS NULL"#,
            template.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let project = ProjectId::from_uuid(found.project_id);
        let title = if found.title.trim().is_empty() {
            found.name
        } else {
            found.title
        };
        self.create_issue(super::NewIssue {
            id,
            project,
            title,
            description_md: found.description_md,
            state,
            issue_type: db::issue_type(&found.issue_type)?,
            priority: u8::try_from(found.priority)
                .ok()
                .and_then(|p| Priority::try_from(p).ok())
                .ok_or(reject(RejectCode::Invalid))?,
            assignee: None,
            sort_key,
        })
        .await?;
        if !found.labels.is_empty() || found.estimate.is_some() {
            let patch = IssuePatch {
                labels: (!found.labels.is_empty()).then(|| {
                    found
                        .labels
                        .into_iter()
                        .map(domain::LabelId::from_uuid)
                        .collect()
                }),
                estimate: found
                    .estimate
                    .map(|points| {
                        u16::try_from(points)
                            .map(Set::To)
                            .map_err(|_| DbError::Stored("estimate"))
                    })
                    .transpose()?,
                ..IssuePatch::default()
            };
            self.update_issue(id, patch).await?;
        }
        Ok(())
    }

    /// Sends an issue to Triage, accepts it into Todo, or declines (archives) it.
    async fn triage(&mut self, id: IssueId, action: TriageAction) -> Result<(), MutationError> {
        let (before, _) = self.editable(id).await?;
        let project = before.project;
        match action {
            TriageAction::Send => {
                sqlx::query!(
                    "UPDATE issues SET triage = true WHERE id = $1",
                    id.as_uuid()
                )
                .execute(&mut *self.tx)
                .await?;
            }
            TriageAction::Accept => self.accept(id, project).await?,
            TriageAction::Decline => {
                // Triage stays on, so the archive's Undo puts it back on the page.
                sqlx::query!(
                    "UPDATE issues SET archived_at = now() WHERE id = $1",
                    id.as_uuid()
                )
                .execute(&mut *self.tx)
                .await?;
            }
            TriageAction::Unknown => return Err(reject(RejectCode::Invalid)),
        }
        let after = self.reload(id).await?;
        self.log(project, Row::Issue(after.clone()), id.as_uuid(), "update")
            .await?;
        if action != TriageAction::Send {
            self.record_activity(Some(&before), &after).await?;
        }
        Ok(())
    }

    /// Moves a triaged issue to the end of the project's first Todo state.
    async fn accept(&mut self, id: IssueId, project: ProjectId) -> Result<(), MutationError> {
        let target = sqlx::query_scalar!(
            "SELECT id FROM workflow_states WHERE project_id = $1 AND category = 'todo' \
             AND archived_at IS NULL ORDER BY sort_key LIMIT 1",
            project.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let found = sqlx::query!(
            r#"SELECT category,
                   (SELECT max(sort_key) FROM issues WHERE state_id = $1) AS last
               FROM workflow_states WHERE id = $1"#,
            target
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let lifecycle = db::category(&found.category)?.lifecycle();
        let last = found
            .last
            .map(SortKey::try_from)
            .transpose()
            .map_err(|_| DbError::Stored("issue sort key"))?;
        let sort_key =
            SortKey::between(last.as_ref(), None).map_err(|_| DbError::Stored("issue sort key"))?;
        sqlx::query!(
            r#"UPDATE issues SET state_id = $2, sort_key = $3, triage = false,
                   started_at = CASE $4 WHEN 'set' THEN COALESCE(started_at, now())
                                       WHEN 'clear' THEN NULL ELSE started_at END,
                   completed_at = CASE $5 WHEN 'set' THEN COALESCE(completed_at, now())
                                          WHEN 'clear' THEN NULL ELSE completed_at END,
                   canceled_at = CASE $6 WHEN 'set' THEN COALESCE(canceled_at, now())
                                         WHEN 'clear' THEN NULL ELSE canceled_at END
               WHERE id = $1"#,
            id.as_uuid(),
            target,
            sort_key.as_str(),
            super::stamp_sql(lifecycle.started),
            super::stamp_sql(lifecycle.completed),
            super::stamp_sql(lifecycle.canceled),
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    async fn create_recurring(
        &mut self,
        id: RecurringId,
        project: ProjectId,
        template: TemplateId,
        starts_on: Day,
        every_days: u32,
    ) -> Result<(), MutationError> {
        self.may_manage(project).await?;
        starts_on
            .checked()
            .map_err(|_| reject(RejectCode::Invalid))?;
        if !(1..=RECURRENCE_EVERY_MAX).contains(&every_days) {
            return Err(reject(RejectCode::Invalid));
        }
        let known = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM issue_templates
                   WHERE id = $1 AND project_id = $2 AND archived_at IS NULL) AS "known!""#,
            template.as_uuid(),
            project.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if !known {
            return Err(reject(RejectCode::NotFound));
        }
        let record = sqlx::query_as!(
            db::RecurringRecord,
            r#"INSERT INTO recurring_issues (id, workspace_id, project_id, template_id,
                   starts_on, every_days, next_on, created_by)
               VALUES ($1, $2, $3, $4, DATE '1970-01-01' + $5::integer, $6,
                   DATE '1970-01-01' + $5::integer, $7)
               RETURNING id, project_id, template_id, every_days,
                   next_on - DATE '1970-01-01' AS "next_on!", false AS "archived!""#,
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            template.as_uuid(),
            starts_on.days(),
            i32::try_from(every_days).map_err(|_| reject(RejectCode::Invalid))?,
            self.actor.user.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await
        .map_err(DbError::from)?;
        let row = protocol::RecurringRow::try_from(record)?;
        self.log(project, Row::Recurring(row), id.as_uuid(), "insert")
            .await
    }

    async fn archive_recurring(
        &mut self,
        id: RecurringId,
        archived: bool,
    ) -> Result<(), MutationError> {
        let project = sqlx::query_scalar!(
            "SELECT project_id FROM recurring_issues WHERE id = $1",
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let project = ProjectId::from_uuid(project);
        self.may_manage(project).await?;
        let record = sqlx::query_as!(
            db::RecurringRecord,
            r#"UPDATE recurring_issues SET archived_at = CASE WHEN $2 THEN now() END
               WHERE id = $1
               RETURNING id, project_id, template_id, every_days,
                   next_on - DATE '1970-01-01' AS "next_on!", archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            archived
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = protocol::RecurringRow::try_from(record)?;
        self.log(project, Row::Recurring(row), id.as_uuid(), "update")
            .await
    }
}
