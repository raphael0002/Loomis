//! Weekly timesheet approval: a person submits a week, or takes it back, and an admin decides it.
//! The rules come from `domain::time`; this checks them against stored rows and writes.
use domain::{APPROVAL_NOTE_MAX, Approval, Day, UserId, can_approve_week, week_start};
use protocol::{Op, RejectCode, Row, WeekApprovalRow};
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
        })
    }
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
            } => self.decide_week(user, week_start, approved, &note).await,
            _ => Err(reject(RejectCode::Invalid)),
        }
    }

    async fn submit_week(&mut self, day: Day, note: &str) -> Result<(), MutationError> {
        day.checked().map_err(|_| reject(RejectCode::Invalid))?;
        if note.chars().count() > APPROVAL_NOTE_MAX {
            return Err(reject(RejectCode::Invalid));
        }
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
        approved: bool,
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

    async fn approval_changed(&mut self, record: ApprovalRecord) -> Result<(), MutationError> {
        let row = WeekApprovalRow::try_from(record)?;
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
