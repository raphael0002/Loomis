#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use common::{
    Client, issue_op, member, new_ids, project_op, scoped_exec, session, state_in, with_project,
};
use domain::{
    Day, IssueId, ProjectId, ProjectRole, RateId, SortKey, StatusCategory, TimeEntryId, UserId,
    Visibility, WorkspaceId,
};
use protocol::{BudgetKind, ClientMessage, Op, RejectCode, Report, Row, ServerMessage};
use server::{bootstrap, run_due_jobs};
use sqlx::PgPool;
use uuid::Uuid;

async fn insights(client: &mut Client, project: ProjectId) -> Option<Report> {
    report_of(client, Some(project)).await
}

/// Of `project`, or with `None` of every project `client` reads.
async fn report_of(client: &mut Client, project: Option<ProjectId>) -> Option<Report> {
    client
        .send(Uuid::now_v7(), ClientMessage::LoadInsights { project })
        .await;
    loop {
        if let ServerMessage::Insights {
            project: answered,
            report,
        } = client.recv().await
        {
            assert_eq!(answered, project);
            return report.map(|r| *r);
        }
    }
}

async fn connect(
    server: &common::Server,
    pool: &PgPool,
    workspace: WorkspaceId,
    user: UserId,
) -> Client {
    let mut client = Client::connect(server, workspace, &session(pool, user).await).await;
    client.hello(0).await;
    client
}

async fn today(pool: &PgPool) -> Day {
    Day::from_days(
        sqlx::query_scalar::<_, i32>("SELECT (now() AT TIME ZONE 'UTC')::date - DATE '1970-01-01'")
            .fetch_one(pool)
            .await
            .unwrap(),
    )
}

/// Makes every job due now.
async fn due_now(pool: &PgPool) {
    sqlx::query("UPDATE jobs SET run_at = now() - interval '1 second'")
        .execute(pool)
        .await
        .unwrap();
}

/// Runs `sql` in `workspace` and returns its one number.
async fn scoped_number(pool: &PgPool, workspace: WorkspaceId, sql: &str) -> i64 {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let number = sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    number
}

/// `workspace`'s snapshot rows for `project`: (day, todo, done, minutes, cost).
async fn snapshot_rows(
    pool: &PgPool,
    workspace: WorkspaceId,
    project: ProjectId,
) -> Vec<(i32, i32, i32, i64, i64)> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query_as(
        "SELECT day - DATE '1970-01-01', todo, done, minutes_logged, cost_minor \
         FROM daily_snapshots WHERE project_id = $1 ORDER BY day",
    )
    .bind(project.as_uuid())
    .fetch_all(&mut *tx)
    .await
    .unwrap()
}

fn log(issue: IssueId, day: Day, minutes: u16) -> Op {
    Op::LogTime {
        id: TimeEntryId::from_uuid(Uuid::now_v7()),
        issue,
        day,
        minutes,
        note: String::new(),
        billable: true,
        started_ms: None,
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_due_job_runs_once_however_many_workers_and_failures_back_off(pool: PgPool) {
    let (workspace, _) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (kind, attempts, later): (String, i32, bool) =
        sqlx::query_as("SELECT kind, attempts, run_at > now() FROM jobs WHERE workspace_id = $1")
            .bind(workspace.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((kind.as_str(), attempts, later), ("nightly", 0, true));
    assert_eq!(run_due_jobs(&pool).await.unwrap(), 0, "not due yet");

    due_now(&pool).await;
    let (a, b) = tokio::join!(run_due_jobs(&pool), run_due_jobs(&pool));
    assert_eq!(a.unwrap() + b.unwrap(), 1, "claimed by one worker only");
    let (attempts, hours_ahead, error): (i32, f64, Option<String>) = sqlx::query_as(
        "SELECT attempts, extract(epoch FROM run_at - now())::float8 / 3600, last_error FROM jobs",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(attempts, 0);
    assert!(error.is_none());
    assert!(hours_ahead > 0.0 && hours_ahead <= 24.1, "{hours_ahead}");

    // A held table lock makes the snapshot time out: the job keeps its error and backs off.
    due_now(&pool).await;
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE daily_snapshots IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *blocker)
        .await
        .unwrap();
    assert_eq!(run_due_jobs(&pool).await.unwrap(), 1);
    blocker.rollback().await.unwrap();
    let (attempts, minutes_ahead, error): (i32, f64, Option<String>) = sqlx::query_as(
        "SELECT attempts, extract(epoch FROM run_at - now())::float8 / 60, last_error FROM jobs",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(attempts, 1);
    assert!(error.is_some_and(|e| !e.is_empty()));
    assert!((1.5..=2.1).contains(&minutes_ahead), "{minutes_ahead}");
    assert_eq!(
        run_due_jobs(&pool).await.unwrap(),
        0,
        "waits out the backoff"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_nightly_run_snapshots_each_project_overwrites_on_rerun_and_prunes_receipts(
    pool: PgPool,
) {
    let (workspace, ada_id) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, project, states) = with_project(&server, &pool, workspace, ada_id).await;
    let todo = state_in(&states, StatusCategory::Todo).id;
    let done = state_in(&states, StatusCategory::Done).id;
    let (first, second) = (new_ids().1, new_ids().1);
    ada.ack(issue_op(first, project, todo, "Login")).await;
    ada.ack(issue_op(second, project, todo, "Signup")).await;
    ada.ack(Op::MoveIssue {
        id: second,
        state: done,
        sort_key: SortKey::spread(1).unwrap().remove(0),
    })
    .await;
    let rate = Op::SetRate {
        id: RateId::from_uuid(Uuid::now_v7()),
        user: ada_id,
        project: None,
        cost_minor: 6_000,
        bill_minor: None,
        from: Day::from_days(20_000),
    };
    ada.ack(rate).await;
    let today = today(&pool).await;
    ada.ack(log(first, today.plus(-1), 90)).await;
    let (empty, old) = (new_ids().0, new_ids().0);
    ada.ack(project_op(empty, "EMP", Visibility::Public)).await;
    ada.ack(project_op(old, "OLD", Visibility::Public)).await;
    scoped_exec(
        &pool,
        workspace,
        "UPDATE projects SET archived_at = now() WHERE id = $1",
        &[old.as_uuid()],
    )
    .await;
    let receipts = "SELECT count(*) FROM mutations";
    let kept = scoped_number(&pool, workspace, receipts).await;
    scoped_exec(
        &pool,
        workspace,
        "UPDATE mutations SET created_at = now() - interval '91 days' \
         WHERE id = (SELECT id FROM mutations ORDER BY created_at LIMIT 1)",
        &[],
    )
    .await;

    // A day records what was there as it ended: make everything yesterday's.
    backdate(&pool, workspace, 1).await;
    due_now(&pool).await;
    assert_eq!(run_due_jobs(&pool).await.unwrap(), 1);
    assert_eq!(
        scoped_number(&pool, workspace, receipts).await,
        kept - 1,
        "receipts past 90 days go"
    );
    let yesterday = today.plus(-1).days();
    assert_eq!(
        snapshot_rows(&pool, workspace, project).await,
        [(yesterday, 1, 1, 90, 9_000)]
    );
    assert_eq!(
        snapshot_rows(&pool, workspace, empty).await,
        [(yesterday, 0, 0, 0, 0)],
        "a project with nothing in it still gets its day"
    );
    assert!(
        snapshot_rows(&pool, workspace, old).await.is_empty(),
        "archived projects are skipped"
    );

    ada.ack(log(first, today.plus(-1), 30)).await;
    due_now(&pool).await;
    run_due_jobs(&pool).await.unwrap();
    assert_eq!(
        snapshot_rows(&pool, workspace, project).await,
        [(yesterday, 1, 1, 120, 12_000)]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn insights_show_money_to_finance_and_hours_by_member_to_managers_only(pool: PgPool) {
    let (workspace, ada_id) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, project, states) = with_project(&server, &pool, workspace, ada_id).await;
    let todo = state_in(&states, StatusCategory::Todo).id;
    let done = state_in(&states, StatusCategory::Done).id;
    let issue = new_ids().1;
    ada.ack(issue_op(issue, project, todo, "Login")).await;
    let ben_id = member(&pool, workspace, "ben", "member").await;
    let cy_id = member(&pool, workspace, "cy", "admin").await;
    let guest_id = member(&pool, workspace, "gus", "guest").await;
    ada.ack(Op::SetProjectRole {
        project,
        user: ben_id,
        role: Some(ProjectRole::Member),
    })
    .await;
    ada.ack(Op::SetRate {
        id: RateId::from_uuid(Uuid::now_v7()),
        user: ada_id,
        project: None,
        cost_minor: 10_000,
        bill_minor: None,
        from: Day::from_days(20_000),
    })
    .await;
    ada.ack(Op::SetBudget {
        project,
        kind: BudgetKind::Hours,
        amount: Some(600),
    })
    .await;
    ada.ack(Op::SetBudget {
        project,
        kind: BudgetKind::Money,
        amount: Some(100_000),
    })
    .await;
    let today = today(&pool).await;
    ada.ack(log(issue, today, 120)).await;
    ada.ack(Op::MoveIssue {
        id: issue,
        state: done,
        sort_key: SortKey::spread(1).unwrap().remove(0),
    })
    .await;

    let full = insights(&mut ada, project).await.unwrap();
    assert_eq!(full.today, today);
    assert_eq!((full.open, full.done, full.in_progress), (0, 1, 0));
    assert_eq!(full.hours.daily, [(today, 120)]);
    assert_eq!(full.hours.budget, Some(600));
    assert_eq!(full.throughput.len(), 12);
    assert_eq!(full.throughput.last(), Some(&1));
    assert_eq!(full.cycle.len(), 1);
    assert_eq!(full.cycle_median, Some(0));
    assert_eq!(full.flow.last().map(|f| f.counts), Some([0, 0, 0, 1, 0]));
    assert_eq!(full.by_member, Some(vec![(ada_id, 120)]));
    let money = full.money.unwrap();
    assert_eq!(money.currency, "USD");
    assert_eq!(money.cost.daily, [(today, 20_000)]);
    assert_eq!(money.cost.budget, Some(100_000));
    assert_eq!(money.burn_rate, 5_000);

    let mut ben = connect(&server, &pool, workspace, ben_id).await;
    let plain = insights(&mut ben, project).await.unwrap();
    assert_eq!(plain.hours.daily, full.hours.daily);
    assert_eq!(plain.hours.budget, None, "budgets are for finance");
    assert!(plain.money.is_none() && plain.by_member.is_none());

    let mut cy = connect(&server, &pool, workspace, cy_id).await;
    let admin = insights(&mut cy, project).await.unwrap();
    assert!(admin.money.is_some(), "admins have finance access");
    assert_eq!(admin.by_member, Some(vec![(ada_id, 120)]));

    let mut gus = connect(&server, &pool, workspace, guest_id).await;
    assert_eq!(insights(&mut gus, project).await, None, "guests get none");

    let private = ProjectId::from_uuid(Uuid::now_v7());
    ada.ack(project_op(private, "SEC", Visibility::Private))
        .await;
    assert_eq!(
        insights(&mut ben, private).await,
        None,
        "outsiders get none"
    );
    let unknown = ProjectId::from_uuid(Uuid::now_v7());
    assert_eq!(insights(&mut ada, unknown).await, None);
}

#[sqlx::test(migrations = "../../migrations")]
async fn project_dates_are_set_by_managers_in_order_and_synced(pool: PgPool) {
    let (workspace, ada_id) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, project, _) = with_project(&server, &pool, workspace, ada_id).await;
    let ben_id = member(&pool, workspace, "ben", "member").await;
    ada.ack(Op::SetProjectRole {
        project,
        user: ben_id,
        role: Some(ProjectRole::Member),
    })
    .await;
    let mut ben = connect(&server, &pool, workspace, ben_id).await;
    let (start, target) = (Day::from_days(20_800), Day::from_days(20_890));
    let dates = |start, target| Op::SetProjectDates {
        project,
        start,
        target,
    };

    assert_eq!(
        ben.reject(dates(Some(start), Some(target))).await,
        RejectCode::Forbidden
    );
    assert_eq!(
        ada.reject(dates(Some(target), Some(start))).await,
        RejectCode::Invalid
    );
    ada.ack(dates(Some(start), Some(target))).await;
    let seen = ben
        .changes_until(|c| matches!(&c.row, Row::Project(p) if p.target.is_some()))
        .await;
    let Some(Row::Project(row)) = seen.last().map(|c| &c.row) else {
        unreachable!()
    };
    assert_eq!(
        (row.start, row.target, row.name.as_str()),
        (Some(start), Some(target), "Web")
    );

    ada.ack(dates(None, Some(target))).await;
    ada.ack(dates(None, None)).await;
    let mut fresh = Client::connect(&server, workspace, &session(&pool, ben_id).await).await;
    let rows = fresh.hello(0).await.rows;
    assert!(rows.iter().any(|r| matches!(r,
        Row::Project(p) if p.id == project && p.start.is_none() && p.target.is_none())));
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_connection_gets_at_most_one_report_a_second(pool: PgPool) {
    let (workspace, ada_id) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, project, _) = with_project(&server, &pool, workspace, ada_id).await;
    let started = std::time::Instant::now();
    for _ in 0..3 {
        assert!(insights(&mut ada, project).await.is_some());
    }
    assert!(
        started.elapsed() >= std::time::Duration::from_millis(1_900),
        "three reports take two paces, not {:?}",
        started.elapsed()
    );
}

/// Moves the workspace's history `days` back: projects, issues and every activity row.
async fn backdate(pool: &PgPool, workspace: WorkspaceId, days: i32) {
    for table in ["projects", "issues", "activity"] {
        scoped_exec(
            pool,
            workspace,
            &format!("UPDATE {table} SET created_at = created_at - interval '{days} days'"),
            &[],
        )
        .await;
    }
}

/// Sets the time of `issue`'s state changes to `days` ago.
async fn moved_ago(pool: &PgPool, workspace: WorkspaceId, issue: IssueId, days: i32) {
    scoped_exec(
        pool,
        workspace,
        &format!(
            "UPDATE activity SET created_at = now() - interval '{days} days' \
             WHERE issue_id = $1 AND field = 'state'"
        ),
        &[issue.as_uuid()],
    )
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn missed_nights_are_filled_with_each_days_true_counts(pool: PgPool) {
    let (workspace, ada_id) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, project, states) = with_project(&server, &pool, workspace, ada_id).await;
    let todo = state_in(&states, StatusCategory::Todo).id;
    let done = state_in(&states, StatusCategory::Done).id;
    let (first, second) = (new_ids().1, new_ids().1);
    ada.ack(issue_op(first, project, todo, "Login")).await;
    ada.ack(issue_op(second, project, todo, "Signup")).await;
    ada.ack(Op::MoveIssue {
        id: second,
        state: done,
        sort_key: SortKey::spread(1).unwrap().remove(0),
    })
    .await;
    let old = new_ids().0;
    ada.ack(project_op(old, "OLD", Visibility::Public)).await;
    backdate(&pool, workspace, 5).await;
    moved_ago(&pool, workspace, second, 3).await;
    scoped_exec(
        &pool,
        workspace,
        "UPDATE projects SET created_at = now() - interval '200 days' WHERE id = $1",
        &[old.as_uuid()],
    )
    .await;

    due_now(&pool).await;
    assert_eq!(run_due_jobs(&pool).await.unwrap(), 1);
    let today = today(&pool).await;
    let counts = |rows: Vec<(i32, i32, i32, i64, i64)>| -> Vec<(i32, i32, i32)> {
        rows.into_iter()
            .map(|(day, todo, done, ..)| (day - today.days(), todo, done))
            .collect()
    };
    let expected = [(-5, 2, 0), (-4, 2, 0), (-3, 1, 1), (-2, 1, 1), (-1, 1, 1)];
    assert_eq!(
        counts(snapshot_rows(&pool, workspace, project).await),
        expected,
        "every day since the project began, as it was at that day's end"
    );
    let old_rows = snapshot_rows(&pool, workspace, old).await;
    assert_eq!(old_rows.len(), 90, "no further back than 90 days");
    assert_eq!(old_rows[0].0, today.plus(-90).days());

    // Three missed nights: the next run fills them on from the last row, with the same truth.
    scoped_exec(
        &pool,
        workspace,
        "DELETE FROM daily_snapshots WHERE project_id = $1 \
         AND day >= (now() AT TIME ZONE 'UTC')::date - 3",
        &[project.as_uuid()],
    )
    .await;
    due_now(&pool).await;
    run_due_jobs(&pool).await.unwrap();
    assert_eq!(
        counts(snapshot_rows(&pool, workspace, project).await),
        expected
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_report_sums_time_in_each_open_status(pool: PgPool) {
    let (workspace, ada_id) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, project, states) = with_project(&server, &pool, workspace, ada_id).await;
    let todo = state_in(&states, StatusCategory::Todo).id;
    let started = state_in(&states, StatusCategory::InProgress).id;
    let done = state_in(&states, StatusCategory::Done).id;
    let (waiting, working, finished) = (new_ids().1, new_ids().1, new_ids().1);
    for (issue, title) in [
        (waiting, "Waiting"),
        (working, "Working"),
        (finished, "Finished"),
    ] {
        ada.ack(issue_op(issue, project, todo, title)).await;
    }
    let to = |id, state| Op::MoveIssue {
        id,
        state,
        sort_key: SortKey::spread(1).unwrap().remove(0),
    };
    ada.ack(to(working, started)).await;
    ada.ack(to(finished, done)).await;
    backdate(&pool, workspace, 10).await;
    moved_ago(&pool, workspace, working, 4).await;
    moved_ago(&pool, workspace, finished, 9).await;

    let report = insights(&mut ada, project).await.unwrap();
    let day = 24 * 60;
    let spent: Vec<_> = report
        .status_time
        .iter()
        .map(|s| (s.state, s.minutes, s.issues))
        .collect();
    assert_eq!(spent.len(), 2, "done is left out: {spent:?}");
    let (todo_row, started_row) = (spent[0], spent[1]);
    assert_eq!((todo_row.0, todo_row.2), (todo, 3), "in workflow order");
    assert!(
        todo_row.1.abs_diff(10 * day + 6 * day + day) <= 2,
        "10 + 6 + 1 days in todo: {todo_row:?}"
    );
    assert_eq!((started_row.0, started_row.2), (started, 1));
    assert!(started_row.1.abs_diff(4 * day) <= 2, "{started_row:?}");
    let longest: Vec<Vec<_>> = report
        .status_time
        .iter()
        .map(|s| s.longest.iter().map(|(id, m)| (*id, m / day)).collect())
        .collect();
    assert_eq!(
        longest,
        [vec![(waiting, 10)], vec![(working, 4)]],
        "only the tasks still there, since their last move"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn admins_set_the_time_zone_and_days_follow_it(pool: PgPool) {
    let (workspace, ada_id) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, project, _) = with_project(&server, &pool, workspace, ada_id).await;
    let bo_id = member(&pool, workspace, "bo", "member").await;
    let mut bo = connect(&server, &pool, workspace, bo_id).await;
    let zone = |name: &str| Op::SetTimeZone { name: name.into() };
    assert_eq!(bo.reject(zone("Asia/Karachi")).await, RejectCode::Forbidden);
    assert_eq!(ada.reject(zone("Mars/Base")).await, RejectCode::Invalid);
    assert_eq!(ada.reject(zone(&"A".repeat(65))).await, RejectCode::Invalid);
    let fresh = Client::connect(&server, workspace, &session(&pool, bo_id).await)
        .await
        .hello(0)
        .await
        .rows;
    assert!(
        fresh
            .iter()
            .any(|row| matches!(row, Row::TimeZone(z) if z.name == "UTC")),
        "every member starts with the zone"
    );

    ada.ack(zone("Asia/Karachi")).await;
    bo.changes_until(|c| matches!(&c.row, Row::TimeZone(z) if z.name == "Asia/Karachi"))
        .await;
    let karachi: i32 =
        sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Asia/Karachi')::date - DATE '1970-01-01'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        insights(&mut ada, project).await.unwrap().today,
        Day::from_days(karachi)
    );
    assert!(
        at_0005_in(&pool, workspace, "Asia/Karachi").await,
        "the nightly run moves to 00:05 in the new zone"
    );
    due_now(&pool).await;
    assert_eq!(run_due_jobs(&pool).await.unwrap(), 1);
    assert!(
        at_0005_in(&pool, workspace, "Asia/Karachi").await,
        "and comes back there after it ran"
    );
}

/// Whether `workspace`'s nightly run is due at the next 00:05 in `zone`.
async fn at_0005_in(pool: &PgPool, workspace: WorkspaceId, zone: &str) -> bool {
    sqlx::query_scalar(
        "SELECT run_at = (date_trunc('day', now() AT TIME ZONE $2) \
                          + interval '1 day 5 minutes') AT TIME ZONE $2 \
         FROM jobs WHERE workspace_id = $1",
    )
    .bind(workspace.as_uuid())
    .bind(zone)
    .fetch_one(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_nightly_run_compacts_old_history_but_keeps_each_projects_floor(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut owner, project, states) = with_project(&server, &pool, workspace, ada).await;
    let todo = state_in(&states, StatusCategory::Todo).id;
    owner
        .ack(issue_op(
            IssueId::from_uuid(Uuid::now_v7()),
            project,
            todo,
            "One",
        ))
        .await;
    // Two rows aged past the keep window: one ordinary, one that is the project's floor
    // (sync_id 0, below every made id).
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO change_log (workspace_id, project_id, entity, entity_id, op, payload,
             created_at)
         SELECT workspace_id, project_id, entity, entity_id, op, payload,
             now() - interval '60 days'
         FROM change_log WHERE project_id = $1 ORDER BY sync_id LIMIT 1",
    )
    .bind(project.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO change_log (sync_id, workspace_id, project_id, entity, entity_id, op,
             payload, created_at) OVERRIDING SYSTEM VALUE
         SELECT 0, workspace_id, project_id, entity, entity_id, op, payload,
             now() - interval '60 days'
         FROM change_log WHERE project_id = $1 ORDER BY sync_id LIMIT 1",
    )
    .bind(project.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();

    due_now(&pool).await;
    assert!(run_due_jobs(&pool).await.unwrap() >= 1);

    let old: i64 = scoped_number(
        &pool,
        workspace,
        "SELECT count(*) FROM change_log WHERE created_at < now() - interval '59 days'",
    )
    .await;
    assert_eq!(old, 1, "only the floor is left of the old rows");
    let floor: i64 = scoped_number(
        &pool,
        workspace,
        "SELECT min(sync_id) FROM change_log WHERE project_id IS NOT NULL",
    )
    .await;
    assert_eq!(floor, 0, "the project's oldest row stays");
}

/// `project`'s to-do status.
async fn first_todo(
    pool: &PgPool,
    workspace: WorkspaceId,
    project: ProjectId,
) -> domain::WorkflowStateId {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let id = sqlx::query_scalar(
        "SELECT id FROM workflow_states WHERE project_id = $1 AND category = 'todo'",
    )
    .bind(project.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    domain::WorkflowStateId::from_uuid(id)
}

#[sqlx::test(migrations = "../../migrations")]
async fn workspace_insights_add_up_the_readable_projects_and_take_medians_from_tasks(pool: PgPool) {
    let (workspace, ada_id) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, web, states) = with_project(&server, &pool, workspace, ada_id).await;
    let (todo, done) = (
        state_in(&states, StatusCategory::Todo).id,
        state_in(&states, StatusCategory::Done).id,
    );
    let secret = new_ids().0;
    ada.ack(project_op(secret, "SEC", Visibility::Private))
        .await;
    let finished: Vec<IssueId> = (0..3).map(|_| new_ids().1).collect();
    for id in &finished {
        ada.ack(issue_op(*id, web, todo, "Done one")).await;
        ada.ack(Op::MoveIssue {
            id: *id,
            state: done,
            sort_key: SortKey::spread(1).unwrap().remove(0),
        })
        .await;
    }
    ada.ack(issue_op(new_ids().1, web, todo, "Open one")).await;
    let hidden_todo = first_todo(&pool, workspace, secret).await;
    let hidden = new_ids().1;
    ada.ack(issue_op(hidden, secret, hidden_todo, "Secret"))
        .await;
    let today = today(&pool).await;
    ada.ack(log(finished[0], today, 30)).await;
    ada.ack(log(hidden, today, 45)).await;
    // The three took 10, 20 and 90 hours, so the middle one is 20: not a mean, nor a sum.
    for (id, hours) in finished.iter().zip([10, 20, 90]) {
        scoped_exec(
            &pool,
            workspace,
            &format!(
                "UPDATE issues SET started_at = completed_at - interval '{hours} hours'
                 WHERE id = $1"
            ),
            &[id.as_uuid()],
        )
        .await;
    }
    for (project, doing) in [(web, 2), (secret, 5)] {
        scoped_exec(
            &pool,
            workspace,
            &format!(
                "INSERT INTO daily_snapshots (workspace_id, project_id, day, backlog, todo,
                     in_progress, done, canceled, points_remaining, minutes_logged, cost_minor)
                 VALUES ($1, $2, DATE '1970-01-01' + {}, 1, 1, {doing}, 1, 0,
                     0, 0, 0)",
                today.plus(-1).days()
            ),
            &[workspace.as_uuid(), project.as_uuid()],
        )
        .await;
    }

    let mut ada = connect(&server, &pool, workspace, ada_id).await;
    let all = report_of(&mut ada, None).await.unwrap();
    assert_eq!((all.open, all.done), (2, 3));
    assert_eq!(all.throughput.last(), Some(&3));
    assert_eq!(all.cycle_median, Some(20));
    assert_eq!(all.hours.daily, [(today, 75)]);
    let yesterday = all.flow.iter().find(|d| d.day == today.plus(-1)).unwrap();
    assert_eq!(yesterday.counts, [2, 2, 7, 2, 0]);
    assert_eq!(
        (&all.money, &all.by_member, &all.cycles, all.hours.budget),
        (&None, &None, &None, None),
        "no money, people or budgets across projects"
    );

    let ben_id = member(&pool, workspace, "ben", "member").await;
    ada.ack(Op::SetProjectRole {
        project: web,
        user: ben_id,
        role: Some(domain::ProjectRole::Member),
    })
    .await;
    let mut ben = connect(&server, &pool, workspace, ben_id).await;
    let seen = report_of(&mut ben, None).await.unwrap();
    assert_eq!(seen.open, 1, "a private project stays out");
    assert_eq!(seen.hours.daily, [(today, 30)]);
    let yesterday = seen.flow.iter().find(|d| d.day == today.plus(-1)).unwrap();
    assert_eq!(yesterday.counts[2], 2);

    let guest_id = member(&pool, workspace, "gus", "guest").await;
    let mut guest = connect(&server, &pool, workspace, guest_id).await;
    assert_eq!(report_of(&mut guest, None).await, None);

    scoped_exec(
        &pool,
        workspace,
        "UPDATE projects SET archived_at = now() WHERE id = $1",
        &[secret.as_uuid()],
    )
    .await;
    let mut ada = connect(&server, &pool, workspace, ada_id).await;
    let live = report_of(&mut ada, None).await.unwrap();
    assert_eq!(live.open, 1, "an archived project stays out");
    assert_eq!(live.hours.daily, [(today, 30)]);
}
