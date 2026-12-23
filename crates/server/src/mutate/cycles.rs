//! Cycles: created, changed, completed and archived by project managers, numbered per project,
//! never overlapping. The rules come from `domain`; this checks them against stored rows and
//! writes.
use domain::{
    Action, CycleId, Day, IssueId, ProjectId, can, can_complete, cycle_dates, cycle_goal,
    cycle_name, held_days, overlaps, unfinished,
};
use protocol::{CyclePatch, CycleRow, Op, RejectCode, Row};

use super::{MutationError, Write, reject, visibility_only};
use crate::db::{self, CycleRecord};

/// A stored cycle the actor may manage.
struct Stored {
    project: ProjectId,
    starts: Day,
    ends: Day,
    archived: bool,
    /// The workspace day it was completed on.
    completed: Option<Day>,
}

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

    /// Cycle `id`, locked, for someone who manages its project.
    async fn managed_cycle(&mut self, id: CycleId) -> Result<Stored, MutationError> {
        let found = sqlx::query!(
            r#"SELECT project_id, starts_on - DATE '1970-01-01' AS "starts!",
                   ends_on - DATE '1970-01-01' AS "ends!", archived_at IS NOT NULL AS "archived!",
                   (completed_at AT TIME ZONE (SELECT time_zone FROM workspaces))::date
                       - DATE '1970-01-01' AS completed
               FROM cycles WHERE id = $1 FOR UPDATE"#,
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        let project = ProjectId::from_uuid(found.project_id);
        self.require_manager(project).await?;
        Ok(Stored {
            project,
            starts: Day::from_days(found.starts),
            ends: Day::from_days(found.ends),
            archived: found.archived,
            completed: found.completed.map(Day::from_days),
        })
    }

    /// As `managed_cycle`, for a cycle that is not archived.
    async fn live_cycle(&mut self, id: CycleId) -> Result<Stored, MutationError> {
        let cycle = self.managed_cycle(id).await?;
        if cycle.archived {
            return Err(reject(RejectCode::NotFound));
        }
        Ok(cycle)
    }

    /// Refuses `days` when another live cycle of `project` holds one of them.
    async fn require_free_days(
        &mut self,
        project: ProjectId,
        except: CycleId,
        days: (Day, Day),
    ) -> Result<(), MutationError> {
        let taken = sqlx::query!(
            r#"SELECT starts_on - DATE '1970-01-01' AS "starts!", ends_on - DATE '1970-01-01' AS "ends!",
                   (completed_at AT TIME ZONE (SELECT time_zone FROM workspaces))::date
                       - DATE '1970-01-01' AS completed
               FROM cycles WHERE project_id = $1 AND id <> $2 AND archived_at IS NULL"#,
            project.as_uuid(),
            except.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let clash = taken.iter().any(|other| {
            held_days(
                Day::from_days(other.starts),
                Day::from_days(other.ends),
                other.completed.map(Day::from_days),
            )
            .is_some_and(|held| overlaps(days, held))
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
            Op::UpdateCycle { id, patch } => self.update_cycle(id, &patch).await,
            Op::CompleteCycle { id, to, undo: None } => self.complete_cycle(id, to).await,
            Op::CompleteCycle {
                id,
                to,
                undo: Some(issues),
            } => self.reopen_cycle(id, to, &issues).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// Logs cycle `id` as it now is.
    async fn log_cycle(
        &mut self,
        project: ProjectId,
        id: CycleId,
        op: &str,
    ) -> Result<(), MutationError> {
        let record = sqlx::query_as!(
            CycleRecord,
            r#"SELECT id, project_id, number, starts_on - DATE '1970-01-01' AS "starts!",
                   ends_on - DATE '1970-01-01' AS "ends!", archived_at IS NOT NULL AS "archived!",
                   coalesce(name, '') AS "name!", coalesce(goal, '') AS "goal!",
                   (completed_at AT TIME ZONE (SELECT time_zone FROM workspaces))::date
                       - DATE '1970-01-01' AS completed
               FROM cycles WHERE id = $1"#,
            id.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = Row::Cycle(CycleRow::try_from(record)?);
        self.log(project, row, id.as_uuid(), op).await
    }

    async fn create_cycle(
        &mut self,
        id: CycleId,
        project: ProjectId,
        starts: Day,
        ends: Day,
    ) -> Result<(), MutationError> {
        let (starts, ends) = checked_days(starts, ends)?;
        self.require_manager(project).await?;
        self.require_free_days(project, id, (starts, ends)).await?;
        // Writes to a workspace are serialized, so the next number is free; numbers of archived
        // cycles are not reused.
        sqlx::query!(
            "INSERT INTO cycles (id, workspace_id, project_id, number, starts_on, ends_on)
             SELECT $1, $2, $3, COALESCE(max(number), 0) + 1,
                 DATE '1970-01-01' + $4::integer, DATE '1970-01-01' + $5::integer
             FROM cycles WHERE project_id = $3",
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            starts.days(),
            ends.days()
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_cycle(project, id, "insert").await
    }

    /// Archiving is the Undo of creating; restoring needs the cycle's days to still be free.
    async fn archive_cycle(&mut self, id: CycleId, archived: bool) -> Result<(), MutationError> {
        let cycle = self.managed_cycle(id).await?;
        if !archived && let Some(days) = held_days(cycle.starts, cycle.ends, cycle.completed) {
            self.require_free_days(cycle.project, id, days).await?;
        }
        sqlx::query!(
            "UPDATE cycles SET archived_at = CASE WHEN $2 THEN COALESCE(archived_at, now()) END
             WHERE id = $1",
            id.as_uuid(),
            archived
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_cycle(cycle.project, id, "update").await
    }

    /// Writes only the patched fields. The days a completed cycle ran are history.
    async fn update_cycle(&mut self, id: CycleId, patch: &CyclePatch) -> Result<(), MutationError> {
        if *patch == CyclePatch::default() {
            return Err(reject(RejectCode::Invalid));
        }
        let invalid = |_| reject(RejectCode::Invalid);
        let name = patch.name.as_deref().map(cycle_name).transpose();
        let goal = patch.goal.as_deref().map(cycle_goal).transpose();
        let (name, goal) = (name.map_err(invalid)?, goal.map_err(invalid)?);
        let cycle = self.live_cycle(id).await?;
        let mut days = (cycle.starts, cycle.ends);
        if patch.starts.is_some() || patch.ends.is_some() {
            days = checked_days(patch.starts.unwrap_or(days.0), patch.ends.unwrap_or(days.1))?;
            if cycle.completed.is_some() {
                return Err(reject(RejectCode::Conflict));
            }
            self.require_free_days(cycle.project, id, days).await?;
        }
        sqlx::query!(
            "UPDATE cycles SET
                 name = CASE WHEN $2::text IS NULL THEN name ELSE NULLIF($2, '') END,
                 goal = CASE WHEN $3::text IS NULL THEN goal ELSE NULLIF($3, '') END,
                 starts_on = DATE '1970-01-01' + $4::integer,
                 ends_on = DATE '1970-01-01' + $5::integer
             WHERE id = $1",
            id.as_uuid(),
            name,
            goal,
            days.0.days(),
            days.1.days()
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_cycle(cycle.project, id, "update").await
    }

    /// Ends a cycle that has started and moves its unfinished issues `to` another live cycle of
    /// the project, or to the backlog.
    async fn complete_cycle(
        &mut self,
        id: CycleId,
        to: Option<CycleId>,
    ) -> Result<(), MutationError> {
        let cycle = self.live_cycle(id).await?;
        let zone = db::time_zone(&mut self.tx).await?;
        let today = sqlx::query_scalar!(
            r#"SELECT (now() AT TIME ZONE $1)::date - DATE '1970-01-01' AS "day!""#,
            zone
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let today = Day::from_days(today);
        if !can_complete(cycle.starts, cycle.completed, today) {
            return Err(reject(RejectCode::Conflict));
        }
        if let Some(to) = to {
            if to == id {
                return Err(reject(RejectCode::Invalid));
            }
            self.require_cycle(cycle.project, to).await?;
        }
        if today <= cycle.ends {
            self.keep_last_day(id, today).await?;
        }
        let issues = sqlx::query!(
            "SELECT i.id, s.category FROM issues i JOIN workflow_states s ON s.id = i.state_id
             WHERE i.cycle_id = $1 AND i.archived_at IS NULL ORDER BY i.sort_key, i.id",
            id.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        sqlx::query!(
            "UPDATE cycles SET completed_at = now() WHERE id = $1",
            id.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_cycle(cycle.project, id, "update").await?;
        for issue in issues {
            if unfinished(db::category(&issue.category)?) {
                self.set_cycle(IssueId::from_uuid(issue.id), to).await?;
            }
        }
        Ok(())
    }

    /// The burndown's row for the day a cycle is completed, with its unfinished issues still in
    /// it: the nightly run comes after they have left.
    async fn keep_last_day(&mut self, id: CycleId, day: Day) -> Result<(), MutationError> {
        sqlx::query!(
            "INSERT INTO cycle_snapshots (workspace_id, cycle_id, day, scope_points, done_points,
                 scope_issues, done_issues)
             SELECT $1, $2, DATE '1970-01-01' + $3::integer,
                 coalesce(sum(i.estimate_points) FILTER (WHERE s.category <> 'canceled'), 0),
                 coalesce(sum(i.estimate_points) FILTER (WHERE s.category = 'done'), 0),
                 count(*) FILTER (WHERE s.category <> 'canceled'),
                 count(*) FILTER (WHERE s.category = 'done')
             FROM issues i JOIN workflow_states s ON s.id = i.state_id
             WHERE i.cycle_id = $2 AND i.archived_at IS NULL
             ON CONFLICT (cycle_id, day) DO UPDATE SET scope_points = EXCLUDED.scope_points,
                 done_points = EXCLUDED.done_points, scope_issues = EXCLUDED.scope_issues,
                 done_issues = EXCLUDED.done_issues",
            self.workspace.as_uuid(),
            id.as_uuid(),
            day.days()
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Undo of `complete_cycle`, while the cycle's days are still free. What completing moved comes
    /// back, with the `issues` the app saw go: it may not have known of all of them. An issue
    /// comes back only from `from`, where completing put it: one moved or archived since stays.
    async fn reopen_cycle(
        &mut self,
        id: CycleId,
        from: Option<CycleId>,
        issues: &[IssueId],
    ) -> Result<(), MutationError> {
        let cycle = self.live_cycle(id).await?;
        if cycle.completed.is_none() {
            return Err(reject(RejectCode::Conflict));
        }
        // The issues of a completed cycle are its history.
        if let Some(from) = from
            && self.managed_cycle(from).await?.completed.is_some()
        {
            return Err(reject(RejectCode::Conflict));
        }
        self.require_free_days(cycle.project, id, (cycle.starts, cycle.ends))
            .await?;
        let ids: Vec<_> = issues.iter().map(|issue| issue.as_uuid()).collect();
        let back = sqlx::query_scalar!(
            "SELECT id FROM issues i WHERE project_id = $2 AND archived_at IS NULL
                 AND cycle_id IS NOT DISTINCT FROM $3
                 AND (id = ANY($1) OR EXISTS (
                     SELECT 1 FROM activity a JOIN cycles c ON c.completed_at = a.created_at
                     WHERE a.issue_id = i.id AND a.field = 'cycle' AND c.id = $4
                         AND a.old_value = c.id::text))
             ORDER BY sort_key, id",
            &ids,
            cycle.project.as_uuid(),
            from.map(CycleId::as_uuid),
            id.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await?;
        sqlx::query!(
            "UPDATE cycles SET completed_at = NULL WHERE id = $1",
            id.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        self.log_cycle(cycle.project, id, "update").await?;
        for issue in back {
            self.set_cycle(IssueId::from_uuid(issue), Some(id)).await?;
        }
        Ok(())
    }

    /// Moves one issue between cycles, with the history and change a person's own move makes.
    async fn set_cycle(
        &mut self,
        id: IssueId,
        cycle: Option<CycleId>,
    ) -> Result<(), MutationError> {
        let before = self.reload(id).await?;
        sqlx::query!(
            "UPDATE issues SET cycle_id = $2 WHERE id = $1",
            id.as_uuid(),
            cycle.map(CycleId::as_uuid)
        )
        .execute(&mut *self.tx)
        .await?;
        let row = self.reload(id).await?;
        self.record_activity(Some(&before), &row).await?;
        self.log(row.project, Row::Issue(row), id.as_uuid(), "update")
            .await
    }

    /// An issue joins only a live cycle of its own project that nobody has completed.
    pub(super) async fn require_cycle(
        &mut self,
        project: ProjectId,
        cycle: CycleId,
    ) -> Result<(), MutationError> {
        sqlx::query_scalar!(
            r#"SELECT 1 AS "one!" FROM cycles
               WHERE id = $1 AND project_id = $2 AND archived_at IS NULL
                   AND completed_at IS NULL"#,
            cycle.as_uuid(),
            project.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(|_| ())
        .ok_or(reject(RejectCode::Invalid))
    }
}

/// Days a cycle may run: real ones, in order and at most `CYCLE_DAYS_MAX`.
fn checked_days(starts: Day, ends: Day) -> Result<(Day, Day), MutationError> {
    let invalid = |_| reject(RejectCode::Invalid);
    let (starts, ends) = (
        starts.checked().map_err(invalid)?,
        ends.checked().map_err(invalid)?,
    );
    cycle_dates(starts, ends).map_err(invalid)?;
    Ok((starts, ends))
}
