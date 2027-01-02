#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use common::{Client, Server, issue_op, member, session, state_in, with_project};
use domain::{
    Day, IssueId, ProjectId, ProjectRole, RateId, StatusCategory, TimeEntryId, UserId, WorkspaceId,
};
use protocol::{BudgetKind, Change, IssuePatch, Op, RejectCode, Row, ServerMessage};
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

/// An owner (`ada`, finance by default) and two members without it (`ben` and `cy`), both in ada's project.
struct Fixture {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    ada: Client,
    ada_id: UserId,
    ben: Client,
    ben_id: UserId,
    cy: Client,
    project: ProjectId,
    issue: IssueId,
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
    let todo = state_in(&states, StatusCategory::Todo).id;
    let issue = IssueId::from_uuid(Uuid::now_v7());
    ada.ack(issue_op(issue, project, todo, "Login")).await;
    let ben_id = member(&pool, workspace, "ben", "member").await;
    let cy_id = member(&pool, workspace, "cy", "member").await;
    for user in [ben_id, cy_id] {
        ada.ack(Op::SetProjectRole {
            project,
            user,
            role: Some(ProjectRole::Member),
        })
        .await;
    }
    let ben = connect(&server, &pool, workspace, ben_id).await;
    let cy = connect(&server, &pool, workspace, cy_id).await;
    Fixture {
        pool,
        server,
        workspace,
        ada,
        ada_id,
        ben,
        ben_id,
        cy,
        project,
        issue,
    }
}

async fn connect(server: &Server, pool: &PgPool, workspace: WorkspaceId, user: UserId) -> Client {
    let mut client = Client::connect(server, workspace, &session(pool, user).await).await;
    client.hello(0).await;
    client
}

fn rate_op(user: UserId, project: Option<ProjectId>, cost_minor: i64, from: Day) -> (RateId, Op) {
    let id = RateId::from_uuid(Uuid::now_v7());
    let op = Op::SetRate {
        id,
        user,
        project,
        cost_minor,
        bill_minor: None,
        from,
    };
    (id, op)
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

fn budget(project: ProjectId, kind: BudgetKind, amount: Option<i64>) -> Op {
    Op::SetBudget {
        project,
        kind,
        amount,
    }
}

/// Waits for `project`'s cost to read `minor` with `unrated` minutes unrated.
fn costs(project: ProjectId, minor: i64, unrated: u32) -> impl Fn(&Change) -> bool {
    move |c| {
        matches!(&c.row, Row::ProjectCost(cost)
            if cost.project == project && cost.cost_minor == minor
                && cost.unrated_minutes == unrated)
    }
}

fn is_money(row: &Row) -> bool {
    matches!(
        row,
        Row::Rate(_) | Row::ProjectCost(_) | Row::Currency(_) | Row::Budget(_)
    )
}

/// The rows of the next snapshot the server pushes on its own.
async fn pushed_snapshot(client: &mut Client) -> Vec<Row> {
    let mut rows = Vec::new();
    loop {
        if let ServerMessage::Snapshot {
            rows: part, last, ..
        } = client.recv().await
        {
            rows.extend(part);
            if last {
                return rows;
            }
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn cost_follows_the_rate_in_force_and_project_rates_win(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (_, default) = rate_op(f.ben_id, None, 6_000, day().plus(-10));
    f.ada.ack(default).await;
    let (project_rate, own) = rate_op(f.ben_id, Some(f.project), 12_000, day());
    f.ada.ack(own).await;
    assert_eq!(
        f.cy.reject(rate_op(f.ben_id, None, 1, day()).1).await,
        RejectCode::Forbidden,
        "a member without finance sets no rates"
    );
    let (_, same_day) = rate_op(f.ben_id, None, 7_000, day().plus(-10));
    assert_eq!(f.ada.reject(same_day).await, RejectCode::Conflict);
    assert_eq!(
        f.ada.reject(rate_op(f.ben_id, None, -1, day()).1).await,
        RejectCode::Invalid
    );

    // 30 minutes before the project rate: the default, 60.00/h.
    f.ben.ack(log(f.issue, day().plus(-5), 30)).await;
    f.ada.changes_until(costs(f.project, 3_000, 0)).await;
    // 60 minutes on the project rate's first day: 120.00/h.
    f.ben.ack(log(f.issue, day(), 60)).await;
    f.ada.changes_until(costs(f.project, 15_000, 0)).await;
    // Before any rate: counted, not costed.
    f.ben.ack(log(f.issue, day().plus(-20), 45)).await;
    f.ada.changes_until(costs(f.project, 15_000, 45)).await;
    // Without the project rate, the default covers both days.
    f.ada
        .ack(Op::ArchiveRate {
            id: project_rate,
            archived: true,
        })
        .await;
    f.ada.changes_until(costs(f.project, 9_000, 45)).await;

    // Purging the issue takes its time, and its cost, with it.
    f.ada
        .ack(Op::UpdateIssue {
            id: f.issue,
            patch: IssuePatch {
                archived: Some(true),
                ..IssuePatch::default()
            },
        })
        .await;
    f.ada.ack(Op::PurgeIssue { id: f.issue }).await;
    f.ada.changes_until(costs(f.project, 0, 0)).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn budgets_stay_with_finance(pool: PgPool) {
    let mut f = fixture(pool).await;
    assert_eq!(
        f.ben
            .reject(budget(f.project, BudgetKind::Hours, Some(2_400)))
            .await,
        RejectCode::Forbidden
    );
    assert_eq!(
        f.ada
            .reject(budget(f.project, BudgetKind::Hours, Some(0)))
            .await,
        RejectCode::Invalid
    );
    f.ada
        .ack(budget(f.project, BudgetKind::Money, Some(500_000)))
        .await;
    f.ada
        .ack(budget(f.project, BudgetKind::Hours, Some(2_400)))
        .await;
    let mut desk = Client::connect(&f.server, f.workspace, &session(&f.pool, f.ben_id).await).await;
    let rows = desk.hello(0).await.rows;
    assert!(!rows.iter().any(is_money), "{rows:?}");
    let money = f
        .ada
        .changes_until(|c| matches!(&c.row, Row::Budget(b) if b.kind == BudgetKind::Money))
        .await;
    let row = money
        .iter()
        .find_map(|c| match &c.row {
            Row::Budget(b) if b.kind == BudgetKind::Money => Some(b.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        (row.amount, row.currency.as_deref(), row.thresholds),
        (500_000, Some("USD"), vec![50, 80, 100])
    );

    // The currency stays while a money budget uses it.
    let currency = |code: &str| Op::SetCurrency { code: code.into() };
    assert_eq!(f.ada.reject(currency("INR")).await, RejectCode::Conflict);
    f.ada.ack(budget(f.project, BudgetKind::Money, None)).await;
    assert_eq!(f.ada.reject(currency("inr")).await, RejectCode::Invalid);
    assert_eq!(f.cy.reject(currency("INR")).await, RejectCode::Forbidden);
    f.ada.ack(currency("INR")).await;
    f.ada
        .changes_until(|c| matches!(&c.row, Row::Currency(c) if c.code == "INR"))
        .await;
    f.ada
        .ack(budget(f.project, BudgetKind::Money, Some(100_000)))
        .await;
    f.ada
        .changes_until(|c| {
            matches!(&c.row, Row::Budget(b)
                if b.kind == BudgetKind::Money && b.currency.as_deref() == Some("INR"))
        })
        .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn money_reaches_only_finance_members_and_leaves_with_their_access(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (_, rate) = rate_op(f.ben_id, None, 6_000, day().plus(-10));
    f.ada.ack(rate).await;
    f.ada
        .ack(budget(f.project, BudgetKind::Money, Some(500_000)))
        .await;
    f.ben.ack(log(f.issue, day(), 60)).await;
    f.ada.changes_until(costs(f.project, 6_000, 0)).await;

    // A fresh snapshot: money for ada, none for ben.
    let mut desk = Client::connect(&f.server, f.workspace, &session(&f.pool, f.ada_id).await).await;
    let ada_rows = desk.hello(0).await.rows;
    assert!(ada_rows.iter().any(|r| matches!(r, Row::Rate(_))));
    assert!(ada_rows.iter().any(|r| matches!(r, Row::ProjectCost(_))));
    assert!(ada_rows.iter().any(|r| matches!(r, Row::Currency(_))));
    // The same while the project is archived: restoring it sends its row alone.
    let archive = |archived| Op::ArchiveProject {
        id: f.project,
        archived,
    };
    f.ada.ack(archive(true)).await;
    let mut away = Client::connect(&f.server, f.workspace, &session(&f.pool, f.ada_id).await).await;
    let archived_rows = away.hello(0).await.rows;
    assert!(
        archived_rows
            .iter()
            .any(|r| matches!(r, Row::ProjectCost(c) if c.cost_minor == 6_000))
    );
    f.ada.ack(archive(false)).await;
    let mut laptop =
        Client::connect(&f.server, f.workspace, &session(&f.pool, f.ben_id).await).await;
    let ben_rows = laptop.hello(0).await.rows;
    assert!(!ben_rows.iter().any(is_money), "{ben_rows:?}");

    // Only an admin grants access, never to themselves.
    let grant = |user, on| Op::SetFinanceAccess { user, on };
    assert_eq!(
        f.ben.reject(grant(f.ben_id, true)).await,
        RejectCode::Forbidden
    );
    assert_eq!(
        f.cy.reject(grant(f.ben_id, true)).await,
        RejectCode::Forbidden
    );
    assert_eq!(
        f.ada.reject(grant(f.ada_id, false)).await,
        RejectCode::Forbidden
    );

    // Granted: ben's client resyncs with the money.
    f.ada.ack(grant(f.ben_id, true)).await;
    let rows = pushed_snapshot(&mut f.ben).await;
    assert!(rows.iter().any(|r| matches!(r, Row::Rate(_))), "{rows:?}");
    assert!(rows.iter().any(|r| matches!(r, Row::ProjectCost(_))));
    assert!(
        rows.iter()
            .any(|r| matches!(r, Row::Member(m) if m.user == f.ben_id && m.finance))
    );

    // Revoked: the next snapshot carries none of it.
    f.ada.ack(grant(f.ben_id, false)).await;
    let rows = pushed_snapshot(&mut f.ben).await;
    assert!(!rows.iter().any(is_money), "{rows:?}");
}

/// Owners who joined before 0011 get finance access from it, even through forced RLS.
#[sqlx::test(migrations = false)]
async fn owners_from_before_money_get_finance_access(pool: PgPool) {
    let all = sqlx::migrate!("../../migrations");
    let before: Vec<_> = all.iter().filter(|m| m.version < 11).cloned().collect();
    let mut older = sqlx::migrate::Migrator::DEFAULT;
    older.migrations = before.into();
    older.run(&pool).await.unwrap();
    let user = Uuid::now_v7();
    let workspace = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, email, name) VALUES ($1, 'old@example.com', 'old')")
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO workspaces (id, slug, name) VALUES ($1, 'old', 'Old')")
        .bind(workspace)
        .execute(&mut *tx)
        .await
        .unwrap();
    for role in ["owner", "admin"] {
        let who = if role == "owner" {
            user
        } else {
            Uuid::now_v7()
        };
        if role == "admin" {
            sqlx::query(
                "INSERT INTO users (id, email, name) VALUES ($1, 'adm@example.com', 'adm')",
            )
            .bind(who)
            .execute(&mut *tx)
            .await
            .unwrap();
        }
        sqlx::query("INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, $3)")
            .bind(workspace)
            .bind(who)
            .bind(role)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();

    all.run(&pool).await.unwrap();

    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let finance: Vec<(String, bool)> =
        sqlx::query_as("SELECT role, can_view_financials FROM memberships ORDER BY role")
            .fetch_all(&mut *tx)
            .await
            .unwrap();
    assert_eq!(
        finance,
        [("admin".to_owned(), false), ("owner".to_owned(), true)]
    );
}

/// Who holds finance access, read straight from the database.
async fn finance_of(pool: &PgPool, workspace: WorkspaceId, user: UserId) -> bool {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query_scalar("SELECT can_view_financials FROM memberships WHERE user_id = $1")
        .bind(user.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn amounts_and_targets_are_checked(pool: PgPool) {
    let mut f = fixture(pool).await;
    let over = rate_op(f.ben_id, None, domain::RATE_MAX_MINOR + 1, day()).1;
    assert_eq!(f.ada.reject(over).await, RejectCode::Invalid);
    f.ada
        .ack(rate_op(f.ben_id, None, domain::RATE_MAX_MINOR, day()).1)
        .await;
    let stranger = UserId::from_uuid(Uuid::now_v7());
    assert_eq!(
        f.ada.reject(rate_op(stranger, None, 100, day()).1).await,
        RejectCode::NotFound
    );
    let nowhere = ProjectId::from_uuid(Uuid::now_v7());
    assert_eq!(
        f.ada
            .reject(rate_op(f.ben_id, Some(nowhere), 100, day()).1)
            .await,
        RejectCode::NotFound
    );
    let huge = budget(
        f.project,
        BudgetKind::Money,
        Some(domain::AMOUNT_MAX_MINOR + 1),
    );
    assert_eq!(f.ada.reject(huge).await, RejectCode::Invalid);
    // The largest rate over a long day still prices without failing the time write.
    f.ben.ack(log(f.issue, day(), 1_440)).await;
    f.ada
        .changes_until(costs(f.project, domain::RATE_MAX_MINOR * 24, 0))
        .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn admins_keep_finance_and_guests_lose_it(pool: PgPool) {
    let mut f = fixture(pool).await;
    let dee_id = member(&f.pool, f.workspace, "dee", "admin").await;
    let mut dee = connect(&f.server, &f.pool, f.workspace, dee_id).await;
    let set = |user, on| Op::SetFinanceAccess { user, on };
    dee.ack(set(f.ben_id, true)).await;
    assert!(finance_of(&f.pool, f.workspace, f.ben_id).await);
    for (who, user) in [("owner", f.ada_id), ("admin", dee_id)] {
        let taken = f.ada.reject(set(user, false)).await;
        assert_eq!(taken, RejectCode::Forbidden, "{who}");
        let taken = dee.reject(set(user, false)).await;
        assert_eq!(taken, RejectCode::Forbidden, "{who}");
    }

    f.ada
        .ack(Op::SetMemberRole {
            user: f.ben_id,
            role: domain::WorkspaceRole::Guest,
        })
        .await;
    assert!(!finance_of(&f.pool, f.workspace, f.ben_id).await);
    f.ada
        .ack(Op::SetMemberRole {
            user: f.ben_id,
            role: domain::WorkspaceRole::Member,
        })
        .await;
    assert!(
        !finance_of(&f.pool, f.workspace, f.ben_id).await,
        "promotion does not bring money back"
    );
}

fn expense(project: ProjectId, minor: i64) -> (domain::ExpenseId, Op) {
    let id = domain::ExpenseId::from_uuid(Uuid::now_v7());
    let op = Op::AddExpense {
        id,
        project,
        day: day(),
        amount_minor: minor,
        category: "Software".into(),
        note: "IDE".into(),
        billable: false,
    };
    (id, op)
}

#[sqlx::test(migrations = "../../migrations")]
async fn expenses_reach_finance_only_and_feed_the_profit_row(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (_, rate) = rate_op(f.ben_id, None, 6_000, day());
    let rate = match rate {
        Op::SetRate {
            id,
            user,
            project,
            cost_minor,
            from,
            ..
        } => Op::SetRate {
            id,
            user,
            project,
            cost_minor,
            bill_minor: Some(12_000),
            from,
        },
        other => other,
    };
    f.ada.ack(rate).await;
    f.ben.ack(log(f.issue, day(), 60)).await;
    f.ada
        .changes_until(|c| {
            matches!(&c.row, Row::ProjectProfit(p)
                if p.labor_cost_minor == 6_000 && p.time_revenue_minor == 12_000)
        })
        .await;

    let (id, add) = expense(f.project, 2_500);
    f.ada.ack(add).await;
    f.ada
        .changes_until(|c| matches!(&c.row, Row::ProjectProfit(p) if p.expenses_minor == 2_500))
        .await;

    // The people who may not see it may not write it either.
    assert_eq!(
        f.ben.reject(expense(f.project, 100).1).await,
        RejectCode::Forbidden
    );
    assert_eq!(
        f.cy.reject(expense(f.project, 100).1).await,
        RejectCode::Forbidden
    );
    let mut laptop =
        Client::connect(&f.server, f.workspace, &session(&f.pool, f.ben_id).await).await;
    let rows = laptop.hello(0).await.rows;
    assert!(
        !rows
            .iter()
            .any(|r| matches!(r, Row::Expense(_) | Row::Billing(_) | Row::ProjectProfit(_))),
        "{rows:?}"
    );

    assert_eq!(
        f.ada
            .reject(Op::AddExpense {
                id: domain::ExpenseId::from_uuid(Uuid::now_v7()),
                project: f.project,
                day: day(),
                amount_minor: 0,
                category: "Software".into(),
                note: String::new(),
                billable: false,
            })
            .await,
        RejectCode::Invalid
    );

    f.ada
        .ack(Op::UpdateExpense {
            id,
            amount_minor: Some(3_000),
            category: None,
            note: None,
            billable: Some(true),
            archived: Some(true),
        })
        .await;
    f.ada
        .changes_until(|c| matches!(&c.row, Row::ProjectProfit(p) if p.expenses_minor == 0))
        .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn billing_is_set_by_finance_and_streams_to_them(pool: PgPool) {
    let mut f = fixture(pool).await;
    let set = |billing, fee_minor| Op::SetBilling {
        project: f.project,
        billing,
        fee_minor,
    };
    assert_eq!(
        f.ben
            .reject(set(protocol::Billing::TimeMaterials, None))
            .await,
        RejectCode::Forbidden
    );
    assert_eq!(
        f.ada.reject(set(protocol::Billing::FixedFee, None)).await,
        RejectCode::Invalid,
        "a fixed fee needs its amount"
    );
    assert_eq!(
        f.ada
            .reject(set(protocol::Billing::Unknown, Some(100)))
            .await,
        RejectCode::Invalid
    );
    f.ada
        .ack(set(protocol::Billing::FixedFee, Some(100_000)))
        .await;
    f.ada
        .changes_until(|c| {
            matches!(&c.row, Row::Billing(b)
            if b.billing == protocol::Billing::FixedFee && b.fee_minor == Some(100_000))
        })
        .await;
    f.ada.ack(set(protocol::Billing::NonBillable, None)).await;
    let mut laptop =
        Client::connect(&f.server, f.workspace, &session(&f.pool, f.ben_id).await).await;
    let rows = laptop.hello(0).await.rows;
    assert!(
        !rows.iter().any(|r| matches!(r, Row::Billing(_))),
        "{rows:?}"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn marking_time_not_billable_takes_its_revenue_away(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (_, rate) = rate_op(f.ben_id, None, 6_000, day());
    let Op::SetRate {
        id,
        user,
        project,
        cost_minor,
        from,
        ..
    } = rate
    else {
        unreachable!("rate_op makes a rate");
    };
    f.ada
        .ack(Op::SetRate {
            id,
            user,
            project,
            cost_minor,
            bill_minor: Some(12_000),
            from,
        })
        .await;
    let logged = log(f.issue, day(), 60);
    let Op::LogTime { id, .. } = logged else {
        unreachable!("log logs");
    };
    f.ben.ack(logged).await;
    let earns = |minor| {
        move |c: &Change| {
            matches!(&c.row, Row::ProjectProfit(p)
                if p.labor_cost_minor == 6_000 && p.time_revenue_minor == minor)
        }
    };
    f.ada.changes_until(earns(12_000)).await;
    let bill = |billable| Op::UpdateTimeEntry {
        id,
        billable: Some(billable),
        minutes: None,
        archived: None,
        note: None,
        day: None,
        started_ms: None,
    };
    f.ben.ack(bill(false)).await;
    f.ada.changes_until(earns(0)).await;
    f.ben.ack(bill(true)).await;
    f.ada.changes_until(earns(12_000)).await;

    // Ben changed it, but may not see what it is worth.
    let seen = f
        .ben
        .changes_until(|c| matches!(&c.row, Row::TimeEntry(e) if e.id == id && !e.billable))
        .await;
    assert!(
        !seen
            .iter()
            .any(|c| is_money(&c.row) || matches!(c.row, Row::ProjectProfit(_))),
        "{seen:?}"
    );
}
