use domain::{
    Cadence, CadenceUnit, Day, ExpenseId, MembershipStatus, NotificationId, ProjectId,
    SubscriptionId, SubscriptionKind, SubscriptionState, UserId, Visibility, WorkspaceRole,
};
use protocol::{
    Assignee, Change, CurrencyRow, MemberRow, Mutation, Op, ProjectRow, RenewalNoticeRow, Row, Set,
    SubscriptionFields, SubscriptionPatch, SubscriptionRow,
};
use uuid::Uuid;

use crate::Model;

const ME: UserId = UserId::from_uuid(Uuid::from_u128(1));
const PROJECT: ProjectId = ProjectId::from_uuid(Uuid::from_u128(3));
const HOST: SubscriptionId = SubscriptionId::from_uuid(Uuid::from_u128(40));
const DOMAIN: SubscriptionId = SubscriptionId::from_uuid(Uuid::from_u128(41));

fn day(text: &str) -> Day {
    text.parse().unwrap()
}

fn paid(id: SubscriptionId, next: &str) -> SubscriptionRow {
    SubscriptionRow {
        id,
        project: PROJECT,
        name: "Hosting".into(),
        provider: String::new(),
        kind: SubscriptionKind::Hosting,
        amount_minor: 1_000,
        currency: "USD".into(),
        cadence: Cadence {
            every: 1,
            unit: CadenceUnit::Month,
        },
        started: None,
        next: day(next),
        anchor: 31,
        renewed: None,
        auto: false,
        state: SubscriptionState::Active,
        url: String::new(),
        note: String::new(),
        person: Some(ME),
        archived: false,
    }
}

fn model(rows: impl IntoIterator<Item = Row>) -> Model {
    let mut all = vec![
        Row::Member(MemberRow {
            user: ME,
            name: "Ada".into(),
            role: WorkspaceRole::Owner,
            status: MembershipStatus::Active,
            email: String::new(),
            invited: false,
            finance: true,
            role_id: None,
            lead: None,
            title: String::new(),
            starts: None,
            ends: None,
            week_minutes: 2400,
            picture: None,
        }),
        Row::Project(ProjectRow {
            id: PROJECT,
            key: "WEB".into(),
            name: "Website".into(),
            color: "#5E6AD2".into(),
            lead: None,
            visibility: Visibility::Public,
            archived: false,
            start: None,
            target: None,
            health: None,
            linked_moves: domain::LinkedMoves::default(),
        }),
        Row::Currency(CurrencyRow { code: "USD".into() }),
    ];
    all.extend(rows);
    Model::new(ME, all, 10)
}

fn mutation(op: Op) -> Mutation {
    Mutation {
        id: Uuid::now_v7(),
        op,
    }
}

fn update(patch: SubscriptionPatch) -> Op {
    Op::UpdateSubscription { id: HOST, patch }
}

fn renew(due: &str, undo: bool) -> Op {
    Op::RenewSubscription {
        id: HOST,
        due: day(due),
        expense: ExpenseId::from_uuid(Uuid::from_u128(50)),
        day: day(due),
        undo,
    }
}

#[test]
fn they_are_listed_by_their_next_day_and_add_up_by_currency() {
    let id = |n| SubscriptionId::from_uuid(Uuid::from_u128(n));
    let euros = SubscriptionRow {
        currency: "EUR".into(),
        cadence: Cadence {
            every: 1,
            unit: CadenceUnit::Year,
        },
        amount_minor: 1_200,
        ..paid(id(41), "2027-01-05")
    };
    let paused = SubscriptionRow {
        state: SubscriptionState::Paused,
        ..paid(id(42), "2027-01-01")
    };
    let archived = SubscriptionRow {
        archived: true,
        ..paid(id(43), "2027-01-02")
    };
    let elsewhere = SubscriptionRow {
        project: ProjectId::from_uuid(Uuid::from_u128(9)),
        ..paid(id(44), "2027-01-03")
    };
    let rows = [paid(HOST, "2027-01-31"), euros, paused, archived, elsewhere];
    let model = model(rows.map(Row::Subscription));
    let ids = |rows: Vec<&SubscriptionRow>| rows.iter().map(|paid| paid.id).collect::<Vec<_>>();
    assert_eq!(ids(model.subscriptions(PROJECT)), [id(42), id(41), HOST]);
    assert_eq!(ids(model.archived_subscriptions(PROJECT)), [id(43)]);
    let costs = model.subscription_costs(PROJECT);
    let costs: Vec<_> = (costs.iter())
        .map(|cost| (cost.month.to_string(), cost.year.to_string()))
        .collect();
    let said = |month: &str, year: &str| (month.to_owned(), year.to_owned());
    assert_eq!(
        costs,
        [
            said("1.00 EUR", "12.00 EUR"),
            said("10.00 USD", "120.00 USD")
        ]
    );
    assert_eq!(model.next_renewal(PROJECT), Some(day("2027-01-05")));
    assert!(model.renewable(HOST));
    assert!(!model.renewable(id(41)), "the workspace pays in dollars");
    assert!(!model.renewable(id(42)), "it is paused");
}

#[test]
fn writes_show_at_once_and_a_refusal_takes_them_back() {
    let mut model = model([]);
    let fields = SubscriptionFields {
        name: "Hosting".into(),
        provider: String::new(),
        kind: SubscriptionKind::Hosting,
        amount_minor: 1_000,
        cadence: Cadence {
            every: 1,
            unit: CadenceUnit::Month,
        },
        started: None,
        next: day("2027-01-31"),
        auto: false,
        url: String::new(),
        note: String::new(),
        person: Some(ME),
    };
    let add = Op::AddSubscription {
        id: HOST,
        project: PROJECT,
        fields,
    };
    let undo = model.inverse(&add).unwrap();
    model.push(mutation(add));
    assert_eq!(
        model.subscription(HOST),
        Some(&paid(HOST, "2027-01-31")),
        "offline too"
    );
    let write = mutation(renew("2027-01-31", false));
    let refused = write.id;
    model.push(write);
    let next = |model: &Model| model.subscription(HOST).unwrap().next;
    assert_eq!(next(&model), day("2027-02-28"));
    model.push(mutation(renew("2027-01-31", false)));
    assert_eq!(next(&model), day("2027-02-28"), "a second press");
    assert!(model.reject(refused));
    assert_eq!(next(&model), day("2027-02-28"), "the second one counts now");
    model.push(mutation(undo));
    assert_eq!(model.subscriptions(PROJECT).len(), 0);
}

#[test]
fn undo_keeps_to_the_day_of_the_month_and_never_mixes_currencies() {
    let was = paid(HOST, "2027-02-28");
    let euros = SubscriptionRow {
        currency: "EUR".into(),
        ..paid(DOMAIN, "2027-02-28")
    };
    let mut model = model([Row::Subscription(was.clone()), Row::Subscription(euros)]);
    let op = update(SubscriptionPatch {
        next: Some(day("2027-03-05")),
        amount_minor: Some(900),
        ..SubscriptionPatch::default()
    });
    let undo = model.inverse(&op).unwrap();
    model.push(mutation(op));
    assert_eq!(model.subscription(HOST).unwrap().anchor, 5);
    model.push(mutation(undo));
    assert_eq!(model.subscription(HOST), Some(&was));
    // The euros are gone once it is priced in dollars, so there is nothing to put back.
    let priced = Op::UpdateSubscription {
        id: DOMAIN,
        patch: SubscriptionPatch {
            amount_minor: Some(900),
            ..SubscriptionPatch::default()
        },
    };
    assert_eq!(model.inverse(&priced), None);
}

#[test]
fn undo_puts_back_what_changed_and_nothing_else() {
    let mut model = model([Row::Subscription(paid(HOST, "2027-01-31"))]);
    let op = update(SubscriptionPatch {
        name: Some("Servers".into()),
        person: Some(Assignee::Nobody),
        started: Some(Set::To(day("2026-01-31"))),
        state: Some(SubscriptionState::Cancelled),
        ..SubscriptionPatch::default()
    });
    let Some(Op::UpdateSubscription { patch, .. }) = model.inverse(&op) else {
        panic!("no undo")
    };
    assert_eq!(
        patch,
        SubscriptionPatch {
            name: Some("Hosting".into()),
            person: Some(Assignee::User(ME)),
            started: Some(Set::Clear),
            anchor: Some(31),
            state: Some(SubscriptionState::Active),
            ..SubscriptionPatch::default()
        }
    );
    model.push(mutation(op));
    model.push(mutation(update(patch)));
    assert_eq!(model.subscription(HOST), Some(&paid(HOST, "2027-01-31")));

    let op = renew("2027-01-31", false);
    let undo = model.inverse(&op).unwrap();
    assert_eq!(undo, renew("2027-01-31", true));
    model.push(mutation(op));
    model.push(mutation(undo));
    assert_eq!(model.subscription(HOST), Some(&paid(HOST, "2027-01-31")));
}

#[test]
fn a_reminder_is_unread_until_it_is_read_and_goes_with_its_subscription() {
    let notice = |n: u128, subscription| RenewalNoticeRow {
        id: NotificationId::from_uuid(Uuid::from_u128(n)),
        user: ME,
        subscription,
        project: PROJECT,
        due: day("2027-01-31"),
        before: 14,
        created_ms: 1,
        read: false,
    };
    let (known, lost) = (
        notice(60, HOST),
        notice(61, SubscriptionId::from_uuid(Uuid::from_u128(99))),
    );
    let mut model = model([
        Row::Subscription(paid(HOST, "2027-01-31")),
        Row::RenewalNotice(known),
    ]);
    model.apply(
        &[Change {
            sync_id: 11,
            row: Row::RenewalNotice(lost),
        }],
        11,
    );
    assert_eq!(model.unread(), 1);
    assert_eq!(model.renewal_notices().count(), 1);
    let read = mutation(Op::ReadNotifications {
        ids: vec![known.id],
        read: true,
    });
    let id = read.id;
    model.push(read);
    assert_eq!(model.unread(), 0);
    assert!(model.reject(id));
    assert_eq!(model.unread(), 1);
}

#[test]
fn what_they_cost_is_told_for_each_kind_the_dearest_first() {
    let one = |n, kind, amount_minor| SubscriptionRow {
        kind,
        amount_minor,
        ..paid(SubscriptionId::from_uuid(Uuid::from_u128(n)), "2027-01-31")
    };
    let paused = SubscriptionRow {
        state: SubscriptionState::Paused,
        ..one(44, SubscriptionKind::Email, 9_000)
    };
    let rows = [
        one(40, SubscriptionKind::Domain, 100),
        one(41, SubscriptionKind::Software, 2_000),
        one(42, SubscriptionKind::Software, 500),
        one(43, SubscriptionKind::Hosting, 1_000),
        paused,
    ];
    let model = model(rows.map(Row::Subscription));
    let kinds = model.subscription_kinds(PROJECT).into_iter();
    let kinds: Vec<_> = kinds
        .map(|(kind, cost)| (kind, cost.month.minor()))
        .collect();
    assert_eq!(
        kinds,
        [
            (SubscriptionKind::Software, 2_500),
            (SubscriptionKind::Hosting, 1_000),
            (SubscriptionKind::Domain, 100)
        ]
    );
}
