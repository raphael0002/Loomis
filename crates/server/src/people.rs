//! The People page: everyone a viewer may see, and one person's page. Whoever opens another
//! person's work leaves an audit entry in the transaction that reads it.
use std::collections::{HashMap, HashSet};

use axum::{
    Json,
    extract::{Path, Query, State},
    http::header,
    response::IntoResponse,
};
use domain::{
    Calendar, Day, FinishedTask, IssueId, MembershipStatus, OpenTask, PEOPLE_WEEKS, ProjectId,
    Stretch, UserId, WorkflowStateId, WorkspaceId, WorkspaceRole, agreed_day, clock_grid, csv_cell,
    cycle_hours, finished_work, minutes_by_week, minutes_per_point, percent_of, period_start,
    planned_days, usual_day, usual_range, weekend_minutes,
};
use protocol::{
    MemberRow, PeopleQuery, PeopleReport, PersonReport, PersonWork, UsualRanges, WorkEvent,
    WorkEventKind, WorkedTask, opened_page,
};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    api::ApiError,
    audit::{self, Kind},
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
    limit::{REPORTS, Turn},
    view::View,
};

/// Weeks a person's trend always covers.
const TREND_WEEKS: u16 = 8;
/// Weeks back the time and finished tasks are read: the longest period and as long before it.
const READ_WEEKS: u16 = 16;
/// Days back that finished tasks tell how long a point takes.
const POINT_DAYS: i32 = 90;
const TASKS_MAX: usize = 500;
const LOG_MAX: usize = 300;

/// Everyone the viewer may see.
pub(crate) async fn everyone(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
    Query(query): Query<PeopleQuery>,
) -> Result<Json<PeopleReport>, ApiError> {
    let what = "Opened People";
    let (report, _) = report(&state.pool, &session, workspace, query, what).await?;
    Ok(Json(report))
}

/// The same as a spreadsheet, a row for each person.
pub(crate) async fn export(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
    Query(query): Query<PeopleQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let what = "Exported People";
    let (report, names) = report(&state.pool, &session, workspace, query, what).await?;
    let mut csv = "name,minutes_logged,minutes_agreed,tasks_finished,with_due_date,\
                   finished_on_time,hours_to_finish,reopened,in_progress\r\n"
        .to_owned();
    let weeks = u32::from(query.weeks);
    for person in report.people {
        let name = names.get(&person.user).map_or("", String::as_str);
        let to_finish = person.done.hours.map(|hours| hours.to_string());
        let cells = [
            csv_cell(name),
            person.minutes().to_string(),
            (u32::from(person.week_minutes) * weeks).to_string(),
            person.done.finished.to_string(),
            person.done.dated.to_string(),
            person.done.on_time.to_string(),
            to_finish.unwrap_or_default(),
            person.reopened.to_string(),
            person.doing.to_string(),
        ];
        csv.push_str(&cells.join(","));
        csv.push_str("\r\n");
    }
    let headers = [
        (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
        (
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"people.csv\"",
        ),
        (header::CACHE_CONTROL, "private, no-store"),
    ];
    Ok((headers, csv))
}

/// The people the viewer may see and their names. Seeing anyone else is noted as `what`.
async fn report(
    pool: &PgPool,
    session: &Authenticated,
    workspace: WorkspaceId,
    query: PeopleQuery,
    what: &str,
) -> Result<(PeopleReport, HashMap<UserId, String>), ApiError> {
    let (_turn, mut tx, view) = open(pool, session, workspace, query, true).await?;
    let mut team = Team::load(&mut tx, query.weeks).await?;
    let usual = team.usual(&view);
    team.members.retain(|member| view.sees_work_of(member.user));
    if team.members.is_empty() {
        return Err(ApiError::Forbidden);
    }
    if team.members.iter().any(|m| m.user != session.user) {
        audit::record(&mut tx, workspace, session.by(), Kind::Private, what).await?;
    }
    tx.commit().await?;
    let mut members = team.members;
    members.sort_by_cached_key(|member| (member.name.to_lowercase(), member.user));
    let (mut people, mut quiet) = (Vec::new(), Vec::new());
    for member in &members {
        match team.work.remove(&member.user) {
            Some(work) if !idle(&work) || awaits(&work) => people.push(work),
            _ => quiet.push(member.user),
        }
    }
    let report = PeopleReport {
        today: team.today,
        people,
        quiet,
        usual,
    };
    let names = members.into_iter().map(|m| (m.user, m.name)).collect();
    Ok((report, names))
}

/// One person's page. Opening one's own is not noted.
pub(crate) async fn person(
    State(state): State<AppState>,
    session: Authenticated,
    Path((workspace, user)): Path<(WorkspaceId, UserId)>,
    Query(query): Query<PeopleQuery>,
) -> Result<Json<PersonReport>, ApiError> {
    let other = user != session.user;
    let (_turn, mut tx, view) = open(&state.pool, &session, workspace, query, other).await?;
    if !view.sees_work_of(user) {
        return Err(ApiError::Forbidden);
    }
    let mut team = Team::load(&mut tx, query.weeks).await?;
    let work = team.work.remove(&user).ok_or(ApiError::NotFound)?;
    if other {
        let member = team.members.iter().find(|member| member.user == user);
        let (name, email) = member.map_or(("", ""), |m| (&m.name, &m.email));
        let what = opened_page(name, email);
        audit::record(&mut tx, workspace, session.by(), Kind::Private, &what).await?;
    }
    let report = page(&mut tx, &view, &team, work, query.weeks).await?;
    tx.commit().await?;
    Ok(Json(report))
}

/// A transaction on `workspace` and what the caller sees in it; one that `writes` can add to the
/// audit log. Neither holds up people's edits.
async fn open(
    pool: &PgPool,
    session: &Authenticated,
    workspace: WorkspaceId,
    query: PeopleQuery,
    writes: bool,
) -> Result<(Turn<'static>, Tx, View), ApiError> {
    if !PEOPLE_WEEKS.contains(&query.weeks) {
        return Err(ApiError::Invalid("weeks"));
    }
    let turn = REPORTS.take(session.user).await.ok_or(ApiError::Busy)?;
    let mut tx = if writes {
        db::begin_job(pool, workspace).await?
    } else {
        db::begin_read(pool, workspace).await?
    };
    let view = View::load(&mut tx, session.user, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)?;
    Ok((turn, tx, view))
}

/// Whether a person has open tasks to come, though nothing in the period.
fn awaits(work: &PersonWork) -> bool {
    work.unplanned > 0 || work.plan.iter().any(|day| day.minutes.unwrap_or(0) > 0)
}

/// Whether the period holds nothing of a person's.
fn idle(work: &PersonWork) -> bool {
    work.minutes() == 0 && work.done.finished == 0 && work.doing == 0 && work.reopened == 0
}

/// Everyone who works in the workspace, whoever asks: guests and people turned off are left out.
struct Team {
    today: Day,
    week: Calendar,
    members: Vec<MemberRow>,
    work: HashMap<UserId, PersonWork>,
}

impl Team {
    async fn load(tx: &mut Tx, weeks: u16) -> Result<Self, DbError> {
        let today = today(tx).await?;
        let from = period_start(today, weeks);
        let calendar = db::calendar(tx).await?;
        let week = Calendar::new(calendar.week, []);
        let off = Calendar::new(calendar.week, calendar.days_off.iter().map(|off| off.day));
        let mut members = db::member_rows(tx, None).await?;
        members.retain(|m| m.status == MembershipStatus::Active && m.role != WorkspaceRole::Guest);

        let entries = entries(tx, today).await?;
        let finished = finished(tx, today).await?;
        let reopened = reopened(tx, from, today).await?;
        let doing = doing(tx).await?;
        let per_point = per_point(tx, today).await?;
        let open = open_tasks(tx, per_point.unwrap_or(0)).await?;
        let of = |user: Uuid| -> (&[(Day, u32)], &[FinishedTask]) {
            (
                entries.get(&user).map_or(&[], Vec::as_slice),
                finished.get(&user).map_or(&[], Vec::as_slice),
            )
        };
        let work: HashMap<UserId, PersonWork> = members
            .iter()
            .map(|member| {
                let id = member.user.as_uuid();
                let (entries, finished) = of(id);
                let (back, back_of) = reopened.get(&id).copied().unwrap_or_default();
                let (tasks, unplanned) = open.get(&id).map_or((&[][..], 0), |o| (&o.0, o.1));
                let before = period_start(from.plus(-1), weeks);
                let plan = per_point.map(|_| planned_days(tasks, &week, &off, today));
                let work = PersonWork {
                    user: member.user,
                    weeks: minutes_by_week(entries, today, weeks),
                    week_minutes: member.week_minutes,
                    day_minutes: agreed_day(member.week_minutes, &week),
                    done: finished_work(finished, from, today),
                    finished_before: finished_work(finished, before, from.plus(-1)).finished,
                    reopened: back,
                    reopened_of: back_of,
                    doing: doing.get(&id).copied().unwrap_or(0),
                    plan: plan.unwrap_or_default(),
                    unplanned,
                };
                (member.user, work)
            })
            .collect();
        Ok(Self {
            today,
            week,
            members,
            work,
        })
    }

    /// Where the middle half of everyone active lies, unless that gives away someone `view` may
    /// not open.
    fn usual(&self, view: &View) -> UsualRanges {
        let range = |figure: fn(&PersonWork) -> Option<u32>| {
            let active = self.work.values().filter(|work| !idle(work));
            let (seen, mut values): (Vec<_>, Vec<_>) = active
                .filter_map(|work| Some((work.user, figure(work)?)))
                .partition(|(user, _)| view.sees_work_of(*user));
            let hidden = values.len();
            values.extend(seen);
            let values: Vec<u32> = values.into_iter().map(|(_, value)| value).collect();
            usual_range(&values, hidden)
        };
        UsualRanges {
            hours: range(|work| {
                let weeks = u16::try_from(work.weeks.len()).ok()?;
                percent_of(
                    work.minutes(),
                    domain::agreed_minutes(work.week_minutes, weeks),
                )
            }),
            finished: range(|work| Some(work.done.finished)),
            on_time: range(|work| work.done.on_time_percent()),
            to_finish: range(|work| work.done.hours),
            reopened: range(|work| percent_of(work.reopened, work.reopened_of)),
            doing: range(|work| Some(work.doing)),
        }
    }
}

async fn today(tx: &mut Tx) -> Result<Day, DbError> {
    Ok(Day::from_days(
        sqlx::query_scalar!(
            r#"SELECT (now() AT TIME ZONE time_zone)::date - DATE '1970-01-01' AS "day!"
               FROM workspaces"#
        )
        .fetch_one(&mut **tx)
        .await?,
    ))
}

/// Live minutes by person and day, as Reports and the timesheet count them.
async fn entries(tx: &mut Tx, today: Day) -> Result<HashMap<Uuid, Vec<(Day, u32)>>, DbError> {
    let mut by_user: HashMap<Uuid, Vec<(Day, u32)>> = HashMap::new();
    let rows = sqlx::query!(
        r#"SELECT user_id, work_date - DATE '1970-01-01' AS "day!",
               sum(minutes)::bigint AS "minutes!"
           FROM time_entries
           WHERE archived_at IS NULL AND minutes > 0
               AND work_date BETWEEN DATE '1970-01-01' + $1::int AND DATE '1970-01-01' + $2::int
           GROUP BY user_id, work_date"#,
        period_start(today, READ_WEEKS).days(),
        today.days()
    )
    .fetch_all(&mut **tx)
    .await?;
    for row in rows {
        let minutes = u32::try_from(row.minutes).unwrap_or(u32::MAX);
        let entry = (Day::from_days(row.day), minutes);
        by_user.entry(row.user_id).or_default().push(entry);
    }
    Ok(by_user)
}

/// Tasks done, by who they are assigned to.
async fn finished(tx: &mut Tx, today: Day) -> Result<HashMap<Uuid, Vec<FinishedTask>>, DbError> {
    let mut by_user: HashMap<Uuid, Vec<FinishedTask>> = HashMap::new();
    let rows = sqlx::query!(
        r#"SELECT i.assignee_id AS "user!",
               (i.completed_at AT TIME ZONE w.time_zone)::date - DATE '1970-01-01' AS "completed!",
               i.due_date - DATE '1970-01-01' AS due,
               (extract(epoch FROM i.started_at) * 1000)::bigint AS started_ms,
               (extract(epoch FROM i.completed_at) * 1000)::bigint AS completed_ms
           FROM issues i JOIN workflow_states s ON s.id = i.state_id
           JOIN projects p ON p.id = i.project_id CROSS JOIN workspaces w
           WHERE i.assignee_id IS NOT NULL AND i.archived_at IS NULL AND p.archived_at IS NULL
             AND s.category = 'done'
               AND (i.completed_at AT TIME ZONE w.time_zone)::date >= DATE '1970-01-01' + $1::int"#,
        period_start(today, READ_WEEKS).days()
    )
    .fetch_all(&mut **tx)
    .await?;
    for row in rows {
        by_user.entry(row.user).or_default().push(FinishedTask {
            completed: Day::from_days(row.completed),
            due: row.due.map(Day::from_days),
            hours: cycle_hours(row.started_ms, row.completed_ms),
        });
    }
    Ok(by_user)
}

/// By assignee: the tasks that left done for work again in the period, and those and the ones
/// finished in it together.
async fn reopened(
    tx: &mut Tx,
    from: Day,
    today: Day,
) -> Result<HashMap<Uuid, (u32, u32)>, DbError> {
    let count = |n: i64| u32::try_from(n).unwrap_or(u32::MAX);
    Ok(sqlx::query!(
        r#"WITH back AS (
               SELECT DISTINCT a.issue_id
               FROM activity a
               JOIN workflow_states was ON was.id::text = a.old_value AND was.category = 'done'
               JOIN workflow_states now ON now.id::text = a.new_value
                   AND now.category NOT IN ('done', 'canceled')
               CROSS JOIN workspaces w
               WHERE a.field = 'state' AND a.created_at >= DATE '1970-01-01' + $1::int - 1
                   AND (a.created_at AT TIME ZONE w.time_zone)::date
                   BETWEEN DATE '1970-01-01' + $1::int AND DATE '1970-01-01' + $2::int)
           SELECT i.assignee_id AS "user!", count(b.issue_id) AS "back!", count(*) AS "all!"
           FROM issues i JOIN workflow_states s ON s.id = i.state_id JOIN projects p ON p.id = i.project_id CROSS JOIN workspaces w
           LEFT JOIN back b ON b.issue_id = i.id
           WHERE i.assignee_id IS NOT NULL AND i.archived_at IS NULL AND p.archived_at IS NULL
               AND (b.issue_id IS NOT NULL
                    OR (s.category = 'done' AND (i.completed_at AT TIME ZONE w.time_zone)::date
                        BETWEEN DATE '1970-01-01' + $1::int AND DATE '1970-01-01' + $2::int))
           GROUP BY i.assignee_id"#,
        from.days(),
        today.days()
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|row| (row.user, (count(row.back), count(row.all))))
    .collect())
}

/// Tasks in progress now, by who they are assigned to.
async fn doing(tx: &mut Tx) -> Result<HashMap<Uuid, u32>, DbError> {
    Ok(sqlx::query!(
        r#"SELECT i.assignee_id AS "user!", count(*) AS "tasks!"
           FROM issues i JOIN workflow_states s ON s.id = i.state_id
           JOIN projects p ON p.id = i.project_id
           WHERE i.assignee_id IS NOT NULL AND i.archived_at IS NULL AND p.archived_at IS NULL
               AND s.category = 'in_progress'
           GROUP BY i.assignee_id"#
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|row| (row.user, u32::try_from(row.tasks).unwrap_or(u32::MAX)))
    .collect())
}

/// Tasks have points and no hours, so what a point took lately stands in for an estimate.
async fn per_point(tx: &mut Tx, today: Day) -> Result<Option<u32>, DbError> {
    let finished: Vec<(u32, u32)> = sqlx::query!(
        r#"SELECT i.estimate_points::int AS "points!", sum(t.minutes)::bigint AS "minutes!"
           FROM issues i JOIN workflow_states s ON s.id = i.state_id
           JOIN time_entries t ON t.issue_id = i.id AND t.archived_at IS NULL
           CROSS JOIN workspaces w
           WHERE i.archived_at IS NULL AND s.category = 'done' AND i.estimate_points > 0
               AND (i.completed_at AT TIME ZONE w.time_zone)::date > DATE '1970-01-01' + $1::int
           GROUP BY i.id"#,
        today.plus(-POINT_DAYS).days()
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|row| {
        let number = |n| u32::try_from(n).unwrap_or(0);
        (number(i64::from(row.points)), number(row.minutes))
    })
    .collect();
    Ok(minutes_per_point(&finished))
}

/// By assignee: the open tasks a plan can hold, with the minutes left in each, and how many it
/// cannot.
async fn open_tasks(
    tx: &mut Tx,
    per_point: u32,
) -> Result<HashMap<Uuid, (Vec<OpenTask>, u32)>, DbError> {
    let mut by_user: HashMap<Uuid, (Vec<OpenTask>, u32)> = HashMap::new();
    let rows = sqlx::query!(
        r#"SELECT i.assignee_id AS "user!", COALESCE(i.estimate_points, 0)::int AS "points!",
               i.start_date - DATE '1970-01-01' AS start, i.due_date - DATE '1970-01-01' AS due,
               (SELECT COALESCE(sum(t.minutes), 0) FROM time_entries t
                WHERE t.issue_id = i.id AND t.archived_at IS NULL)::bigint AS "spent!"
           FROM issues i JOIN workflow_states s ON s.id = i.state_id
           JOIN projects p ON p.id = i.project_id
           WHERE i.assignee_id IS NOT NULL AND i.archived_at IS NULL AND p.archived_at IS NULL
               AND NOT i.triage AND s.category NOT IN ('done', 'canceled')"#
    )
    .fetch_all(&mut **tx)
    .await?;
    for row in rows {
        let (tasks, unplanned) = by_user.entry(row.user).or_default();
        let points = u32::try_from(row.points).unwrap_or(0);
        if points == 0 || row.due.is_none() {
            *unplanned += 1;
            continue;
        }
        let spent = u32::try_from(row.spent).unwrap_or(u32::MAX);
        tasks.push(OpenTask {
            minutes: points.saturating_mul(per_point).saturating_sub(spent),
            start: row.start.map(Day::from_days),
            due: row.due.map(Day::from_days),
        });
    }
    Ok(by_user)
}

/// What only a person's own page shows. Projects `view` does not see stay unnamed.
async fn page(
    tx: &mut Tx,
    view: &View,
    team: &Team,
    work: PersonWork,
    weeks: u16,
) -> Result<PersonReport, DbError> {
    let from = period_start(team.today, weeks);
    let reach: HashSet<ProjectId> = view.reach();
    let time = sqlx::query!(
        r#"SELECT t.project_id, t.work_date - DATE '1970-01-01' AS "day!", t.minutes,
               (t.started_at AT TIME ZONE w.time_zone)::date - DATE '1970-01-01' AS start_day,
               (extract(epoch FROM (t.started_at AT TIME ZONE w.time_zone)::time) / 60)::int
                   AS start_minute
           FROM time_entries t CROSS JOIN workspaces w
           WHERE t.user_id = $1 AND t.archived_at IS NULL AND t.minutes > 0
               AND t.work_date BETWEEN DATE '1970-01-01' + $2::int AND DATE '1970-01-01' + $3::int"#,
        work.user.as_uuid(),
        period_start(team.today, TREND_WEEKS.max(weeks)).days(),
        team.today.days()
    )
    .fetch_all(&mut **tx)
    .await?;
    let (mut all, mut days, mut stretches) = (Vec::new(), Vec::new(), Vec::new());
    let mut projects: HashMap<Option<ProjectId>, u32> = HashMap::new();
    for entry in time {
        let day = Day::from_days(entry.day);
        let minutes = u16::try_from(entry.minutes).unwrap_or(0);
        all.push((day, u32::from(minutes)));
        if day < from {
            continue;
        }
        days.push((day, u32::from(minutes)));
        let project = Some(ProjectId::from_uuid(entry.project_id)).filter(|id| reach.contains(id));
        *projects.entry(project).or_default() += u32::from(minutes);
        if let (Some(start_day), Some(start)) = (entry.start_day, entry.start_minute) {
            stretches.push(Stretch {
                day: Day::from_days(start_day),
                start: u16::try_from(start).unwrap_or(0),
                minutes,
            });
        }
    }
    let mut projects: Vec<_> = projects.into_iter().collect();
    projects.sort_unstable_by_key(|(id, minutes)| (id.is_none(), u32::MAX - minutes, *id));
    let reach: Vec<Uuid> = reach.into_iter().map(ProjectId::as_uuid).collect();
    let (tasks, more_tasks) = worked_tasks(tx, &reach, work.user, from, team.today).await?;
    let (log, more_log) = events(tx, &reach, work.user, from).await?;
    Ok(PersonReport {
        today: team.today,
        trend: minutes_by_week(&all, team.today, TREND_WEEKS),
        projects,
        clock: clock_grid(&stretches, weeks),
        day: usual_day(&stretches),
        weekend: weekend_minutes(&days, &team.week),
        tasks,
        more_tasks,
        log,
        more_log,
        usual: team.usual(view),
        work,
    })
}

/// The tasks behind a person's figures, in progress first, then the last finished; and how many
/// more there are.
async fn worked_tasks(
    tx: &mut Tx,
    reach: &[Uuid],
    user: UserId,
    from: Day,
    today: Day,
) -> Result<(Vec<WorkedTask>, u32), DbError> {
    let found = sqlx::query!(
        r#"SELECT i.id, i.project_id, i.number, i.title, i.state_id,
               COALESCE(mine.minutes, 0)::bigint AS "minutes!",
               (i.completed_at AT TIME ZONE w.time_zone)::date - DATE '1970-01-01' AS completed,
               i.due_date - DATE '1970-01-01' AS due
           FROM issues i JOIN workflow_states s ON s.id = i.state_id
           JOIN projects p ON p.id = i.project_id CROSS JOIN workspaces w
           LEFT JOIN (SELECT issue_id, sum(minutes) AS minutes FROM time_entries
                      WHERE user_id = $1 AND archived_at IS NULL AND minutes > 0
                          AND work_date BETWEEN DATE '1970-01-01' + $2::int
                              AND DATE '1970-01-01' + $3::int
                      GROUP BY issue_id) mine ON mine.issue_id = i.id
           WHERE mine.minutes IS NOT NULL
               OR (i.assignee_id = $1 AND i.archived_at IS NULL AND p.archived_at IS NULL
                   AND (s.category = 'in_progress'
                        OR (s.category = 'done' AND (i.completed_at AT TIME ZONE w.time_zone)::date
                            BETWEEN DATE '1970-01-01' + $2::int AND DATE '1970-01-01' + $3::int)))
           ORDER BY s.category = 'in_progress' DESC, i.completed_at DESC NULLS LAST, i.id DESC"#,
        user.as_uuid(),
        from.days(),
        today.days()
    )
    .fetch_all(&mut **tx)
    .await?;
    let all = found.len();
    let tasks = found
        .into_iter()
        .filter(|row| reach.contains(&row.project_id))
        .take(TASKS_MAX)
        .map(|row| {
            Ok(WorkedTask {
                issue: IssueId::from_uuid(row.id),
                project: ProjectId::from_uuid(row.project_id),
                number: u32::try_from(row.number).map_err(|_| DbError::Stored("issue number"))?,
                title: row.title,
                state: WorkflowStateId::from_uuid(row.state_id),
                minutes: u32::try_from(row.minutes).unwrap_or(u32::MAX),
                completed: row.completed.map(Day::from_days),
                due: row.due.map(Day::from_days),
            })
        })
        .collect::<Result<Vec<_>, DbError>>()?;
    let more = u32::try_from(all - tasks.len()).unwrap_or(u32::MAX);
    Ok((tasks, more))
}

/// What a person did since `from`, newest first, and whether there is more. Only facts about
/// tasks: no notes, no titles they changed.
async fn events(
    tx: &mut Tx,
    reach: &[Uuid],
    user: UserId,
    from: Day,
) -> Result<(Vec<WorkEvent>, bool), DbError> {
    let found = sqlx::query!(
        r#"SELECT (extract(epoch FROM e.at) * 1000)::bigint AS "at_ms!", e.kind AS "kind!",
               e.minutes, e.state, i.id, i.project_id, i.title
           FROM (
               SELECT COALESCE(t.ended_at, t.created_at) AS at, t.issue_id, 'logged' AS kind,
                   t.minutes, NULL AS state
               FROM time_entries t
               WHERE t.user_id = $1 AND t.archived_at IS NULL AND t.minutes > 0
                   AND COALESCE(t.ended_at, t.created_at) >= DATE '1970-01-01' + $3::int - 1
               UNION ALL
               SELECT a.created_at, a.issue_id,
                   CASE WHEN a.field = 'created' THEN 'created'
                        WHEN now.category = 'done' THEN 'finished'
                        WHEN was.category = 'done' AND now.category <> 'canceled' THEN 'reopened'
                        WHEN lower(now.name) = 'in review' THEN 'review'
                        WHEN now.category = 'in_progress' AND was.category <> 'in_progress'
                            THEN 'started'
                        ELSE 'moved' END,
                   NULL, now.name
               FROM activity a
               LEFT JOIN workflow_states was ON was.id::text = a.old_value
               LEFT JOIN workflow_states now ON now.id::text = a.new_value
               WHERE a.actor_id = $1 AND a.actor_kind = 'user'
                   AND a.created_at >= DATE '1970-01-01' + $3::int - 1
                   AND (a.field = 'created' OR (a.field = 'state' AND now.id IS NOT NULL))
           ) e
           JOIN issues i ON i.id = e.issue_id CROSS JOIN workspaces w
           WHERE i.project_id = ANY($2)
               AND (e.at AT TIME ZONE w.time_zone)::date >= DATE '1970-01-01' + $3::int
           ORDER BY e.at DESC, i.id LIMIT $4"#,
        user.as_uuid(),
        reach,
        from.days(),
        i64::try_from(LOG_MAX + 1).unwrap_or(i64::MAX)
    )
    .fetch_all(&mut **tx)
    .await?;
    let more = found.len() > LOG_MAX;
    let events = found
        .into_iter()
        .take(LOG_MAX)
        .map(|row| WorkEvent {
            at_ms: row.at_ms,
            kind: match row.kind.as_str() {
                "logged" => WorkEventKind::Logged,
                "created" => WorkEventKind::Created,
                "started" => WorkEventKind::Started,
                "review" => WorkEventKind::Review,
                "finished" => WorkEventKind::Finished,
                "reopened" => WorkEventKind::Reopened,
                _ => WorkEventKind::Moved,
            },
            issue: IssueId::from_uuid(row.id),
            project: ProjectId::from_uuid(row.project_id),
            title: row.title,
            minutes: row.minutes.and_then(|minutes| u32::try_from(minutes).ok()),
            state: row.state,
        })
        .collect();
    Ok((events, more))
}
