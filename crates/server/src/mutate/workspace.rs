//! Workspace-wide settings anyone in it streams: the time zone its days are counted in.
use domain::can_set_time_zone;
use protocol::{RejectCode, Row, TimeZoneRow};

use super::{MutationError, Write, reject};

/// Longest zone name stored; the IANA database's longest is 32.
const ZONE_MAX: usize = 64;

impl Write {
    /// Sets the zone, which Postgres must know, and moves the nightly run to 00:05 in it.
    pub(super) async fn set_time_zone(&mut self, name: &str) -> Result<(), MutationError> {
        if !can_set_time_zone(&self.actor) {
            return Err(reject(RejectCode::Forbidden));
        }
        if name.is_empty() || name.len() > ZONE_MAX {
            return Err(reject(RejectCode::Invalid));
        }
        let known = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1) AS "known!""#,
            name
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if !known {
            return Err(reject(RejectCode::Invalid));
        }
        sqlx::query!(
            "UPDATE workspaces SET time_zone = $1 WHERE id = $2",
            name,
            self.workspace.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        sqlx::query!(
            "UPDATE jobs SET run_at = (date_trunc('day', now() AT TIME ZONE $1) \
                                       + interval '1 day 5 minutes') AT TIME ZONE $1 \
             WHERE workspace_id = $2 AND kind = 'nightly'",
            name,
            self.workspace.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        let row = Row::TimeZone(TimeZoneRow {
            name: name.to_owned(),
        });
        self.log_in(None, row, self.workspace.as_uuid()).await
    }
}
