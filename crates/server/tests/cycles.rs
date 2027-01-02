#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use common::{
    Client, Server, issue_op, member, new_ids, project_op, scoped_exec, session, start, state_in,
};
use domain::{
    CycleId, Day, IssueId, ProjectId, ProjectRole, SortKey, StatusCategory, UserId, Visibility,
    WorkflowStateId, WorkspaceId,
};
use protocol::{
    ClientMessage, CycleDone, CyclePatch, CycleRow, IssuePatch, Op, RejectCode, Report, Row,
    ServerMessage, Set,
};
use server::{bootstrap, run_due_jobs};
use sqlx::PgPool;
use uuid::Uuid;

struct States {
    todo: WorkflowStateId,
    done: WorkflowStateId,
    canceled: WorkflowStateId,
}

struct Fixture {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    ada: UserId,
    owner: Client,
    project: ProjectId,
    states: States,
    today: Day,
}

async fn fixture(pool: PgPool) -> Fixture {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let mut owner = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    owner.hello(0).await;
    let (project, _) = new_ids();
    let states = new_project(&mut owner, project, "WEB").await;
    let today = Day::from_days(
        sqlx::query_scalar::<_, i32>("SELECT (now() AT TIME ZONE 'UTC')::date - DATE '1970-01-01'")
            .fetch_one(&pool)
            .await
            .unwrap(),
    );
    Fixture {
        pool,
        server,
        workspace,
        ada,
        owner,
        project,
        states,
        today,
    }
}

async fn new_project(owner: &mut Client, project: ProjectId, key: &str) -> States {
    owner
        .ack(project_op(project, key, Visibility::Public))
        .await;
    let seen = owner
        .changes_until(|c| {
            matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled && s.project == project)
        })
        .await;
    States {
        todo: state_in(&seen, StatusCategory::Todo).id,
        done: state_in(&seen, StatusCategory::Done).id,
        canceled: state_in(&seen, StatusCategory::Canceled).id,
    }
}

fn create(id: CycleId, project: ProjectId, starts: Day, ends: Day) -> Op {
    Op::CreateCycle {
        id,
        project,
        starts,
        ends,
    }
}

fn new_cycle() -> CycleId {
    CycleId::from_uuid(Uuid::now_v7())
}

fn in_cycle(issue: IssueId, cycle: Option<CycleId>) -> Op {
    Op::UpdateIssue {
        id: issue,
        patch: IssuePatch {
            cycle: Some(Set::from_option(cycle)),
            ..IssuePatch::default()
        },
    }
}

/// Cycles in `rows`, by project then number.
fn cycles(rows: &[Row]) -> Vec<CycleRow> {
    let mut cycles: Vec<CycleRow> = rows
        .iter()
        .filter_map(|row| match row {
            Row::Cycle(cycle) => Some(cycle.clone()),
            _ => None,
        })
        .collect();
    cycles.sort_by_key(|c| (c.project, c.number));
    cycles
}

impl Fixture {
    async fn person(&mut self, name: &str, role: ProjectRole) -> Client {
        let user = member(&self.pool, self.workspace, name, "member").await;
        self.owner
            .ack(Op::SetProjectRole {
                project: self.project,
                user,
                role: Some(role),
            })
            .await;
        let token = session(&self.pool, user).await;
        let mut client = Client::connect(&self.server, self.workspace, &token).await;
        client.hello(0).await;
        client
    }

    /// A cycle from `starts` to `ends` days after today.
    async fn cycle(&mut self, starts: i32, ends: i32) -> CycleId {
        let id = new_cycle();
        let op = create(
            id,
            self.project,
            self.today.plus(starts),
            self.today.plus(ends),
        );
        self.owner.ack(op).await;
        id
    }

    /// An issue with `points` in `state`, in `cycle`.
    async fn issue(&mut self, points: u16, state: WorkflowStateId, cycle: CycleId) -> IssueId {
        let id = IssueId::from_uuid(Uuid::now_v7());
        let op = issue_op(id, self.project, self.states.todo, "Work");
        self.owner.ack(op).await;
        self.owner
            .ack(Op::UpdateIssue {
                id,
                patch: IssuePatch {
                    estimate: Some(Set::To(points)),
                    cycle: Some(Set::To(cycle)),
                    ..IssuePatch::default()
                },
            })
            .await;
        if state != self.states.todo {
            let sort_key = SortKey::spread(1).unwrap().pop().unwrap();
            self.owner
                .ack(Op::MoveIssue {
                    id,
                    state,
                    sort_key,
                })
                .await;
        }
        id
    }

    /// Moves the issue's completion `days` back.
    async fn completed_ago(&self, issue: IssueId, days: i32) {
        scoped_exec(
            &self.pool,
            self.workspace,
            &format!(
                "UPDATE issues SET completed_at = now() - interval '{days} days' WHERE id = $1"
            ),
            &[issue.as_uuid()],
        )
        .await;
    }

    /// The owner on a new connection, with the snapshot it got.
    async fn fresh(&self) -> (Client, Vec<Row>) {
        let token = session(&self.pool, self.ada).await;
        let mut client = Client::connect(&self.server, self.workspace, &token).await;
        let rows = client.hello(0).await.rows;
        (client, rows)
    }
}

async fn report(client: &mut Client, project: ProjectId) -> Report {
    client
        .send(
            Uuid::now_v7(),
            ClientMessage::LoadInsights {
                project: Some(project),
            },
        )
        .await;
    loop {
        if let ServerMessage::Insights {
            project: answered,
            report,
        } = client.recv().await
        {
            assert_eq!(answered, Some(project));
            return *report.unwrap();
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn cycles_are_numbered_per_project_and_made_by_managers(pool: PgPool) {
    let mut f = fixture(pool).await;
    let first = f.cycle(0, 13).await;
    let second = f.cycle(14, 27).await;
    let mut dana = f.person("dana", ProjectRole::Member).await;
    let refused = create(new_cycle(), f.project, f.today.plus(30), f.today.plus(40));
    assert_eq!(
        dana.reject(refused).await,
        RejectCode::Forbidden,
        "cycles are for project managers"
    );
    let (other, _) = new_ids();
    new_project(&mut f.owner, other, "OPS").await;
    let third = new_cycle();
    f.owner
        .ack(create(third, other, f.today, f.today.plus(6)))
        .await;

    let numbered: Vec<(CycleId, u32, Day, Day)> = cycles(&f.fresh().await.1)
        .iter()
        .map(|c| (c.id, c.number, c.starts, c.ends))
        .collect();
    assert_eq!(
        numbered,
        [
            (first, 1, f.today, f.today.plus(13)),
            (second, 2, f.today.plus(14), f.today.plus(27)),
            (third, 1, f.today, f.today.plus(6)),
        ]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn cycles_never_overlap_and_last_one_to_fifty_six_days(pool: PgPool) {
    let mut f = fixture(pool).await;
    f.cycle(0, 13).await;
    let t = f.today;
    for (starts, ends, code) in [
        (13, 20, RejectCode::Conflict),
        (-5, 0, RejectCode::Conflict),
        (5, 4, RejectCode::Invalid),
        (14, 70, RejectCode::Invalid),
    ] {
        let op = create(new_cycle(), f.project, t.plus(starts), t.plus(ends));
        assert_eq!(f.owner.reject(op).await, code, "{starts}..{ends}");
    }
    let far = create(
        new_cycle(),
        f.project,
        Day::from_days(i32::MAX - 3),
        Day::from_days(i32::MAX),
    );
    assert_eq!(f.owner.reject(far).await, RejectCode::Invalid);
    f.cycle(14, 14 + 55).await;
    let (other, _) = new_ids();
    new_project(&mut f.owner, other, "OPS").await;
    f.owner.ack(create(new_cycle(), other, t, t.plus(13))).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn issues_join_and_leave_cycles_of_their_project(pool: PgPool) {
    let mut f = fixture(pool).await;
    let cycle = f.cycle(0, 13).await;
    let issue = IssueId::from_uuid(Uuid::now_v7());
    f.owner
        .ack(issue_op(issue, f.project, f.states.todo, "Login"))
        .await;
    let mut dana = f.person("dana", ProjectRole::Member).await;
    dana.ack(in_cycle(issue, Some(cycle))).await;
    f.owner
        .changes_until(
            |c| matches!(&c.row, Row::Issue(i) if i.id == issue && i.cycle == Some(cycle)),
        )
        .await;

    let (other, _) = new_ids();
    new_project(&mut f.owner, other, "OPS").await;
    let foreign = new_cycle();
    f.owner
        .ack(create(foreign, other, f.today, f.today.plus(6)))
        .await;
    let archived = f.cycle(20, 25).await;
    f.owner
        .ack(Op::ArchiveCycle {
            id: archived,
            archived: true,
        })
        .await;
    for refused in [foreign, archived, new_cycle()] {
        assert_eq!(
            f.owner.reject(in_cycle(issue, Some(refused))).await,
            RejectCode::Invalid
        );
    }
    f.owner.ack(in_cycle(issue, None)).await;
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(f.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let (stored, history): (Option<Uuid>, i64) = sqlx::query_as(
        "SELECT (SELECT cycle_id FROM issues WHERE id = $1), \
                (SELECT count(*) FROM activity WHERE issue_id = $1 AND field = 'cycle')",
    )
    .bind(issue.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!((stored, history), (None, 2), "joined then left");
}

#[sqlx::test(migrations = "../../migrations")]
async fn archiving_hides_a_cycle_and_restoring_checks_its_days(pool: PgPool) {
    let mut f = fixture(pool).await;
    let first = f.cycle(0, 13).await;
    let mut dana = f.person("dana", ProjectRole::Member).await;
    let archive = |id, archived| Op::ArchiveCycle { id, archived };
    assert_eq!(
        dana.reject(archive(first, true)).await,
        RejectCode::Forbidden
    );
    f.owner.ack(archive(first, true)).await;
    assert!(
        cycles(&f.fresh().await.1).is_empty(),
        "archived cycles leave the snapshot"
    );
    let replacement = f.cycle(0, 13).await;
    assert_eq!(
        f.owner.reject(archive(first, false)).await,
        RejectCode::Conflict,
        "its days are taken"
    );
    f.owner.ack(archive(replacement, true)).await;
    f.owner.ack(archive(first, false)).await;
    let live: Vec<(CycleId, u32)> = cycles(&f.fresh().await.1)
        .iter()
        .map(|c| (c.id, c.number))
        .collect();
    assert_eq!(live, [(first, 1)]);
    assert_eq!(
        f.owner.reject(archive(new_cycle(), true)).await,
        RejectCode::NotFound
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_report_shows_the_current_cycle_and_what_ended_ones_finished(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (done, todo, canceled) = (f.states.done, f.states.todo, f.states.canceled);
    let oldest = f.cycle(-30, -17).await;
    let last = f.cycle(-16, -2).await;
    let current = f.cycle(-1, 12).await;
    f.cycle(13, 26).await;
    let early = f.issue(8, done, oldest).await;
    f.completed_ago(early, 20).await;
    let in_time = f.issue(4, done, last).await;
    f.completed_ago(in_time, 5).await;
    f.issue(1, done, last).await;
    f.issue(3, done, current).await;
    f.issue(5, todo, current).await;
    f.issue(2, canceled, current).await;
    for (id, days) in [(oldest, 17), (last, 2)] {
        let sql = format!(
            "UPDATE cycles SET completed_at = now() - interval '{days} days', \
                 created_at = now() - interval '40 days' WHERE id = $1"
        );
        scoped_exec(&f.pool, f.workspace, &sql, &[id.as_uuid()]).await;
    }

    let report_now = report(&mut f.owner, f.project).await;
    let cycles = report_now.cycles.unwrap();
    let shown = cycles.shown.unwrap();
    assert_eq!(
        (shown.id, shown.number, shown.starts, shown.ends),
        (current, 3, f.today.plus(-1), f.today.plus(12))
    );
    let today = shown.days.last().unwrap();
    assert_eq!(
        (
            today.day,
            today.scope_points,
            today.done_points,
            today.scope_issues,
            today.done_issues
        ),
        (f.today, 8, 3, 2, 1),
        "canceled work leaves the scope"
    );
    assert_eq!(
        cycles.ended,
        [
            CycleDone {
                number: 1,
                points: 8,
                issues: 1
            },
            CycleDone {
                number: 2,
                points: 4,
                issues: 1
            },
        ],
        "work finished after a cycle ended does not count for it"
    );

    let (plain, _) = new_ids();
    new_project(&mut f.owner, plain, "OPS").await;
    let (mut other, _) = f.fresh().await;
    assert_eq!(
        report(&mut other, plain).await.cycles,
        None,
        "projects without cycles see nothing new"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_nightly_run_snapshots_cycles_that_span_yesterday(pool: PgPool) {
    let mut f = fixture(pool).await;
    let current = f.cycle(-1, 12).await;
    scoped_exec(
        &f.pool,
        f.workspace,
        "UPDATE cycles SET created_at = now() - interval '2 days' WHERE id = $1",
        &[current.as_uuid()],
    )
    .await;
    let ended = f.cycle(-30, -17).await;
    f.cycle(20, 30).await;
    f.issue(3, f.states.todo, current).await;
    f.issue(2, f.states.done, ended).await;
    let sql = "UPDATE cycles SET completed_at = now() - interval '17 days' WHERE id = $1";
    scoped_exec(&f.pool, f.workspace, sql, &[ended.as_uuid()]).await;
    // Made today, so it has no figures for yesterday although its days include it.
    let (other, _) = new_ids();
    new_project(&mut f.owner, other, "OPS").await;
    f.owner
        .ack(create(
            new_cycle(),
            other,
            f.today.plus(-1),
            f.today.plus(5),
        ))
        .await;
    // A day records what was there as it ended: the issues and their moves were yesterday.
    for table in ["issues", "activity"] {
        scoped_exec(
            &f.pool,
            f.workspace,
            &format!("UPDATE {table} SET created_at = created_at - interval '1 day'"),
            &[],
        )
        .await;
    }
    // A second run the same night rewrites the same row.
    for _ in 0..2 {
        sqlx::query("UPDATE jobs SET run_at = now() - interval '1 second'")
            .execute(&f.pool)
            .await
            .unwrap();
        assert_eq!(run_due_jobs(&f.pool).await.unwrap(), 1);
    }

    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(f.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let rows: Vec<(Uuid, i32, i32, i32)> = sqlx::query_as(
        "SELECT cycle_id, day - DATE '1970-01-01', scope_points, done_points FROM cycle_snapshots",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    drop(tx);
    assert_eq!(rows, [(current.as_uuid(), f.today.plus(-1).days(), 3, 0)]);

    let days: Vec<(Day, u32)> = report(&mut f.owner, f.project)
        .await
        .cycles
        .unwrap()
        .shown
        .unwrap()
        .days
        .iter()
        .map(|d| (d.day, d.scope_points))
        .collect();
    assert_eq!(days, [(f.today.plus(-1), 3), (f.today, 3)]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn missed_cycle_days_are_filled_from_the_day_it_was_made(pool: PgPool) {
    let mut f = fixture(pool).await;
    let current = f.cycle(-6, 6).await;
    f.issue(3, f.states.todo, current).await;
    let finished = f.issue(2, f.states.done, current).await;
    let late = f.issue(5, f.states.todo, current).await;
    // The cycle and its issues are four days old; one was done two days ago, one joined
    // yesterday.
    for table in ["cycles", "issues", "activity"] {
        scoped_exec(
            &f.pool,
            f.workspace,
            &format!("UPDATE {table} SET created_at = created_at - interval '4 days'"),
            &[],
        )
        .await;
    }
    let ago = |table: &str, days: i32, only: &str| {
        format!("UPDATE {table} SET created_at = now() - interval '{days} days' WHERE {only}")
    };
    let state = ago("activity", 2, "issue_id = $1 AND field = 'state'");
    scoped_exec(&f.pool, f.workspace, &state, &[finished.as_uuid()]).await;
    for table in ["issues", "activity"] {
        let column = if table == "issues" { "id" } else { "issue_id" };
        let sql = ago(table, 1, &format!("{column} = $1"));
        scoped_exec(&f.pool, f.workspace, &sql, &[late.as_uuid()]).await;
    }
    sqlx::query("UPDATE jobs SET run_at = now() - interval '1 second'")
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(run_due_jobs(&f.pool).await.unwrap(), 1);

    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(f.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let rows: Vec<(i32, i32, i32, i32, i32)> = sqlx::query_as(
        "SELECT day - DATE '1970-01-01', scope_points, done_points, scope_issues, done_issues \
         FROM cycle_snapshots ORDER BY day",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    drop(tx);
    let today = f.today.days();
    let rows: Vec<_> = rows
        .into_iter()
        .map(|(day, a, b, c, d)| (day - today, a, b, c, d))
        .collect();
    assert_eq!(
        rows,
        [
            (-4, 5, 0, 2, 0),
            (-3, 5, 0, 2, 0),
            (-2, 5, 2, 2, 1),
            (-1, 10, 2, 3, 1)
        ],
        "each day as it ended, none before the cycle was made"
    );
}

fn change(id: CycleId, patch: CyclePatch) -> Op {
    Op::UpdateCycle { id, patch }
}

fn complete(id: CycleId, to: Option<CycleId>) -> Op {
    Op::CompleteCycle { id, to, undo: None }
}

fn reopen(id: CycleId, from: Option<CycleId>, issues: &[IssueId]) -> Op {
    Op::CompleteCycle {
        id,
        to: from,
        undo: Some(issues.to_vec()),
    }
}

impl Fixture {
    /// Where a new device sees `issues`.
    async fn cycles_of(&self, issues: &[IssueId]) -> Vec<Option<CycleId>> {
        let rows = self.fresh().await.1;
        let cycle = |id: &IssueId| {
            rows.iter().find_map(|row| match row {
                Row::Issue(issue) if issue.id == *id => Some(issue.cycle),
                _ => None,
            })
        };
        issues.iter().map(|id| cycle(id).unwrap()).collect()
    }

    /// What a counting query finds in the workspace.
    async fn count(&self, sql: &'static str) -> i64 {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_scalar(sql).fetch_one(&mut *tx).await.unwrap()
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_changed_sprint_shows_for_others_and_in_snapshots(pool: PgPool) {
    let mut f = fixture(pool).await;
    let sprint = f.cycle(0, 13).await;
    let mut dana = f.person("dana", ProjectRole::Member).await;
    let patch = CyclePatch {
        name: Some("  Beta push ".into()),
        goal: Some("Ship sign-in".into()),
        starts: Some(f.today.plus(1)),
        ends: Some(f.today.plus(10)),
    };
    assert_eq!(
        dana.reject(change(sprint, patch.clone())).await,
        RejectCode::Forbidden
    );
    f.owner.ack(change(sprint, patch)).await;
    let seen = dana
        .changes_until(|c| matches!(&c.row, Row::Cycle(c) if !c.name.is_empty()))
        .await;
    let expected = CycleRow {
        id: sprint,
        project: f.project,
        number: 1,
        starts: f.today.plus(1),
        ends: f.today.plus(10),
        archived: false,
        name: "Beta push".into(),
        goal: "Ship sign-in".into(),
        completed: None,
    };
    let rows: Vec<Row> = seen.into_iter().map(|change| change.row).collect();
    assert_eq!(cycles(&rows).last(), Some(&expected));
    assert_eq!(cycles(&f.fresh().await.1), std::slice::from_ref(&expected));

    // An empty name clears it and leaves the rest.
    let unnamed = CyclePatch {
        name: Some(String::new()),
        ..CyclePatch::default()
    };
    f.owner.ack(change(sprint, unnamed)).await;
    let expected = CycleRow {
        name: String::new(),
        ..expected
    };
    assert_eq!(cycles(&f.fresh().await.1), [expected]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn changing_a_sprint_follows_the_rules_of_making_one(pool: PgPool) {
    let mut f = fixture(pool).await;
    let sprint = f.cycle(0, 13).await;
    f.cycle(14, 27).await;
    let gone = f.cycle(40, 45).await;
    f.owner
        .ack(Op::ArchiveCycle {
            id: gone,
            archived: true,
        })
        .await;
    let t = f.today;
    let days = |starts: Option<i32>, ends: Option<i32>| CyclePatch {
        starts: starts.map(|n| t.plus(n)),
        ends: ends.map(|n| t.plus(n)),
        ..CyclePatch::default()
    };
    let named = |name: usize, goal: usize| CyclePatch {
        name: Some("n".repeat(name)),
        goal: Some("g".repeat(goal)),
        ..CyclePatch::default()
    };
    for (patch, code) in [
        (days(None, Some(14)), RejectCode::Conflict),
        (days(Some(14), None), RejectCode::Invalid),
        (days(Some(-50), None), RejectCode::Invalid),
        (named(61, 1), RejectCode::Invalid),
        (named(1, 201), RejectCode::Invalid),
        (CyclePatch::default(), RejectCode::Invalid),
    ] {
        let what = format!("{patch:?}");
        assert_eq!(f.owner.reject(change(sprint, patch)).await, code, "{what}");
    }
    for unknown in [gone, new_cycle()] {
        assert_eq!(
            f.owner.reject(change(unknown, named(1, 1))).await,
            RejectCode::NotFound
        );
    }
    f.owner.ack(change(sprint, named(60, 200))).await;
    f.owner.ack(change(sprint, days(Some(-42), None))).await;
}

/// E1.
#[sqlx::test(migrations = "../../migrations")]
async fn completing_a_sprint_moves_its_open_issues_and_undo_returns_them(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (todo, done, canceled) = (f.states.todo, f.states.done, f.states.canceled);
    let sprint = f.cycle(-3, 10).await;
    let next = f.cycle(11, 24).await;
    let mut issues = Vec::new();
    for state in [todo, todo, todo, done, canceled] {
        issues.push(f.issue(2, state, sprint).await);
    }
    let archived = f.issue(1, todo, sprint).await;
    f.owner
        .ack(Op::UpdateIssue {
            id: archived,
            patch: IssuePatch {
                archived: Some(true),
                ..IssuePatch::default()
            },
        })
        .await;
    let other = f.issue(2, todo, next).await;
    let mut dana = f.person("dana", ProjectRole::Member).await;
    assert_eq!(
        dana.reject(complete(sprint, Some(next))).await,
        RejectCode::Forbidden
    );
    let moves = "SELECT count(*) FROM activity WHERE field = 'cycle'";
    let logged = "SELECT count(*) FROM change_log";
    let before = (f.count(moves).await, f.count(logged).await);

    f.owner.ack(complete(sprint, Some(next))).await;
    let (s, n) = (Some(sprint), Some(next));
    assert_eq!(f.cycles_of(&issues).await, [n, n, n, s, s]);
    assert_eq!(f.count(moves).await - before.0, 3, "one entry for each");
    assert_eq!(f.count(logged).await - before.1, 4, "the sprint and 3");
    let row = cycles(&f.fresh().await.1).remove(0);
    assert_eq!((row.id, row.completed), (sprint, Some(f.today)));
    dana.changes_until(|c| matches!(&c.row, Row::Cycle(c) if c.completed.is_some()))
        .await;
    let left = "SELECT count(*) FROM issues WHERE cycle_id IS NOT NULL AND archived_at IS NOT NULL";
    assert_eq!(f.count(left).await, 1, "an archived issue stays in it");

    // Dana moves one on, and Undo leaves it there.
    dana.ack(in_cycle(issues[1], None)).await;
    // The app did not know of the third yet: it comes back all the same.
    let undo = reopen(sprint, n, &[&issues[..3], &[other][..]].concat());
    assert_eq!(dana.reject(undo).await, RejectCode::Forbidden);
    f.owner.ack(reopen(sprint, n, &issues[..2])).await;
    assert_eq!(f.cycles_of(&issues).await, [s, None, s, s, s]);
    assert_eq!(f.cycles_of(&[other]).await, [n]);
    assert_eq!(cycles(&f.fresh().await.1)[0].completed, None);
    assert_eq!(
        f.owner.reject(reopen(sprint, n, &issues[..3])).await,
        RejectCode::Conflict,
        "it is open"
    );

    // What went into a sprint that was completed too is that one's history.
    f.owner.ack(complete(sprint, Some(next))).await;
    let start = CyclePatch {
        starts: Some(f.today),
        ..CyclePatch::default()
    };
    f.owner.ack(change(next, start)).await;
    f.owner.ack(complete(next, None)).await;
    let undo = reopen(sprint, n, &issues[..3]);
    assert_eq!(f.owner.reject(undo).await, RejectCode::Conflict);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_completed_sprint_takes_no_issues_days_or_second_completion(pool: PgPool) {
    let mut f = fixture(pool).await;
    let sprint = f.cycle(-3, 10).await;
    let next = f.cycle(11, 24).await;
    let issue = f.issue(2, f.states.todo, sprint).await;
    let (other, _) = new_ids();
    new_project(&mut f.owner, other, "OPS").await;
    let foreign = new_cycle();
    f.owner
        .ack(create(foreign, other, f.today, f.today.plus(6)))
        .await;
    for (op, code) in [
        (complete(next, None), RejectCode::Conflict),
        (complete(sprint, Some(sprint)), RejectCode::Invalid),
        (complete(sprint, Some(foreign)), RejectCode::Invalid),
        (complete(new_cycle(), None), RejectCode::NotFound),
    ] {
        let what = format!("{op:?}");
        assert_eq!(f.owner.reject(op).await, code, "{what}");
    }
    assert_eq!(f.cycles_of(&[issue]).await, [Some(sprint)], "nothing moved");

    f.owner.ack(complete(sprint, None)).await;
    assert_eq!(f.cycles_of(&[issue]).await, [None], "to the backlog");
    let ends = CyclePatch {
        ends: Some(f.today.plus(5)),
        ..CyclePatch::default()
    };
    for (op, code) in [
        (complete(sprint, None), RejectCode::Conflict),
        (in_cycle(issue, Some(sprint)), RejectCode::Invalid),
        (change(sprint, ends), RejectCode::Conflict),
    ] {
        let what = format!("{op:?}");
        assert_eq!(f.owner.reject(op).await, code, "{what}");
    }
    let goal = CyclePatch {
        goal: Some("Shipped".into()),
        ..CyclePatch::default()
    };
    f.owner.ack(change(sprint, goal)).await;

    // The days it did not use are free, and then it cannot open again.
    let early = CyclePatch {
        starts: Some(f.today),
        ..CyclePatch::default()
    };
    f.owner.ack(change(next, early)).await;
    assert_eq!(
        f.owner.reject(reopen(sprint, None, &[issue])).await,
        RejectCode::Conflict
    );
    assert_eq!(f.cycles_of(&[issue]).await, [None]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_sprint_runs_past_its_last_day_until_it_is_completed(pool: PgPool) {
    let mut f = fixture(pool).await;
    let late = f.cycle(-10, -2).await;
    f.cycle(-1, 12).await;
    let done = f.issue(3, f.states.done, late).await;
    f.issue(5, f.states.todo, late).await;
    let project = f.project;
    let cycles = report(&mut f.owner, project).await.cycles.unwrap();
    assert_eq!(cycles.ended, []);
    let shown = cycles.shown.unwrap();
    let day = shown.days.last().unwrap();
    assert_eq!(
        (shown.id, day.day, day.scope_points, day.done_points),
        (late, f.today.plus(-2), 8, 3),
        "as it stands now, on its last day"
    );
    // What was finished after the last day counts, up to the day it was completed.
    f.completed_ago(done, 1).await;
    f.owner.ack(complete(late, None)).await;
    let cycles = report(&mut f.owner, project).await.cycles.unwrap();
    assert_eq!(cycles.ended[0].points, 3);
    assert_ne!(cycles.shown.unwrap().id, late, "the next one runs");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_completed_sprint_is_over_in_the_report_and_keeps_its_burndown(pool: PgPool) {
    let mut f = fixture(pool).await;
    let sprint = f.cycle(-3, 10).await;
    f.issue(3, f.states.done, sprint).await;
    let open = f.issue(5, f.states.todo, sprint).await;
    f.owner.ack(complete(sprint, None)).await;
    let project = f.project;
    let report_now = report(&mut f.owner, project).await;
    let cycles = report_now.cycles.unwrap();
    assert_eq!(
        cycles.ended,
        [CycleDone {
            number: 1,
            points: 3,
            issues: 1,
        }]
    );
    let last = |days: &[protocol::CycleDay]| {
        let day = days.last().unwrap();
        (day.day, day.scope_points, day.done_points, day.scope_issues)
    };
    let shown = cycles.shown.unwrap();
    assert_eq!(
        last(&shown.days),
        (f.today, 8, 3, 2),
        "with the work that was left"
    );

    // Two days later the nightly run adds nothing after it.
    for sql in [
        "UPDATE cycles SET completed_at = now() - interval '2 days', created_at = now() - interval '3 days' WHERE id = $1",
        "UPDATE cycle_snapshots SET day = day - 2 WHERE cycle_id = $1",
    ] {
        scoped_exec(&f.pool, f.workspace, sql, &[sprint.as_uuid()]).await;
    }
    sqlx::query("UPDATE jobs SET run_at = now() - interval '1 second' WHERE kind = 'nightly'")
        .execute(&f.pool)
        .await
        .unwrap();
    run_due_jobs(&f.pool).await.unwrap();
    let after =
        "SELECT count(*) FROM cycle_snapshots WHERE day > (now() AT TIME ZONE 'UTC')::date - 2";
    assert_eq!(f.count(after).await, 0);
    // The rows moved without a synced change, so the owner's connection still has its old report.
    let mut lead = f.person("dana", ProjectRole::Lead).await;
    let shown = report(&mut lead, project).await.cycles.unwrap().shown;
    let days = shown.unwrap().days;
    assert_eq!(last(&days), (f.today.plus(-2), 8, 3, 2));

    // Opened again, it runs with live figures.
    f.owner.ack(reopen(sprint, None, &[open])).await;
    let shown = report(&mut f.owner, project).await.cycles.unwrap().shown;
    assert_eq!(last(&shown.unwrap().days), (f.today, 8, 3, 2));
}
