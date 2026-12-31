//! Weekly timesheet approval: a person submits a week, or takes it back, and an admin decides it.
//! The rules come from `domain::time`; this checks them against stored rows and writes.
use std::collections::HashMap;

use domain::{
    APPROVAL_NOTE_MAX, Approval, Day, UserId, can_approve_week, can_track_time, week_start,
};
use protocol::{Op, RejectCode, Row, WeekApprovalRow};
use sqlx::PgConnection;
use uuid::Uuid;

use super::{MutationError, Write, reject};
use crate::{db::DbError, notices};

/// A `week_approvals` row (`week_start` in days since 1970).
pub(crate) struct ApprovalRecord {
    pub(crate) user_id: Uuid,
    pub(crate) week_start: i32,
    pub(crate) status: String,
    pub(crate) note: String,
    pub(crate) decided_by: Option<Uuid>,
}

/// A stored approval state.
pub(crate) fn approval(text: &str) -> Result<Approval, DbError> {
    match text {
        "submitted" => Ok(Approval::Submitted),
        "approved" => Ok(Approval::Approved),
        "rejected" => Ok(Approval::Rejected),
        "withdrawn" => Ok(Approval::Withdrawn),
        _ => Err(DbError::Stored("approval")),
    }
}

impl TryFrom<ApprovalRecord> for WeekApprovalRow {
    type Error = DbError;

    fn try_from(record: ApprovalRecord) -> Result<Self, DbError> {
        Ok(Self {
            user: UserId::from_uuid(record.user_id),
            week_start: Day::from_days(record.week_start),
            status: approval(&record.status)?,
            note: record.note,
            decided_by: record.decided_by.map(UserId::from_uuid),
            minutes: None,
        })
    }
}

/// All the time in each week that waits to be decided, or only in `user`'s.
pub(crate) async fn waiting_minutes(
    tx: &mut PgConnection,
    user: Option<UserId>,
) -> Result<HashMap<(UserId, Day), u32>, DbError> {
    let weeks = sqlx::query!(
        r#"SELECT w.user_id, w.week_start - DATE '1970-01-01' AS "week_start!",
               COALESCE(sum(t.minutes), 0) AS "minutes!"
           FROM week_approvals w
           LEFT JOIN time_entries t ON t.user_id = w.user_id AND t.archived_at IS NULL
               AND t.work_date >= w.week_start AND t.work_date < w.week_start + 7
           WHERE w.status = 'submitted' AND ($1::uuid IS NULL OR w.user_id = $1)
           GROUP BY w.user_id, w.week_start"#,
        user.map(UserId::as_uuid)
    )
    .fetch_all(tx)
    .await?;
    let weeks = weeks.into_iter().map(|week| {
        let key = (
            UserId::from_uuid(week.user_id),
            Day::from_days(week.week_start),
        );
        (key, u32::try_from(week.minutes).unwrap_or(u32::MAX))
    });
    Ok(weeks.collect())
}

impl Write {
    pub(super) async fn approval_op(&mut self, op: Op) -> Result<(), MutationError> {
        match op {
            Op::SubmitWeek { week_start, note } => self.submit_week(week_start, &note).await,
            Op::WithdrawWeek { week_start } => self.withdraw_week(week_start).await,
            Op::DecideWeek {
                user,
                week_start,
                approved,
                note,
                minutes,
            } => {
                self.decide_week(user, week_start, (approved, minutes), &note)
                    .await
            }
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    async fn submit_week(&mut self, day: Day, note: &str) -> Result<(), MutationError> {
        day.checked().map_err(|_| reject(RejectCode::Invalid))?;
        if note.chars().count() > APPROVAL_NOTE_MAX {
            return Err(reject(RejectCode::Invalid));
        }
        if !can_track_time(&self.actor) {
            return Err(reject(RejectCode::Forbidden));
        }
        self.day_must_be_near(day).await?;
        // Any day names its week; the row is the Monday's.
        let monday = week_start(day);
        let record = sqlx::query_as!(
            ApprovalRecord,
            r#"INSERT INTO week_approvals (workspace_id, user_id, week_start, status, note)
               VALUES ($1, $2, DATE '1970-01-01' + $3::integer, 'submitted', $4)
               ON CONFLICT (workspace_id, user_id, week_start) DO UPDATE
                   SET status = 'submitted', note = EXCLUDED.note, decided_by = NULL,
                       decided_at = NULL, updated_at = now()
                   WHERE week_approvals.status <> 'approved'
               RETURNING user_id, week_start - DATE '1970-01-01' AS "week_start!", status, note,
                   decided_by"#,
            self.workspace.as_uuid(),
            self.actor.user.as_uuid(),
            monday.days(),
            note.trim()
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        // An approved week is reopened only by an admin rejecting it.
        let record = record.ok_or(reject(RejectCode::Conflict))?;
        self.approval_changed(record).await?;
        let owner = self.actor.user;
        let deciders = notices::deciders(&mut self.tx, owner).await?;
        self.notify_week(&deciders, "week_submitted", (owner, monday))
            .await
    }

    /// Has the actor's approved week with `day` in it decided again: a timer that ran on after the
    /// approval added to it.
    pub(super) async fn approve_again(&mut self, day: Day) -> Result<(), MutationError> {
        let (owner, monday) = (self.actor.user, week_start(day));
        let reopened = sqlx::query!(
            "UPDATE week_approvals SET status = 'submitted', decided_by = NULL, decided_at = NULL, updated_at = now()              WHERE user_id = $1 AND week_start = DATE '1970-01-01' + $2::integer                AND status = 'approved'",
            owner.as_uuid(),
            monday.days()
        )
        .execute(&mut *self.tx)
        .await?;
        if reopened.rows_affected() == 0 {
            return Ok(());
        }
        let deciders = notices::deciders(&mut self.tx, owner).await?;
        self.notify_week(&deciders, "week_submitted", (owner, monday))
            .await
    }

    /// Only the actor's own week is reached, and only while it waits.
    async fn withdraw_week(&mut self, day: Day) -> Result<(), MutationError> {
        day.checked().map_err(|_| reject(RejectCode::Invalid))?;
        let record = sqlx::query_as!(
            ApprovalRecord,
            r#"UPDATE week_approvals SET status = 'withdrawn', updated_at = now()
               WHERE user_id = $1 AND week_start = DATE '1970-01-01' + $2::integer
                 AND status = 'submitted'
               RETURNING user_id, week_start - DATE '1970-01-01' AS "week_start!", status, note,
                   decided_by"#,
            self.actor.user.as_uuid(),
            week_start(day).days()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::Invalid))?;
        self.approval_changed(record).await
    }

    async fn decide_week(
        &mut self,
        user: UserId,
        day: Day,
        (approved, seen): (bool, Option<u32>),
        note: &str,
    ) -> Result<(), MutationError> {
        day.checked().map_err(|_| reject(RejectCode::Invalid))?;
        if note.chars().count() > APPROVAL_NOTE_MAX {
            return Err(reject(RejectCode::Invalid));
        }
        let leads = crate::db::leads(&mut self.tx, self.actor.user, user).await?;
        if !can_approve_week(&self.actor, user, leads) {
            return Err(reject(RejectCode::Forbidden));
        }
        let monday = week_start(day);
        // They took it back, changed it and sent it again: whoever decides has to look again.
        if let Some(seen) = seen {
            let weeks = waiting_minutes(&mut self.tx, Some(user)).await?;
            if weeks.get(&(user, monday)).is_some_and(|now| *now != seen) {
                return Err(reject(RejectCode::Conflict));
            }
        }
        let status = if approved { "approved" } else { "rejected" };
        let record = sqlx::query_as!(
            ApprovalRecord,
            r#"UPDATE week_approvals
               SET status = $4, note = $5, decided_by = $3, decided_at = now(), updated_at = now()
               WHERE user_id = $1 AND week_start = DATE '1970-01-01' + $2::integer
                 AND status = 'submitted'
               RETURNING user_id, week_start - DATE '1970-01-01' AS "week_start!", status, note,
                   decided_by"#,
            user.as_uuid(),
            monday.days(),
            self.actor.user.as_uuid(),
            status,
            note.trim()
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .ok_or(reject(RejectCode::NotFound))?;
        self.approval_changed(record).await?;
        let kind = if approved {
            "week_approved"
        } else {
            "week_rejected"
        };
        self.notify_week(&[user], kind, (user, monday)).await
    }

    /// Sends the waiting weeks of these people and days again: their time changed after they were
    /// sent, by a timer that still ran or a task deleted for good.
    pub(super) async fn waiting_weeks_changed(
        &mut self,
        users: &[Uuid],
        days: &[i32],
    ) -> Result<(), MutationError> {
        let weeks = sqlx::query_as!(
            ApprovalRecord,
            r#"SELECT user_id, week_start - DATE '1970-01-01' AS "week_start!", status, note,
                   decided_by
               FROM week_approvals w
               WHERE status = 'submitted' AND EXISTS (
                   SELECT 1 FROM UNNEST($1::uuid[], $2::integer[]) AS moved (user_id, day)
                   WHERE moved.user_id = w.user_id
                     AND DATE '1970-01-01' + moved.day >= w.week_start
                     AND DATE '1970-01-01' + moved.day < w.week_start + 7)
               ORDER BY week_start, user_id"#,
            users,
            days
        )
        .fetch_all(&mut *self.tx)
        .await?;
        for week in weeks {
            self.approval_changed(week).await?;
        }
        Ok(())
    }

    async fn approval_changed(&mut self, record: ApprovalRecord) -> Result<(), MutationError> {
        let mut row = WeekApprovalRow::try_from(record)?;
        if row.status.waits() {
            let weeks = waiting_minutes(&mut self.tx, Some(row.user)).await?;
            row.minutes = weeks.get(&(row.user, row.week_start)).copied();
        }
        let entity = approval_key(row.user, row.week_start);
        // No project: an approval belongs to a person, like a membership.
        self.log_in(None, Row::WeekApproval(row), entity).await
    }
}

/// A stable id for one person's week, for `change_log`.
fn approval_key(user: UserId, day: Day) -> Uuid {
    let mut bytes = [0_u8; 16];
    bytes[..8].copy_from_slice(&u64::try_from(day.days()).unwrap_or(0).to_be_bytes());
    bytes[8..].copy_from_slice(&user.as_uuid().as_bytes()[..8]);
    Uuid::from_bytes(bytes)
}
