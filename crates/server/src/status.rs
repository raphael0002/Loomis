//! What is stored of people's statuses (ADR 0015): what each set theirs to and when they were last
//! here. It has no change log row, as that log goes to everyone's device.
use std::{collections::HashMap, convert::Infallible, sync::Arc, time::Duration};

use domain::{Choice, ChosenStatus, UserId, WorkspaceId};
use sqlx::PgPool;
use tokio::time::MissedTickBehavior;
use uuid::Uuid;

use crate::{
    auth,
    db::{self, DbError},
    mail,
    presence::Person,
    sync::Hub,
};

/// How often changed statuses go out together: others see one within a second, and many people
/// coming back at once are a few messages.
const TELL_EVERY: Duration = Duration::from_millis(500);

const fn choice_name(choice: Choice) -> &'static str {
    match choice {
        Choice::Automatic => "automatic",
        Choice::Away => "away",
        Choice::DoNotDisturb => "do_not_disturb",
        Choice::AppearOffline => "appear_offline",
    }
}

/// The table allows no other names.
fn choice(name: &str) -> Choice {
    match name {
        "away" => Choice::Away,
        "do_not_disturb" => Choice::DoNotDisturb,
        "appear_offline" => Choice::AppearOffline,
        _ => Choice::Automatic,
    }
}

pub(crate) async fn load(
    pool: &PgPool,
    workspace: WorkspaceId,
) -> Result<HashMap<UserId, Person>, DbError> {
    let mut tx = db::begin_read(pool, workspace).await?;
    let rows = sqlx::query!(
        r#"SELECT user_id, choice, note, hides_last_seen,
               (extract(epoch FROM until) * 1000)::bigint AS until_ms,
               (extract(epoch FROM note_until) * 1000)::bigint AS note_until_ms,
               (extract(epoch FROM last_seen) * 1000)::bigint AS last_seen_ms,
               outward_note, outward_hides_last_seen,
               (extract(epoch FROM outward_note_until) * 1000)::bigint AS outward_note_until_ms
           FROM member_status"#
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let now = mail::now_ms();
    let people = rows.into_iter().map(|row| {
        let chosen = ChosenStatus {
            choice: choice(&row.choice),
            until_ms: row.until_ms,
            text: row.note,
            text_until_ms: row.note_until_ms,
            hides_last_seen: row.hides_last_seen,
        };
        let outward = ChosenStatus {
            text: row.outward_note,
            text_until_ms: row.outward_note_until_ms,
            hides_last_seen: row.outward_hides_last_seen,
            ..ChosenStatus::default()
        };
        let person = Person {
            outward: chosen.outward(outward, now),
            chosen,
            last_seen_ms: row.last_seen_ms,
        };
        (UserId::from_uuid(row.user_id), person)
    });
    Ok(people.collect())
}

/// Stores what `user` set, what others may see of it, and with it `last_seen_ms` when they are to be seen as gone since then.
pub(crate) async fn store(
    pool: &PgPool,
    workspace: WorkspaceId,
    user: UserId,
    chosen: &ChosenStatus,
    outward: &ChosenStatus,
    last_seen_ms: Option<i64>,
) -> Result<(), DbError> {
    let mut tx = db::begin_job(pool, workspace).await?;
    sqlx::query!(
        "INSERT INTO member_status (workspace_id, user_id, choice, until, note, note_until, \
             hides_last_seen, last_seen, outward_note, outward_note_until, \
             outward_hides_last_seen) \
         VALUES ($1, $2, $3, to_timestamp($4::bigint / 1000.0), $5, \
                 to_timestamp($6::bigint / 1000.0), $7, to_timestamp($8::bigint / 1000.0), $9, \
                 to_timestamp($10::bigint / 1000.0), $11) \
         ON CONFLICT (workspace_id, user_id) DO UPDATE \
         SET choice = EXCLUDED.choice, until = EXCLUDED.until, note = EXCLUDED.note, \
             note_until = EXCLUDED.note_until, hides_last_seen = EXCLUDED.hides_last_seen, \
             last_seen = coalesce(EXCLUDED.last_seen, member_status.last_seen), \
             outward_note = EXCLUDED.outward_note, \
             outward_note_until = EXCLUDED.outward_note_until, \
             outward_hides_last_seen = EXCLUDED.outward_hides_last_seen",
        workspace.as_uuid(),
        user.as_uuid(),
        choice_name(chosen.choice),
        chosen.until_ms,
        chosen.text,
        chosen.text_until_ms,
        chosen.hides_last_seen,
        last_seen_ms,
        outward.text,
        outward.text_until_ms,
        outward.hides_last_seen
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Sets `user`'s status: one person is one in all their workspaces, so that nothing disturbs them
/// from another one either. They did so at `set_ms`; a newer choice of theirs stands.
pub(crate) async fn choose(
    pool: &PgPool,
    hub: &Hub,
    here: WorkspaceId,
    user: UserId,
    chosen: ChosenStatus,
    set_ms: i64,
) -> Result<(), DbError> {
    if !hub.takes_status(user, set_ms) {
        return Ok(());
    }
    hub.choose(pool, here, user, chosen.clone()).await?;
    for workspace in auth::workspaces_of(pool, user).await? {
        if workspace != here {
            hub.choose(pool, workspace, user, chosen.clone()).await?;
        }
    }
    Ok(())
}

/// Whoever is new in `here` comes with the status they have in their other workspaces.
pub(crate) async fn bring(
    pool: &PgPool,
    hub: &Hub,
    here: WorkspaceId,
    user: UserId,
) -> Result<(), DbError> {
    if hub.chosen(pool, here, user).await?.is_some() {
        return Ok(());
    }
    for workspace in auth::workspaces_of(pool, user).await? {
        if let Some(chosen) = hub.chosen(pool, workspace, user).await? {
            return hub.choose(pool, here, user, chosen).await;
        }
    }
    Ok(())
}

/// Tells of changed statuses, for as long as the server runs, and stores when people left.
pub(crate) async fn work(pool: PgPool, hub: Arc<Hub>) -> Infallible {
    let mut ticks = tokio::time::interval(TELL_EVERY);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        store_seen(&pool, hub.tick()).await;
    }
}

/// Stores when everyone who is here was last at a device: the server stops, and whoever does not
/// come back to the next one left now.
pub(crate) async fn stop(pool: &PgPool, hub: &Hub) {
    store_seen(pool, hub.present()).await;
}

async fn store_seen(pool: &PgPool, left: Vec<(WorkspaceId, Vec<(UserId, i64)>)>) {
    for (workspace, people) in left {
        if let Err(error) = store_seen_in(pool, workspace, &people).await {
            tracing::warn!(%error, "when people were last here was not stored");
        }
    }
}

/// What ended since goes with it, so that no old text stays behind.
async fn store_seen_in(
    pool: &PgPool,
    workspace: WorkspaceId,
    people: &[(UserId, i64)],
) -> Result<(), DbError> {
    let users: Vec<Uuid> = people.iter().map(|(user, _)| user.as_uuid()).collect();
    let seen: Vec<i64> = people.iter().map(|&(_, seen)| seen).collect();
    let mut tx = db::begin_job(pool, workspace).await?;
    sqlx::query!(
        "INSERT INTO member_status AS s (workspace_id, user_id, last_seen) \
         SELECT $1, m.user_id, to_timestamp(l.seen / 1000.0) \
         FROM unnest($2::uuid[], $3::bigint[]) AS l (user_id, seen) \
         JOIN memberships m ON m.workspace_id = $1 AND m.user_id = l.user_id \
         ON CONFLICT (workspace_id, user_id) DO UPDATE \
         SET last_seen = EXCLUDED.last_seen, \
             choice = CASE WHEN s.until <= now() THEN 'automatic' ELSE s.choice END, \
             until = CASE WHEN s.until > now() THEN s.until END, \
             note = CASE WHEN s.note_until <= now() THEN '' ELSE s.note END, \
             note_until = CASE WHEN s.note_until > now() THEN s.note_until END, \
             outward_note = CASE WHEN s.outward_note_until <= now() THEN '' \
                                 ELSE s.outward_note END, \
             outward_note_until = CASE WHEN s.outward_note_until > now() \
                                       THEN s.outward_note_until END",
        workspace.as_uuid(),
        &users,
        &seen
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
