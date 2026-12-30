//! A project's own fields: dates, name, colour, lead and health, and archiving it.
use domain::{
    Action, Day, ProjectId, ProjectRole, UserId, can, can_lead, label_color, project_name,
};
use protocol::{Assignee, Op, ProjectPatch, ProjectRow, RejectCode, Row};

use super::{MutationError, Write, reject, visibility_only};
use crate::{
    audit::Kind,
    db::{self, ProjectRecord},
};

impl Write {
    pub(super) async fn project_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::SetProjectDates {
                project,
                start,
                target,
            } => self.set_project_dates(project, start, target).await,
            Op::UpdateProject { id, patch } => self.update_project(id, patch).await,
            Op::ArchiveProject { id, archived } => self.archive_project(id, archived).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// A project's start and target dates; project managers only, the target never first.
    async fn set_project_dates(
        &mut self,
        project: ProjectId,
        start: Option<Day>,
        target: Option<Day>,
    ) -> Result<(), MutationError> {
        self.require_manager(project).await?;
        let checked = |day: Option<Day>| day.map(Day::checked).transpose();
        let (start, target) = (
            checked(start).map_err(|_| reject(RejectCode::Invalid))?,
            checked(target).map_err(|_| reject(RejectCode::Invalid))?,
        );
        if matches!((start, target), (Some(s), Some(t)) if t < s) {
            return Err(reject(RejectCode::Invalid));
        }
        sqlx::query!(
            r#"UPDATE projects SET start_date = DATE '1970-01-01' + $2::int,
                   target_date = DATE '1970-01-01' + $3::int
               WHERE id = $1"#,
            project.as_uuid(),
            start.map(Day::days),
            target.map(Day::days)
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_project(project).await
    }

    /// Writes the patched fields. A new lead gets the Lead role in the project if they lack it;
    /// the one before keeps theirs.
    async fn update_project(
        &mut self,
        project: ProjectId,
        patch: ProjectPatch,
    ) -> Result<(), MutationError> {
        self.require_manager(project).await?;
        if patch == ProjectPatch::default() {
            return Err(reject(RejectCode::Invalid));
        }
        let invalid = |_| reject(RejectCode::Invalid);
        let name = patch
            .name
            .as_deref()
            .map(project_name)
            .transpose()
            .map_err(invalid)?;
        let color = patch
            .color
            .as_deref()
            .map(label_color)
            .transpose()
            .map_err(invalid)?;
        let lead = match patch.lead {
            Some(Assignee::User(user)) => {
                self.make_lead(project, user).await?;
                Some(user)
            }
            Some(Assignee::Nobody) | None => None,
        };
        let health = patch.health.and_then(protocol::Set::into_option);
        sqlx::query!(
            r#"UPDATE projects SET name = COALESCE($2, name), color = COALESCE($3, color),
                   lead_id = CASE WHEN $4 THEN $5 ELSE lead_id END,
                   health = CASE WHEN $6 THEN $7 ELSE health END,
                   linked_moves = COALESCE($8, linked_moves)
               WHERE id = $1"#,
            project.as_uuid(),
            name,
            color,
            patch.lead.is_some(),
            lead.map(UserId::as_uuid),
            patch.health.is_some(),
            health.map(db::health_sql),
            patch.linked_moves.map(db::linked_moves_sql)
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_project(project).await
    }

    /// For the audit log.
    pub(super) async fn project_name(
        &mut self,
        project: ProjectId,
    ) -> Result<String, MutationError> {
        Ok(
            sqlx::query_scalar!("SELECT name FROM projects WHERE id = $1", project.as_uuid())
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// Hides the project, or brings it back; its tasks and time stay as they are.
    async fn archive_project(
        &mut self,
        project: ProjectId,
        archived: bool,
    ) -> Result<(), MutationError> {
        let (actor, visibility) = self.in_any_project(project, true).await?;
        if !can(&actor, Action::ManageProject, &visibility_only(visibility)) {
            return Err(reject(RejectCode::Forbidden));
        }
        sqlx::query!(
            r#"UPDATE projects SET
                   archived_at = CASE WHEN $2 THEN COALESCE(archived_at, now()) END
               WHERE id = $1"#,
            project.as_uuid(),
            archived
        )
        .execute(&mut *self.tx)
        .await?;
        let name = self.project_name(project).await?;
        let done = if archived { "Archived" } else { "Brought back" };
        self.audit(Kind::Work, &format!("{done} the project {name}"))
            .await?;
        self.log_project(project).await
    }

    /// Checks that `user` may lead, and gives them the Lead role in the project if they lack it.
    async fn make_lead(&mut self, project: ProjectId, user: UserId) -> Result<(), MutationError> {
        let (member, role) = self
            .member(user)
            .await
            .map_err(|_| reject(RejectCode::Invalid))?;
        if !can_lead(role.kind, member.status) {
            return Err(reject(RejectCode::Invalid));
        }
        let leads = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM project_members
                              WHERE project_id = $1 AND user_id = $2 AND role = 'lead')
                   AS "leads!""#,
            project.as_uuid(),
            user.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if leads {
            return Ok(());
        }
        self.set_project_role(project, user, Some(ProjectRole::Lead))
            .await
    }

    /// Ends `user`'s lead of the project, if they lead it: they no longer have the role, and an
    /// Undo that named them again would hand it back.
    pub(super) async fn end_lead(
        &mut self,
        project: ProjectId,
        user: UserId,
    ) -> Result<(), MutationError> {
        let ended = sqlx::query!(
            "UPDATE projects SET lead_id = NULL WHERE id = $1 AND lead_id = $2",
            project.as_uuid(),
            user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        if ended.rows_affected() > 0 {
            self.log_project(project).await?;
        }
        Ok(())
    }

    async fn log_project(&mut self, project: ProjectId) -> Result<(), MutationError> {
        let record = sqlx::query_as!(
            ProjectRecord,
            r#"SELECT id, key, name, color, lead_id, visibility, health,
                   archived_at IS NOT NULL AS "archived!",
                   start_date - DATE '1970-01-01' AS start,
                   target_date - DATE '1970-01-01' AS target,
                   linked_moves
               FROM projects WHERE id = $1"#,
            project.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = Row::Project(ProjectRow::try_from(record)?);
        self.log(project, row, project.as_uuid(), "update").await
    }
}
