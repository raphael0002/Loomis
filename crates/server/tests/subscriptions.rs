#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use std::path::PathBuf;

use common::{Client, Server, member, scoped_exec, session, with_project};
use domain::{
    Cadence, CadenceUnit, Day, ExpenseId, ProjectId, ProjectRole, SubscriptionId, SubscriptionKind,
    SubscriptionState, UserId, WorkspaceId,
};
use protocol::{
    Assignee, Change, ExpenseRow, Op, RejectCode, RenewalNoticeRow, Row, ServerMessage, Set,
    SubscriptionFields, SubscriptionPatch, SubscriptionRow,
};
use server::{HookReach, Mailer, bootstrap, run_due_jobs_with};
use sqlx::PgPool;
use uuid::Uuid;

/// Ada owns the workspace and sees money; Ben leads the project without seeing it; Cy sees money
/// and is only a member of it.
struct Fixture {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    ada: Client,
    ada_id: UserId,
    ben: Client,
    ben_id: UserId,
    cy: Client,
    cy_id: UserId,
    project: ProjectId,
    out: PathBuf,
}

async fn connect(server: &Server, pool: &PgPool, workspace: WorkspaceId, user: UserId) -> Client {
    let mut client = Client::connect(server, workspace, &session(pool, user).await).await;
    client.hello(0).await;
    client
}

async fn fixture(pool: PgPool) -> Fixture {
    let (workspace, ada_id) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, project, _) = with_project(&server, &pool, workspace, ada_id).await;
    let ben_id = member(&pool, workspace, "ben", "member").await;
    let cy_id = member(&pool, workspace, "cy", "member").await;
    for (user, role) in [(ben_id, ProjectRole::Lead), (cy_id, ProjectRole::Member)] {
        let role = Some(role);
        ada.ack(Op::SetProjectRole {
            project,
            user,
            role,
        })
        .await;
    }
    let on = true;
    ada.ack(Op::SetFinanceAccess { user: cy_id, on }).await;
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
        cy_id,
        project,
        out: std::env::temp_dir().join(format!("loomis-renewals-{}", Uuid::now_v7())),
    }
}

fn today() -> Day {
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis();
    Day::from_ms(i64::try_from(now).unwrap())
}

fn day(text: &str) -> Day {
    text.parse().unwrap()
}

fn fields(next: Day) -> SubscriptionFields {
    SubscriptionFields {
        name: " example.com ".into(),
        provider: "Namecheap".into(),
        kind: SubscriptionKind::Domain,
        amount_minor: 1_299,
        cadence: Cadence {
            every: 1,
            unit: CadenceUnit::Month,
        },
        started: None,
        next,
        auto: false,
        url: "https://namecheap.com".into(),
        note: "The company's account".into(),
        person: None,
    }
}

fn id() -> SubscriptionId {
    SubscriptionId::from_uuid(Uuid::now_v7())
}

fn is_paid(id: SubscriptionId) -> impl Fn(&Change) -> bool {
    move |change| matches!(&change.row, Row::Subscription(row) if row.id == id)
}

fn paid(changes: &[Change]) -> SubscriptionRow {
    let rows = changes.iter().rev().find_map(|change| match &change.row {
        Row::Subscription(row) => Some(row.clone()),
        _ => None,
    });
    rows.unwrap()
}

fn update(id: SubscriptionId, patch: SubscriptionPatch) -> Op {
    Op::UpdateSubscription { id, patch }
}

fn renew(id: SubscriptionId, due: Day) -> Op {
    Op::RenewSubscription {
        id,
        due,
        expense: ExpenseId::from_uuid(Uuid::now_v7()),
        day: today(),
        undo: false,
    }
}

impl Fixture {
    fn add(&self, fields: SubscriptionFields) -> (SubscriptionId, Op) {
        let id = id();
        let project = self.project;
        (
            id,
            Op::AddSubscription {
                id,
                project,
                fields,
            },
        )
    }

    /// Adds one that renews on `next`, as it then is.
    async fn added(&mut self, fields: SubscriptionFields) -> SubscriptionRow {
        let (id, op) = self.add(fields);
        self.ada.ack(op).await;
        paid(&self.ada.changes_until(is_paid(id)).await)
    }

    async fn change(&mut self, id: SubscriptionId, patch: SubscriptionPatch) -> SubscriptionRow {
        self.ada.ack(update(id, patch)).await;
        paid(&self.ada.changes_until(is_paid(id)).await)
    }

    /// What a new device of `user` is sent.
    async fn rows(&self, user: UserId) -> Vec<Row> {
        let token = session(&self.pool, user).await;
        let mut laptop = Client::connect(&self.server, self.workspace, &token).await;
        laptop.hello(0).await.rows
    }

    async fn paid(&self, user: UserId) -> Vec<SubscriptionRow> {
        let rows = self.rows(user).await.into_iter();
        rows.filter_map(|row| match row {
            Row::Subscription(row) => Some(row),
            _ => None,
        })
        .collect()
    }

    async fn expenses(&self) -> Vec<ExpenseRow> {
        let rows = self.rows(self.ada_id).await.into_iter();
        rows.filter_map(|row| match row {
            Row::Expense(row) => Some(row),
            _ => None,
        })
        .collect()
    }

    async fn inbox(&self, user: UserId) -> Vec<RenewalNoticeRow> {
        let rows = self.rows(user).await.into_iter();
        rows.filter_map(|row| match row {
            Row::RenewalNotice(row) => Some(row),
            _ => None,
        })
        .collect()
    }

    async fn exec(&self, sql: &str) {
        scoped_exec(&self.pool, self.workspace, sql, &[]).await;
    }

    /// Another morning: the jobs run, and the emails they send come back.
    async fn morning(&self) -> Vec<String> {
        for when in [
            "UPDATE jobs SET run_at = now() WHERE kind = 'renewals'",
            "UPDATE jobs SET run_at = now() WHERE kind = 'notices'",
        ] {
            self.exec(when).await;
            self.exec("UPDATE notifications SET mail_at = mail_at - interval '11 minutes'")
                .await;
            run_due_jobs_with(&self.pool, Mailer::local(&self.out), HookReach::Public)
                .await
                .unwrap();
        }
        let Ok(files) = std::fs::read_dir(&self.out) else {
            return Vec::new();
        };
        let mut sent = Vec::new();
        for file in files {
            let path = file.unwrap().path();
            sent.push(std::fs::read_to_string(&path).unwrap());
            std::fs::remove_file(path).unwrap();
        }
        sent
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_who_sees_money_gets_one_and_only_who_manages_it_changes_it(pool: PgPool) {
    let mut f = fixture(pool).await;
    let domain = SubscriptionFields {
        name: "zephyr-shop.example".into(),
        ..fields(today().plus(60))
    };
    let row = f.added(domain).await;
    assert_eq!(row.name, "zephyr-shop.example");
    assert_eq!((row.amount_minor, row.currency.as_str()), (1_299, "USD"));
    assert_eq!(row.state, SubscriptionState::Active);

    // Cy sees money: the row reaches them live and on a new device.
    let seen = paid(&f.cy.changes_until(is_paid(row.id)).await);
    assert_eq!(seen, row);
    assert_eq!(f.paid(f.cy_id).await, std::slice::from_ref(&row));
    // Ben leads the project and sees none of it, in any row.
    let rows = f.rows(f.ben_id).await;
    let text = format!("{rows:?}");
    assert!(!text.contains("zephyr-shop") && !text.contains("amount_minor: 1299"));
    assert_eq!(f.paid(f.ben_id).await, [] as [protocol::SubscriptionRow; 0]);

    let pause = || SubscriptionPatch {
        state: Some(SubscriptionState::Paused),
        ..SubscriptionPatch::default()
    };
    let (_, add) = f.add(fields(today()));
    let ops = [add, update(row.id, pause()), renew(row.id, row.next)];
    for op in ops {
        // Ben may not see money, and Cy does not manage the project.
        assert_eq!(f.ben.reject(op.clone()).await, RejectCode::Forbidden);
        assert_eq!(f.cy.reject(op).await, RejectCode::Forbidden);
    }
    assert_eq!(f.expenses().await, [] as [protocol::ExpenseRow; 0]);

    // Who stops seeing money keeps nothing of it.
    let (user, on) = (f.cy_id, false);
    f.ada.ack(Op::SetFinanceAccess { user, on }).await;
    assert_eq!(f.paid(f.cy_id).await, [] as [protocol::SubscriptionRow; 0]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn another_workspace_sees_and_changes_nothing(pool: PgPool) {
    let mut f = fixture(pool).await;
    let row = f.added(fields(today())).await;
    let (other, eve_id) = bootstrap(&f.pool, "eve@example.com", "evil", "Evil")
        .await
        .unwrap();
    let mut eve = connect(&f.server, &f.pool, other, eve_id).await;
    let token = session(&f.pool, eve_id).await;
    let mut laptop = Client::connect(&f.server, other, &token).await;
    let rows = laptop.hello(0).await.rows;
    assert!(!rows.iter().any(|row| matches!(row, Row::Subscription(_))));
    assert_eq!(
        eve.reject(renew(row.id, row.next)).await,
        RejectCode::NotFound
    );
    let archived = SubscriptionPatch {
        archived: Some(true),
        ..SubscriptionPatch::default()
    };
    let refused = eve.reject(update(row.id, archived)).await;
    assert_eq!(refused, RejectCode::NotFound);
    let (_, add) = f.add(fields(today()));
    assert_eq!(eve.reject(add).await, RejectCode::NotFound);
    assert_eq!(f.paid(f.ada_id).await, [row]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn it_is_changed_paused_cancelled_archived_and_brought_back(pool: PgPool) {
    let mut f = fixture(pool).await;
    let row = f.added(fields(day("2027-01-31"))).await;
    let changed = f
        .change(
            row.id,
            SubscriptionPatch {
                name: Some("other.com".into()),
                amount_minor: Some(2_000),
                person: Some(Assignee::User(f.cy_id)),
                started: Some(Set::To(day("2026-01-31"))),
                ..SubscriptionPatch::default()
            },
        )
        .await;
    assert_eq!(changed.name, "other.com");
    assert_eq!(changed.amount_minor, 2_000);
    assert_eq!(changed.person, Some(f.cy_id));
    assert_eq!(changed.started, Some(day("2026-01-31")));
    assert_eq!(changed.url, row.url, "what was not named stays");
    let meant = |currency: &str| SubscriptionPatch {
        amount_minor: Some(2_100),
        currency: Some(currency.into()),
        ..SubscriptionPatch::default()
    };
    let euros = Op::UpdateSubscription {
        id: row.id,
        patch: meant("EUR"),
    };
    assert_eq!(f.ada.reject(euros).await, RejectCode::Invalid);
    assert_eq!(f.change(row.id, meant("USD")).await.amount_minor, 2_100);
    for state in [
        SubscriptionState::Paused,
        SubscriptionState::Cancelled,
        SubscriptionState::Active,
    ] {
        let patch = SubscriptionPatch {
            state: Some(state),
            ..SubscriptionPatch::default()
        };
        assert_eq!(f.change(row.id, patch).await.state, state);
    }
    for archived in [true, false] {
        let patch = SubscriptionPatch {
            archived: Some(archived),
            ..SubscriptionPatch::default()
        };
        assert_eq!(f.change(row.id, patch).await.archived, archived);
    }
    // The audit log tells that it happened, not what it is or costs.
    let told: Vec<String> = {
        let mut tx = f.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(f.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_scalar("SELECT what FROM audit_log WHERE what LIKE '%subscription%'")
            .fetch_all(&mut *tx)
            .await
            .unwrap()
    };
    assert_eq!(told.len(), 8, "{told:?}");
    assert!(
        told.iter()
            .all(|what| !what.contains(".com") && !what.contains("20"))
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_is_not_right_is_refused(pool: PgPool) {
    let mut f = fixture(pool).await;
    let row = f.added(fields(day("2027-01-31"))).await;
    let with = |change: fn(&mut SubscriptionFields)| {
        let mut fields = fields(day("2027-01-31"));
        change(&mut fields);
        fields
    };
    let wrong = [
        with(|f| f.name = "  ".into()),
        with(|f| f.name = "x".repeat(81)),
        with(|f| f.provider = "x".repeat(81)),
        with(|f| f.note = "x".repeat(201)),
        with(|f| f.amount_minor = 0),
        with(|f| f.amount_minor = -5),
        with(|f| f.amount_minor = i64::MAX),
        with(|f| f.cadence.every = 0),
        with(|f| f.cadence.every = 121),
        with(|f| f.url = "javascript:alert(1)".into()),
        with(|f| f.url = "https://me:secret@a.b".into()),
        with(|f| f.started = Some(day("2027-02-01"))),
        with(|f| f.next = Day::from_days(i32::MAX)),
        with(|f| f.person = Some(UserId::from_uuid(Uuid::now_v7()))),
    ];
    for fields in wrong {
        let (_, add) = f.add(fields.clone());
        assert_eq!(f.ada.reject(add).await, RejectCode::Invalid, "{fields:?}");
    }
    let nothing = update(row.id, SubscriptionPatch::default());
    assert_eq!(f.ada.reject(nothing).await, RejectCode::Invalid);
    let gone = renew(id(), today());
    assert_eq!(f.ada.reject(gone).await, RejectCode::NotFound);
    assert_eq!(f.paid(f.ada_id).await, [row]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_renewal_writes_one_expense_however_often_it_is_sent(pool: PgPool) {
    let mut f = fixture(pool).await;
    let due = day("2027-01-31");
    let row = f.added(fields(due)).await;
    let (message, op) = (Uuid::now_v7(), renew(row.id, due));
    f.ada.mutate_with(message, op.clone()).await;
    let changes = f.ada.changes_until(is_paid(row.id)).await;
    let moved = paid(&changes);
    assert_eq!((moved.next, moved.renewed), (day("2027-02-28"), Some(due)));
    assert!(
        changes.iter().any(
            |c| matches!(&c.row, Row::ProjectProfit(p) if p.expenses_minor == row.amount_minor)
        )
    );
    let expenses = f.expenses().await;
    let [expense] = expenses.as_slice() else {
        panic!("{expenses:?}")
    };
    assert_eq!(expense.category, "Subscriptions");
    assert_eq!(
        (expense.note.as_str(), expense.amount_minor),
        ("example.com", 1_299)
    );

    // The same message again, a second press, and one from a device that was away.
    for reply in [
        f.ada.mutate_with(message, op.clone()).await,
        f.ada.mutate(renew(row.id, due)).await,
        f.ada.mutate(renew(row.id, due)).await,
    ] {
        assert!(matches!(reply, ServerMessage::Ack { .. }), "{reply:?}");
    }
    assert_eq!(f.expenses().await.len(), 1);
    assert_eq!(f.paid(f.ada_id).await, std::slice::from_ref(&moved));

    // The month after goes back to the 31st.
    f.ada.ack(renew(row.id, moved.next)).await;
    let next = paid(&f.ada.changes_until(is_paid(row.id)).await);
    assert_eq!(next.next, day("2027-03-31"));
    assert_eq!(f.expenses().await.len(), 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_devices_renew_at_once_and_one_expense_is_written(pool: PgPool) {
    let mut f = fixture(pool).await;
    let due = today();
    let row = f.added(fields(due)).await;
    let mut laptop = connect(&f.server, &f.pool, f.workspace, f.ada_id).await;
    let (one, two) = tokio::join!(
        f.ada.mutate(renew(row.id, due)),
        laptop.mutate(renew(row.id, due))
    );
    for reply in [one, two] {
        assert!(matches!(reply, ServerMessage::Ack { .. }), "{reply:?}");
    }
    assert_eq!(f.expenses().await.len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_renewal_that_cannot_be_written_moves_nothing(pool: PgPool) {
    let mut f = fixture(pool).await;
    let due = today();
    let row = f.added(fields(due)).await;
    // Not the one that waits.
    let other = f.ada.reject(renew(row.id, due.plus(40))).await;
    assert_eq!(other, RejectCode::Conflict);
    // An expense that is there already, and a day that is none: all of it is taken back.
    let taken = ExpenseId::from_uuid(Uuid::now_v7());
    f.ada
        .ack(Op::AddExpense {
            id: taken,
            project: f.project,
            day: due,
            amount_minor: 1,
            category: "Food".into(),
            note: String::new(),
            billable: false,
        })
        .await;
    for (expense, day, code) in [
        (taken, due, RejectCode::Conflict),
        (
            ExpenseId::from_uuid(Uuid::now_v7()),
            Day::from_days(i32::MAX),
            RejectCode::Invalid,
        ),
    ] {
        let op = Op::RenewSubscription {
            id: row.id,
            due,
            expense,
            day,
            undo: false,
        };
        assert_eq!(f.ada.reject(op).await, code);
    }
    // Paused, and in a currency the workspace has left: an expense would be wrong.
    let to = |state| SubscriptionPatch {
        state: Some(state),
        ..SubscriptionPatch::default()
    };
    f.change(row.id, to(SubscriptionState::Paused)).await;
    let paused = f.ada.reject(renew(row.id, due)).await;
    assert_eq!(paused, RejectCode::Conflict);
    f.change(row.id, to(SubscriptionState::Active)).await;
    f.ada.ack(Op::SetCurrency { code: "EUR".into() }).await;
    let dollars = f.ada.reject(renew(row.id, due)).await;
    assert_eq!(dollars, RejectCode::Conflict);
    assert_eq!(f.expenses().await.len(), 1);
    assert_eq!(f.paid(f.ada_id).await, std::slice::from_ref(&row));
    // A new price is in the new one, and can be paid.
    let patch = SubscriptionPatch {
        amount_minor: Some(900),
        ..SubscriptionPatch::default()
    };
    assert_eq!(f.change(row.id, patch).await.currency, "EUR");
    f.ada.ack(renew(row.id, due)).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_renewal_is_taken_back_with_its_expense(pool: PgPool) {
    let mut f = fixture(pool).await;
    let due = day("2027-01-31");
    let row = f.added(fields(due)).await;
    let Op::RenewSubscription { expense, day, .. } = renew(row.id, due) else {
        unreachable!()
    };
    let op = |expense, undo| Op::RenewSubscription {
        id: row.id,
        due,
        expense,
        day,
        undo,
    };
    f.ada.ack(op(expense, false)).await;
    let other = ExpenseId::from_uuid(Uuid::now_v7());
    assert_eq!(f.ada.reject(op(other, true)).await, RejectCode::NotFound);
    f.ada.ack(op(expense, true)).await;
    f.ada.ack(op(expense, true)).await;
    assert_eq!(f.paid(f.ada_id).await, std::slice::from_ref(&row));
    assert!(f.expenses().await.iter().all(|expense| expense.archived));
    f.ada.ack(op(other, false)).await;
    let live = f.expenses().await;
    assert_eq!(live.iter().filter(|expense| !expense.archived).count(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn reminders_go_out_once_each_to_who_may_know(pool: PgPool) {
    let mut f = fixture(pool).await;
    let responsible = |user| SubscriptionFields {
        person: Some(user),
        ..fields(today().plus(14))
    };
    let cys = f.added(responsible(f.cy_id)).await;
    // Ben may not see money, so Ada, who manages the budget, hears of his.
    let bens = f.added(responsible(f.ben_id)).await;
    f.added(fields(today().plus(15))).await;
    let quiet = f.added(fields(today())).await;
    f.change(
        quiet.id,
        SubscriptionPatch {
            state: Some(SubscriptionState::Paused),
            ..SubscriptionPatch::default()
        },
    )
    .await;

    let sent = f.morning().await;
    let about = |rows: Vec<RenewalNoticeRow>| -> Vec<(SubscriptionId, u8)> {
        rows.iter()
            .map(|row| (row.subscription, row.before))
            .collect()
    };
    assert_eq!(about(f.inbox(f.cy_id).await), [(cys.id, 14)]);
    assert_eq!(about(f.inbox(f.ada_id).await), [(bens.id, 14)]);
    assert_eq!(
        f.inbox(f.ben_id).await,
        [] as [protocol::RenewalNoticeRow; 0]
    );
    assert_eq!(sent.len(), 2, "{sent:?}");
    for mail in &sent {
        assert!(mail.contains("example.com renews on"), "{mail}");
        assert!(!mail.contains("12.99") && !mail.contains("1299") && !mail.contains("USD"));
        assert!(!mail.contains("ben@example.com"));
    }

    assert!(f.morning().await.is_empty(), "the same morning again");
    f.exec("UPDATE subscriptions SET next_on = next_on - 11")
        .await;
    f.exec("UPDATE notifications SET renews_on = renews_on - 11")
        .await;
    f.morning().await;
    f.exec("UPDATE subscriptions SET next_on = next_on - 3")
        .await;
    f.exec("UPDATE notifications SET renews_on = renews_on - 3")
        .await;
    f.morning().await;
    f.morning().await;
    let mut all: Vec<u8> = (f.inbox(f.cy_id).await.iter())
        .map(|row| row.before)
        .collect();
    all.sort_unstable();
    assert_eq!(all, [0, 3, 14]);

    // Reading one is theirs alone, and other devices hear of it.
    let notice = f.inbox(f.cy_id).await[0];
    let read = Op::ReadNotifications {
        ids: vec![notice.id],
        read: true,
    };
    assert_eq!(f.ada.reject(read.clone()).await, RejectCode::NotFound);
    f.cy.ack(read.clone()).await;
    f.cy.ack(read).await;
    f.cy.changes_until(
        |c| matches!(&c.row, Row::RenewalNotice(row) if row.id == notice.id && row.read),
    )
    .await;
}

/// The job waits for nine in the morning where the workspace is, and comes back the next day.
#[sqlx::test(migrations = "../../migrations")]
async fn the_job_comes_back_each_morning(pool: PgPool) {
    let mut f = fixture(pool).await;
    f.ada
        .ack(Op::SetTimeZone {
            name: "Asia/Karachi".into(),
        })
        .await;
    f.added(fields(today())).await;
    let when = "SELECT to_char(run_at AT TIME ZONE 'Asia/Karachi', 'HH24:MI') FROM jobs \
                WHERE kind = 'renewals' AND run_at > now() AND run_at <= now() + interval '1 day'";
    let at: String = sqlx::query_scalar(when).fetch_one(&f.pool).await.unwrap();
    assert_eq!(at, "09:00");
    f.morning().await;
    let at: String = sqlx::query_scalar(when).fetch_one(&f.pool).await.unwrap();
    assert_eq!(at, "09:00");
}
