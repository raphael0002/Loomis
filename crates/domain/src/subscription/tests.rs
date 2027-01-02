use super::*;
use crate::{MembershipStatus, ProjectRole, RoleKind, Visibility};
use proptest::prelude::*;
use uuid::Uuid;

fn day(text: &str) -> Day {
    text.parse().unwrap()
}

fn money(minor: i64, code: &str) -> Money {
    Money::new(minor, code.parse().unwrap())
}

const fn each(every: u16, unit: CadenceUnit) -> Cadence {
    Cadence { every, unit }
}

/// The renewals that follow `first`, as they are recorded one after another.
fn run(first: &str, cadence: Cadence, anchor: u8, times: usize) -> Vec<String> {
    let mut at = day(first);
    let mut all = Vec::new();
    for _ in 0..times {
        at = renewal_after(at, cadence, anchor).unwrap();
        all.push(at.to_string());
    }
    all
}

#[test]
fn a_month_without_the_day_renews_on_its_last_one_and_the_next_goes_back() {
    assert_eq!(
        run("2027-01-31", each(1, CadenceUnit::Month), 31, 4),
        ["2027-02-28", "2027-03-31", "2027-04-30", "2027-05-31"]
    );
    assert_eq!(
        run("2027-11-30", each(3, CadenceUnit::Month), 30, 2),
        ["2028-02-29", "2028-05-30"]
    );
}

#[test]
fn a_leap_day_renews_on_the_28th_until_the_next_leap_year() {
    assert_eq!(
        run("2028-02-29", each(1, CadenceUnit::Year), 29, 4),
        ["2029-02-28", "2030-02-28", "2031-02-28", "2032-02-29"]
    );
}

#[test]
fn weeks_are_seven_days_and_the_year_2999_is_the_last() {
    assert_eq!(
        run("2026-12-25", each(2, CadenceUnit::Week), 25, 1),
        ["2027-01-08"]
    );
    for unit in [CadenceUnit::Week, CadenceUnit::Month, CadenceUnit::Year] {
        assert_eq!(renewal_after(day("2999-12-30"), each(1, unit), 30), None);
    }
    let far = Day::from_days(i32::MAX);
    assert_eq!(renewal_after(far, each(120, CadenceUnit::Year), 1), None);
}

#[test]
fn the_anchor_is_the_day_it_began_on_only_where_a_short_month_cut_it() {
    let anchor = |started: Option<&str>, next| renewal_anchor(started.map(day), day(next));
    assert_eq!(anchor(Some("2027-01-31"), "2027-02-28"), 31);
    assert_eq!(anchor(Some("2027-01-30"), "2027-02-28"), 30);
    assert_eq!(anchor(Some("2027-01-31"), "2027-03-15"), 15, "set by hand");
    assert_eq!(anchor(Some("2027-01-10"), "2027-02-28"), 28);
    assert_eq!(anchor(None, "2027-02-28"), 28);
    assert_eq!(anchor(Some("2027-01-31"), "2027-01-30"), 30, "not its end");
}

#[test]
fn a_price_is_taken_over_a_month_and_a_year_without_losing_a_cent() {
    let cost = |minor, cadence: Cadence| {
        let cost = cadence.cost(money(minor, "USD"));
        (cost.month.minor(), cost.year.minor())
    };
    assert_eq!(cost(1_000, each(1, CadenceUnit::Month)), (1_000, 12_000));
    assert_eq!(cost(1_200, each(1, CadenceUnit::Year)), (100, 1_200));
    // 52 weeks: $10 a week is $43.33 a month.
    assert_eq!(cost(1_000, each(1, CadenceUnit::Week)), (4_333, 52_000));
    assert_eq!(cost(1_000, each(3, CadenceUnit::Month)), (333, 4_000));
    // Half a cent goes up: 6 a year is 0.5 a month; 5 is less than half.
    assert_eq!(cost(6, each(1, CadenceUnit::Year)), (1, 6));
    assert_eq!(cost(5, each(1, CadenceUnit::Year)), (0, 5));
    assert_eq!(cost(1_500, each(2, CadenceUnit::Year)), (63, 750));
}

#[test]
fn only_active_ones_cost_and_each_currency_stands_alone() {
    let monthly = each(1, CadenceUnit::Month);
    let costs = subscription_costs([
        (SubscriptionState::Active, money(1_000, "USD"), monthly),
        (SubscriptionState::Active, money(500, "EUR"), monthly),
        (
            SubscriptionState::Active,
            money(1_000, "USD"),
            each(3, CadenceUnit::Month),
        ),
        (SubscriptionState::Paused, money(9_999, "USD"), monthly),
        (SubscriptionState::Cancelled, money(9_999, "JPY"), monthly),
    ]);
    let said: Vec<String> = (costs.iter())
        .map(|cost| format!("{} {}", cost.month, cost.year))
        .collect();
    assert_eq!(
        said,
        ["5.00 EUR 60.00 EUR", "13.33 USD 160.00 USD"],
        "the month is the sum of what the lines say"
    );
    assert_eq!(subscription_costs([]), []);
}

#[test]
fn a_cadence_says_how_often_and_takes_1_to_120() {
    assert_eq!(each(1, CadenceUnit::Month).to_string(), "Monthly");
    assert_eq!(each(3, CadenceUnit::Month).to_string(), "Every 3 months");
    assert_eq!(each(2, CadenceUnit::Year).to_string(), "Every 2 years");
    assert!(each(120, CadenceUnit::Week).checked().is_ok());
    for every in [0, 121, u16::MAX] {
        let refused = each(every, CadenceUnit::Month).checked();
        assert_eq!(refused, Err(DomainError::InvalidCadence));
    }
}

#[test]
fn one_is_late_from_the_day_after_and_soon_for_thirty_days() {
    let today = day("2027-01-10");
    let at = |next| renewal(SubscriptionState::Active, day(next), today);
    assert_eq!(at("2027-01-09"), Renewal::Late);
    assert_eq!(at("2027-01-10"), Renewal::Soon);
    assert_eq!(at("2027-02-09"), Renewal::Soon);
    assert_eq!(at("2027-02-10"), Renewal::Later);
    for state in [SubscriptionState::Paused, SubscriptionState::Cancelled] {
        assert_eq!(renewal(state, day("2027-01-09"), today), Renewal::Stopped);
    }
    assert!(Renewal::Late < Renewal::Soon && Renewal::Later < Renewal::Stopped);
}

#[test]
fn reminders_come_14_3_and_0_days_before_and_a_missed_one_is_made_up_for() {
    let next = day("2027-02-15");
    let told = |left: i32, every, unit| renewal_reminder(next, next.plus(-left), each(every, unit));
    let on = |left| told(left, 1, CadenceUnit::Month);
    assert_eq!(on(15), None);
    assert_eq!(on(14), Some(14));
    assert_eq!(on(4), Some(14), "the server was down on the 14th day");
    assert_eq!(on(3), Some(3));
    assert_eq!(on(1), Some(3));
    assert_eq!(on(0), Some(0));
    assert_eq!(on(-40), Some(0));
    // A weekly one would hear of the next payment the day the last one was made.
    assert_eq!(told(7, 1, CadenceUnit::Week), None);
    assert_eq!(told(3, 1, CadenceUnit::Week), Some(3));
    assert_eq!(told(14, 2, CadenceUnit::Week), None);
    assert_eq!(told(14, 3, CadenceUnit::Week), Some(14));
}

#[test]
fn a_rhythm_from_a_newer_server_is_shown_and_counts_for_nothing() {
    let odd = each(1, CadenceUnit::Unknown);
    assert_eq!(odd.checked(), Err(DomainError::InvalidCadence));
    assert_eq!(renewal_after(day("2027-01-31"), odd, 31), None);
    assert_eq!(odd.to_string(), "Another rhythm");
    assert_eq!(
        odd.cost(Money::new(500, "USD".parse().unwrap()))
            .year
            .minor(),
        0
    );
}

#[test]
fn an_edit_keeps_the_day_of_the_month_while_the_next_one_allows_it() {
    let feb = day("2027-02-28");
    assert_eq!(edited_anchor(Some(31), None, feb), 31);
    assert_eq!(edited_anchor(Some(28), None, feb), 28);
    assert_eq!(edited_anchor(None, Some(day("2026-12-30")), feb), 30);
    for never in [0, 27, 32] {
        assert_eq!(edited_anchor(Some(never), None, feb), 28, "{never}");
    }
    assert_eq!(edited_anchor(Some(31), None, day("2027-03-05")), 5);
}

#[test]
fn a_renewal_is_recorded_once_and_only_the_one_that_waits() {
    let (due, monthly) = (day("2027-01-31"), each(1, CadenceUnit::Month));
    let go = |due, recorded, next, payable| renew(due, (recorded, next), payable, (monthly, 31));
    let feb = day("2027-02-28");
    assert_eq!(go(due, None, due, true), Ok(Renewed::Until(feb)));
    // The second press, and one older still.
    assert_eq!(go(due, Some(due), feb, true), Ok(Renewed::Already));
    assert_eq!(go(due, Some(due), feb, false), Ok(Renewed::Already));
    assert_eq!(
        go(due.plus(-31), Some(due), feb, true),
        Ok(Renewed::Already)
    );
    // Someone moved the date meanwhile, or it is paused.
    assert_eq!(go(due, None, feb, true), Err(DomainError::NotToRenew));
    assert_eq!(go(due, None, due, false), Err(DomainError::NotToRenew));
    let end = day("2999-12-31");
    assert_eq!(go(end, None, end, true), Err(DomainError::InvalidDate));
}

#[test]
fn a_reminder_goes_to_the_responsible_who_sees_money_else_to_who_manages_the_budget() {
    let user = |n| UserId::from_uuid(Uuid::from_u128(n));
    let person = |n, kind: RoleKind, project_role, finance| {
        let actor = Actor {
            user: user(n),
            kind,
            rights: kind.rights().held(kind, finance),
            project_role,
            status: MembershipStatus::Active,
            timed_out: false,
        };
        let target = Target {
            visibility: Visibility::Private,
            assignee: None,
        };
        (actor, target)
    };
    let people = [
        person(1, RoleKind::Owner, None, true),
        person(2, RoleKind::Member, Some(ProjectRole::Member), false),
        person(3, RoleKind::Member, Some(ProjectRole::Member), true),
        person(4, RoleKind::Member, Some(ProjectRole::Lead), true),
        person(5, RoleKind::Member, None, false),
    ];
    let hears = |responsible: Option<u128>| renewal_hearers(responsible.map(user), &people);
    assert_eq!(hears(Some(3)), [user(3)]);
    assert_eq!(hears(Some(2)), [user(1), user(4)], "sees no money");
    assert_eq!(hears(None), [user(1), user(4)]);
    assert_eq!(hears(Some(9)), [user(1), user(4)], "left the company");
}

#[test]
fn texts_are_trimmed_and_bounded() {
    assert_eq!(subscription_name("  example.com "), Ok("example.com"));
    assert_eq!(subscription_name("  "), Err(DomainError::EmptyName));
    assert_eq!(subscription_name("a\nb"), Err(DomainError::InvalidName));
    let long = "é".repeat(SUBSCRIPTION_NAME_MAX);
    assert!(subscription_name(&long).is_ok());
    let longer = format!("{long}é");
    assert_eq!(subscription_name(&longer), Err(DomainError::NameTooLong));
    assert_eq!(subscription_provider(" "), Ok(""));
    let note = "é".repeat(SUBSCRIPTION_NOTE_MAX + 1);
    assert_eq!(subscription_note(&note), Err(DomainError::NoteTooLong));
}

#[test]
fn an_address_is_https_with_a_host_and_no_sign_in() {
    for good in [
        "",
        "https://namecheap.com",
        "https://a.b/c?d#e",
        "https://x.test:8443/",
    ] {
        assert_eq!(subscription_url(good), Ok(good));
    }
    let long = format!("https://a.b/{}", "x".repeat(SUBSCRIPTION_URL_MAX));
    for bad in [
        "namecheap.com",
        "http://a.b",
        "ftp://a.b",
        "javascript:alert(1)",
        "file:///c:/x",
        "https://",
        "https:///x",
        "https://me:secret@a.b",
        "https://a b",
        long.as_str(),
    ] {
        assert_eq!(subscription_url(bad), Err(DomainError::InvalidUrl), "{bad}");
    }
    assert_eq!(
        typed_url(" namecheap.com "),
        Ok("https://namecheap.com".into())
    );
    assert_eq!(typed_url("a.b:8080/x"), Ok("https://a.b:8080/x".into()));
    assert_eq!(typed_url("HTTPS://a.b/C"), Ok("https://a.b/C".into()));
    assert_eq!(typed_url(""), Ok(String::new()));
    for bad in [
        "javascript:alert(1)",
        "mailto:x@y.z",
        "ftp://a.b",
        "http://a.b",
    ] {
        assert_eq!(typed_url(bad), Err(DomainError::InvalidUrl), "{bad}");
    }
}

proptest! {
    /// However often it is recorded, a monthly one stays on its day or on the end of the month.
    #[test]
    fn renewals_keep_to_their_day(start in 0_i32..40_000, every in 1_u16..=24, times in 1_usize..60) {
        let mut at = Day::from_days(start);
        let anchor = renewal_anchor(None, at);
        for _ in 0..times {
            let next = renewal_after(at, each(every, CadenceUnit::Month), anchor).unwrap();
            prop_assert!(next > at);
            let (year, month, day) = next.ymd();
            let end = Day::from_ymd(year, month, day + 1).is_none();
            prop_assert!(day == u32::from(anchor) || (end && day < u32::from(anchor)));
            at = next;
        }
    }

    /// A cost is never off by more than half a minor unit.
    #[test]
    fn a_year_is_the_price_times_how_often(minor in 1_i64..=crate::AMOUNT_MAX_MINOR, every in 1_u16..=120) {
        let cost = each(every, CadenceUnit::Month).cost(money(minor, "USD"));
        let off = i128::from(cost.year.minor()) * i128::from(every) - i128::from(minor) * 12;
        prop_assert!(off.abs() * 2 <= i128::from(every));
    }
}

#[test]
fn a_recorded_renewal_is_taken_back_while_nothing_moved_it() {
    let (due, rhythm) = (day("2027-01-31"), (each(1, CadenceUnit::Month), 31));
    let (feb, mar) = (day("2027-02-28"), day("2027-03-31"));
    let back = |recorded, next| unrenew(due, (recorded, next), rhythm);
    assert_eq!(back(Some(due), feb), Ok(Renewed::Until(due)));
    assert_eq!(back(None, due), Ok(Renewed::Already));
    assert_eq!(back(Some(feb), mar), Err(DomainError::NotToRenew));
    assert_eq!(back(Some(due), mar), Err(DomainError::NotToRenew));
    assert_eq!(back(None, feb), Err(DomainError::NotToRenew));
}

#[test]
fn it_renews_on_a_real_day_not_before_it_began() {
    let (jan, feb) = (day("2027-01-31"), day("2027-02-28"));
    assert!(subscription_days(None, jan).is_ok());
    assert!(subscription_days(Some(jan), jan).is_ok());
    for (started, next) in [
        (Some(feb), jan),
        (None, Day::from_days(i32::MAX)),
        (Some(Day::from_days(i32::MIN)), jan),
    ] {
        let refused = subscription_days(started, next);
        assert_eq!(refused, Err(DomainError::InvalidDate));
    }
}
