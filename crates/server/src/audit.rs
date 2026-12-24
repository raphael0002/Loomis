//! The audit log: who changed access, and who opened private data. Rows are only ever added.
use domain::{UserId, WorkspaceId};
use uuid::Uuid;

use crate::db::{DbError, Tx};

/// Longest entry kept; names and addresses in one are cut to fit.
const WHAT_MAX: usize = 400;

/// What an entry is about; the log is filtered by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Role,
    Member,
    Security,
    SignIn,
}

impl Kind {
    pub(crate) const fn sql(self) -> &'static str {
        match self {
            Self::Role => "role",
            Self::Member => "member",
            Self::Security => "security",
            Self::SignIn => "sign_in",
        }
    }
}

/// Who did something, and the sign-in they did it from.
#[derive(Debug, Clone, Copy)]
pub(crate) struct By {
    pub(crate) user: UserId,
    pub(crate) session: Option<Uuid>,
}

/// Adds an entry in the transaction of what it tells about, so neither happens without the other.
pub(crate) async fn record(
    tx: &mut Tx,
    workspace: WorkspaceId,
    by: By,
    kind: Kind,
    what: &str,
) -> Result<(), DbError> {
    let what: String = what.chars().take(WHAT_MAX).collect();
    sqlx::query!(
        r#"INSERT INTO audit_log (id, workspace_id, actor_id, kind, what, device)
           VALUES ($1, $2, $3, $4, $5,
                   COALESCE((SELECT left(device_name, 100) FROM sessions WHERE id = $6), ''))"#,
        Uuid::now_v7(),
        workspace.as_uuid(),
        by.user.as_uuid(),
        kind.sql(),
        what,
        by.session
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}
