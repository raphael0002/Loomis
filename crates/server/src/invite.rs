//! Invitations: made by a member, or asked for through the workspace's invite link. Someone who is in
//! no workspace yet accepts by signing in with the invited address; anyone else on the page the mail
//! links to. Each works once and while it lasts.
use domain::{
    INVITE_DAYS, InvitationId, ProjectId, ProjectRole, RoleId, RoleKind, UserId, WorkspaceId,
    company_domain, invite_email, may_ask_to_join,
};
use protocol::{Change, ProjectMemberRow, Row};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    audit::{self, By, Kind},
    db::{self, DbError, Tx},
    moderation,
    sync::Hub,
};

/// The most invitations of a workspace that wait at once because someone asked through its link.
const ASKED_MAX: i64 = 50;

/// How many invitations a workspace makes in a day.
pub(crate) const INVITES_A_DAY: i64 = 200;
/// How many mails with an invitation one address gets in a day.
const MAILS_A_DAY: i64 = 5;
/// How many people may ask through one link in an hour, whoever they are.
const ASKED_AN_HOUR: i64 = 20;

/// How many invitations members made in the last day.
pub(crate) async fn made_today(tx: &mut Tx) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT count(*) AS "made!" FROM invitations
           WHERE invited_by IS NOT NULL AND created_at > now() - interval '1 day'"#
    )
    .fetch_one(&mut **tx)
    .await?)
}

/// Whether `email` got as many mails today as one address may.
pub(crate) async fn mailed_often(tx: &mut Tx, email: &str) -> Result<bool, DbError> {
    let mails = sqlx::query_scalar!(
        r#"SELECT count(*) AS "mails!" FROM mail_outbox
           WHERE to_email = $1 AND created_at > now() - interval '1 day' AND off_url IS NULL"#,
        email
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(mails >= MAILS_A_DAY)
}

/// `email` as its mailbox is known: many services deliver `ann+anything@` to `ann@`.
fn mailbox(email: &str) -> String {
    match email.rsplit_once('@') {
        Some((local, domain)) => {
            let local = local.split_once('+').map_or(local, |(local, _)| local);
            format!("{local}@{domain}")
        }
        None => email.to_owned(),
    }
}

/// An invitation to make.
pub(crate) struct Invitation<'a> {
    pub(crate) id: InvitationId,
    pub(crate) email: &'a str,
    pub(crate) role: RoleId,
    pub(crate) projects: &'a [ProjectId],
    /// `None` when its person asked for it.
    pub(crate) by: Option<UserId>,
}

/// Stores an invitation and queues its mail; returns the invitations that changed: ones of the
/// address that ran out make room for it. `Conflict` when the address is a member's, even a
/// suspended one's, is already invited, or is banned.
pub(crate) async fn create(
    tx: &mut Tx,
    workspace: WorkspaceId,
    new: &Invitation<'_>,
) -> Result<Vec<InvitationId>, DbError> {
    let known = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM memberships m JOIN users u ON u.id = m.user_id
                          WHERE u.email = $1) AS "known!""#,
        new.email
    )
    .fetch_one(&mut **tx)
    .await?;
    if known || moderation::is_banned(tx, new.email).await? {
        return Err(DbError::Conflict);
    }
    let lapsed = sqlx::query_scalar!(
        "UPDATE invitations SET cancelled_at = now() WHERE email = $1 AND used_at IS NULL \
         AND cancelled_at IS NULL AND expires_at <= now() RETURNING id",
        new.email
    )
    .fetch_all(&mut **tx)
    .await?;
    let token = new_token()?;
    let projects: Vec<Uuid> = new.projects.iter().map(|id| id.as_uuid()).collect();
    sqlx::query!(
        "INSERT INTO invitations (id, workspace_id, email, role_id, projects, invited_by, \
             token_hash, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, now() + make_interval(days => $8::int))",
        new.id.as_uuid(),
        workspace.as_uuid(),
        new.email,
        new.role.as_uuid(),
        &projects,
        new.by.map(UserId::as_uuid),
        crate::auth::hash_token(&token),
        INVITE_DAYS
    )
    .execute(&mut **tx)
    .await?;
    mail(tx, workspace, new.by, new.email, &token).await?;
    let mut changed: Vec<_> = lapsed.into_iter().map(InvitationId::from_uuid).collect();
    changed.push(new.id);
    Ok(changed)
}

/// Queues an invitation's email in its transaction: one that cannot be mailed is not made.
pub(crate) async fn mail(
    tx: &mut Tx,
    workspace: WorkspaceId,
    by: Option<UserId>,
    email: &str,
    token: &str,
) -> Result<(), DbError> {
    let named = sqlx::query!(
        r#"SELECT w.name AS workspace, (SELECT name FROM users WHERE id = $2) AS inviter
           FROM workspaces w WHERE w.id = $1"#,
        workspace.as_uuid(),
        by.map(UserId::as_uuid)
    )
    .fetch_one(&mut **tx)
    .await?;
    let message = crate::mail::invite_message(&crate::mail::Invite {
        workspace: &named.workspace,
        inviter: named.inviter.as_deref(),
        email,
        link: &crate::mail::invite_link(token),
    });
    crate::mail::queue(tx, workspace, email, message, None).await
}

pub(crate) fn new_token() -> Result<String, DbError> {
    crate::auth::new_token().map_err(|_| DbError::Stored("invite token"))
}

/// The address the invite link goes by: that of the workspace's first owner.
async fn owner_email(tx: &mut Tx) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT lower(u.email) AS "email!" FROM memberships m JOIN users u ON u.id = m.user_id
           WHERE m.role = 'owner' AND m.status = 'active' ORDER BY m.created_at, u.id LIMIT 1"#
    )
    .fetch_optional(&mut **tx)
    .await?)
}

/// Whose addresses the transaction's workspace lets ask to join.
pub(crate) async fn link_domain(tx: &mut Tx) -> Result<Option<String>, DbError> {
    let owner = owner_email(tx).await?;
    Ok(owner.and_then(|email| company_domain(&email).map(str::to_owned)))
}

/// The workspace whose invite link has `code`, while it works.
async fn by_code(pool: &PgPool, code: &str) -> Result<Option<WorkspaceId>, DbError> {
    let mut tx = pool.begin().await?;
    // RLS `invite_code` policy: the workspace with this link.
    sqlx::query("SELECT set_config('app.invite_code', $1, true)")
        .bind(code)
        .execute(&mut *tx)
        .await?;
    let found = sqlx::query_scalar!(
        "SELECT id FROM workspaces WHERE invite_code = $1 AND invite_code_expires_at > now()",
        code
    )
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(found.map(WorkspaceId::from_uuid))
}

/// The name and domain of the workspace whose invite link has `code`, while it works.
pub(crate) async fn opened(pool: &PgPool, code: &str) -> Result<Option<(String, String)>, DbError> {
    let Some(workspace) = by_code(pool, code).await? else {
        return Ok(None);
    };
    let mut tx = db::begin_read(pool, workspace).await?;
    let name = db::workspace_row(&mut tx).await?.name;
    let domain = link_domain(&mut tx).await?;
    tx.commit().await?;
    Ok(domain.map(|domain| (name, domain)))
}

/// Invites `email` as a member if the invite link `code` lets it ask. Whether it did is for the
/// workspace to see, never for who asked.
pub(crate) async fn ask(pool: &PgPool, hub: &Hub, code: &str, email: &str) -> Result<(), DbError> {
    let (Ok(email), Some(workspace)) = (invite_email(email), by_code(pool, code).await?) else {
        return Ok(());
    };
    let writer = hub.writer(workspace).await;
    let mut tx = db::begin_write(pool, workspace).await?;
    // Under the lock: the link may have been turned off meanwhile.
    let works = sqlx::query_scalar!(
        r#"SELECT invite_code = $1 AND invite_code_expires_at > now() AS "works" FROM workspaces"#,
        code
    )
    .fetch_one(&mut *tx)
    .await?;
    let owner = owner_email(&mut tx).await?;
    if works != Some(true) || !owner.is_some_and(|owner| may_ask_to_join(&email, &owner)) {
        return Ok(());
    }
    let asked = sqlx::query_scalar!(
        r#"SELECT count(*) AS "asked!" FROM invitations WHERE invited_by IS NULL
           AND used_at IS NULL AND cancelled_at IS NULL AND expires_at > now()"#
    )
    .fetch_one(&mut *tx)
    .await?;
    if asked >= ASKED_MAX {
        tracing::warn!(%workspace, "too many people are asking to join");
        return Ok(());
    }
    let lately = sqlx::query_scalar!(
        r#"SELECT count(*) AS "lately!" FROM invitations
           WHERE invited_by IS NULL AND created_at > now() - interval '1 hour'"#
    )
    .fetch_one(&mut *tx)
    .await?;
    if lately >= ASKED_AN_HOUR {
        tracing::warn!(%workspace, "too many people are asking to join at once");
        return Ok(());
    }
    // Another form of an address that was let go, or already asked, is the same mailbox.
    let known = sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM (
                   SELECT lower(email) AS email FROM workspace_bans
                   UNION ALL
                   SELECT lower(u.email) FROM memberships m JOIN users u ON u.id = m.user_id
                   UNION ALL
                   SELECT email FROM invitations
                   WHERE used_at IS NULL AND cancelled_at IS NULL AND expires_at > now()
               ) k
               WHERE regexp_replace(k.email, '\+[^@]*@', '@') = $1) AS "known!""#,
        mailbox(&email)
    )
    .fetch_one(&mut *tx)
    .await?;
    if known {
        return Ok(());
    }
    let roles = db::role_rows(&mut tx, None).await?;
    let role = (roles.iter())
        .find(|role| role.kind == RoleKind::Member)
        .ok_or(DbError::Stored("built-in roles"))?;
    let new = Invitation {
        id: InvitationId::from_uuid(Uuid::now_v7()),
        email: &email,
        role: role.id,
        projects: &[],
        by: None,
    };
    let invitations = match create(&mut tx, workspace, &new).await {
        // A member, or already invited.
        Err(DbError::Conflict) => return Ok(()),
        made => made?,
    };
    let what = format!("{email} asked to join through the invite link");
    audit::record(&mut tx, workspace, None, Kind::Member, &what).await?;
    let mut changes = Vec::with_capacity(invitations.len());
    for id in invitations {
        for row in db::invitation_rows(&mut tx, Some(id)).await? {
            let row = Row::Invitation(row);
            let sync_id =
                db::log_change(&mut tx, workspace, None, None, &row, id.as_uuid(), "update")
                    .await?;
            changes.push(Change { sync_id, row });
        }
    }
    tx.commit().await?;
    writer.publish(changes);
    Ok(())
}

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

/// The invitation behind a mailed link that still works.
pub(crate) struct Linked {
    pub(crate) workspace: WorkspaceId,
    /// The workspace's.
    pub(crate) name: String,
    pub(crate) email: String,
    /// `None` when they asked for it themself.
    pub(crate) inviter: Option<String>,
    pub(crate) role: String,
    /// How many whole days it lasts.
    pub(crate) days: i32,
}

pub(crate) async fn by_link(pool: &PgPool, token: &str) -> Result<Option<Linked>, DbError> {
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
    let workspace = WorkspaceId::from_uuid(found.workspace_id);
    let mut tx = db::begin_read(pool, workspace).await?;
    let more = sqlx::query!(
        r#"SELECT w.name, r.name AS role, u.name AS "inviter?",
                  extract(day FROM i.expires_at - now())::int AS "days!"
           FROM invitations i
           JOIN workspaces w ON w.id = i.workspace_id
           JOIN roles r ON r.id = i.role_id
           LEFT JOIN users u ON u.id = i.invited_by
           WHERE i.token_hash = $1"#,
        hash
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(Linked {
        workspace,
        name: more.name,
        email: found.email,
        inviter: more.inviter,
        role: more.role,
        days: more.days,
    }))
}

/// The invitation a link opens, marking it opened if it is from before invitations were a table of
/// their own; `None` for an unknown or expired one.
pub(crate) async fn opened_invite(pool: &PgPool, token: &str) -> Result<Option<Linked>, DbError> {
    if let Some(found) = by_link(pool, token).await? {
        return Ok(Some(found));
    }
    let hash = crate::auth::hash_token(token);
    let found = sqlx::query!(
        r#"UPDATE invite_tokens t SET opened_at = COALESCE(opened_at, now()) FROM users u
           WHERE t.token_hash = $1 AND t.expires_at > now() AND u.id = t.user_id
           RETURNING t.workspace_id, u.email, extract(day FROM t.expires_at - now())::int AS "days!""#,
        &hash
    )
    .fetch_optional(pool)
    .await?;
    let Some(found) = found else {
        return Ok(None);
    };
    let workspace = WorkspaceId::from_uuid(found.workspace_id);
    let mut tx = db::begin_read(pool, workspace).await?;
    let name = sqlx::query_scalar!("SELECT name FROM workspaces")
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(Linked {
        workspace,
        name,
        email: found.email,
        inviter: None,
        role: String::from("Member"),
        days: found.days,
    }))
}

/// Whose invitation it is, if they are in a workspace already and so accept it on its page.
pub(crate) async fn joins_here(pool: &PgPool, email: &str) -> Result<Option<UserId>, DbError> {
    let user = sqlx::query_scalar!("SELECT id FROM users WHERE email = $1", email)
        .fetch_optional(pool)
        .await?
        .map(UserId::from_uuid);
    match user {
        Some(user) if !crate::auth::workspaces_of(pool, user).await?.is_empty() => Ok(Some(user)),
        _ => Ok(None),
    }
}

/// Keeps that whoever has the mailbox of the invitation with this link opened it.
pub(crate) async fn prove(
    pool: &PgPool,
    workspace: WorkspaceId,
    token: &str,
) -> Result<(), DbError> {
    let mut tx = db::begin_write(pool, workspace).await?;
    sqlx::query!(
        "UPDATE invitations SET proven_at = now() WHERE token_hash = $1",
        crate::auth::hash_token(token)
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Whether whoever has the mailbox of `email` confirmed it with an invitation that still waits. It
/// counts for an hour: later, somebody else with an account of that address could use it.
pub(crate) async fn proven(pool: &PgPool, email: &str) -> Result<bool, DbError> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT set_config('app.email', $1, true)")
        .bind(email)
        .execute(&mut *tx)
        .await?;
    let proven = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM invitations WHERE email = $1
               AND proven_at > now() - interval '1 hour'
               AND used_at IS NULL AND cancelled_at IS NULL AND expires_at > now()) AS "proven!""#,
        email
    )
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(proven)
}

/// Accepts `linked` for `user`, who proved the address by opening the link mailed to it.
pub(crate) async fn accept_link(
    pool: &PgPool,
    hub: &Hub,
    user: UserId,
    linked: &Linked,
) -> Result<(), DbError> {
    let by = By {
        user,
        session: None,
    };
    accept_in(pool, hub, linked.workspace, by, &linked.email).await
}

/// Accepts every invitation waiting for `email`, whose owner just proved it by signing in.
pub(crate) async fn accept(pool: &PgPool, hub: &Hub, by: By, email: &str) -> Result<(), DbError> {
    for workspace in waiting(pool, email).await? {
        accept_in(pool, hub, WorkspaceId::from_uuid(workspace), by, email).await?;
    }
    Ok(())
}

async fn accept_in(
    pool: &PgPool,
    hub: &Hub,
    workspace: WorkspaceId,
    by: By,
    email: &str,
) -> Result<(), DbError> {
    let writer = hub.writer(workspace).await;
    let mut tx = db::begin_write(pool, workspace).await?;
    let changes = join(&mut tx, workspace, by, email).await?;
    tx.commit().await?;
    writer.publish(changes);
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
             AND NOT EXISTS (SELECT 1 FROM workspace_bans b WHERE b.email = i.email)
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
