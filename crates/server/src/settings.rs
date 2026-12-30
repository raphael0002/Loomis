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
    AuditCount, AuditEntry, AuditPage, AuditQuery, EmailChoices, InviteLink, InviteLinkChange,
    MyWorkspace, NewWorkspace, Provider, RejectCode, SessionRow,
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

/// How many entries a page of the audit log holds, and the most that may be asked for.
const AUDIT_PAGE: u16 = 50;
const AUDIT_PAGE_MAX: u16 = 100;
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
    let (kinds, search) = asked(&query);
    let person = query.person.map(UserId::as_uuid);
    let size = query.limit.unwrap_or(AUDIT_PAGE).clamp(1, AUDIT_PAGE_MAX);
    let mut found = sqlx::query!(
        r#"SELECT id AS "id!", (extract(epoch FROM at) * 1000)::bigint AS "at_ms!", actor_id,
                  kind AS "kind!", what AS "what!", device AS "device!", host(ip) AS ip,
                  app AS "app!", provider, session_id
           FROM audit_found($1, $2, $3, $4, $5, $6)
           WHERE ($7::uuid IS NULL OR (at, id) < (SELECT at, id FROM audit_log WHERE id = $7))
             AND ($8::uuid IS NULL OR (at, id) <= (SELECT at, id FROM audit_log WHERE id = $8))
           ORDER BY at DESC, id DESC LIMIT $9 OFFSET $10"#,
        kinds.as_deref(),
        search,
        person,
        query.from_ms,
        query.until_ms,
        query.ip,
        query.before,
        query.upto,
        i64::from(size) + 1,
        i64::from(query.skip.unwrap_or(0))
    )
    .fetch_all(&mut *tx)
    .await?;
    // How many of each kind the other filters leave.
    // ponytail: reads all of them; keep daily counts when a log reaches millions of entries.
    let counts = if query.before.is_none() {
        sqlx::query!(
            r#"SELECT kind AS "kind!", count(*) AS "count!"
               FROM audit_found(NULL, $1, $2, $3, $4, $5)
               WHERE $6::uuid IS NULL OR (at, id) <= (SELECT at, id FROM audit_log WHERE id = $6)
               GROUP BY kind"#,
            search,
            person,
            query.from_ms,
            query.until_ms,
            query.ip,
            query.upto
        )
        .fetch_all(&mut *tx)
        .await?
    } else {
        Vec::new()
    };
    tx.commit().await?;
    let more = found.len() > usize::from(size);
    found.truncate(usize::from(size));
    let entries = (found.into_iter())
        .map(|entry| AuditEntry {
            id: entry.id,
            at_ms: entry.at_ms,
            actor: entry.actor_id.map(UserId::from_uuid),
            kind: kind(&entry.kind),
            what: entry.what,
            device: entry.device,
            app: entry.app,
            ip: entry.ip,
            provider: entry.provider.as_deref().and_then(provider),
            session: entry.session_id,
        })
        .collect();
    let counts = (counts.into_iter())
        .map(|found| AuditCount {
            kind: kind(&found.kind),
            count: found.count,
        })
        .collect();
    Ok(Json(AuditPage {
        entries,
        more,
        counts,
    }))
}

/// The kinds and the text that `query` asks for.
fn asked(query: &AuditQuery) -> (Option<Vec<String>>, String) {
    let kinds = query.kind.map(|kind| {
        let sign_ins = (kind == Kind::Security).then_some(Kind::SignIn);
        let kinds = [Some(kind), sign_ins].into_iter().flatten();
        kinds.map(|kind| kind.name().to_owned()).collect()
    });
    let typed = query.q.as_deref().unwrap_or_default().trim();
    (kinds, typed.chars().take(SEARCH_MAX).collect())
}

fn provider(stored: &str) -> Option<Provider> {
    [Provider::Google, Provider::Microsoft, Provider::GitHub]
        .into_iter()
        .find(|provider| db::provider_sql(*provider) == stored)
}

fn kind(stored: &str) -> Kind {
    [
        Kind::Role,
        Kind::Member,
        Kind::Security,
        Kind::Private,
        Kind::SignIn,
        Kind::Work,
    ]
    .into_iter()
    .find(|kind| kind.name() == stored)
    .unwrap_or(Kind::Unknown)
}

/// The entries `query` asks for, or all, as a spreadsheet. Taking it out is an entry of its own,
/// in one transaction with
/// the reading.
pub(crate) async fn audit_export(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
    Query(query): Query<AuditQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let mut tx = db::begin_write(&state.pool, workspace).await?;
    check(&mut tx, &session, Permission::ReadAudit).await?;
    let (kinds, search) = asked(&query);
    // ponytail: the log is built in memory, under the workspace's write lock; stream it in pages
    // when a log reaches hundreds of thousands of entries.
    let entries = sqlx::query!(
        r#"SELECT to_char(a.at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS') AS "at!",
                  COALESCE(u.name, '') AS "name!", COALESCE(u.email, '') AS "email!",
                  a.kind AS "kind!", a.what AS "what!", a.device AS "device!",
                  COALESCE(host(a.ip), '') AS "ip!", a.app AS "app!",
                  COALESCE(a.provider, '') AS "provider!"
           FROM audit_found($1, $2, $3, $4, $5, $6) a LEFT JOIN users u ON u.id = a.actor_id
           ORDER BY a.at DESC, a.id DESC"#,
        kinds.as_deref(),
        search,
        query.person.map(UserId::as_uuid),
        query.from_ms,
        query.until_ms,
        query.ip
    )
    .fetch_all(&mut *tx)
    .await?;
    let what = if query == AuditQuery::default() {
        "Exported the audit log"
    } else {
        "Exported a part of the audit log"
    };
    audit::record(&mut tx, workspace, session.by(), Kind::Private, what).await?;
    tx.commit().await?;
    let mut csv = "time_utc,name,email,kind,what,device,ip,app,signed_in_with\r\n".to_owned();
    for entry in entries {
        let cells = [
            &entry.at,
            &entry.name,
            &entry.email,
            &entry.kind,
            &entry.what,
            &entry.device,
            &entry.ip,
            &entry.app,
            &entry.provider,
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
