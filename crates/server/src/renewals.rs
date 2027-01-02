//! Subscriptions as they are read, and the job that reminds people each morning of what renews.
use std::collections::{HashMap, hash_map::Entry};

use domain::{
    Actor, Cadence, CadenceUnit, Day, MAIL_AFTER_MINUTES, NotificationId, ProjectId,
    RENEWAL_REMINDERS, SubscriptionId, SubscriptionKind, SubscriptionState, Target, UserId,
    WorkspaceId, renewal_hearers, renewal_reminder,
};
use protocol::{Change, RenewalNoticeRow, Row, SubscriptionRow};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    db::{self, DbError, Tx},
    mutate::visibility_only,
    notices,
    sync::Hub,
};

/// The hour of the workspace's day at which people are reminded.
const HOUR: i32 = 9;

pub(crate) const fn kind_sql(kind: SubscriptionKind) -> &'static str {
    match kind {
        SubscriptionKind::Domain => "domain",
        SubscriptionKind::Hosting => "hosting",
        SubscriptionKind::Media => "media",
        SubscriptionKind::Email => "email",
        SubscriptionKind::Software => "software",
        SubscriptionKind::Other => "other",
    }
}

fn kind(stored: &str) -> Result<SubscriptionKind, DbError> {
    (SubscriptionKind::ALL.into_iter())
        .find(|&kind| kind_sql(kind) == stored)
        .ok_or(DbError::Stored("subscription kind"))
}

pub(crate) const fn state_sql(state: SubscriptionState) -> &'static str {
    match state {
        SubscriptionState::Active => "active",
        SubscriptionState::Paused => "paused",
        SubscriptionState::Cancelled => "cancelled",
    }
}

fn state(stored: &str) -> Result<SubscriptionState, DbError> {
    match stored {
        "active" => Ok(SubscriptionState::Active),
        "paused" => Ok(SubscriptionState::Paused),
        "cancelled" => Ok(SubscriptionState::Cancelled),
        _ => Err(DbError::Stored("subscription state")),
    }
}

pub(crate) const fn unit_sql(unit: CadenceUnit) -> &'static str {
    match unit {
        CadenceUnit::Week => "week",
        CadenceUnit::Month => "month",
        CadenceUnit::Year => "year",
        // Refused before it gets here; the table would refuse it too.
        CadenceUnit::Unknown => "unknown",
    }
}

fn unit(stored: &str) -> Result<CadenceUnit, DbError> {
    match stored {
        "week" => Ok(CadenceUnit::Week),
        "month" => Ok(CadenceUnit::Month),
        "year" => Ok(CadenceUnit::Year),
        _ => Err(DbError::Stored("subscription unit")),
    }
}

/// Every subscription of the workspace, archived ones too, or `only` one.
pub(crate) async fn rows(
    tx: &mut Tx,
    only: Option<SubscriptionId>,
) -> Result<Vec<SubscriptionRow>, DbError> {
    let found = sqlx::query!(
        r#"SELECT id, project_id, name, provider, kind, amount, currency::text AS "currency!",
               every, unit, started_on - DATE '1970-01-01' AS started,
               next_on - DATE '1970-01-01' AS "next!", anchor,
               renewed_on - DATE '1970-01-01' AS renewed, auto, state, url, note, person_id,
               archived_at IS NOT NULL AS "archived!"
           FROM subscriptions WHERE $1::uuid IS NULL OR id = $1 ORDER BY next_on, created_at"#,
        only.map(SubscriptionId::as_uuid)
    )
    .fetch_all(&mut **tx)
    .await?;
    let rows = found.into_iter().map(|row| {
        Ok(SubscriptionRow {
            id: SubscriptionId::from_uuid(row.id),
            project: ProjectId::from_uuid(row.project_id),
            name: row.name,
            provider: row.provider,
            kind: kind(&row.kind)?,
            amount_minor: row.amount,
            currency: row.currency,
            cadence: Cadence {
                every: u16::try_from(row.every).map_err(|_| DbError::Stored("cadence"))?,
                unit: unit(&row.unit)?,
            },
            started: row.started.map(Day::from_days),
            next: Day::from_days(row.next),
            anchor: u8::try_from(row.anchor).map_err(|_| DbError::Stored("anchor"))?,
            renewed: row.renewed.map(Day::from_days),
            auto: row.auto,
            state: state(&row.state)?,
            url: row.url,
            note: row.note,
            person: row.person_id.map(UserId::from_uuid),
            archived: row.archived,
        })
    });
    rows.collect()
}

/// `user`'s reminders, the newest first, or `only` some of them.
pub(crate) async fn notice_rows(
    tx: &mut Tx,
    user: UserId,
    only: Option<&[Uuid]>,
) -> Result<Vec<RenewalNoticeRow>, DbError> {
    let found = sqlx::query!(
        r#"SELECT n.id, n.subscription_id AS "subscription_id!", s.project_id,
               n.renews_on - DATE '1970-01-01' AS "due!", n.days_before AS "before!",
               n.read_at IS NOT NULL AS "read!",
               (extract(epoch FROM n.created_at) * 1000)::bigint AS "created_ms!"
           FROM notifications n JOIN subscriptions s ON s.id = n.subscription_id
           WHERE n.user_id = $1 AND ($2::uuid[] IS NULL OR n.id = ANY($2))
           ORDER BY n.created_at DESC LIMIT $3"#,
        user.as_uuid(),
        only,
        i64::try_from(domain::INBOX_MAX).unwrap_or(i64::MAX)
    )
    .fetch_all(&mut **tx)
    .await?;
    let rows = found.into_iter().map(|notice| {
        Ok(RenewalNoticeRow {
            id: NotificationId::from_uuid(notice.id),
            user,
            subscription: SubscriptionId::from_uuid(notice.subscription_id),
            project: ProjectId::from_uuid(notice.project_id),
            due: Day::from_days(notice.due),
            before: u8::try_from(notice.before).map_err(|_| DbError::Stored("reminder"))?,
            created_ms: notice.created_ms,
            read: notice.read,
        })
    });
    rows.collect()
}

/// Has the job look each morning at nine where the workspace is. One that waits keeps its time,
/// unless it ran just now and comes back `again`.
pub(crate) async fn look(tx: &mut Tx, workspace: WorkspaceId, again: bool) -> Result<(), DbError> {
    sqlx::query!(
        "INSERT INTO jobs (id, workspace_id, kind, run_at) \
         SELECT $1, w.id, 'renewals', \
             (date_trunc('day', now() AT TIME ZONE w.time_zone - make_interval(hours => $3)) \
              + make_interval(days => 1, hours => $3)) AT TIME ZONE w.time_zone \
         FROM workspaces w WHERE w.id = $2 \
         ON CONFLICT (workspace_id, kind) DO UPDATE \
             SET run_at = CASE WHEN $4 THEN EXCLUDED.run_at ELSE jobs.run_at END",
        Uuid::now_v7(),
        workspace.as_uuid(),
        HOUR,
        again
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Reminds of what renews soon, then comes back the next morning. `hub` tells the open apps.
pub(crate) async fn run_due(
    pool: &PgPool,
    hub: Option<&Hub>,
    workspace: WorkspaceId,
) -> Result<(), DbError> {
    let writer = match hub {
        Some(hub) => Some(hub.writer_soon(workspace).await?),
        None => None,
    };
    let mut tx = db::begin_write(pool, workspace).await?;
    let changes = remind(&mut tx, workspace).await?;
    look(&mut tx, workspace, true).await?;
    tx.commit().await?;
    if let Some(writer) = writer {
        writer.publish(changes);
    }
    Ok(())
}

/// Puts each reminder that is due in the Inbox of whoever it goes to, unless they had it.
async fn remind(tx: &mut Tx, workspace: WorkspaceId) -> Result<Vec<Change>, DbError> {
    let first = RENEWAL_REMINDERS.into_iter().max().unwrap_or_default();
    let due = sqlx::query!(
        r#"SELECT s.id, s.project_id, s.person_id, p.visibility,
               s.next_on - DATE '1970-01-01' AS "next!", s.every, s.unit,
               (now() AT TIME ZONE w.time_zone)::date - DATE '1970-01-01' AS "today!"
           FROM subscriptions s JOIN projects p ON p.id = s.project_id
               JOIN workspaces w ON w.id = s.workspace_id
           WHERE s.archived_at IS NULL AND s.state = 'active' AND p.archived_at IS NULL
             AND s.next_on <= (now() AT TIME ZONE w.time_zone)::date + $1::integer
           ORDER BY s.next_on, s.id"#,
        i32::from(first)
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut changes = Vec::new();
    let mut people = HashMap::new();
    for paid in due {
        let next = Day::from_days(paid.next);
        let cadence = Cadence {
            every: u16::try_from(paid.every)
                .map_err(|_| DbError::Stored("subscription cadence"))?,
            unit: unit(&paid.unit)?,
        };
        let Some(before) = renewal_reminder(next, Day::from_days(paid.today), cadence) else {
            continue;
        };
        let project = ProjectId::from_uuid(paid.project_id);
        let people = match people.entry(project) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => {
                let target = visibility_only(db::visibility(&paid.visibility)?);
                new.insert(people_in(tx, project, target).await?)
            }
        };
        let responsible = paid.person_id.map(UserId::from_uuid);
        for user in renewal_hearers(responsible, people) {
            let about = (SubscriptionId::from_uuid(paid.id), next, before);
            for row in add(tx, workspace, user, about).await? {
                let id = row.id.as_uuid();
                let row = Row::RenewalNotice(row);
                let sync_id =
                    db::log_change(tx, workspace, Some(project), None, &row, id, "insert").await?;
                changes.push(Change { sync_id, row });
            }
        }
    }
    if !changes.is_empty() {
        notices::mail_later(tx, workspace).await?;
    }
    Ok(changes)
}

/// The active members as they are in `project`.
/// ponytail: one read per member, and only for projects with something due; join the roles if
/// companies here reach thousands.
async fn people_in(
    tx: &mut Tx,
    project: ProjectId,
    target: Target,
) -> Result<Vec<(Actor, Target)>, DbError> {
    let members = sqlx::query!(
        r#"SELECT m.user_id, pm.role AS "role?" FROM memberships m
           LEFT JOIN project_members pm ON pm.user_id = m.user_id AND pm.project_id = $1
           WHERE m.status = 'active' ORDER BY m.user_id"#,
        project.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut people = Vec::new();
    for member in members {
        if let Some((actor, _)) = db::actor(tx, UserId::from_uuid(member.user_id)).await? {
            let project_role = member.role.as_deref().map(db::project_role).transpose()?;
            let actor = Actor {
                project_role,
                ..actor
            };
            people.push((actor, target));
        }
    }
    Ok(people)
}

/// The new notice, or none for whoever had this one.
async fn add(
    tx: &mut Tx,
    workspace: WorkspaceId,
    user: UserId,
    (subscription, due, before): (SubscriptionId, Day, u8),
) -> Result<Vec<RenewalNoticeRow>, DbError> {
    let made = sqlx::query_scalar!(
        "INSERT INTO notifications (id, workspace_id, user_id, kind, subscription_id, renews_on, \
             days_before, mail_at) \
         VALUES ($1, $2, $3, 'renewal', $4, DATE '1970-01-01' + $5::integer, $6, \
             now() + make_interval(mins => $7)) \
         ON CONFLICT DO NOTHING RETURNING id",
        Uuid::now_v7(),
        workspace.as_uuid(),
        user.as_uuid(),
        subscription.as_uuid(),
        due.days(),
        i16::from(before),
        MAIL_AFTER_MINUTES
    )
    .fetch_all(&mut **tx)
    .await?;
    notice_rows(tx, user, Some(&made)).await
}
