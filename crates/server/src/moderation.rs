//! Time outs and bans as they stream, and the end of a ban from the workspace: a time out ends by
//! the clock alone, but someone who was banned has to be let in again.
use domain::{ChannelId, UserId, WorkspaceId};
use protocol::{Change, ChannelBanRow, Row, TimeOutRow, WorkspaceBanRow};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    audit::{self, By, Kind},
    db::{self, DbError, Tx},
    sync::Hub,
};

/// All that holds now, for a snapshot; the caller passes each row through a view.
pub(crate) async fn rows(tx: &mut Tx) -> Result<Vec<Row>, DbError> {
    let time_outs = sqlx::query!(
        r#"SELECT user_id, (extract(epoch FROM until) * 1000)::bigint AS "until_ms!", by_id, reason
           FROM time_outs WHERE until > now()"#
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut rows: Vec<Row> = (time_outs.into_iter())
        .map(|out| {
            Row::TimeOut(TimeOutRow {
                user: UserId::from_uuid(out.user_id),
                until_ms: Some(out.until_ms),
                by: UserId::from_uuid(out.by_id),
                reason: out.reason,
            })
        })
        .collect();
    let bans = channel_bans(tx, None).await?;
    rows.extend(bans.into_iter().map(Row::ChannelBan));
    let bans = workspace_bans(tx, None).await?;
    rows.extend(bans.into_iter().map(Row::WorkspaceBan));
    Ok(rows)
}

/// The bans from channels, or `only` one.
pub(crate) async fn channel_bans(
    tx: &mut Tx,
    only: Option<(ChannelId, UserId)>,
) -> Result<Vec<ChannelBanRow>, DbError> {
    let (channel, user) = only.unzip();
    let found = sqlx::query!(
        r#"SELECT channel_id, user_id, by_id, name, reason,
               (extract(epoch FROM at) * 1000)::bigint AS "at_ms!"
           FROM channel_bans
           WHERE ($1::uuid IS NULL OR channel_id = $1) AND ($2::uuid IS NULL OR user_id = $2)
           ORDER BY at"#,
        channel.map(ChannelId::as_uuid),
        user.map(UserId::as_uuid)
    )
    .fetch_all(&mut **tx)
    .await?;
    let rows = found.into_iter().map(|ban| ChannelBanRow {
        channel: ChannelId::from_uuid(ban.channel_id),
        user: UserId::from_uuid(ban.user_id),
        name: ban.name,
        by: UserId::from_uuid(ban.by_id),
        at_ms: ban.at_ms,
        reason: ban.reason,
        lifted: false,
    });
    Ok(rows.collect())
}

/// The bans from the workspace, or `only` one person's.
pub(crate) async fn workspace_bans(
    tx: &mut Tx,
    only: Option<UserId>,
) -> Result<Vec<WorkspaceBanRow>, DbError> {
    let found = sqlx::query!(
        r#"SELECT user_id, email, by_id, reason, (extract(epoch FROM at) * 1000)::bigint AS "at_ms!",
               (extract(epoch FROM until) * 1000)::bigint AS until_ms
           FROM workspace_bans WHERE $1::uuid IS NULL OR user_id = $1 ORDER BY at"#,
        only.map(UserId::as_uuid)
    )
    .fetch_all(&mut **tx)
    .await?;
    let rows = found.into_iter().map(|ban| WorkspaceBanRow {
        user: UserId::from_uuid(ban.user_id),
        email: ban.email,
        by: UserId::from_uuid(ban.by_id),
        at_ms: ban.at_ms,
        until_ms: ban.until_ms,
        reason: ban.reason,
        lifted: false,
    });
    Ok(rows.collect())
}

/// Whether nobody may be invited at `email` now.
pub(crate) async fn is_banned(tx: &mut Tx, email: &str) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM workspace_bans WHERE email = lower($1)) AS "banned!""#,
        email
    )
    .fetch_one(&mut **tx)
    .await?)
}

/// Ends the ban of `user` from the workspace, and the suspension if that came with it; what
/// changed is empty when there was none. `by` is `None` when its time was up.
pub(crate) async fn lift(
    tx: &mut Tx,
    workspace: WorkspaceId,
    by: Option<By>,
    user: UserId,
) -> Result<Vec<Change>, DbError> {
    let Some(ban) = workspace_bans(tx, Some(user)).await?.pop() else {
        return Ok(Vec::new());
    };
    sqlx::query!(
        "WITH lifted AS (DELETE FROM workspace_bans WHERE user_id = $1 RETURNING suspended) \
         UPDATE memberships SET status = 'active', suspended_reason = '' \
         WHERE user_id = $1 AND (SELECT suspended FROM lifted)",
        user.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    let member = db::member_row(tx, user)
        .await?
        .ok_or(DbError::Stored("member"))?;
    let what = match by {
        Some(_) => format!("Lifted the ban of {} from the workspace", member.name),
        None => format!("The ban of {} from the workspace ended", member.name),
    };
    audit::record(tx, workspace, by, Kind::Member, &what).await?;
    let lifted = WorkspaceBanRow {
        lifted: true,
        ..ban
    };
    let mut changes = Vec::with_capacity(2);
    for row in [Row::Member(member), Row::WorkspaceBan(lifted)] {
        let actor = by.map(|by| by.user);
        let sync_id =
            db::log_change(tx, workspace, None, actor, &row, user.as_uuid(), "update").await?;
        changes.push(Change { sync_id, row });
    }
    Ok(changes)
}

/// Has the bans of `workspace` looked at when one ends at `until_ms`.
pub(crate) async fn look_at(
    tx: &mut Tx,
    workspace: WorkspaceId,
    until_ms: i64,
) -> Result<(), DbError> {
    sqlx::query!(
        "INSERT INTO jobs (id, workspace_id, kind, run_at) \
         VALUES ($1, $2, 'bans', to_timestamp($3::bigint::float8 / 1000)) \
         ON CONFLICT (workspace_id, kind) DO UPDATE \
             SET run_at = least(jobs.run_at, EXCLUDED.run_at)",
        Uuid::now_v7(),
        workspace.as_uuid(),
        until_ms
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Lifts the bans whose time is up and sets when to look again. `hub` tells the open apps.
pub(crate) async fn lift_ended(
    pool: &PgPool,
    hub: Option<&Hub>,
    workspace: WorkspaceId,
) -> Result<(), DbError> {
    let writer = match hub {
        Some(hub) => Some(hub.writer_soon(workspace).await?),
        None => None,
    };
    let mut tx = db::begin_write(pool, workspace).await?;
    let ended = sqlx::query_scalar!("SELECT user_id FROM workspace_bans WHERE until <= now()")
        .fetch_all(&mut *tx)
        .await?;
    let mut changes = Vec::new();
    for user in ended {
        changes.extend(lift(&mut tx, workspace, None, UserId::from_uuid(user)).await?);
    }
    sqlx::query!(
        "UPDATE jobs SET run_at = COALESCE((SELECT min(until) FROM workspace_bans), \
                                           now() + interval '1 day') \
         WHERE workspace_id = $1 AND kind = 'bans'",
        workspace.as_uuid()
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    if let Some(writer) = writer {
        writer.publish(changes);
    }
    Ok(())
}
