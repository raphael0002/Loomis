use domain::{Day, MembershipStatus, ProjectId, RateId, UserId, WorkspaceRole};
use protocol::{
    BudgetKind, BudgetRow, Change, CurrencyRow, IssueRow, MemberRow, Mutation, Op, ProjectCostRow,
    RateRow, Row,
};
use uuid::Uuid;

use crate::Model;

const ME: UserId = UserId::from_uuid(Uuid::from_u128(1));
const BEN: UserId = UserId::from_uuid(Uuid::from_u128(2));
const PROJECT: ProjectId = ProjectId::from_uuid(Uuid::from_u128(3));
const DAY: Day = Day::from_days(20_799);

fn me(finance: bool) -> Row {
    Row::Member(MemberRow {
        user: ME,
        name: "Ada".into(),
        role: WorkspaceRole::Member,
        status: MembershipStatus::Active,
        email: String::new(),
        invited: false,
        finance,
        role_id: None,
        lead: None,
        title: String::new(),
        starts: None,
        ends: None,
        week_minutes: 2400,
        picture: None,
    })
}

fn issue(n: u128, minutes: u32) -> Row {
    Row::Issue(IssueRow {
        id: domain::IssueId::from_uuid(Uuid::from_u128(100 + n)),
        project: PROJECT,
        number: 1,
        title: "x".into(),
        description_md: String::new(),
        state: domain::WorkflowStateId::from_uuid(Uuid::from_u128(5)),
        issue_type: domain::IssueType::Task,
        priority: domain::Priority::None,
        assignee: None,
        sort_key: domain::SortKey::spread(1).unwrap().pop().unwrap(),
        archived: false,
        parent: None,
        milestone: None,
        cycle: None,
        labels: Vec::new(),
        due: None,
        due_minute: None,
        estimate: None,
        logged_minutes: minutes,
        start: None,
        triage: false,
        dates_locked: false,
        first_start: None,
        first_due: None,
        color: None,
        release: None,
    })
}

fn rate() -> RateRow {
    RateRow {
        id: RateId::from_uuid(Uuid::from_u128(9)),
        user: BEN,
        project: None,
        cost_minor: 6_000,
        bill_minor: None,
        currency: "USD".into(),
        from: DAY,
        archived: false,
    }
}

fn money_rows() -> Vec<Row> {
    vec![
        Row::Rate(rate()),
        Row::Budget(BudgetRow {
            project: PROJECT,
            kind: BudgetKind::Money,
            amount: 500_000,
            currency: Some("USD".into()),
            thresholds: vec![50, 80, 100],
            archived: false,
        }),
        Row::ProjectCost(ProjectCostRow {
            project: PROJECT,
            cost_minor: 6_000,
            currency: "USD".into(),
            unrated_minutes: 0,
        }),
        Row::Currency(CurrencyRow { code: "USD".into() }),
    ]
}

fn mutation(op: Op) -> Mutation {
    Mutation {
        id: Uuid::now_v7(),
        op,
    }
}

#[test]
fn finance_members_read_cost_budgets_and_rates() {
    let mut rows = vec![me(true), issue(1, 90), issue(2, 30)];
    rows.extend(money_rows());
    let model = Model::new(ME, rows, 10);
    assert!(model.finance());
    assert!(model.budgets());
    assert_eq!(model.logged_minutes(PROJECT), 120);
    assert_eq!(model.project_cost(PROJECT).unwrap().cost_minor, 6_000);
    assert_eq!(
        model.budget(PROJECT, BudgetKind::Money).unwrap().amount,
        500_000
    );
    assert_eq!(
        model.currency().map(|c| c.to_string()).as_deref(),
        Some("USD")
    );
    assert_eq!(model.rates().len(), 1);
}

#[test]
fn a_snapshot_without_finance_leaves_no_money_behind() {
    let mut rows = vec![me(true)];
    rows.extend(money_rows());
    let mut model = Model::new(ME, rows, 10);
    model.replace(vec![me(false), issue(1, 60)], 20);
    assert!(!model.finance());
    assert!(model.project_cost(PROJECT).is_none());
    assert!(model.budget(PROJECT, BudgetKind::Money).is_none());
    assert!(model.currency().is_none());
    assert_eq!(model.rates(), Vec::<&protocol::RateRow>::new());
    assert_eq!(
        model.money_rows(),
        0,
        "nothing of money in shown or confirmed rows"
    );
}

#[test]
fn budgets_and_rates_show_at_once_and_a_refusal_restores_them() {
    let mut rows = vec![me(true)];
    rows.extend(money_rows());
    let mut model = Model::new(ME, rows, 10);
    let set = mutation(Op::SetBudget {
        project: PROJECT,
        kind: BudgetKind::Hours,
        amount: Some(2_400),
    });
    let refused = set.id;
    model.push(set);
    assert_eq!(
        model.budget(PROJECT, BudgetKind::Hours).unwrap().amount,
        2_400
    );
    assert!(model.reject(refused));
    assert!(model.budget(PROJECT, BudgetKind::Hours).is_none());

    model.push(mutation(Op::SetBudget {
        project: PROJECT,
        kind: BudgetKind::Money,
        amount: None,
    }));
    assert!(
        model.budget(PROJECT, BudgetKind::Money).is_none(),
        "cleared"
    );

    model.push(mutation(Op::ArchiveRate {
        id: rate().id,
        archived: true,
    }));
    assert_eq!(model.rates(), Vec::<&protocol::RateRow>::new());
    model.push(mutation(Op::SetFinanceAccess {
        user: ME,
        on: false,
    }));
    assert!(!model.finance());
    model.apply(
        &[Change {
            sync_id: 11,
            row: Row::Currency(CurrencyRow { code: "INR".into() }),
        }],
        11,
    );
    assert_eq!(
        model.currency().map(|c| c.to_string()).as_deref(),
        Some("INR")
    );
}

#[test]
fn a_rate_waits_for_the_currency_and_live_money_holds_it() {
    let mut model = Model::new(ME, vec![me(true)], 10);
    assert!(!model.currency_in_use());
    model.push(mutation(Op::SetRate {
        id: RateId::from_uuid(Uuid::from_u128(20)),
        user: BEN,
        project: None,
        cost_minor: 100,
        bill_minor: None,
        from: DAY,
    }));
    assert_eq!(
        model.rates(),
        Vec::<&protocol::RateRow>::new(),
        "no currency yet"
    );

    let mut rows = vec![me(true)];
    rows.extend(money_rows());
    let mut model = Model::new(ME, rows, 10);
    assert!(model.currency_in_use());
    model.push(mutation(Op::ArchiveRate {
        id: rate().id,
        archived: true,
    }));
    model.push(mutation(Op::SetBudget {
        project: PROJECT,
        kind: BudgetKind::Money,
        amount: None,
    }));
    assert!(!model.currency_in_use());
}

#[test]
fn an_expense_shows_at_once_and_a_refusal_takes_it_back() {
    let mut rows = vec![me(true)];
    rows.extend(money_rows());
    let mut model = Model::new(ME, rows, 10);
    let id = domain::ExpenseId::from_uuid(Uuid::from_u128(77));
    let add = mutation(Op::AddExpense {
        id,
        project: PROJECT,
        day: DAY,
        amount_minor: 2_500,
        category: "Software".into(),
        note: String::new(),
        billable: false,
    });
    let refused = add.id;
    model.push(add);
    assert_eq!(model.expense(id).unwrap().amount_minor, 2_500);
    assert_eq!(model.expenses(PROJECT).len(), 1);
    model.reject(refused);
    assert!(model.expense(id).is_none());
}
