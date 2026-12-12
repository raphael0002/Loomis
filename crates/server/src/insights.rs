//! A project's Insights for one viewer, worked out on request: issue counts, throughput, cycle
//! and lead times, cumulative flow, hours (and for finance, cost) against the budget, and for
//! projects with cycles, the current cycle by day and what ended ones finished. Not
//! synced: derived figures over the whole project would otherwise ride every delta.
use std::collections::{BTreeMap, HashMap};

use domain::{
    CycleId, CyclePhase, Day, ProjectId, StatusCategory, UserId, Work, burn_rate, cumulative_cost,
    cycle_hours, percentile, phase, weekly_throughput,
};
use protocol::{
    CycleDay, CycleDone, CyclePoint, CycleProgress, CycleReport, FlowDay, MoneyReport, Report,
    Series, ServerMessage,
};
use uuid::Uuid;

use crate::{
    db::{self, DbError, Tx},
    money,
    view::{Shows, View},
};

/// Weeks of throughput and days of cycle times and flow shown.
const WEEKS: u16 = 12;
const RECENT_DAYS: i32 = 90;
/// Newest cycle points kept, so a reply stays far under the frame limit.
const CYCLE_MAX: usize = 2_000;
/// Ended cycles whose totals are sent: enough for velocity (3) and a short trend.
const ENDED_MAX: usize = 6;

pub(crate) async fn load(
    tx: &mut Tx,
    view: &View,
    project: ProjectId,
) -> Result<ServerMessage, DbError> {
    let report = match view.insights(project) {
        Some(shows) => Some(Box::new(report(tx, project, shows).await?)),
        None => None,
    };
    Ok(ServerMessage::Insights { project, report })
}

struct Issue {
    number: u32,
    category: StatusCategory,
    created_ms: i64,
    started_ms: Option<i64>,
    completed_ms: Option<i64>,
}

async fn report(tx: &mut Tx, project: ProjectId, shows: Shows) -> Result<Report, DbError> {
    let today = Day::from_days(
        sqlx::query_scalar!(
            r#"SELECT (now() AT TIME ZONE 'UTC')::date - DATE '1970-01-01' AS "day!""#
        )
        .fetch_one(&mut **tx)
        .await?,
    );
    let issues = issues(tx, project).await?;
    let work = work(tx, project).await?;
    let budgets = budgets(tx, project).await?;
    let mut flow = snapshots(tx, project, today).await?;
    let mut counts = [0_u32; 5];
    for issue in &issues {
        counts[issue.category as usize] += 1;
    }
    flow.push(FlowDay { day: today, counts });

    let recent = today.plus(-RECENT_DAYS);
    let done: Vec<&Issue> = issues
        .iter()
        .filter(|i| i.category == StatusCategory::Done)
        .collect();
    let done_days: Vec<Day> = done
        .iter()
        .filter_map(|i| i.completed_ms.map(Day::from_ms))
        .collect();
    let mut cycle: Vec<CyclePoint> = done
        .iter()
        .filter_map(|i| {
            let completed = Day::from_ms(i.completed_ms?);
            Some(CyclePoint {
                number: i.number,
                completed,
                hours: cycle_hours(i.started_ms, i.completed_ms)?,
            })
        })
        .filter(|p| p.completed > recent)
        .collect();
    cycle.sort_unstable_by_key(|p| std::cmp::Reverse(p.completed));
    cycle.truncate(CYCLE_MAX);
    let hours: Vec<u32> = cycle.iter().map(|p| p.hours).collect();
    let leads: Vec<u32> = done
        .iter()
        .filter(|i| i.completed_ms.is_some_and(|ms| Day::from_ms(ms) > recent))
        .filter_map(|i| cycle_hours(Some(i.created_ms), i.completed_ms))
        .collect();

    Ok(Report {
        today,
        hours: Series {
            daily: running_minutes(&work),
            budget: budgets.hours,
        },
        open: counts[0] + counts[1] + counts[2],
        done: counts[3],
        in_progress: counts[2],
        throughput: weekly_throughput(&done_days, today, WEEKS),
        cycle_median: percentile(&hours, 50),
        cycle_p85: percentile(&hours, 85),
        lead_median: percentile(&leads, 50),
        cycle,
        flow,
        by_member: shows.by_member.then(|| by_member(&work)),
        money: if shows.money {
            Some(money_report(tx, project, &work, budgets.money, today).await?)
        } else {
            None
        },
        cycles: cycles(tx, project, today).await?,
    })
}

async fn issues(tx: &mut Tx, project: ProjectId) -> Result<Vec<Issue>, DbError> {
    sqlx::query!(
        r#"SELECT i.number, s.category,
               (extract(epoch FROM i.created_at) * 1000)::bigint AS "created_ms!",
               (extract(epoch FROM i.started_at) * 1000)::bigint AS started_ms,
               (extract(epoch FROM i.completed_at) * 1000)::bigint AS completed_ms
           FROM issues i JOIN workflow_states s ON s.id = i.state_id
           WHERE i.project_id = $1 AND i.archived_at IS NULL"#,
        project.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|r| {
        Ok(Issue {
            number: u32::try_from(r.number).map_err(|_| DbError::Stored("issue number"))?,
            category: db::category(&r.category)?,
            created_ms: r.created_ms,
            started_ms: r.started_ms,
            completed_ms: r.completed_ms,
        })
    })
    .collect()
}

/// Live time on the project, summed per member and day.
async fn work(tx: &mut Tx, project: ProjectId) -> Result<Vec<Work>, DbError> {
    Ok(sqlx::query!(
        r#"SELECT user_id, work_date - DATE '1970-01-01' AS "day!",
               sum(minutes)::bigint AS "minutes!"
           FROM time_entries
           WHERE project_id = $1 AND archived_at IS NULL AND minutes > 0
           GROUP BY user_id, work_date"#,
        project.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|r| Work {
        user: UserId::from_uuid(r.user_id),
        day: Day::from_days(r.day),
        minutes: u32::try_from(r.minutes).unwrap_or(u32::MAX),
    })
    .collect())
}

struct Budgets {
    /// Minutes.
    hours: Option<i64>,
    /// Minor units and currency code.
    money: Option<(i64, String)>,
}

async fn budgets(tx: &mut Tx, project: ProjectId) -> Result<Budgets, DbError> {
    let mut budgets = Budgets {
        hours: None,
        money: None,
    };
    let rows = sqlx::query!(
        "SELECT kind, amount, currency::text AS currency FROM budgets \
         WHERE project_id = $1 AND archived_at IS NULL",
        project.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    for row in rows {
        match (row.kind.as_str(), row.currency) {
            ("hours", _) => budgets.hours = Some(row.amount),
            ("money", Some(currency)) => budgets.money = Some((row.amount, currency)),
            _ => return Err(DbError::Stored("budget kind")),
        }
    }
    Ok(budgets)
}

/// Nightly counts per status category for the days before `today`, oldest first.
async fn snapshots(tx: &mut Tx, project: ProjectId, today: Day) -> Result<Vec<FlowDay>, DbError> {
    sqlx::query!(
        r#"SELECT day - DATE '1970-01-01' AS "day!", backlog, todo, in_progress, done, canceled
           FROM daily_snapshots
           WHERE project_id = $1 AND day >= DATE '1970-01-01' + $2::int
               AND day < DATE '1970-01-01' + $3::int
           ORDER BY day"#,
        project.as_uuid(),
        today.plus(-RECENT_DAYS).days(),
        today.days()
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|r| {
        let count = |n: i32| u32::try_from(n).map_err(|_| DbError::Stored("snapshot count"));
        Ok(FlowDay {
            day: Day::from_days(r.day),
            counts: [
                count(r.backlog)?,
                count(r.todo)?,
                count(r.in_progress)?,
                count(r.done)?,
                count(r.canceled)?,
            ],
        })
    })
    .collect()
}

fn running_minutes(work: &[Work]) -> Vec<(Day, i64)> {
    let mut by_day: BTreeMap<Day, i64> = BTreeMap::new();
    for w in work {
        *by_day.entry(w.day).or_default() += i64::from(w.minutes);
    }
    let mut running = 0;
    by_day
        .into_iter()
        .map(|(day, minutes)| {
            running += minutes;
            (day, running)
        })
        .collect()
}

fn by_member(work: &[Work]) -> Vec<(UserId, u64)> {
    let mut minutes: HashMap<UserId, u64> = HashMap::new();
    for w in work {
        *minutes.entry(w.user).or_default() += u64::from(w.minutes);
    }
    let mut members: Vec<(UserId, u64)> = minutes.into_iter().collect();
    members.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    members
}

async fn money_report(
    tx: &mut Tx,
    project: ProjectId,
    work: &[Work],
    budget: Option<(i64, String)>,
    today: Day,
) -> Result<MoneyReport, DbError> {
    let currency = money::currency(tx).await?;
    let rates = money::cost_rates(tx, currency).await?;
    let daily = cumulative_cost(project, work, &rates);
    Ok(MoneyReport {
        currency: currency.to_string(),
        burn_rate: burn_rate(&daily, today),
        cost: Series {
            daily,
            // A budget left in an older currency is not comparable; the Budget screen says so.
            budget: budget
                .filter(|(_, code)| code == currency.as_str())
                .map(|(amount, _)| amount),
        },
    })
}

struct Cycle {
    id: CycleId,
    number: u32,
    starts: Day,
    ends: Day,
}

/// The current cycle by day (else the last ended one) and what the last ended cycles finished;
/// `None` for a project without live cycles.
async fn cycles(
    tx: &mut Tx,
    project: ProjectId,
    today: Day,
) -> Result<Option<CycleReport>, DbError> {
    let cycles = sqlx::query!(
        r#"SELECT id, number, starts_on - DATE '1970-01-01' AS "starts!",
               ends_on - DATE '1970-01-01' AS "ends!"
           FROM cycles WHERE project_id = $1 AND archived_at IS NULL ORDER BY starts_on"#,
        project.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|r| {
        Ok(Cycle {
            id: CycleId::from_uuid(r.id),
            number: u32::try_from(r.number).map_err(|_| DbError::Stored("cycle number"))?,
            starts: Day::from_days(r.starts),
            ends: Day::from_days(r.ends),
        })
    })
    .collect::<Result<Vec<Cycle>, DbError>>()?;
    if cycles.is_empty() {
        return Ok(None);
    }
    let at = |c: &&Cycle| phase(c.starts, c.ends, today);
    let current = cycles.iter().find(|c| at(c) == CyclePhase::Current);
    let ended: Vec<&Cycle> = cycles
        .iter()
        .filter(|c| at(c) == CyclePhase::Ended)
        .collect();
    let shown = match current.or(ended.last().copied()) {
        Some(cycle) => Some(progress(tx, cycle, today, current.is_some()).await?),
        None => None,
    };
    let last = ended
        .get(ended.len().saturating_sub(ENDED_MAX)..)
        .unwrap_or_default();
    Ok(Some(CycleReport {
        shown,
        ended: finished(tx, last).await?,
    }))
}

fn count(n: i32) -> Result<u32, DbError> {
    u32::try_from(n).map_err(|_| DbError::Stored("cycle figure"))
}

/// The cycle's nightly days, then today's live figures while it runs.
async fn progress(
    tx: &mut Tx,
    cycle: &Cycle,
    today: Day,
    running: bool,
) -> Result<CycleProgress, DbError> {
    let mut days = sqlx::query!(
        r#"SELECT day - DATE '1970-01-01' AS "day!", scope_points, done_points, scope_issues,
               done_issues
           FROM cycle_snapshots WHERE cycle_id = $1 AND day < DATE '1970-01-01' + $2::integer
           ORDER BY day"#,
        cycle.id.as_uuid(),
        today.days()
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|r| {
        Ok(CycleDay {
            day: Day::from_days(r.day),
            scope_points: count(r.scope_points)?,
            done_points: count(r.done_points)?,
            scope_issues: count(r.scope_issues)?,
            done_issues: count(r.done_issues)?,
        })
    })
    .collect::<Result<Vec<CycleDay>, DbError>>()?;
    if running {
        let live = sqlx::query!(
            r#"SELECT
                   coalesce(sum(i.estimate_points) FILTER (WHERE s.category <> 'canceled'), 0)::integer AS "scope_points!",
                   coalesce(sum(i.estimate_points) FILTER (WHERE s.category = 'done'), 0)::integer AS "done_points!",
                   (count(*) FILTER (WHERE s.category <> 'canceled'))::integer AS "scope_issues!",
                   (count(*) FILTER (WHERE s.category = 'done'))::integer AS "done_issues!"
               FROM issues i JOIN workflow_states s ON s.id = i.state_id
               WHERE i.cycle_id = $1 AND i.archived_at IS NULL"#,
            cycle.id.as_uuid()
        )
        .fetch_one(&mut **tx)
        .await?;
        days.push(CycleDay {
            day: today,
            scope_points: count(live.scope_points)?,
            done_points: count(live.done_points)?,
            scope_issues: count(live.scope_issues)?,
            done_issues: count(live.done_issues)?,
        });
    }
    Ok(CycleProgress {
        id: cycle.id,
        number: cycle.number,
        starts: cycle.starts,
        ends: cycle.ends,
        days,
    })
}

/// Per ended cycle, in order: the done issues in it completed by its last day (UTC).
async fn finished(tx: &mut Tx, ended: &[&Cycle]) -> Result<Vec<CycleDone>, DbError> {
    let ids: Vec<Uuid> = ended.iter().map(|c| c.id.as_uuid()).collect();
    let totals: HashMap<Uuid, (i32, i32)> = sqlx::query!(
        r#"SELECT c.id, coalesce(sum(i.estimate_points), 0)::integer AS "points!",
               count(i.id)::integer AS "issues!"
           FROM cycles c
           LEFT JOIN issues i ON i.cycle_id = c.id AND i.archived_at IS NULL
               AND (i.completed_at AT TIME ZONE 'UTC')::date <= c.ends_on
               AND EXISTS (SELECT 1 FROM workflow_states s
                           WHERE s.id = i.state_id AND s.category = 'done')
           WHERE c.id = ANY($1)
           GROUP BY c.id"#,
        &ids
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|r| (r.id, (r.points, r.issues)))
    .collect();
    ended
        .iter()
        .map(|c| {
            let (points, issues) = totals.get(&c.id.as_uuid()).copied().unwrap_or_default();
            Ok(CycleDone {
                number: c.number,
                points: count(points)?,
                issues: count(issues)?,
            })
        })
        .collect()
}
