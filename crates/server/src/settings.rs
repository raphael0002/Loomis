//! What the app's Settings read and change outside sync. Only a sign-in may: API tokens are for
//! issues.
use axum::{
    Json,
    extract::{Path, Query, State},
    http::header,
    response::IntoResponse,
};
use domain::{Permission, UserId, WorkspaceId, allowed, csv_cell};
use protocol::{AuditEntry, AuditPage, AuditQuery};

use crate::{
    api::ApiError,
    audit::{self, By, Kind},
    db::{self, Tx},
    http::{AppState, Authenticated},
};

const AUDIT_PAGE: usize = 50;
/// Longest text the audit log is searched for.
const SEARCH_MAX: usize = 100;

/// Refuses who may not open the transaction's workspace, or whose role lacks `permission`.
async fn check(
    tx: &mut Tx,
    session: &Authenticated,
    permission: Permission,
) -> Result<(), ApiError> {
    let (actor, _) = db::acting(tx, session.user, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)?;
    if allowed(&actor, permission) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

pub(crate) async fn audit_page(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
    Query(query): Query<AuditQuery>,
) -> Result<Json<AuditPage>, ApiError> {
    let mut tx = db::begin_read(&state.pool, workspace).await?;
    check(&mut tx, &session, Permission::ReadAudit).await?;
    let kinds: Option<Vec<String>> = query.kind.map(|kind| {
        let sign_ins = (kind == Kind::Security).then_some(Kind::SignIn);
        let kinds = [Some(kind), sign_ins];
        (kinds.into_iter().flatten())
            .map(|kind| kind.name().to_owned())
            .collect()
    });
    let search: String = (query.q.unwrap_or_default().trim().chars())
        .take(SEARCH_MAX)
        .collect();
    let mut found = sqlx::query!(
        r#"SELECT a.id, (extract(epoch FROM a.at) * 1000)::bigint AS "at_ms!", a.actor_id,
                  a.kind, a.what, a.device
           FROM audit_log a LEFT JOIN users u ON u.id = a.actor_id
           WHERE ($1::text[] IS NULL OR a.kind = ANY($1))
             AND strpos(lower(a.what || ' ' || COALESCE(u.name, '')), lower($2)) > 0
             AND ($3::uuid IS NULL
                  OR (a.at, a.id) < (SELECT at, id FROM audit_log WHERE id = $3))
           ORDER BY a.at DESC, a.id DESC LIMIT $4"#,
        kinds.as_deref(),
        search,
        query.before,
        i64::try_from(AUDIT_PAGE + 1).unwrap_or(i64::MAX)
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let more = found.len() > AUDIT_PAGE;
    found.truncate(AUDIT_PAGE);
    let entries = (found.into_iter())
        .map(|entry| AuditEntry {
            id: entry.id,
            at_ms: entry.at_ms,
            actor: entry.actor_id.map(UserId::from_uuid),
            kind: kind(&entry.kind),
            what: entry.what,
            device: entry.device,
        })
        .collect();
    Ok(Json(AuditPage { entries, more }))
}

fn kind(stored: &str) -> Kind {
    [
        Kind::Role,
        Kind::Member,
        Kind::Security,
        Kind::Private,
        Kind::SignIn,
    ]
    .into_iter()
    .find(|kind| kind.name() == stored)
    .unwrap_or(Kind::Unknown)
}

/// The whole log as a spreadsheet. Taking it out is an entry of its own, in one transaction with
/// the reading.
pub(crate) async fn audit_export(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
) -> Result<impl IntoResponse, ApiError> {
    let mut tx = db::begin_write(&state.pool, workspace).await?;
    check(&mut tx, &session, Permission::ReadAudit).await?;
    // ponytail: the log is built in memory, under the workspace's write lock; stream it in pages
    // when a log reaches hundreds of thousands of entries.
    let entries = sqlx::query!(
        r#"SELECT to_char(a.at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS') AS "at!",
                  COALESCE(u.name, '') AS "name!", COALESCE(u.email, '') AS "email!",
                  a.kind, a.what, a.device
           FROM audit_log a LEFT JOIN users u ON u.id = a.actor_id
           ORDER BY a.at DESC, a.id DESC"#
    )
    .fetch_all(&mut *tx)
    .await?;
    let by = By {
        user: session.user,
        session: Some(session.id),
    };
    let what = "Exported the audit log";
    audit::record(&mut tx, workspace, by, Kind::Private, what).await?;
    tx.commit().await?;
    let mut csv = "time_utc,name,email,kind,what,device\r\n".to_owned();
    for entry in entries {
        let cells = [
            &entry.at,
            &entry.name,
            &entry.email,
            &entry.kind,
            &entry.what,
            &entry.device,
        ];
        csv.push_str(&cells.map(|cell| csv_cell(cell)).join(","));
        csv.push_str("\r\n");
    }
    let headers = [
        (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
        (
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"audit-log.csv\"",
        ),
        (header::CACHE_CONTROL, "private, no-store"),
    ];
    Ok((headers, csv))
}
