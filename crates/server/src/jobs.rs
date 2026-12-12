//! The job queue: due jobs are claimed with `FOR UPDATE SKIP LOCKED`, so any number of workers
//! never run one twice, and each runs in a transaction scoped to its workspace. A failed job keeps
//! its error and retries with backoff. The only job so far is each workspace's nightly run:
//! project snapshots, then pruning old mutation receipts.
use std::{convert::Infallible, time::Duration};

use domain::{ProjectId, WorkspaceId};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    db::{self, DbError, Tx},
    money,
};

/// How often the worker looks for due jobs.
const POLL: Duration = Duration::from_secs(30);
/// How long a mutation receipt is kept for deduplicating resends.
const RECEIPT_DAYS: i32 = 90;
/// How long a GitHub delivery id is kept: a repo admin can redeliver from GitHub's list of recent
/// deliveries for a few days, and a redelivery keeps its id.
const DELIVERY_DAYS: i32 = 30;

/// Runs due jobs for as long as the server runs.
pub(crate) async fn work(pool: PgPool) -> Infallible {
    let mut ticks = tokio::time::interval(POLL);
    loop {
        ticks.tick().await;
        if let Err(error) = run_due_jobs(&pool).await {
            tracing::warn!(%error, "job queue unavailable");
        }
    }
}

/// Runs every job due now, one at a time; returns how many ran, failed ones included.
pub async fn run_due_jobs(pool: &PgPool) -> Result<u32, DbError> {
    let mut ran = 0;
    while let Some(job) = claim(pool).await? {
        let outcome = match job.kind.as_str() {
            "nightly" => nightly(pool, WorkspaceId::from_uuid(job.workspace_id)).await,
            _ => Err(DbError::Stored("job kind")),
        };
        match outcome {
            Ok(()) => done(pool, job.id).await?,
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
async fn claim(pool: &PgPool) -> Result<Option<Claimed>, DbError> {
    Ok(sqlx::query_as!(
        Claimed,
        "UPDATE jobs SET locked_until = now() + interval '5 minutes', attempts = attempts + 1 \
         WHERE id = (SELECT id FROM jobs \
                     WHERE run_at <= now() AND (locked_until IS NULL OR locked_until < now()) \
                     ORDER BY run_at FOR UPDATE SKIP LOCKED LIMIT 1) \
         RETURNING id, workspace_id, kind, attempts"
    )
    .fetch_optional(pool)
    .await?)
}

/// A recurring job comes back at the next 00:05 UTC.
async fn done(pool: &PgPool, id: Uuid) -> Result<(), DbError> {
    sqlx::query!(
        "UPDATE jobs SET run_at = (date_trunc('day', now() AT TIME ZONE 'UTC') \
                                   + interval '1 day 5 minutes') AT TIME ZONE 'UTC', \
             attempts = 0, locked_until = NULL, last_error = NULL \
         WHERE id = $1",
        id
    )
    .execute(pool)
    .await?;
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

/// A new workspace's nightly run, at the next 00:05 UTC.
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

/// Snapshots yesterday (UTC) for every live project of `workspace`: issues per status category,
/// points still open, minutes logged and cost to date; running it again for a day overwrites the
/// day. Each live cycle spanning yesterday gets its scope and done work, in points and issues.
/// Then drops mutation receipts past `RECEIPT_DAYS`: they only stop a resent write from
/// applying twice, and a device offline that long resends nothing it was not refused. GitHub
/// delivery ids go after `DELIVERY_DAYS`.
async fn nightly(pool: &PgPool, workspace: WorkspaceId) -> Result<(), DbError> {
    let mut tx = db::begin_job(pool, workspace).await?;
    let currency = money::currency(&mut tx).await?;
    let costs = money::project_costs(&mut tx, None, currency).await?;
    let (projects, cost): (Vec<Uuid>, Vec<i64>) = costs
        .iter()
        .map(|c| (ProjectId::as_uuid(c.project), c.cost_minor))
        .unzip();
    sqlx::query!(
        r#"INSERT INTO daily_snapshots (workspace_id, project_id, day, backlog, todo, in_progress,
               done, canceled, points_remaining, minutes_logged, cost_minor)
           SELECT p.workspace_id, p.id, (now() AT TIME ZONE 'UTC')::date - 1,
               count(i.id) FILTER (WHERE s.category = 'backlog'),
               count(i.id) FILTER (WHERE s.category = 'todo'),
               count(i.id) FILTER (WHERE s.category = 'in_progress'),
               count(i.id) FILTER (WHERE s.category = 'done'),
               count(i.id) FILTER (WHERE s.category = 'canceled'),
               coalesce(sum(i.estimate_points)
                   FILTER (WHERE s.category NOT IN ('done', 'canceled')), 0),
               coalesce((SELECT sum(t.minutes) FROM time_entries t
                         WHERE t.project_id = p.id AND t.archived_at IS NULL
                           AND t.minutes > 0), 0),
               c.cost
           FROM unnest($1::uuid[], $2::bigint[]) AS c(project, cost)
           JOIN projects p ON p.id = c.project
           LEFT JOIN issues i ON i.project_id = p.id AND i.archived_at IS NULL
           LEFT JOIN workflow_states s ON s.id = i.state_id
           GROUP BY p.workspace_id, p.id, c.cost
           ON CONFLICT (project_id, day) DO UPDATE SET
               backlog = EXCLUDED.backlog, todo = EXCLUDED.todo,
               in_progress = EXCLUDED.in_progress, done = EXCLUDED.done,
               canceled = EXCLUDED.canceled, points_remaining = EXCLUDED.points_remaining,
               minutes_logged = EXCLUDED.minutes_logged, cost_minor = EXCLUDED.cost_minor"#,
        &projects,
        &cost
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        r#"INSERT INTO cycle_snapshots (workspace_id, cycle_id, day, scope_points, done_points,
               scope_issues, done_issues)
           SELECT c.workspace_id, c.id, y.day,
               coalesce(sum(i.estimate_points) FILTER (WHERE s.category <> 'canceled'), 0)::integer,
               coalesce(sum(i.estimate_points) FILTER (WHERE s.category = 'done'), 0)::integer,
               (count(i.id) FILTER (WHERE s.category <> 'canceled'))::integer,
               (count(i.id) FILTER (WHERE s.category = 'done'))::integer
           FROM (SELECT (now() AT TIME ZONE 'UTC')::date - 1 AS day) y
           JOIN cycles c ON c.archived_at IS NULL AND y.day BETWEEN c.starts_on AND c.ends_on
               -- A cycle made later than that day has no figures for it.
               AND (c.created_at AT TIME ZONE 'UTC')::date <= y.day
           JOIN projects p ON p.id = c.project_id AND p.archived_at IS NULL
           LEFT JOIN issues i ON i.cycle_id = c.id AND i.archived_at IS NULL
           LEFT JOIN workflow_states s ON s.id = i.state_id
           GROUP BY c.workspace_id, c.id, y.day
           ON CONFLICT (cycle_id, day) DO UPDATE SET
               scope_points = EXCLUDED.scope_points, done_points = EXCLUDED.done_points,
               scope_issues = EXCLUDED.scope_issues, done_issues = EXCLUDED.done_issues"#
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "DELETE FROM mutations WHERE created_at < now() - make_interval(days => $1)",
        RECEIPT_DAYS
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
    tx.commit().await?;
    Ok(())
}
