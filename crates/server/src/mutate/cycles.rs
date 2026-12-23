//! Cycles: created and archived by project managers, numbered per project, never overlapping.
//! The rules come from `domain`; this checks them against stored rows and writes.
use domain::{Action, CycleId, Day, ProjectId, can, cycle_dates, overlaps};
use protocol::{CycleRow, Op, RejectCode, Row};

use super::{MutationError, Write, reject, visibility_only};
use crate::db::CycleRecord;

impl Write {
    /// Managers only: cycles shape the project's plan.
    pub(super) async fn require_manager(
        &mut self,
        project: ProjectId,
    ) -> Result<(), MutationError> {
        let (actor, visibility) = self.in_project(project).await?;
        if can(&actor, Action::ManageProject, &visibility_only(visibility)) {
            Ok(())
        } else {
            Err(reject(RejectCode::Forbidden))
        }
    }

    /// Refuses `days` when another live cycle of `project` has one of them.
    async fn require_free_days(
        &mut self,
        project: ProjectId,
        except: CycleId,
        days: (Day, Day),
    ) -> Result<(), MutationError> {
        let taken = sqlx::query!(
            r#"SELECT starts_on - DATE '1970-01-01' AS "starts!", ends_on - DATE '1970-01-01' AS "ends!"
               FROM cycles WHERE project_id = $1 AND id <> $2 AND archived_at IS NULL"#,
            project.as_uuid(),
            except.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let clash = taken.iter().any(|other| {
            overlaps(
                days,
                (Day::from_days(other.starts), Day::from_days(other.ends)),
            )
        });
        if clash {
            Err(reject(RejectCode::Conflict))
        } else {
            Ok(())
        }
    }

    pub(super) async fn cycle_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::CreateCycle {
                id,
                project,
                starts,
                ends,
            } => self.create_cycle(id, project, starts, ends).await,
            Op::ArchiveCycle { id, archived } => self.archive_cycle(id, archived).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    async fn create_cycle(
        &mut self,
        id: CycleId,
        project: ProjectId,
        starts: Day,
        ends: Day,
    ) -> Result<(), MutationError> {
        let invalid = |_| reject(RejectCode::Invalid);
        let starts = starts.checked().map_err(invalid)?;
        let ends = ends.checked().map_err(invalid)?;
        cycle_dates(starts, ends).map_err(invalid)?;
        self.require_manager(project).await?;
        self.require_free_days(project, id, (starts, ends)).await?;
        // Writes to a workspace are serialized, so the next number is free; numbers of archived
        // cycles are not reused.
        let record = sqlx::query_as!(
            CycleRecord,
            r#"INSERT INTO cycles (id, workspace_id, project_id, number, starts_on, ends_on)
               SELECT $1, $2, $3, COALESCE(max(number), 0) + 1,
                   DATE '1970-01-01' + $4::integer, DATE '1970-01-01' + $5::integer
               FROM cycles WHERE project_id = $3
               RETURNING id, project_id, number, starts_on - DATE '1970-01-01' AS "starts!",
                   ends_on - DATE '1970-01-01' AS "ends!", false AS "archived!""#,
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            starts.days(),
            ends.days()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = Row::Cycle(CycleRow::try_from(record)?);
        self.log(project, row, id.as_uuid(), "insert").await
    }

    /// Archiving is the Undo of creating; restoring needs the cycle's days to still be free.
    async fn archive_cycle(&mut self, id: CycleId, archived: bool) -> Result<(), MutationError> {
        let found = sqlx::query!(
            r#"SELECT project_id, starts_on - DATE '1970-01-01' AS "starts!",
                   ends_on - DATE '1970-01-01' AS "ends!"
               FROM cycles WHERE id = $1 FOR UPDATE"#,
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let project = ProjectId::from_uuid(found.project_id);
        self.require_manager(project).await?;
        if !archived {
            let days = (Day::from_days(found.starts), Day::from_days(found.ends));
            self.require_free_days(project, id, days).await?;
        }
        let record = sqlx::query_as!(
            CycleRecord,
            r#"UPDATE cycles SET archived_at = CASE WHEN $2 THEN COALESCE(archived_at, now()) END
               WHERE id = $1
               RETURNING id, project_id, number, starts_on - DATE '1970-01-01' AS "starts!",
                   ends_on - DATE '1970-01-01' AS "ends!", archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            archived
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = Row::Cycle(CycleRow::try_from(record)?);
        self.log(project, row, id.as_uuid(), "update").await
    }

    /// An issue joins only a live cycle of its own project.
    pub(super) async fn require_cycle(
        &mut self,
        project: ProjectId,
        cycle: CycleId,
    ) -> Result<(), MutationError> {
        sqlx::query_scalar!(
            r#"SELECT 1 AS "one!" FROM cycles
               WHERE id = $1 AND project_id = $2 AND archived_at IS NULL"#,
            cycle.as_uuid(),
            project.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(|_| ())
        .ok_or(reject(RejectCode::Invalid))
    }
}
