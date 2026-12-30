//! Timers and worklogs. The rules come from `domain::time`; this checks them against stored
//! rows and writes. Timer minutes come from the server clock only.
use domain::{
    Action, Day, ENTRY_MAX_MINUTES, IssueId, NOTE_MAX, ProjectId, Target, TimeEntryId, UserId, can,
    can_edit_entry, can_track_time, day_holds, elapsed_minutes, loggable, start_fits,
};
use protocol::{Op, RejectCode, Row, Set, TimeEntryRow};

use super::{MutationError, Write, reject};
use crate::db::TimeEntryRecord;

/// What the rules need of a stored entry.
struct Stored {
    running: bool,
    project: ProjectId,
    issue: IssueId,
    minutes: i32,
    day: Day,
    archived: bool,
    start: Start,
}

/// Whether a stored entry says when it began.
#[derive(PartialEq, Eq)]
enum Start {
    Unset,
    Typed,
    /// By a timer, which always does.
    Timed,
}

/// Time logged by hand, as asked for.
struct NewEntry {
    id: TimeEntryId,
    issue: IssueId,
    day: Day,
    minutes: u16,
    note: String,
    billable: bool,
    started_ms: Option<i64>,
}

/// What an owner changes of an entry; `None` leaves a field as it is.
struct EntryChange {
    billable: Option<bool>,
    minutes: Option<u16>,
    archived: Option<bool>,
    note: Option<String>,
    day: Option<Day>,
    started_ms: Option<Set<i64>>,
}

impl Write {
    pub(super) async fn time_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::StartTimer { id, issue, day } => self.start_timer(id, issue, day).await,
            Op::StopTimer { id } => self.stop_timer(id).await,
            Op::LogTime {
                id,
                issue,
                day,
                minutes,
                note,
                billable,
                started_ms,
            } => {
                self.log_time(NewEntry {
                    id,
                    issue,
                    day,
                    minutes,
                    note,
                    billable,
                    started_ms,
                })
                .await
            }
            Op::UpdateTimeEntry {
                id,
                billable,
                minutes,
                archived,
                note,
                day,
                started_ms,
            } => {
                let change = EntryChange {
                    billable,
                    minutes,
                    archived,
                    note,
                    day,
                    started_ms,
                };
                self.update_time_entry(id, change).await
            }
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    /// Starts the actor's timer on `issue`, stopping the one they have running here first.
    /// One running in another workspace trips the unique index: `Conflict`.
    async fn start_timer(
        &mut self,
        id: TimeEntryId,
        issue: IssueId,
        day: Day,
    ) -> Result<(), MutationError> {
        self.day_must_be_near(day).await?;
        self.week_must_be_open(day).await?;
        let project = self.may_log_on(issue).await?;
        let running = sqlx::query_scalar!(
            "SELECT id FROM time_entries WHERE user_id = $1 AND source = 'timer' \
             AND ended_at IS NULL AND archived_at IS NULL FOR UPDATE",
            self.actor.user.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        if let Some(running) = running {
            self.stop_timer(TimeEntryId::from_uuid(running)).await?;
        }
        let record = sqlx::query_as!(
            TimeEntryRecord,
            r#"INSERT INTO time_entries (id, workspace_id, project_id, issue_id, user_id, work_date,
                   started_at, source)
               VALUES ($1, $2, $3, $4, $5, DATE '1970-01-01' + $6::integer, now(), 'timer')
               RETURNING id, issue_id, project_id, user_id,
                   work_date - DATE '1970-01-01' AS "day!",
                   (extract(epoch FROM started_at) * 1000)::bigint AS started_ms,
                   (extract(epoch FROM ended_at) * 1000)::bigint AS ended_ms,
                   minutes, billable, note, source, archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            issue.as_uuid(),
            self.actor.user.as_uuid(),
            day.days()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let row = Row::TimeEntry(TimeEntryRow::try_from(record)?);
        self.log(project, row, id.as_uuid(), "insert").await
    }

    /// Stops the actor's running timer. Under a minute it logs nothing: the entry is archived.
    async fn stop_timer(&mut self, id: TimeEntryId) -> Result<(), MutationError> {
        if !self.own_entry(id).await?.running {
            return Err(reject(RejectCode::Invalid));
        }
        let times = sqlx::query!(
            r#"SELECT (extract(epoch FROM started_at) * 1000)::bigint AS "started!",
                   (extract(epoch FROM now()) * 1000)::bigint AS "now!"
               FROM time_entries WHERE id = $1"#,
            id.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let minutes = elapsed_minutes(times.started, times.now);
        let record = sqlx::query_as!(
            TimeEntryRecord,
            r#"UPDATE time_entries
               SET ended_at = now(), minutes = $2,
                   archived_at = CASE WHEN $3 THEN now() END
               WHERE id = $1
               RETURNING id, issue_id, project_id, user_id,
                   work_date - DATE '1970-01-01' AS "day!",
                   (extract(epoch FROM started_at) * 1000)::bigint AS started_ms,
                   (extract(epoch FROM ended_at) * 1000)::bigint AS ended_ms,
                   minutes, billable, note, source, archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            i32::from(minutes.unwrap_or(0)),
            minutes.is_none()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let (user, day) = (record.user_id, record.day);
        self.entry_changed(record, minutes.is_some()).await?;
        if minutes.is_some() {
            self.approve_again(Day::from_days(day)).await?;
        }
        // Its week may have been sent while it ran.
        self.waiting_weeks_changed(&[user], &[day]).await
    }

    async fn log_time(&mut self, entry: NewEntry) -> Result<(), MutationError> {
        let NewEntry {
            id,
            issue,
            day,
            minutes,
            note,
            billable,
            started_ms,
        } = entry;
        self.day_must_be_near(day).await?;
        if !(1..=ENTRY_MAX_MINUTES).contains(&minutes) || note.chars().count() > NOTE_MAX {
            return Err(reject(RejectCode::Invalid));
        }
        if let Some(start) = started_ms {
            self.start_must_fit(start, day, minutes, false).await?;
        }
        self.week_must_be_open(day).await?;
        let project = self.may_log_on(issue).await?;
        self.day_must_hold(id, day, minutes.into()).await?;
        let record = sqlx::query_as!(
            TimeEntryRecord,
            r#"INSERT INTO time_entries (id, workspace_id, project_id, issue_id, user_id, work_date,
                   minutes, billable, note, source, started_at)
               VALUES ($1, $2, $3, $4, $5, DATE '1970-01-01' + $6::integer, $7, $8, $9, 'manual',
                   TIMESTAMPTZ 'epoch' + $10::bigint * INTERVAL '1 millisecond')
               RETURNING id, issue_id, project_id, user_id,
                   work_date - DATE '1970-01-01' AS "day!",
                   (extract(epoch FROM started_at) * 1000)::bigint AS started_ms,
                   (extract(epoch FROM ended_at) * 1000)::bigint AS ended_ms,
                   minutes, billable, note, source, archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            self.workspace.as_uuid(),
            project.as_uuid(),
            issue.as_uuid(),
            self.actor.user.as_uuid(),
            day.days(),
            i32::from(minutes),
            billable,
            note.trim(),
            started_ms
        )
        .fetch_one(&mut *self.tx)
        .await?;
        self.entry_changed(record, true).await
    }

    /// The owner changes an entry, or archives it (`archived: Some(false)` restores it).
    async fn update_time_entry(
        &mut self,
        id: TimeEntryId,
        change: EntryChange,
    ) -> Result<(), MutationError> {
        let EntryChange {
            billable,
            minutes,
            archived,
            note,
            day,
            started_ms,
        } = change;
        let stored = self.own_entry(id).await?;
        // Time in a project the actor can no longer see is out of reach, as the project is.
        self.in_project(stored.project).await?;
        self.week_must_be_open(stored.day).await?;
        // A running timer is stopped, never edited; a timer that logged nothing has nothing to
        // bring back.
        let moved = day.filter(|day| *day != stored.day);
        let start = started_ms.map(Set::into_option);
        let timer = stored.start == Start::Timed;
        let refused = stored.running
            || minutes.is_some_and(|m| !(1..=ENTRY_MAX_MINUTES).contains(&m))
            || archived == Some(false) && minutes.is_none() && stored.minutes == 0
            || note.as_ref().is_some_and(|n| n.chars().count() > NOTE_MAX)
            // A timer always knows when it began, and a start is on its entry's day.
            || start == Some(None) && timer
            || moved.is_some() && start.is_none() && stored.start != Start::Unset;
        if refused {
            return Err(reject(RejectCode::Invalid));
        }
        let length = match minutes {
            Some(minutes) => minutes,
            None => u16::try_from(stored.minutes).unwrap_or(ENTRY_MAX_MINUTES),
        };
        if let Some(day) = moved {
            self.day_must_be_near(day).await?;
            self.week_must_be_open(day).await?;
        }
        if let Some(start) = start.flatten() {
            self.start_must_fit(start, day.unwrap_or(stored.day), length, timer)
                .await?;
        }
        let restored = stored.archived && archived == Some(false);
        let longer = minutes.is_some_and(|minutes| i32::from(minutes) > stored.minutes);
        if restored || longer || moved.is_some() || billable == Some(true) {
            self.may_log_on(stored.issue).await?;
        }
        let live = !archived.unwrap_or(stored.archived);
        if live && (minutes.is_some() || moved.is_some() || restored) {
            self.day_must_hold(id, day.unwrap_or(stored.day), length.into())
                .await?;
        }
        let record = sqlx::query_as!(
            TimeEntryRecord,
            r#"UPDATE time_entries
               SET minutes = COALESCE($2, minutes), billable = COALESCE($4, billable),
                   archived_at = CASE WHEN $3::boolean IS NULL THEN archived_at
                                      WHEN $3 THEN COALESCE(archived_at, now()) END,
                   note = COALESCE($5, note),
                   work_date = COALESCE(DATE '1970-01-01' + $6::integer, work_date),
                   -- A timer's stop moves with its start.
                   ended_at = CASE WHEN $7::boolean AND started_at IS NOT NULL
                                   THEN ended_at + (TIMESTAMPTZ 'epoch'
                                       + $8::bigint * INTERVAL '1 millisecond' - started_at)
                                   ELSE ended_at END,
                   started_at = CASE WHEN $7
                                     THEN TIMESTAMPTZ 'epoch' + $8 * INTERVAL '1 millisecond'
                                     ELSE started_at END
               WHERE id = $1
               RETURNING id, issue_id, project_id, user_id,
                   work_date - DATE '1970-01-01' AS "day!",
                   (extract(epoch FROM started_at) * 1000)::bigint AS started_ms,
                   (extract(epoch FROM ended_at) * 1000)::bigint AS ended_ms,
                   minutes, billable, note, source, archived_at IS NOT NULL AS "archived!""#,
            id.as_uuid(),
            minutes.map(i32::from),
            archived,
            billable,
            note.as_deref().map(str::trim),
            day.map(Day::days),
            start.is_some(),
            start.flatten()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        self.entry_changed(record, true).await
    }

    /// Refuses new time on a day too far from the workspace's today.
    pub(super) async fn day_must_be_near(&mut self, day: Day) -> Result<(), MutationError> {
        let today = sqlx::query_scalar!(
            r#"SELECT (now() AT TIME ZONE time_zone)::date - DATE '1970-01-01' AS "day!"
               FROM workspaces WHERE id = $1"#,
            self.workspace.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if loggable(day, Day::from_days(today)) {
            Ok(())
        } else {
            Err(reject(RejectCode::Invalid))
        }
    }

    /// Refuses a start that is not on `day` in the workspace's zone, or leaves `minutes` no room
    /// before midnight.
    async fn start_must_fit(
        &mut self,
        started_ms: i64,
        day: Day,
        minutes: u16,
        timer: bool,
    ) -> Result<(), MutationError> {
        // No zone is more than a day from UTC, and a start further off may be past what the
        // database can hold.
        if (Day::from_ms(started_ms).days().saturating_sub(day.days())).abs() > 1 {
            return Err(reject(RejectCode::Invalid));
        }
        let local = sqlx::query!(
            r#"SELECT local::date - DATE '1970-01-01' AS "day!",
                   (extract(hour FROM local) * 60 + extract(minute FROM local))::integer AS "minute!"
               FROM (SELECT (TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 millisecond')
                         AT TIME ZONE time_zone AS local
                     FROM workspaces WHERE id = $1) at_work"#,
            self.workspace.as_uuid(),
            started_ms
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let fits = u16::try_from(local.minute).is_ok_and(|at| start_fits(at, minutes, timer));
        if local.day == day.days() && fits {
            Ok(())
        } else {
            Err(reject(RejectCode::Invalid))
        }
    }

    /// The issue's project, when the actor may log time on it (anyone who tracks time and may edit it).
    async fn may_log_on(&mut self, issue: IssueId) -> Result<ProjectId, MutationError> {
        let (project, assignee) = self.issue_owner(issue).await?;
        let (actor, visibility) = self.in_project(project).await?;
        let target = Target {
            visibility,
            assignee,
        };
        if !can_track_time(&actor) || !can(&actor, Action::EditIssue, &target) {
            return Err(reject(RejectCode::Forbidden));
        }
        Ok(project)
    }

    /// Locks the actor's own entry; someone else's does not exist for them.
    async fn own_entry(&mut self, id: TimeEntryId) -> Result<Stored, MutationError> {
        let found = sqlx::query!(
            r#"SELECT user_id, project_id, issue_id, minutes, source = 'timer' AS "timer!",
                   started_at IS NOT NULL AS "has_start!",
                   work_date - DATE '1970-01-01' AS "day!",
                   (source = 'timer' AND ended_at IS NULL AND archived_at IS NULL) AS "running!",
                   archived_at IS NOT NULL AS "archived!"
               FROM time_entries WHERE id = $1 FOR UPDATE"#,
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        if !can_edit_entry(&self.actor, UserId::from_uuid(found.user_id)) {
            return Err(reject(RejectCode::NotFound));
        }
        Ok(Stored {
            running: found.running,
            project: ProjectId::from_uuid(found.project_id),
            issue: IssueId::from_uuid(found.issue_id),
            minutes: found.minutes,
            day: Day::from_days(found.day),
            archived: found.archived,
            start: match (found.timer, found.has_start) {
                (true, _) => Start::Timed,
                (false, true) => Start::Typed,
                (false, false) => Start::Unset,
            },
        })
    }

    /// Refuses `minutes` for the actor's entry `id` when their `day` cannot hold them.
    async fn day_must_hold(
        &mut self,
        id: TimeEntryId,
        day: Day,
        minutes: i32,
    ) -> Result<(), MutationError> {
        let logged = sqlx::query!(
            r#"SELECT COALESCE(sum(minutes), 0) AS "was!",
                   COALESCE(sum(minutes) FILTER (WHERE id <> $1), 0) + $4::integer AS "now!"
               FROM time_entries
               WHERE user_id = $2 AND work_date = DATE '1970-01-01' + $3::integer
                 AND archived_at IS NULL"#,
            id.as_uuid(),
            self.actor.user.as_uuid(),
            day.days(),
            minutes
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let total = |sum: i64| u32::try_from(sum).unwrap_or(u32::MAX);
        if day_holds(total(logged.was), total(logged.now)) {
            Ok(())
        } else {
            Err(reject(RejectCode::Invalid))
        }
    }

    /// Refuses a write in a week that was submitted or approved: its time is as submitted until
    /// an admin rejects it.
    async fn week_must_be_open(&mut self, day: Day) -> Result<(), MutationError> {
        let locked = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                   SELECT 1 FROM week_approvals
                   WHERE user_id = $1 AND status IN ('submitted', 'approved')
                     AND week_start = date_trunc('week', DATE '1970-01-01' + $2::integer)::date
               ) AS "locked!""#,
            self.actor.user.as_uuid(),
            day.days()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if locked {
            Err(reject(RejectCode::Forbidden))
        } else {
            Ok(())
        }
    }

    /// Logs the entry, and its issue too when the issue's total may have moved.
    async fn entry_changed(
        &mut self,
        record: TimeEntryRecord,
        total_moved: bool,
    ) -> Result<(), MutationError> {
        let row = TimeEntryRow::try_from(record)?;
        let (project, issue, id) = (row.project, row.issue, row.id);
        self.log(project, Row::TimeEntry(row), id.as_uuid(), "update")
            .await?;
        if total_moved {
            let issue_row = self.reload(issue).await?;
            self.log(project, Row::Issue(issue_row), issue.as_uuid(), "update")
                .await?;
            self.cost_changed(project).await?;
        }
        Ok(())
    }
}
