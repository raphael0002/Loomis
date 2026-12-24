//! The audit log: who changed access, and who opened private data. Rows are only ever added.
use domain::{UserId, WorkspaceId};
pub(crate) use protocol::AuditKind as Kind;
use uuid::Uuid;

use crate::db::{DbError, Tx};

/// Longest entry kept; names and addresses in one are cut to fit.
const WHAT_MAX: usize = 400;

/// Who did something, and the sign-in they did it from.
#[derive(Debug, Clone, Copy)]
pub(crate) struct By {
    pub(crate) user: UserId,
    pub(crate) session: Option<Uuid>,
}

/// Adds an entry in the transaction of what it tells about, so neither happens without the other.
/// `by` is `None` when nobody signed in did it.
pub(crate) async fn record(
    tx: &mut Tx,
    workspace: WorkspaceId,
    by: impl Into<Option<By>>,
    kind: Kind,
    what: &str,
) -> Result<(), DbError> {
    let by = by.into();
    let what: String = what.chars().take(WHAT_MAX).collect();
    sqlx::query!(
        r#"INSERT INTO audit_log (id, workspace_id, actor_id, kind, what, device)
           VALUES ($1, $2, $3, $4, $5,
                   COALESCE((SELECT left(device_name, 100) FROM sessions WHERE id = $6), ''))"#,
        Uuid::now_v7(),
        workspace.as_uuid(),
        by.map(|by| by.user.as_uuid()),
        kind.name(),
        what,
        by.and_then(|by| by.session)
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}
