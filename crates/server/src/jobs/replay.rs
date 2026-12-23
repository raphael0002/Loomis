//! Past days' snapshots, rebuilt from `activity`: every issue is rewound from now to the end of
//! each day that needs a row (yesterday always, and any day a missed run left out), so whenever
//! the run happens a day records what was true as it ended, in the workspace's time zone.
use std::collections::HashMap;

use domain::{CycleId, Facts, IssueNow, Rewind, StatusCategory, Was, WorkflowStateId, rewind};
use uuid::Uuid;

use crate::{
    db::{self, DbError, Tx},
    money,
};

/// Days back one run fills at most, yesterday included.
const BACKFILL_DAYS: i32 = 90;

/// What one day's end held for a project or a cycle. Canceled work is out of scope.
#[derive(Clone, Copy, Default)]
struct Tally {
    counts: [i32; 5],
    scope_points: i32,
    done_points: i32,
}

/// The days a project or a cycle gets rows for, `first` to `first + days.len() - 1`.
struct Span {
    id: Uuid,
    first: i32,
    days: Vec<Tally>,
}

impl Span {
    /// From the later of the day after the last row (but at most `yesterday`) and `starts`, to
    /// `last`.
    fn new(
        id: Uuid,
        last_row: Option<i32>,
        starts: i32,
        last: i32,
        yesterday: i32,
    ) -> Option<Self> {
        let after = last_row.map_or(i32::MIN, |day| (day + 1).min(yesterday));
        let first = after.max(starts);
        let days = usize::try_from(last - first + 1).ok().filter(|n| *n > 0)?;
        Some(Self {
            id,
            first,
            days: vec![Tally::default(); days],
        })
    }

    fn add(&mut self, day: i32, category: StatusCategory, points: i32) {
        let Some(tally) = usize::try_from(day - self.first)
            .ok()
            .and_then(|n| self.days.get_mut(n))
        else {
            return;
        };
        tally.counts[category as usize] += 1;
        match category {
            StatusCategory::Canceled => {}
            StatusCategory::Done => {
                tally.scope_points += points;
                tally.done_points += points;
            }
            StatusCategory::Backlog | StatusCategory::Todo | StatusCategory::InProgress => {
                tally.scope_points += points;
            }
        }
    }

    fn rows(&self) -> impl Iterator<Item = (i32, &Tally)> {
        (self.first..).zip(&self.days)
    }
}

/// Writes the rows every live project and cycle is due.
pub(super) async fn snapshots(tx: &mut Tx, zone: &str) -> Result<(), DbError> {
    let yesterday = sqlx::query_scalar!(
        r#"SELECT (now() AT TIME ZONE $1)::date - DATE '1970-01-01' - 1 AS "day!""#,
        zone
    )
    .fetch_one(&mut **tx)
    .await?;
    let oldest = yesterday - (BACKFILL_DAYS - 1);
    let mut projects = project_spans(tx, zone, yesterday, oldest).await?;
    let mut cycles = cycle_spans(tx, zone, yesterday, oldest).await?;
    let Some(first) = projects.iter().chain(&cycles).map(|s| s.first).min() else {
        return Ok(());
    };
    let ends = sqlx::query_scalar!(
        r#"SELECT (extract(epoch FROM ((DATE '1970-01-01' + g + 1)::timestamp AT TIME ZONE $3))
                   * 1000)::bigint AS "end_ms!"
           FROM generate_series($1::int, $2::int) g ORDER BY g"#,
        first,
        yesterday,
        zone
    )
    .fetch_all(&mut **tx)
    .await?;
    let (issues, owners) = issues(tx).await?;
    let changes = changes(tx, &owners, ends.first().copied().unwrap_or(i64::MAX)).await?;
    let categories: HashMap<WorkflowStateId, StatusCategory> =
        sqlx::query!("SELECT id, category FROM workflow_states")
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .map(|r| Ok((WorkflowStateId::from_uuid(r.id), db::category(&r.category)?)))
            .collect::<Result<_, DbError>>()?;
    let project_of: HashMap<Uuid, usize> = projects
        .iter()
        .enumerate()
        .map(|(n, s)| (s.id, n))
        .collect();
    let cycle_of: HashMap<Uuid, usize> =
        cycles.iter().enumerate().map(|(n, s)| (s.id, n)).collect();
    // ponytail: walks every issue for each day from the earliest span; replay per span if a
    // workspace's first fill (issues × 90 days) ever shows up in the job's time.
    rewind(&issues, &changes, &ends, |end, issue, facts| {
        // States are never deleted, so an unknown one only means a row from mid-write.
        let Some(category) = categories.get(&facts.state).copied() else {
            return;
        };
        if facts.archived {
            return;
        }
        let day = first + i32::try_from(end).unwrap_or(i32::MAX);
        let points = facts.estimate.map_or(0, i32::from);
        if let Some(&n) = owners
            .get(issue)
            .and_then(|(_, project)| project_of.get(project))
        {
            projects[n].add(day, category, points);
        }
        if let Some(&n) = facts.cycle.and_then(|c| cycle_of.get(&c.as_uuid())) {
            cycles[n].add(day, category, points);
        }
    });
    write_projects(tx, &projects).await?;
    write_cycles(tx, &cycles).await
}

/// Live projects, from the day each was made.
async fn project_spans(
    tx: &mut Tx,
    zone: &str,
    yesterday: i32,
    oldest: i32,
) -> Result<Vec<Span>, DbError> {
    Ok(sqlx::query!(
        r#"SELECT p.id, (p.created_at AT TIME ZONE $1)::date - DATE '1970-01-01' AS "made!",
               (SELECT max(d.day) FROM daily_snapshots d WHERE d.project_id = p.id)
                   - DATE '1970-01-01' AS last_row
           FROM projects p WHERE p.archived_at IS NULL"#,
        zone
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .filter_map(|r| Span::new(r.id, r.last_row, r.made.max(oldest), yesterday, yesterday))
    .collect())
}

/// Live cycles of live projects over their days up to yesterday, from the day each was made. The
/// day a cycle is completed on is written then, and none come after it.
async fn cycle_spans(
    tx: &mut Tx,
    zone: &str,
    yesterday: i32,
    oldest: i32,
) -> Result<Vec<Span>, DbError> {
    Ok(sqlx::query!(
        r#"SELECT c.id, c.starts_on - DATE '1970-01-01' AS "starts!",
               c.ends_on - DATE '1970-01-01' AS "ends!",
               (c.completed_at AT TIME ZONE $1)::date - DATE '1970-01-01' AS completed,
               (c.created_at AT TIME ZONE $1)::date - DATE '1970-01-01' AS "made!",
               (SELECT max(s.day) FROM cycle_snapshots s WHERE s.cycle_id = c.id
                    AND s.day IS DISTINCT FROM (c.completed_at AT TIME ZONE $1)::date)
                   - DATE '1970-01-01' AS last_row
           FROM cycles c JOIN projects p ON p.id = c.project_id AND p.archived_at IS NULL
           WHERE c.archived_at IS NULL AND c.ends_on >= DATE '1970-01-01' + $2::int"#,
        zone,
        oldest
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .filter_map(|r| {
        let starts = r.made.max(r.starts).max(oldest);
        let last = r.completed.map_or(r.ends, |day| r.ends.min(day - 1));
        Span::new(r.id, r.last_row, starts, last.min(yesterday), yesterday)
    })
    .collect())
}

/// Every issue of a live project as it is now, and per issue its id and project.
async fn issues(tx: &mut Tx) -> Result<(Vec<IssueNow>, Vec<(Uuid, Uuid)>), DbError> {
    let rows = sqlx::query!(
        r#"SELECT i.id, i.project_id, i.state_id, i.archived_at IS NOT NULL AS "archived!",
               i.cycle_id, i.estimate_points,
               floor(extract(epoch FROM i.created_at) * 1000)::bigint AS "created_ms!"
           FROM issues i JOIN projects p ON p.id = i.project_id AND p.archived_at IS NULL"#
    )
    .fetch_all(&mut **tx)
    .await?;
    let owners = rows.iter().map(|r| (r.id, r.project_id)).collect();
    let issues = rows
        .into_iter()
        .map(|r| IssueNow {
            created_ms: r.created_ms,
            facts: Facts {
                state: WorkflowStateId::from_uuid(r.state_id),
                archived: r.archived,
                cycle: r.cycle_id.map(CycleId::from_uuid),
                estimate: r.estimate_points.and_then(|p| u16::try_from(p).ok()),
            },
        })
        .collect();
    Ok((issues, owners))
}

/// The state, archive, cycle and estimate changes at or after `since_ms`, newest first.
async fn changes(
    tx: &mut Tx,
    owners: &[(Uuid, Uuid)],
    since_ms: i64,
) -> Result<Vec<Rewind>, DbError> {
    let index: HashMap<Uuid, usize> = owners
        .iter()
        .enumerate()
        .map(|(n, (id, _))| (*id, n))
        .collect();
    Ok(sqlx::query!(
        r#"SELECT issue_id, field, old_value,
               floor(extract(epoch FROM created_at) * 1000)::bigint AS "at_ms!"
           FROM activity
           WHERE field IN ('state', 'archived', 'cycle', 'estimate')
             AND created_at >= to_timestamp($1::bigint / 1000)
           ORDER BY created_at DESC, id DESC"#,
        since_ms
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .filter_map(|r| {
        let issue = *index.get(&r.issue_id)?;
        let Some(was) = was(&r.field, r.old_value.as_deref()) else {
            // A day rewound one change short beats a workspace with no figures at all.
            tracing::warn!(
                field = r.field,
                "skipped an activity value that does not parse"
            );
            return None;
        };
        Some(Rewind {
            issue,
            at_ms: r.at_ms,
            was,
        })
    })
    .collect())
}

/// The value a stored change replaced.
fn was(field: &str, old: Option<&str>) -> Option<Was> {
    let id = |text: &str| text.parse::<Uuid>().ok();
    match (field, old) {
        ("state", Some(old)) => id(old).map(|id| Was::State(WorkflowStateId::from_uuid(id))),
        ("archived", Some(old)) => old.parse().ok().map(Was::Archived),
        ("cycle", None) => Some(Was::Cycle(None)),
        ("cycle", Some(old)) => id(old).map(|id| Was::Cycle(Some(CycleId::from_uuid(id)))),
        ("estimate", None) => Some(Was::Estimate(None)),
        ("estimate", Some(old)) => old.parse().ok().map(|p| Was::Estimate(Some(p))),
        _ => None,
    }
}

/// Upserts the projects' rows; minutes and cost are the run's totals (only counts are read).
async fn write_projects(tx: &mut Tx, spans: &[Span]) -> Result<(), DbError> {
    let currency = money::currency(tx).await?;
    let cost: HashMap<Uuid, i64> = money::project_costs(tx, None, currency)
        .await?
        .into_iter()
        .map(|c| (c.project.as_uuid(), c.cost_minor))
        .collect();
    let minutes: HashMap<Uuid, i64> = sqlx::query!(
        r#"SELECT project_id, sum(minutes)::bigint AS "minutes!" FROM time_entries
           WHERE archived_at IS NULL AND minutes > 0 GROUP BY project_id"#
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|r| (r.project_id, r.minutes))
    .collect();
    let mut rows = Columns::default();
    for span in spans {
        for (day, tally) in span.rows() {
            rows.push(span.id, day, tally);
            rows.minutes
                .push(minutes.get(&span.id).copied().unwrap_or(0));
            rows.cost.push(cost.get(&span.id).copied().unwrap_or(0));
        }
    }
    sqlx::query!(
        r#"INSERT INTO daily_snapshots (workspace_id, project_id, day, backlog, todo, in_progress,
               done, canceled, points_remaining, minutes_logged, cost_minor)
           SELECT p.workspace_id, r.id, DATE '1970-01-01' + r.day, r.backlog, r.todo,
               r.in_progress, r.done, r.canceled, r.scope - r.finished, r.minutes, r.cost
           FROM unnest($1::uuid[], $2::int[], $3::int[], $4::int[], $5::int[], $6::int[],
                       $7::int[], $8::int[], $9::int[], $10::bigint[], $11::bigint[])
               AS r(id, day, backlog, todo, in_progress, done, canceled, scope, finished,
                    minutes, cost)
           JOIN projects p ON p.id = r.id
           ON CONFLICT (project_id, day) DO UPDATE SET
               backlog = EXCLUDED.backlog, todo = EXCLUDED.todo,
               in_progress = EXCLUDED.in_progress, done = EXCLUDED.done,
               canceled = EXCLUDED.canceled, points_remaining = EXCLUDED.points_remaining,
               minutes_logged = EXCLUDED.minutes_logged, cost_minor = EXCLUDED.cost_minor"#,
        &rows.ids,
        &rows.days,
        &rows.counts[0],
        &rows.counts[1],
        &rows.counts[2],
        &rows.counts[3],
        &rows.counts[4],
        &rows.scope_points,
        &rows.done_points,
        &rows.minutes,
        &rows.cost
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Upserts the cycles' rows: scope and done work, in points and issues.
async fn write_cycles(tx: &mut Tx, spans: &[Span]) -> Result<(), DbError> {
    let mut rows = Columns::default();
    for span in spans {
        for (day, tally) in span.rows() {
            rows.push(span.id, day, tally);
        }
    }
    let [backlog, todo, in_progress, done_issues, _] = &rows.counts;
    let scope_issues: Vec<i32> = (0..rows.ids.len())
        .map(|n| backlog[n] + todo[n] + in_progress[n] + done_issues[n])
        .collect();
    sqlx::query!(
        r#"INSERT INTO cycle_snapshots (workspace_id, cycle_id, day, scope_points, done_points,
               scope_issues, done_issues)
           SELECT c.workspace_id, r.id, DATE '1970-01-01' + r.day, r.scope, r.finished,
               r.scope_issues, r.done_issues
           FROM unnest($1::uuid[], $2::int[], $3::int[], $4::int[], $5::int[], $6::int[])
               AS r(id, day, scope, finished, scope_issues, done_issues)
           JOIN cycles c ON c.id = r.id
           ON CONFLICT (cycle_id, day) DO UPDATE SET
               scope_points = EXCLUDED.scope_points, done_points = EXCLUDED.done_points,
               scope_issues = EXCLUDED.scope_issues, done_issues = EXCLUDED.done_issues"#,
        &rows.ids,
        &rows.days,
        &rows.scope_points,
        &rows.done_points,
        &scope_issues,
        done_issues
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Rows as columns, for one `unnest` insert.
#[derive(Default)]
struct Columns {
    ids: Vec<Uuid>,
    days: Vec<i32>,
    counts: [Vec<i32>; 5],
    scope_points: Vec<i32>,
    done_points: Vec<i32>,
    minutes: Vec<i64>,
    cost: Vec<i64>,
}

impl Columns {
    fn push(&mut self, id: Uuid, day: i32, tally: &Tally) {
        self.ids.push(id);
        self.days.push(day);
        for (column, count) in self.counts.iter_mut().zip(tally.counts) {
            column.push(count);
        }
        self.scope_points.push(tally.scope_points);
        self.done_points.push(tally.done_points);
    }
}

#[cfg(test)]
mod tests;
