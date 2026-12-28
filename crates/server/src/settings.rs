//! What the app's Settings read and change outside sync. Only a sign-in may: API tokens are for
//! issues.
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use domain::{
    INVITE_DAYS, Permission, UserId, WORKSPACE_LOOKS, WorkspaceId, WorkspaceRole, allowed,
    can_create_workspace, csv_cell, workspace_name, workspace_slug,
};
use protocol::{
    AuditEntry, AuditPage, AuditQuery, EmailChoices, InviteLink, InviteLinkChange, MyWorkspace,
    NewWorkspace, RejectCode, SessionRow,
};
use uuid::Uuid;

use crate::{
    api::ApiError,
    audit::{self, Kind},
    auth,
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
    invite, mail, notices,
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
    let what = "Exported the audit log";
    audit::record(&mut tx, workspace, session.by(), Kind::Private, what).await?;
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

async fn link(tx: &mut Tx) -> Result<InviteLink, ApiError> {
    let domain = invite::link_domain(tx).await?;
    let on = sqlx::query!(
        r#"SELECT invite_code AS "code!",
                  (extract(epoch FROM invite_code_expires_at) * 1000)::bigint AS "expires_ms!"
           FROM workspaces WHERE invite_code IS NOT NULL AND invite_code_expires_at > now()"#
    )
    .fetch_optional(&mut **tx)
    .await?
    .filter(|_| domain.is_some());
    Ok(InviteLink {
        domain,
        expires_ms: on.as_ref().map(|on| on.expires_ms),
        url: on.map(|on| mail::join_link(&on.code)),
    })
}

pub(crate) async fn invite_link(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
) -> Result<Json<InviteLink>, ApiError> {
    let mut tx = db::begin_read(&state.pool, workspace).await?;
    check(&mut tx, &session, Permission::ManageMembers).await?;
    let link = link(&mut tx).await?;
    tx.commit().await?;
    Ok(Json(link))
}

pub(crate) async fn change_invite_link(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
    Json(change): Json<InviteLinkChange>,
) -> Result<Json<InviteLink>, ApiError> {
    let mut tx = db::begin_write(&state.pool, workspace).await?;
    check(&mut tx, &session, Permission::ManageMembers).await?;
    let was = link(&mut tx).await?;
    if was.domain.is_none() && change != InviteLinkChange::Off {
        return Err(ApiError::Invalid("domain: the owner's address is public"));
    }
    let what = match change {
        InviteLinkChange::On => "Turned on the invite link",
        InviteLinkChange::Off => "Turned off the invite link",
        InviteLinkChange::Reset => "Reset the invite link",
    };
    match (change, was.url.is_some()) {
        // Someone turned it off meanwhile: resetting must not turn it on again.
        (InviteLinkChange::Reset, false) => return Err(ApiError::Rejected(RejectCode::Conflict)),
        (InviteLinkChange::Off, _) => {
            sqlx::query!(
                "UPDATE workspaces SET invite_code = NULL, invite_code_expires_at = NULL \
                 WHERE id = $1",
                workspace.as_uuid()
            )
            .execute(&mut *tx)
            .await?;
        }
        (_, on) => {
            let keep = on && change == InviteLinkChange::On;
            sqlx::query!(
                "UPDATE workspaces SET invite_code = CASE WHEN $1 THEN invite_code ELSE $2 END, \
                     invite_code_expires_at = now() + make_interval(days => $3::int) \
                 WHERE id = $4",
                keep,
                invite::new_token()?,
                INVITE_DAYS,
                workspace.as_uuid()
            )
            .execute(&mut *tx)
            .await?;
        }
    }
    audit::record(&mut tx, workspace, session.by(), Kind::Security, what).await?;
    let link = link(&mut tx).await?;
    tx.commit().await?;
    Ok(Json(link))
}

pub(crate) async fn sessions(
    State(state): State<AppState>,
    session: Authenticated,
) -> Result<Json<Vec<SessionRow>>, ApiError> {
    Ok(Json(
        auth::sessions(&state.pool, session.user, session.id).await?,
    ))
}

pub(crate) async fn end_session(
    State(state): State<AppState>,
    session: Authenticated,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    if auth::end_session(&state.pool, &state.hub, session.by(), id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

pub(crate) async fn email_choices(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
) -> Result<Json<EmailChoices>, ApiError> {
    let mut tx = db::begin_read(&state.pool, workspace).await?;
    db::acting(&mut tx, session.user, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)?;
    Ok(Json(notices::choices(&mut tx, session.user).await?))
}

pub(crate) async fn choose_email(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
    Json(choices): Json<EmailChoices>,
) -> Result<StatusCode, ApiError> {
    let mut tx = db::begin_write(&state.pool, workspace).await?;
    db::acting(&mut tx, session.user, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)?;
    notices::choose(&mut tx, workspace, session.user, choices).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn create_workspace(
    State(state): State<AppState>,
    session: Authenticated,
    Json(new): Json<NewWorkspace>,
) -> Result<Json<MyWorkspace>, ApiError> {
    let name = workspace_name(&new.name).map_err(|_| ApiError::Invalid("name"))?;
    if new.look.is_some_and(|look| look >= WORKSPACE_LOOKS) {
        return Err(ApiError::Invalid("look"));
    }
    let id = WorkspaceId::from_uuid(Uuid::now_v7());
    let mut tx = db::begin_write(&state.pool, id).await?;
    if !can_create_workspace(&db::roles_everywhere(&mut tx, session.user).await?) {
        return Err(ApiError::Forbidden);
    }
    let mut slug = workspace_slug(name);
    if !db::create_workspace(&mut tx, id, name, &slug, session.user).await? {
        // Another workspace has it: a tag from the id's random end sets this one apart.
        slug = format!("{slug}-{:06x}", id.as_uuid().as_u128() & 0xff_ffff);
        if !db::create_workspace(&mut tx, id, name, &slug, session.user).await? {
            return Err(DbError::Conflict.into());
        }
    }
    sqlx::query!(
        "UPDATE workspaces SET look = $1 WHERE id = $2",
        new.look.map(i16::from),
        id.as_uuid()
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(MyWorkspace {
        id,
        name: name.to_owned(),
        slug,
        role: WorkspaceRole::Owner,
        picture: None,
        look: new.look,
    }))
}
