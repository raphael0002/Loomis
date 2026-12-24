//! Workspace-wide settings anyone in it streams: its name, who may sign in to it, and the time
//! zone its days are counted in.
use domain::{can_keep_only, can_run_workspace, valid_idle_days, workspace_name};
use protocol::{Provider, RejectCode, Row, TimeZoneRow};

use super::{MutationError, Write, reject};
use crate::{audit::Kind, db};

/// Longest zone name stored; the IANA database's longest is 32.
const ZONE_MAX: usize = 64;

impl Write {
    pub(super) async fn rename_workspace(&mut self, name: &str) -> Result<(), MutationError> {
        if !can_run_workspace(&self.actor) {
            return Err(reject(RejectCode::Forbidden));
        }
        let name = workspace_name(name).map_err(|_| reject(RejectCode::Invalid))?;
        sqlx::query!(
            "UPDATE workspaces SET name = $1 WHERE id = $2",
            name,
            self.workspace.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        let what = format!("Renamed the workspace to {name}");
        self.audit(Kind::Security, &what).await?;
        self.log_workspace().await
    }

    /// Who may sign in to the workspace. Open connections it no longer allows close as they
    /// receive the row.
    pub(super) async fn set_security(
        &mut self,
        idle_days: Option<u16>,
        mut providers: Vec<Provider>,
    ) -> Result<(), MutationError> {
        if !can_run_workspace(&self.actor) {
            return Err(reject(RejectCode::Forbidden));
        }
        providers.sort_unstable();
        providers.dedup();
        let used = sqlx::query_scalar!("SELECT provider FROM sessions WHERE id = $1", self.session)
            .fetch_optional(&mut *self.tx)
            .await?
            .flatten()
            .map(|used| db::provider(&used))
            .transpose()?;
        if !valid_idle_days(idle_days) || !can_keep_only(&providers, used.as_ref()) {
            return Err(reject(RejectCode::Invalid));
        }
        let was = db::workspace_row(&mut self.tx).await?;
        let stored: Vec<String> = (providers.iter())
            .map(|&provider| db::provider_sql(provider).to_owned())
            .collect();
        if was.providers.iter().any(|kept| !providers.contains(kept)) {
            self.keeps_a_way_in(used, &stored).await?;
        }
        sqlx::query!(
            "UPDATE workspaces SET idle_days = $1::int, providers = $2 WHERE id = $3",
            idle_days.map(i32::from),
            &stored,
            self.workspace.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        if was.idle_days != idle_days {
            let what = match idle_days {
                Some(1) => "Set sign-ins to end after 1 day without use".to_owned(),
                Some(days) => format!("Set sign-ins to end after {days} days without use"),
                None => "Set sign-ins not to end without use".to_owned(),
            };
            self.audit(Kind::Security, &what).await?;
        }
        if was.providers != providers {
            let names: Vec<_> = providers.iter().map(|provider| provider.name()).collect();
            let what = format!("Set sign-in methods to {}", names.join(", "));
            self.audit(Kind::Security, &what).await?;
        }
        self.log_workspace().await
    }

    /// Refuses to turn a method off when the actor's own is not known (a sign-in from before it was
    /// kept), or when an owner has no other.
    async fn keeps_a_way_in(
        &mut self,
        used: Option<Provider>,
        methods: &[String],
    ) -> Result<(), MutationError> {
        if used.is_none() {
            return Err(reject(RejectCode::NotFound));
        }
        let locked_out = sqlx::query_scalar!(
            r#"SELECT EXISTS (
                   SELECT 1 FROM memberships m JOIN identities i ON i.user_id = m.user_id
                   WHERE m.role = 'owner' AND m.status = 'active'
                   GROUP BY m.user_id HAVING NOT bool_or(i.provider = ANY($1))
               ) AS "locked_out!""#,
            methods
        )
        .fetch_one(&mut *self.tx)
        .await?;
        if locked_out {
            return Err(reject(RejectCode::Conflict));
        }
        Ok(())
    }

    async fn log_workspace(&mut self) -> Result<(), MutationError> {
        let row = Row::Workspace(db::workspace_row(&mut self.tx).await?);
        self.log_in(None, row, self.workspace.as_uuid()).await
    }

    /// Sets the zone, which Postgres must know, and moves the nightly run to 00:05 in it.
    pub(super) async fn set_time_zone(&mut self, name: &str) -> Result<(), MutationError> {
        if !can_run_workspace(&self.actor) {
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
