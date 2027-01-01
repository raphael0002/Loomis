//! The job queue: due jobs are claimed with `FOR UPDATE SKIP LOCKED`, so any number of workers
//! never run one twice, and each runs in a transaction scoped to its workspace. A failed job keeps
//! its error and retries with backoff. Each workspace's nightly run takes project snapshots, then
//! prunes old mutation receipts.
use std::{
    collections::HashSet,
    convert::Infallible,
    sync::Arc,
    time::{Duration, Instant},
};

use domain::WorkspaceId;
use sqlx::PgPool;
use tokio::time::MissedTickBehavior;
use uuid::Uuid;

use crate::{
    db::{self, DbError, Tx},
    sync::Hub,
    webhooks::HookReach,
};

mod replay;

/// How often each worker looks for due jobs: an email of now leaves at once.
const POLL: Duration = Duration::from_secs(1);
/// How long after a start the workers begin.
const FIRST: Duration = Duration::from_secs(30);
/// How long a mutation receipt is kept for deduplicating resends.
const RECEIPT_DAYS: i32 = 90;
/// How long a GitHub delivery id is kept: a repo admin can redeliver from GitHub's list of recent
/// deliveries for a few days, and a redelivery keeps its id.
const DELIVERY_DAYS: i32 = 30;
/// How long an email that went out is kept: it may quote what people wrote.
const MAIL_DAYS: i32 = 30;
/// How long after a start apps may take to come back online.
const SETTLED: Duration = Duration::from_secs(120);

/// Runs due jobs for as long as the server runs: three workers. What waits for other servers never
/// has them all: one sends webhooks, two send emails.
pub(crate) async fn work(pool: PgPool, hub: Arc<Hub>) -> Infallible {
    let started = Instant::now();
    let mailer = crate::mail::Mailer::from_env();
    let worker = |leaves| worker(&pool, &hub, &mailer, started, leaves);
    tokio::join!(
        worker(&[]),
        worker(&["webhooks"]),
        worker(&["webhooks", "mail"])
    )
    .0
}

async fn worker(
    pool: &PgPool,
    hub: &Hub,
    mailer: &crate::mail::Mailer,
    started: Instant,
    leaves: &[&str],
) -> Infallible {
    let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + FIRST, POLL);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        let live = Some((hub, started.elapsed() > SETTLED));
        if let Err(error) = run(pool, mailer, HookReach::Public, live, leaves).await {
            tracing::warn!(%error, "job queue unavailable");
        }
    }
}

/// Runs every job due now, one at a time; returns how many ran, failed ones included. Nobody
/// counts as online.
pub async fn run_due_jobs(pool: &PgPool) -> Result<u32, DbError> {
    run_due_jobs_with(pool, crate::mail::Mailer::from_env(), HookReach::Public).await
}

/// `run_due_jobs` with the mailer and the webhooks' reach given: tests read what was "sent" from
/// a folder, and receive webhooks on their own computer.
pub async fn run_due_jobs_with(
    pool: &PgPool,
    mailer: crate::mail::Mailer,
    reach: HookReach,
) -> Result<u32, DbError> {
    run(pool, &mailer, reach, None, &[]).await
}

/// `live` knows who is at a device now, and whether apps had the time to say so since the start;
/// without it nobody is. Jobs of the kinds in `leaves` are left for others.
async fn run(
    pool: &PgPool,
    mailer: &crate::mail::Mailer,
    reach: HookReach,
    live: Option<(&Hub, bool)>,
    leaves: &[&str],
) -> Result<u32, DbError> {
    let mut ran = 0;
    while let Some(job) = claim(pool, leaves).await? {
        let outcome = match job.kind.as_str() {
            "nightly" => {
                nightly(
                    pool,
                    WorkspaceId::from_uuid(job.workspace_id),
                    live.map(|(hub, _)| hub),
                )
                .await
            }
            "webhooks" => {
                let workspace = WorkspaceId::from_uuid(job.workspace_id);
                crate::webhooks::deliver(pool, workspace, reach).await
            }
            "mail" => {
                crate::mail::deliver(pool, WorkspaceId::from_uuid(job.workspace_id), mailer).await
            }
            "notices" => {
                let workspace = WorkspaceId::from_uuid(job.workspace_id);
                let unrung = match live {
                    None => Some(HashSet::new()),
                    Some((_, false)) => None,
                    Some((hub, true)) => Some(hub.unrung(pool, workspace).await?),
                };
                crate::notices::mail(pool, workspace, unrung.as_ref()).await
            }
            "bans" => {
                let workspace = WorkspaceId::from_uuid(job.workspace_id);
                crate::moderation::lift_ended(pool, live.map(|(hub, _)| hub), workspace).await
            }
            "later" => {
                let workspace = WorkspaceId::from_uuid(job.workspace_id);
                crate::chat::later::run_due(pool, live.map(|(hub, _)| hub), workspace).await
            }
            "renewals" => {
                let workspace = WorkspaceId::from_uuid(job.workspace_id);
                crate::renewals::run_due(pool, live.map(|(hub, _)| hub), workspace).await
            }
            _ => Err(DbError::Stored("job kind")),
        };
        match outcome {
            Ok(()) => {
                done(
                    pool,
                    job.id,
                    WorkspaceId::from_uuid(job.workspace_id),
                    &job.kind,
                )
                .await?;
            }
            Err(error) => {
                tracing::warn!(%error, kind = job.kind, attempts = job.attempts, "job failed");
                failed(pool, job.id, &error.to_string()).await?;
            }
        }
        ran += 1;
    }
    Ok(ran)
}

struct Claimed {
    id: Uuid,
    workspace_id: Uuid,
    kind: String,
    attempts: i32,
}

/// Takes the oldest due job, leasing it for five minutes; a worker that dies lets it go then.
async fn claim(pool: &PgPool, leaves: &[&str]) -> Result<Option<Claimed>, DbError> {
    Ok(sqlx::query_as!(
        Claimed,
        "UPDATE jobs SET locked_until = now() + interval '5 minutes', attempts = attempts + 1 \
         WHERE id = (SELECT id FROM jobs \
                     WHERE run_at <= now() AND (locked_until IS NULL OR locked_until < now()) \
                       AND kind <> ALL($1) \
                     ORDER BY run_at FOR UPDATE SKIP LOCKED LIMIT 1) \
         RETURNING id, workspace_id, kind, attempts",
        leaves as &[&str]
    )
    .fetch_optional(pool)
    .await?)
}

/// Holds the job of `kind` in `tx`: whoever adds to its queue waits until it knows when to come
/// back, so nothing just added is overlooked. `tx` must see what is committed while it waits.
pub(crate) async fn hold(tx: &mut Tx, workspace: WorkspaceId, kind: &str) -> Result<(), DbError> {
    sqlx::query!(
        "SELECT 1 AS held FROM jobs WHERE workspace_id = $1 AND kind = $2 FOR UPDATE",
        workspace.as_uuid(),
        kind
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(())
}

/// A recurring job comes back at the next 00:05 in the workspace's zone. It takes the writer
/// lock, so a zone change made while the job ran is read here rather than overwritten.
async fn done(pool: &PgPool, id: Uuid, workspace: WorkspaceId, kind: &str) -> Result<(), DbError> {
    let mut tx = db::begin_write(pool, workspace).await?;
    // These set their own next time, like the earliest retry; they only have to let go.
    if matches!(
        kind,
        "webhooks" | "mail" | "notices" | "bans" | "later" | "renewals"
    ) {
        sqlx::query!(
            "UPDATE jobs SET attempts = 0, locked_until = NULL, last_error = NULL WHERE id = $1",
            id
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(());
    }
    sqlx::query!(
        "UPDATE jobs SET run_at = (date_trunc('day', now() AT TIME ZONE w.time_zone) \
                                   + interval '1 day 5 minutes') AT TIME ZONE w.time_zone, \
             attempts = 0, locked_until = NULL, last_error = NULL \
         FROM workspaces w WHERE jobs.id = $1 AND w.id = jobs.workspace_id",
        id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Tries again after 2^attempts minutes, at most an hour.
async fn failed(pool: &PgPool, id: Uuid, error: &str) -> Result<(), DbError> {
    sqlx::query!(
        "UPDATE jobs SET run_at = now() + least(power(2, attempts), 60) * interval '1 minute', \
             locked_until = NULL, last_error = left($2, 2000) \
         WHERE id = $1",
        id,
        error
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// A new workspace's nightly run, at the next 00:05 UTC (its zone until an admin sets one).
pub(crate) async fn schedule_nightly(tx: &mut Tx, workspace: WorkspaceId) -> Result<(), DbError> {
    sqlx::query!(
        "INSERT INTO jobs (id, workspace_id, kind, run_at) \
         VALUES ($1, $2, 'nightly', (date_trunc('day', now() AT TIME ZONE 'UTC') \
                                      + interval '1 day 5 minutes') AT TIME ZONE 'UTC') \
         ON CONFLICT (workspace_id, kind) DO NOTHING",
        Uuid::now_v7(),
        workspace.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Snapshots every live project of `workspace` and each live cycle for yesterday, in the
/// workspace's time zone, and for any day a missed run left out (see `replay`); running it again
/// overwrites yesterday.
/// Then drops mutation receipts past `RECEIPT_DAYS`: they only stop a resent write from
/// applying twice, and a device offline that long resends nothing it was not refused. GitHub
/// delivery ids go after `DELIVERY_DAYS`, and deleted messages as `chat::purge` says.
async fn nightly(pool: &PgPool, workspace: WorkspaceId, hub: Option<&Hub>) -> Result<(), DbError> {
    let turned = turn_day(pool, workspace).await;
    // What fails there every night does not keep old data for good.
    tidy(pool, workspace).await?;
    crate::files::erase_trash(pool, workspace, hub).await?;
    turned
}

/// Yesterday's snapshots and today's repeating issues.
async fn turn_day(pool: &PgPool, workspace: WorkspaceId) -> Result<(), DbError> {
    let mut tx = db::begin_job(pool, workspace).await?;
    let zone = db::time_zone(&mut tx).await?;
    replay::snapshots(&mut tx, &zone).await?;
    // After the replay, so today's new issues do not enter yesterday's snapshots.
    let today = sqlx::query_scalar!(
        r#"SELECT (now() AT TIME ZONE $1)::date - DATE '1970-01-01' AS "day!""#,
        zone
    )
    .fetch_one(&mut *tx)
    .await?;
    crate::recurring::make_due(&mut tx, workspace, domain::Day::from_days(today)).await?;
    Ok(tx.commit().await?)
}

/// Deletes what has been kept long enough.
async fn tidy(pool: &PgPool, workspace: WorkspaceId) -> Result<(), DbError> {
    let mut tx = db::begin_job(pool, workspace).await?;
    sqlx::query!(
        "DELETE FROM mutations WHERE created_at < now() - make_interval(days => $1)",
        RECEIPT_DAYS
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM mail_outbox WHERE sent_at < now() - make_interval(days => $1)",
        MAIL_DAYS
    )
    .execute(&mut *tx)
    .await?;
    // Old history goes, but each project keeps its oldest row: a client older than the log is
    // snapshotted, and a newly visible project is still known to have history before it.
    sqlx::query!(
        "DELETE FROM change_log WHERE created_at < now() - make_interval(days => $1)
         AND sync_id NOT IN (SELECT min(sync_id) FROM change_log GROUP BY project_id)",
        crate::sync::LOG_KEEP_DAYS
    )
    .execute(&mut *tx)
    .await?;
    // Each change of a task holds the whole of it, so only the last one is of use.
    sqlx::query!(
        "DELETE FROM change_log c WHERE c.entity = 'issue' \
           AND c.created_at < now() - interval '1 day' \
           AND EXISTS (SELECT FROM change_log n WHERE n.entity = 'issue' \
               AND n.entity_id = c.entity_id AND n.project_id = c.project_id \
               AND n.sync_id > c.sync_id) \
           AND c.sync_id NOT IN (SELECT min(sync_id) FROM change_log GROUP BY project_id)"
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM github_deliveries d USING github_repos r \
         WHERE d.repo_id = r.id AND r.workspace_id = $1 \
           AND d.received_at < now() - make_interval(days => $2)",
        workspace.as_uuid(),
        DELIVERY_DAYS
    )
    .execute(&mut *tx)
    .await?;
    crate::chat::purge(&mut tx).await?;
    crate::calls::purge(&mut tx).await?;
    Ok(tx.commit().await?)
}
