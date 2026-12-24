//! Accepting invitations: signing in with the invited address makes its person a member of each
//! workspace that asked for them, once and while the invitation lasts.
use domain::{InvitationId, ProjectId, ProjectRole, WorkspaceId};
use protocol::{Change, ProjectMemberRow, Row};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    audit::{self, By, Kind},
    db::{self, DbError, Tx},
    sync::Hub,
};

/// The workspaces with an invitation `email` can still accept.
pub(crate) async fn waiting(pool: &PgPool, email: &str) -> Result<Vec<Uuid>, DbError> {
    let mut tx = pool.begin().await?;
    // RLS `invitee` policy: this address's own invitations, across workspaces.
    sqlx::query("SELECT set_config('app.email', $1, true)")
        .bind(email)
        .execute(&mut *tx)
        .await?;
    let found = sqlx::query_scalar!(
        "SELECT workspace_id FROM invitations WHERE email = $1 AND used_at IS NULL \
         AND cancelled_at IS NULL AND expires_at > now()",
        email
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(found)
}

/// The workspace's name and the address of the invitation behind a link that still works.
pub(crate) async fn by_link(
    pool: &PgPool,
    token: &str,
) -> Result<Option<(String, String)>, DbError> {
    let hash = crate::auth::hash_token(token);
    let mut tx = pool.begin().await?;
    // RLS `link` policy: the invitation with this link, whatever its workspace.
    sqlx::query("SELECT set_config('app.invite_hash', encode($1, 'hex'), true)")
        .bind(&hash)
        .execute(&mut *tx)
        .await?;
    let found = sqlx::query!(
        "SELECT workspace_id, email FROM invitations WHERE token_hash = $1 AND used_at IS NULL \
         AND cancelled_at IS NULL AND expires_at > now()",
        hash
    )
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    let Some(found) = found else {
        return Ok(None);
    };
    let mut tx = db::begin_read(pool, WorkspaceId::from_uuid(found.workspace_id)).await?;
    let name = sqlx::query_scalar!("SELECT name FROM workspaces")
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some((name, found.email)))
}

/// Accepts every invitation waiting for `email`, whose owner just proved it by signing in.
pub(crate) async fn accept(pool: &PgPool, hub: &Hub, by: By, email: &str) -> Result<(), DbError> {
    for workspace in waiting(pool, email).await? {
        let workspace = WorkspaceId::from_uuid(workspace);
        let writer = hub.writer(workspace).await;
        let mut tx = db::begin_write(pool, workspace).await?;
        let changes = join(&mut tx, workspace, by, email).await?;
        tx.commit().await?;
        writer.publish(changes);
    }
    Ok(())
}

async fn join(
    tx: &mut Tx,
    workspace: WorkspaceId,
    by: By,
    email: &str,
) -> Result<Vec<Change>, DbError> {
    let user = by.user;
    // Under the workspace lock: of two sign-ins at once, one uses the invitation.
    let Some(invitation) = sqlx::query!(
        r#"UPDATE invitations i SET used_at = now() FROM roles r
           WHERE i.email = $1 AND i.used_at IS NULL AND i.cancelled_at IS NULL
             AND i.expires_at > now() AND r.id = i.role_id
           RETURNING i.id, i.role_id, i.projects, r.kind, r.name"#,
        email
    )
    .fetch_optional(&mut **tx)
    .await?
    else {
        return Ok(Vec::new());
    };
    let kind = db::role_kind(&invitation.kind)?;
    // Someone who was a member stays as they are: an old invitation ends no suspension.
    let joined = sqlx::query!(
        "INSERT INTO memberships (workspace_id, user_id, role, role_id) VALUES ($1, $2, $3, $4) \
         ON CONFLICT DO NOTHING",
        workspace.as_uuid(),
        user.as_uuid(),
        db::workspace_role_sql(kind.base()),
        invitation.role_id
    )
    .execute(&mut **tx)
    .await?
    .rows_affected()
        > 0;
    let mut rows = Vec::new();
    let id = InvitationId::from_uuid(invitation.id);
    for row in db::invitation_rows(tx, Some(id)).await? {
        rows.push((None, id.as_uuid(), Row::Invitation(row)));
    }
    if joined {
        for row in db::member_rows(tx, Some(user)).await? {
            rows.push((None, user.as_uuid(), Row::Member(row)));
        }
        let role = ProjectRole::Member;
        let projects = sqlx::query_scalar!(
            "INSERT INTO project_members (project_id, workspace_id, user_id, role) \
             SELECT id, workspace_id, $2, $3 FROM projects WHERE id = ANY($1) \
             ON CONFLICT DO NOTHING RETURNING project_id",
            &invitation.projects,
            user.as_uuid(),
            db::project_role_sql(role)
        )
        .fetch_all(&mut **tx)
        .await?;
        for project in projects.into_iter().map(ProjectId::from_uuid) {
            let row = Row::ProjectMember(ProjectMemberRow {
                project,
                user,
                role: Some(role),
            });
            rows.push((Some(project), user.as_uuid(), row));
        }
        let what = format!("Joined as {}", invitation.name);
        audit::record(tx, workspace, by, Kind::Member, &what).await?;
    }
    let mut changes = Vec::with_capacity(rows.len());
    for (project, entity, row) in rows {
        let sync_id =
            db::log_change(tx, workspace, project, Some(user), &row, entity, "update").await?;
        changes.push(Change { sync_id, row });
    }
    Ok(changes)
}
