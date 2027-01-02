#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use common::{
    Client, Server, issue_op, member, project_op, scoped_exec, session, state_in, with_project,
};
use domain::{
    Day, IssueId, ProjectId, ProjectRole, StatusCategory, TimeEntryId, UserId, Visibility,
    WorkspaceId,
};
use futures_util::StreamExt;
use protocol::{Change, IssueRow, Op, RejectCode, Row, Set, TimeEntryRow, TimeSource};
use server::bootstrap;
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

/// An owner (`ada`) with a project and two issues, and a member (`ben`) in the project.
struct Fixture {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    ada: Client,
    ada_token: String,
    ben: Client,
    ben_id: UserId,
    project: ProjectId,
    login: IssueId,
    docs: IssueId,
}

/// Two weeks ago: near enough to log on, whenever this runs.
fn day() -> Day {
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis();
    Day::from_ms(i64::try_from(now).unwrap()).plus(-14)
}

async fn fixture(pool: PgPool) -> Fixture {
    let (workspace, ada_id) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, project, states) = with_project(&server, &pool, workspace, ada_id).await;
    let ada_token = session(&pool, ada_id).await;
    let todo = state_in(&states, StatusCategory::Todo).id;
    let (login, docs) = (issue(), issue());
    ada.ack(issue_op(login, project, todo, "Login")).await;
    ada.ack(issue_op(docs, project, todo, "Docs")).await;
    let ben_id = member(&pool, workspace, "ben", "member").await;
    ada.ack(Op::SetProjectRole {
        project,
        user: ben_id,
        role: Some(ProjectRole::Member),
    })
    .await;
    let mut ben = Client::connect(&server, workspace, &session(&pool, ben_id).await).await;
    ben.hello(0).await;
    Fixture {
        pool,
        server,
        workspace,
        ada,
        ada_token,
        ben,
        ben_id,
        project,
        login,
        docs,
    }
}

fn issue() -> IssueId {
    IssueId::from_uuid(Uuid::now_v7())
}

fn entry() -> TimeEntryId {
    TimeEntryId::from_uuid(Uuid::now_v7())
}

fn start(id: TimeEntryId, issue: IssueId) -> Op {
    Op::StartTimer {
        id,
        issue,
        day: day(),
    }
}

fn log(id: TimeEntryId, issue: IssueId, day: Day, minutes: u16, note: &str) -> Op {
    Op::LogTime {
        id,
        issue,
        day,
        minutes,
        note: note.into(),
        billable: true,
        started_ms: None,
    }
}

fn entry_row(changes: &[Change], id: TimeEntryId) -> TimeEntryRow {
    changes
        .iter()
        .rev()
        .find_map(|c| match &c.row {
            Row::TimeEntry(e) if e.id == id => Some(e.clone()),
            _ => None,
        })
        .unwrap()
}

fn issue_row(changes: &[Change], id: IssueId) -> IssueRow {
    changes
        .iter()
        .rev()
        .find_map(|c| match &c.row {
            Row::Issue(i) if i.id == id => Some(i.clone()),
            _ => None,
        })
        .unwrap()
}

/// Waits for `issue` to show `minutes` logged.
fn logged(issue: IssueId, minutes: u32) -> impl Fn(&Change) -> bool {
    move |c| matches!(&c.row, Row::Issue(i) if i.id == issue && i.logged_minutes == minutes)
}

impl Fixture {
    /// Moves a running timer's start back, as if it had run that long.
    async fn backdate(&self, id: TimeEntryId, minutes: u32) {
        scoped_exec(
            &self.pool,
            self.workspace,
            &format!(
                "UPDATE time_entries SET started_at = started_at - interval '{minutes} minutes' \
                 WHERE id = $1"
            ),
            &[id.as_uuid()],
        )
        .await;
    }

    async fn running(&self, user: UserId) -> i64 {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_scalar(
            "SELECT count(*) FROM time_entries WHERE user_id = $1 AND source = 'timer' \
             AND ended_at IS NULL AND archived_at IS NULL",
        )
        .bind(user.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .unwrap()
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_timer_runs_at_a_time_and_stopping_logs_its_minutes(pool: PgPool) {
    let mut f = fixture(pool).await;
    let first = entry();
    f.ben.ack(start(first, f.login)).await;
    let changes = f
        .ben
        .changes_until(|c| matches!(&c.row, Row::TimeEntry(e) if e.id == first))
        .await;
    let row = entry_row(&changes, first);
    assert!(row.running(), "{row:?}");
    assert_eq!(
        (
            row.issue,
            row.project,
            row.user,
            row.day,
            row.source,
            row.minutes
        ),
        (f.login, f.project, f.ben_id, day(), TimeSource::Timer, 0)
    );
    assert!(row.started_ms.is_some());

    // Starting on another issue stops the first, in the same write.
    f.backdate(first, 25).await;
    let second = entry();
    f.ben.ack(start(second, f.docs)).await;
    let changes = f
        .ben
        .changes_until(|c| matches!(&c.row, Row::TimeEntry(e) if e.id == second))
        .await;
    let stopped = entry_row(&changes, first);
    assert!(!stopped.running());
    assert_eq!(stopped.minutes, 25);
    assert!(entry_row(&changes, second).running());
    assert_eq!(issue_row(&changes, f.login).logged_minutes, 25);
    assert_eq!(f.running(f.ben_id).await, 1);

    // Others see the issue total but never the entry.
    let seen = f.ada.changes_until(logged(f.login, 25)).await;
    assert!(
        !seen.iter().any(|c| matches!(c.row, Row::TimeEntry(_))),
        "{seen:?}"
    );

    // A stop under a minute logs nothing.
    f.ben.ack(Op::StopTimer { id: second }).await;
    let changes = f
        .ben
        .changes_until(|c| matches!(&c.row, Row::TimeEntry(e) if e.id == second && !e.running()))
        .await;
    assert!(entry_row(&changes, second).archived);
    assert_eq!(f.running(f.ben_id).await, 0);
    assert_eq!(
        f.ben.reject(Op::StopTimer { id: second }).await,
        RejectCode::Invalid,
        "already stopped"
    );
    assert_eq!(
        f.ada.reject(Op::StopTimer { id: first }).await,
        RejectCode::NotFound,
        "someone else's timer"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn time_logged_by_hand_can_change_and_go_away(pool: PgPool) {
    let mut f = fixture(pool).await;
    let id = entry();
    let long = "x".repeat(domain::NOTE_MAX + 1);
    for refused in [
        log(id, f.login, day(), 0, ""),
        log(id, f.login, day(), 1441, ""),
        log(id, f.login, Day::from_days(i32::MAX), 30, ""),
        log(id, f.login, day(), 30, &long),
    ] {
        assert_eq!(f.ben.reject(refused).await, RejectCode::Invalid);
    }
    f.ben.ack(log(id, f.login, day(), 90, "review")).await;
    let changes = f.ben.changes_until(logged(f.login, 90)).await;
    let row = entry_row(&changes, id);
    assert_eq!(
        (
            row.minutes,
            row.source,
            row.note.as_str(),
            row.billable,
            row.started_ms
        ),
        (90, TimeSource::Manual, "review", true, None)
    );

    let update = |minutes, archived| Op::UpdateTimeEntry {
        id,
        billable: None,
        minutes,
        archived,
        note: None,
        day: None,
        started_ms: None,
    };
    assert_eq!(
        f.ada.reject(update(Some(10), None)).await,
        RejectCode::NotFound,
        "only the owner"
    );
    assert_eq!(
        f.ben.reject(update(Some(0), None)).await,
        RejectCode::Invalid
    );
    f.ben.ack(update(Some(120), None)).await;
    f.ben.changes_until(logged(f.login, 120)).await;
    f.ben.ack(update(None, Some(true))).await;
    f.ben.changes_until(logged(f.login, 0)).await;
    f.ben.ack(update(None, Some(false))).await;
    f.ben.changes_until(logged(f.login, 120)).await;

    // A viewer cannot log time.
    let cy = member(&f.pool, f.workspace, "cy", "member").await;
    f.ada
        .ack(Op::SetProjectRole {
            project: f.project,
            user: cy,
            role: Some(ProjectRole::Viewer),
        })
        .await;
    let mut cy = Client::connect(&f.server, f.workspace, &session(&f.pool, cy).await).await;
    cy.hello(0).await;
    assert_eq!(
        cy.reject(start(entry(), f.login)).await,
        RejectCode::Forbidden
    );
    assert_eq!(
        cy.reject(log(entry(), f.login, day(), 30, "")).await,
        RejectCode::Forbidden
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn entries_reach_only_their_owner_and_purge_removes_them(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (mine, running) = (entry(), entry());
    f.ben.ack(log(mine, f.login, day(), 45, "")).await;
    f.ben.ack(start(running, f.docs)).await;

    let token = session(&f.pool, f.ben_id).await;
    let mut laptop = Client::connect(&f.server, f.workspace, &token).await;
    let rows = laptop.hello(0).await.rows;
    let entries: Vec<_> = rows
        .iter()
        .filter_map(|r| match r {
            Row::TimeEntry(e) => Some(e.id),
            _ => None,
        })
        .collect();
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert!(entries.contains(&mine) && entries.contains(&running));
    let login = rows
        .iter()
        .find_map(|r| match r {
            Row::Issue(i) if i.id == f.login => Some(i.logged_minutes),
            _ => None,
        })
        .unwrap();
    assert_eq!(login, 45);

    let mut ada_laptop = Client::connect(&f.server, f.workspace, &f.ada_token).await;
    let ada_rows = ada_laptop.hello(0).await.rows;
    assert!(
        !ada_rows.iter().any(|r| matches!(r, Row::TimeEntry(_))),
        "the workspace owner does not get ben's entries"
    );

    // Purging an issue takes its entries with it, running timer included.
    ada_laptop
        .ack(Op::UpdateIssue {
            id: f.docs,
            patch: protocol::IssuePatch {
                archived: Some(true),
                ..protocol::IssuePatch::default()
            },
        })
        .await;
    ada_laptop.ack(Op::PurgeIssue { id: f.docs }).await;
    assert_eq!(f.running(f.ben_id).await, 0);
    f.ben.ack(start(entry(), f.login)).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_running_or_hidden_entry_cannot_be_changed(pool: PgPool) {
    let mut f = fixture(pool).await;
    let archive = |id, archived| Op::UpdateTimeEntry {
        id,
        billable: None,
        minutes: None,
        archived: Some(archived),
        note: None,
        day: None,
        started_ms: None,
    };
    // A running timer is stopped, never archived.
    let running = entry();
    f.ben.ack(start(running, f.login)).await;
    assert_eq!(
        f.ben.reject(archive(running, true)).await,
        RejectCode::Invalid
    );
    // Under a minute it logged nothing, so there is nothing to bring back.
    f.ben.ack(Op::StopTimer { id: running }).await;
    assert_eq!(
        f.ben.reject(archive(running, false)).await,
        RejectCode::Invalid
    );
    assert_eq!(f.running(f.ben_id).await, 0);

    // Time in a private project ben has left is out of his reach.
    let secret = ProjectId::from_uuid(Uuid::now_v7());
    f.ada
        .ack(project_op(secret, "SEC", Visibility::Private))
        .await;
    let states = f
        .ada
        .changes_until(|c| matches!(&c.row, Row::State(s) if s.project == secret && s.category == StatusCategory::Canceled))
        .await;
    let task = issue();
    let todo = state_in(&states, StatusCategory::Todo).id;
    f.ada.ack(issue_op(task, secret, todo, "Secret")).await;
    let join = |role| Op::SetProjectRole {
        project: secret,
        user: f.ben_id,
        role,
    };
    f.ada.ack(join(Some(ProjectRole::Member))).await;
    let kept = entry();
    f.ben.ack(log(kept, task, day(), 30, "secret work")).await;
    f.ben.changes_until(logged(task, 30)).await;
    f.ada.ack(join(None)).await;
    assert_eq!(
        f.ben.reject(archive(kept, true)).await,
        RejectCode::NotFound
    );
    let token = session(&f.pool, f.ben_id).await;
    let mut laptop = Client::connect(&f.server, f.workspace, &token).await;
    let rows = laptop.hello(0).await.rows;
    assert!(
        !rows
            .iter()
            .any(|r| matches!(r, Row::TimeEntry(e) if e.id == kept)),
        "{rows:?}"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_submitted_week_locks_time_until_an_admin_decides(pool: PgPool) {
    let mut f = fixture(pool).await;
    let submit = || Op::SubmitWeek {
        week_start: day(),
        note: String::new(),
    };
    let decide = |approved, note: &str| Op::DecideWeek {
        user: f.ben_id,
        week_start: day(),
        approved,
        note: note.into(),
        minutes: None,
    };
    f.ben.ack(log(entry(), f.login, day(), 60, "")).await;
    f.ben.ack(submit()).await;
    assert_eq!(
        f.ben.reject(log(entry(), f.login, day(), 30, "")).await,
        RejectCode::Forbidden,
        "a submitted week locks its time"
    );
    // Another week is open.
    f.ben
        .ack(log(entry(), f.login, day().plus(7), 30, ""))
        .await;
    // Only an admin decides, and only a submitted week.
    assert_eq!(f.ben.reject(decide(true, "")).await, RejectCode::Forbidden);
    f.ada.ack(decide(false, "Fix the note")).await;
    f.ben.ack(log(entry(), f.login, day(), 30, "")).await;
    f.ben.ack(submit()).await;
    f.ada.ack(decide(true, "")).await;
    assert_eq!(
        f.ben.reject(log(entry(), f.login, day(), 10, "")).await,
        RejectCode::Forbidden,
        "an approved week stays locked"
    );
    assert_eq!(
        f.ben.reject(submit()).await,
        RejectCode::Conflict,
        "only an admin reopens an approved week"
    );
    let seen = f
        .ada
        .changes_until(|c| {
            matches!(&c.row, Row::WeekApproval(w)
                if w.user == f.ben_id && w.status == domain::Approval::Approved)
        })
        .await;
    assert!(
        seen.iter().any(|c| matches!(&c.row, Row::WeekApproval(w)
            if w.decided_by.is_some() && w.decided_by != Some(f.ben_id))),
        "an admin, not ben, decided"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_day_holds_at_most_24_hours_logged_by_hand(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (first, second, timer) = (entry(), entry(), entry());
    let update = |id, minutes, archived| Op::UpdateTimeEntry {
        id,
        billable: None,
        minutes,
        archived,
        note: None,
        day: None,
        started_ms: None,
    };
    f.ben.ack(log(first, f.login, day(), 1000, "")).await;
    let over = log(entry(), f.docs, day(), 441, "");
    assert_eq!(f.ben.reject(over).await, RejectCode::Invalid);
    f.ben.ack(log(second, f.docs, day(), 440, "")).await;
    f.ben
        .ack(log(entry(), f.docs, day().plus(1), 1440, ""))
        .await;
    f.ada.ack(log(entry(), f.docs, day(), 1440, "")).await;

    assert_eq!(
        f.ben.reject(update(first, Some(1001), None)).await,
        RejectCode::Invalid
    );
    // Removed time makes room, and comes back while the day still has it: else a day could be
    // filled again and again.
    f.ben.ack(update(second, None, Some(true))).await;
    f.ben.ack(update(first, Some(1440), None)).await;
    let back = f.ben.reject(update(second, None, Some(false))).await;
    assert_eq!(back, RejectCode::Invalid);
    f.ben.ack(update(first, Some(1000), None)).await;
    f.ben.ack(update(second, None, Some(false))).await;
    assert_eq!(
        f.ben.reject(update(second, Some(441), None)).await,
        RejectCode::Invalid
    );

    // A timer always stops with all its time; the day can only shrink after that.
    f.ben.ack(start(timer, f.login)).await;
    f.backdate(timer, 30).await;
    f.ben.ack(Op::StopTimer { id: timer }).await;
    assert_eq!(
        f.ben.reject(update(timer, Some(31), None)).await,
        RejectCode::Invalid
    );
    f.ben.ack(update(timer, Some(20), None)).await;
    f.ben.ack(update(first, None, Some(true))).await;
}

fn withdraw() -> Op {
    Op::WithdrawWeek { week_start: day() }
}

fn submit() -> Op {
    Op::SubmitWeek {
        week_start: day(),
        note: "All of it".into(),
    }
}

fn bill(id: TimeEntryId, billable: bool) -> Op {
    Op::UpdateTimeEntry {
        id,
        billable: Some(billable),
        minutes: None,
        archived: None,
        note: None,
        day: None,
        started_ms: None,
    }
}

/// Waits until `user`'s week shows `status`.
fn week(user: UserId, status: domain::Approval) -> impl Fn(&Change) -> bool {
    move |c| matches!(&c.row, Row::WeekApproval(w) if w.user == user && w.status == status)
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_withdrawn_week_opens_again_and_tells_the_approver(pool: PgPool) {
    let mut f = fixture(pool).await;
    let id = entry();
    f.ben.ack(log(id, f.login, day(), 60, "")).await;
    assert_eq!(
        f.ben.reject(withdraw()).await,
        RejectCode::Invalid,
        "never sent"
    );
    f.ben.ack(submit()).await;
    f.ada
        .changes_until(week(f.ben_id, domain::Approval::Submitted))
        .await;
    assert_eq!(
        f.ada.reject(withdraw()).await,
        RejectCode::Invalid,
        "ada reaches only her own week, and sent none"
    );
    assert_eq!(f.ben.reject(bill(id, false)).await, RejectCode::Forbidden);

    f.ben.ack(withdraw()).await;
    f.ada
        .changes_until(week(f.ben_id, domain::Approval::Withdrawn))
        .await;
    let decide = |approved| Op::DecideWeek {
        user: f.ben_id,
        week_start: day(),
        approved,
        note: String::new(),
        minutes: None,
    };
    assert_eq!(
        f.ada.reject(decide(true)).await,
        RejectCode::NotFound,
        "nothing left to decide"
    );
    f.ben.ack(bill(id, false)).await;
    f.ben.ack(log(entry(), f.login, day(), 30, "")).await;

    // Sent again and decided, it stays as decided.
    f.ben.ack(submit()).await;
    f.ada.ack(decide(true)).await;
    assert_eq!(f.ben.reject(withdraw()).await, RejectCode::Invalid);
    assert_eq!(f.ben.reject(bill(id, true)).await, RejectCode::Forbidden);
    f.ada
        .changes_until(week(f.ben_id, domain::Approval::Approved))
        .await;
}

/// Waits until `user`'s week waits with `minutes`.
fn waits_with(user: UserId, minutes: u32) -> impl Fn(&Change) -> bool {
    move |c| {
        matches!(&c.row, Row::WeekApproval(w)
            if w.user == user && w.status.waits() && w.minutes == Some(minutes))
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_waiting_week_tells_its_hours_to_whoever_may_decide_it(pool: PgPool) {
    let mut f = fixture(pool).await;
    let cy = member(&f.pool, f.workspace, "cy", "member").await;
    f.ada
        .ack(Op::SetProjectRole {
            project: f.project,
            user: cy,
            role: Some(ProjectRole::Member),
        })
        .await;
    let cy_token = session(&f.pool, cy).await;
    let mut cy = Client::connect(&f.server, f.workspace, &cy_token).await;
    let before = cy.hello(0).await.up_to;

    let (running, gone) = (entry(), entry());
    f.ben.ack(log(entry(), f.login, day(), 60, "")).await;
    f.ben.ack(log(entry(), f.docs, day(), 15, "")).await;
    f.ben.ack(log(gone, f.login, day(), 5, "")).await;
    f.ben
        .ack(Op::UpdateTimeEntry {
            id: gone,
            billable: None,
            minutes: None,
            archived: Some(true),
            note: None,
            day: None,
            started_ms: None,
        })
        .await;
    // Another week's time is not this one's.
    f.ben
        .ack(log(entry(), f.login, day().plus(-7), 40, ""))
        .await;
    f.ben.ack(start(running, f.login)).await;
    f.backdate(running, 30).await;
    f.ben.ack(submit()).await;
    f.ada.changes_until(waits_with(f.ben_id, 75)).await;
    f.ben.changes_until(waits_with(f.ben_id, 75)).await;

    // Two things still move it: the timer that ran on, and a task deleted for good.
    f.ben.ack(Op::StopTimer { id: running }).await;
    f.ada.changes_until(waits_with(f.ben_id, 105)).await;
    f.ada
        .ack(Op::UpdateIssue {
            id: f.docs,
            patch: protocol::IssuePatch {
                archived: Some(true),
                ..protocol::IssuePatch::default()
            },
        })
        .await;
    f.ada.ack(Op::PurgeIssue { id: f.docs }).await;
    f.ada.changes_until(waits_with(f.ben_id, 90)).await;

    let weeks = |rows: Vec<Row>| -> Vec<_> {
        let rows = rows.into_iter();
        rows.filter_map(|row| match row {
            Row::WeekApproval(week) => Some((week.user, week.minutes)),
            _ => None,
        })
        .collect()
    };
    let mut fresh = Client::connect(&f.server, f.workspace, &f.ada_token).await;
    assert_eq!(
        weeks(fresh.hello(0).await.rows),
        [(f.ben_id, Some(90))],
        "in a snapshot"
    );
    for from in [0, before] {
        let mut colleague = Client::connect(&f.server, f.workspace, &cy_token).await;
        let caught_up = colleague.hello(from).await;
        assert_eq!(weeks(caught_up.rows), [], "not for a colleague");
        let changes = caught_up.changes.into_iter().map(|change| change.row);
        assert_eq!(weeks(changes.collect()), [], "nor in the stream");
    }

    // Open again, its hours are the owner's own business.
    f.ben.ack(withdraw()).await;
    let changes = f
        .ada
        .changes_until(week(f.ben_id, domain::Approval::Withdrawn))
        .await;
    let open = weeks(changes.into_iter().map(|change| change.row).collect());
    assert_eq!(open.last(), Some(&(f.ben_id, None)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn new_time_goes_from_a_year_back_to_a_week_ahead(pool: PgPool) {
    let mut f = fixture(pool).await;
    // A day far from UTC's most of the time: the workspace's own today counts.
    f.ada
        .ack(Op::SetTimeZone {
            name: "Pacific/Kiritimati".into(),
        })
        .await;
    let today: i32 = sqlx::query_scalar(
        "SELECT (now() AT TIME ZONE 'Pacific/Kiritimati')::date - DATE '1970-01-01'",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    let today = Day::from_days(today);
    let (year, month, date) = today.ymd();
    let first = Day::from_ymd(year - 1, month, date)
        .or_else(|| Day::from_ymd(year - 1, month, 28))
        .unwrap();
    let old = entry();
    f.ben.ack(log(old, f.login, first, 30, "")).await;
    f.ben
        .ack(log(entry(), f.login, today.plus(7), 30, ""))
        .await;
    for far in [first.plus(-1), today.plus(8)] {
        assert_eq!(
            f.ben.reject(log(entry(), f.login, far, 30, "")).await,
            RejectCode::Invalid
        );
        let timer = Op::StartTimer {
            id: entry(),
            issue: f.login,
            day: far,
        };
        assert_eq!(f.ben.reject(timer).await, RejectCode::Invalid);
    }

    // What is already logged further back can still change.
    scoped_exec(
        &f.pool,
        f.workspace,
        "UPDATE time_entries SET work_date = work_date - 400 WHERE id = $1",
        &[old.as_uuid()],
    )
    .await;
    f.ben.ack(bill(old, false)).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_running_timer_is_not_marked_billable_or_not(pool: PgPool) {
    let mut f = fixture(pool).await;
    let id = entry();
    f.ben.ack(start(id, f.login)).await;
    assert_eq!(f.ben.reject(bill(id, false)).await, RejectCode::Invalid);
    assert_eq!(f.ada.reject(bill(id, false)).await, RejectCode::NotFound);
}

/// The frames as the previous desktop reads them: it knows three week statuses and cannot read a
/// row with a fourth.
#[derive(Debug, serde::Deserialize)]
#[serde(tag = "t")]
enum OldMessage {
    Snapshot {
        rows: Vec<OldRow>,
    },
    Delta {
        changes: Vec<OldChange>,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, serde::Deserialize)]
struct OldChange {
    row: OldRow,
}

#[derive(Debug, serde::Deserialize)]
#[serde(tag = "t")]
enum OldRow {
    WeekApproval {
        status: OldApproval,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, PartialEq, serde::Deserialize)]
enum OldApproval {
    Submitted,
    Approved,
    Rejected,
}

/// The next week statuses the previous desktop would read off `client`'s socket.
async fn old_statuses(client: &mut Client) -> Vec<OldApproval> {
    loop {
        let frame = tokio::time::timeout(common::WAIT, client.ws.next()).await;
        let Message::Binary(bytes) = frame.unwrap().unwrap().unwrap() else {
            continue;
        };
        let rows = match protocol::decode::<OldMessage>(&bytes).unwrap().body {
            OldMessage::Snapshot { rows } => rows,
            OldMessage::Delta { changes } => changes.into_iter().map(|c| c.row).collect(),
            OldMessage::Other => Vec::new(),
        };
        let found: Vec<OldApproval> = rows
            .into_iter()
            .filter_map(|row| match row {
                OldRow::WeekApproval { status } => Some(status),
                OldRow::Other => None,
            })
            .collect();
        if !found.is_empty() {
            return found;
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_previous_desktop_reads_a_withdrawn_week_as_rejected(pool: PgPool) {
    let mut f = fixture(pool).await;
    let hello = |last_sync_id| protocol::ClientMessage::Hello {
        last_sync_id,
        here: None,
    };
    let token = session(&f.pool, f.ben_id).await;
    let mut live = Client::connect(&f.server, f.workspace, &token).await;
    let before = live.hello(0).await.up_to;

    f.ben.ack(submit()).await;
    assert_eq!(old_statuses(&mut live).await, [OldApproval::Submitted]);
    f.ben.ack(withdraw()).await;
    assert_eq!(
        old_statuses(&mut live).await,
        [OldApproval::Rejected],
        "streamed"
    );

    let mut replayed = Client::connect(&f.server, f.workspace, &token).await;
    replayed.send(Uuid::now_v7(), hello(before)).await;
    assert_eq!(
        old_statuses(&mut replayed).await,
        [OldApproval::Submitted, OldApproval::Rejected],
        "replayed from the change log"
    );
    let mut fresh = Client::connect(&f.server, f.workspace, &token).await;
    fresh.send(Uuid::now_v7(), hello(0)).await;
    assert_eq!(
        old_statuses(&mut fresh).await,
        [OldApproval::Rejected],
        "in a snapshot"
    );
}

/// Milliseconds since 1970 of `minute` minutes into `day`, in UTC.
fn at(day: Day, minute: i64) -> i64 {
    i64::from(day.days()) * 86_400_000 + minute * 60_000
}

fn change(id: TimeEntryId) -> Op {
    Op::UpdateTimeEntry {
        id,
        billable: None,
        minutes: None,
        archived: None,
        note: None,
        day: None,
        started_ms: None,
    }
}

/// `op`, an entry's change, moved to `to` and starting at `start`.
fn moved(op: Op, to: Option<Day>, start: Option<Set<i64>>) -> Op {
    match op {
        Op::UpdateTimeEntry {
            id,
            billable,
            minutes,
            archived,
            note,
            ..
        } => Op::UpdateTimeEntry {
            id,
            billable,
            minutes,
            archived,
            note,
            day: to,
            started_ms: start,
        },
        other => other,
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn time_logged_by_hand_has_a_start_on_its_day(pool: PgPool) {
    let mut f = fixture(pool).await;
    let begins = |id, day, minutes, start| match log(id, f.login, day, minutes, "") {
        Op::LogTime {
            id,
            issue,
            day,
            minutes,
            note,
            billable,
            ..
        } => Op::LogTime {
            id,
            issue,
            day,
            minutes,
            note,
            billable,
            started_ms: Some(start),
        },
        other => other,
    };
    let id = entry();
    for refused in [
        begins(id, day(), 60, at(day(), -1)),
        begins(id, day(), 60, at(day(), 1440)),
        begins(id, day(), 60, at(day(), 1381)),
        begins(id, day(), 60, i64::MAX),
        begins(id, day(), 60, i64::MIN),
    ] {
        assert_eq!(f.ben.reject(refused).await, RejectCode::Invalid);
    }
    f.ben.ack(begins(id, day(), 60, at(day(), 1380))).await;
    let changes = f.ben.changes_until(logged(f.login, 60)).await;
    assert_eq!(
        entry_row(&changes, id).started_ms,
        Some(at(day(), 1380)),
        "the last hour of the day"
    );

    // It moves with its start, and only to a day that start is on.
    let next = day().plus(1);
    let to = |day, start| moved(change(id), Some(day), start);
    for refused in [
        to(next, None),
        to(next, Some(Set::To(at(day(), 540)))),
        to(day().plus(400), Some(Set::To(at(day().plus(400), 540)))),
        moved(change(id), None, Some(Set::To(at(day(), 1400)))),
    ] {
        assert_eq!(f.ben.reject(refused).await, RejectCode::Invalid);
    }
    f.ben.ack(to(next, Some(Set::To(at(next, 540))))).await;
    let here = |c: &Change| matches!(&c.row, Row::TimeEntry(e) if e.id == id && e.day == next);
    let row = entry_row(&f.ben.changes_until(here).await, id);
    assert_eq!(
        (row.started_ms, row.minutes),
        (Some(at(next, 540)), 60),
        "{row:?}"
    );

    // A start can go again, and a note change alone keeps everything else.
    f.ben.ack(moved(change(id), None, Some(Set::Clear))).await;
    let noted = |note: &str| Op::UpdateTimeEntry {
        id,
        billable: None,
        minutes: None,
        archived: None,
        note: Some(note.into()),
        day: None,
        started_ms: None,
    };
    let long = "x".repeat(domain::NOTE_MAX + 1);
    assert_eq!(f.ben.reject(noted(&long)).await, RejectCode::Invalid);
    f.ben.ack(noted(" standup ")).await;
    let seen =
        |c: &Change| matches!(&c.row, Row::TimeEntry(e) if e.id == id && e.note == "standup");
    let row = entry_row(&f.ben.changes_until(seen).await, id);
    assert_eq!((row.day, row.started_ms, row.minutes), (next, None, 60));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_moved_entry_minds_locked_weeks_full_days_and_timers(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (id, full) = (entry(), entry());
    let locked = day().plus(-7);
    f.ben.ack(log(id, f.login, day(), 60, "")).await;
    f.ben
        .ack(log(full, f.login, day().plus(7), 1_400, ""))
        .await;
    f.ben
        .ack(Op::SubmitWeek {
            week_start: locked,
            note: String::new(),
        })
        .await;
    assert_eq!(
        f.ben.reject(moved(change(id), Some(locked), None)).await,
        RejectCode::Forbidden,
        "into a week sent for approval"
    );
    assert_eq!(
        f.ben
            .reject(moved(change(id), Some(day().plus(7)), None))
            .await,
        RejectCode::Invalid,
        "onto a full day"
    );
    f.ben
        .ack(moved(change(id), Some(day().plus(1)), None))
        .await;

    // A timer keeps a start; its stop moves along with it.
    let timer = entry();
    f.ben.ack(start(timer, f.docs)).await;
    f.backdate(timer, 30).await;
    f.ben.ack(Op::StopTimer { id: timer }).await;
    f.ben.changes_until(logged(f.docs, 30)).await;
    assert_eq!(
        f.ben
            .reject(moved(change(timer), None, Some(Set::Clear)))
            .await,
        RejectCode::Invalid
    );
    let begins = at(day(), 1430);
    f.ben
        .ack(moved(change(timer), None, Some(Set::To(begins))))
        .await;
    let seen = |c: &Change| matches!(&c.row, Row::TimeEntry(e) if e.id == timer && e.started_ms == Some(begins));
    let row = entry_row(&f.ben.changes_until(seen).await, timer);
    assert_eq!(row.minutes, 30, "a timer may run past midnight");
    let ran = row.ended_ms.unwrap() - begins;
    assert!((1_790_000..1_810_000).contains(&ran), "{ran}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_timer_that_outlives_the_approval_is_approved_again(pool: PgPool) {
    let mut f = fixture(pool).await;
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis();
    let today = Day::from_ms(i64::try_from(now).unwrap());
    let id = entry();
    f.ben
        .ack(Op::StartTimer {
            id,
            issue: f.login,
            day: today,
        })
        .await;
    f.ben
        .ack(Op::SubmitWeek {
            week_start: today,
            note: String::new(),
        })
        .await;
    f.ada
        .ack(Op::DecideWeek {
            user: f.ben_id,
            week_start: today,
            approved: true,
            note: String::new(),
            minutes: None,
        })
        .await;
    f.backdate(id, 600).await;
    f.ben.ack(Op::StopTimer { id }).await;
    let ben_id = f.ben_id;
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(f.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let status: String = sqlx::query_scalar("SELECT status FROM week_approvals WHERE user_id = $1")
        .bind(ben_id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(status, "submitted", "ten hours nobody looked at");
}

#[sqlx::test(migrations = "../../migrations")]
async fn brought_back_time_fits_its_day_and_far_weeks_are_refused(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (first, second) = (entry(), entry());
    f.ben.ack(log(first, f.login, day(), 1_000, "")).await;
    let archive = |archived| Op::UpdateTimeEntry {
        id: first,
        billable: None,
        minutes: None,
        archived: Some(archived),
        note: None,
        day: None,
        started_ms: None,
    };
    f.ben.ack(archive(true)).await;
    f.ben.ack(log(second, f.login, day(), 1_000, "")).await;
    assert_eq!(f.ben.reject(archive(false)).await, RejectCode::Invalid);
    let far = Op::SubmitWeek {
        week_start: day().plus(7_000),
        note: String::new(),
    };
    assert_eq!(f.ben.reject(far).await, RejectCode::Invalid);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_decision_is_about_the_hours_that_were_seen(pool: PgPool) {
    let mut f = fixture(pool).await;
    let submit = || Op::SubmitWeek {
        week_start: day(),
        note: String::new(),
    };
    let decide = |minutes| Op::DecideWeek {
        user: f.ben_id,
        week_start: day(),
        approved: true,
        note: String::new(),
        minutes,
    };
    f.ben.ack(log(entry(), f.login, day(), 60, "")).await;
    f.ben.ack(submit()).await;
    f.ben.ack(Op::WithdrawWeek { week_start: day() }).await;
    f.ben.ack(log(entry(), f.login, day(), 600, "")).await;
    f.ben.ack(submit()).await;
    assert_eq!(f.ada.reject(decide(Some(60))).await, RejectCode::Conflict);
    f.ada.ack(decide(Some(660))).await;
}
