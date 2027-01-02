use super::*;
use crate::{Day, DomainError, ProjectId, UserId};
use proptest::prelude::*;

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn m(minor: i64) -> Money {
    Money::new(minor, usd())
}

#[test]
fn currency_parse() {
    assert_eq!(usd().as_str(), "USD");
    assert_eq!(usd().to_string(), "USD");
    for bad in ["usd", "US", "USDX", "", "U$D", "ÜSD", "US1"] {
        assert_eq!(
            bad.parse::<Currency>(),
            Err(DomainError::InvalidCurrency),
            "{bad}"
        );
    }
}

#[test]
fn add_and_sub() {
    assert_eq!(m(1_050).checked_add(m(-50)), Ok(m(1_000)));
    assert_eq!(m(1_050).checked_sub(m(-50)), Ok(m(1_100)));
    assert_eq!(m(7).minor(), 7);
    assert_eq!(m(7).currency(), usd());
}

#[test]
fn mismatch_and_overflow_are_errors() {
    let eur = Money::new(1, "EUR".parse().unwrap());
    assert_eq!(m(1).checked_add(eur), Err(DomainError::CurrencyMismatch));
    assert_eq!(m(1).checked_sub(eur), Err(DomainError::CurrencyMismatch));
    assert_eq!(
        m(i64::MAX).checked_add(m(1)),
        Err(DomainError::MoneyOverflow)
    );
    assert_eq!(
        m(i64::MIN).checked_sub(m(1)),
        Err(DomainError::MoneyOverflow)
    );
    assert_eq!(
        Money::sum(usd(), [m(i64::MAX), m(1)]),
        Err(DomainError::MoneyOverflow)
    );
    assert_eq!(
        Money::sum(usd(), [m(1), eur]),
        Err(DomainError::CurrencyMismatch)
    );
}

#[test]
fn sum_of_nothing_is_zero() {
    assert_eq!(Money::sum(usd(), []), Ok(m(0)));
}

#[test]
fn sum_survives_intermediate_overflow() {
    assert_eq!(
        Money::sum(usd(), [m(i64::MAX), m(1), m(-1)]),
        Ok(m(i64::MAX))
    );
}

proptest! {
    #[test]
    fn sum_is_partition_and_order_independent(
        values in prop::collection::vec(-1_000_000_000_000_i64..1_000_000_000_000, 0..50),
        split in any::<prop::sample::Index>(),
    ) {
        let items: Vec<Money> = values.iter().map(|&v| m(v)).collect();
        let whole = Money::sum(usd(), items.iter().copied()).unwrap();
        let (left, right) = items.split_at(split.index(items.len() + 1));
        let parts = Money::sum(usd(), left.iter().copied())
            .unwrap()
            .checked_add(Money::sum(usd(), right.iter().copied()).unwrap())
            .unwrap();
        prop_assert_eq!(whole, parts);
        prop_assert_eq!(Money::sum(usd(), items.iter().rev().copied()).unwrap(), whole);
        prop_assert_eq!(whole.minor(), values.iter().sum::<i64>());
    }
}

fn user(n: u8) -> UserId {
    UserId::from_uuid(uuid::Uuid::from_u128(u128::from(n)))
}

fn project(n: u8) -> ProjectId {
    ProjectId::from_uuid(uuid::Uuid::from_u128(1_000 + u128::from(n)))
}

fn day(n: i32) -> Day {
    Day::from_days(20_000 + n)
}

fn rate(who: u8, on: Option<u8>, per_hour: i64, from: i32) -> Rate {
    Rate {
        user: user(who),
        project: on.map(project),
        per_hour,
        bill: None,
        from: day(from),
    }
}

fn work(who: u8, on: i32, minutes: u32) -> Work {
    Work {
        user: user(who),
        day: day(on),
        minutes,
        billable_minutes: 0,
    }
}

#[test]
fn amounts_read_and_print_in_the_currency_s_minor_units() {
    let jpy: Currency = "JPY".parse().unwrap();
    let kwd: Currency = "KWD".parse().unwrap();
    assert_eq!(
        (usd().exponent(), jpy.exponent(), kwd.exponent()),
        (2, 0, 3)
    );
    assert_eq!(m(125_000).to_string(), "1,250.00 USD");
    assert_eq!(m(-5).to_string(), "-0.05 USD");
    assert_eq!(Money::new(1_234_567, jpy).to_string(), "1,234,567 JPY");
    assert_eq!(Money::new(1_500, kwd).to_string(), "1.500 KWD");
    for (text, minor) in [
        ("5000", 500_000),
        ("5,000", 500_000),
        ("75.5", 7_550),
        ("75.50", 7_550),
        ("0.05", 5),
        ("$1,250.00", 125_000),
        ("USD 12", 1_200),
        ("1,234,567", 123_456_700),
    ] {
        assert_eq!(parse_money(text, usd()), Ok(m(minor)), "{text}");
    }
    assert_eq!(parse_money("1.5", jpy), Err(DomainError::InvalidAmount));
    for bad in [
        "",
        "abc",
        "1.234",
        "-5",
        "1..2",
        "99999999999999999999",
        ".5",
        "75,50",
        "1,2,3",
        "abcd12",
        "12,3456",
        "$-5",
        "10000000000000.01",
    ] {
        assert_eq!(
            parse_money(bad, usd()),
            Err(DomainError::InvalidAmount),
            "{bad}"
        );
    }
}

#[test]
fn cost_uses_the_rate_in_force_on_each_day_and_project_rates_win() {
    let rates = [
        rate(1, None, 6_000, 0),
        rate(1, None, 9_000, 10),
        rate(1, Some(1), 12_000, 5),
        rate(2, None, 3_000, 20),
    ];
    let cost = |entries: &[Work], on: u8| labor_cost(usd(), project(on), entries, &rates);
    // Day 2: only the first default applies; 30 minutes at 60.00/h.
    assert_eq!(
        cost(&[work(1, 2, 30)], 2),
        Cost {
            total: m(3_000),
            unrated_minutes: 0
        }
    );
    // Day 12 on project 1: the project rate (from day 5) beats the newer default.
    assert_eq!(cost(&[work(1, 12, 60)], 1).total, m(12_000));
    // Day 12 on project 2: the newer default.
    assert_eq!(cost(&[work(1, 12, 60)], 2).total, m(9_000));
    // Day 3 on project 1: the project rate has not started, so the default applies.
    assert_eq!(cost(&[work(1, 3, 60)], 1).total, m(6_000));
    // User 2 before their first rate: unrated.
    assert_eq!(
        cost(&[work(2, 5, 45), work(2, 25, 60)], 1),
        Cost {
            total: m(3_000),
            unrated_minutes: 45
        }
    );
}

#[test]
fn cost_rounds_once_over_the_whole_project() {
    let rates = [rate(1, None, 1, 0)];
    // Three 20-minute entries at 0.01/h are 0.0033 each, a whole cent together.
    let entries = [work(1, 1, 20), work(1, 1, 20), work(1, 1, 20)];
    assert_eq!(labor_cost(usd(), project(1), &entries, &rates).total, m(1));
    // Half a cent rounds up.
    assert_eq!(
        labor_cost(usd(), project(1), &[work(1, 1, 30)], &rates).total,
        m(1)
    );
}

#[test]
fn burn_reports_percent_and_crossed_thresholds() {
    let thresholds = [50, 80, 100];
    assert_eq!(
        burn(0, 4_000, &thresholds),
        Burn {
            percent: 0,
            crossed: None
        }
    );
    assert_eq!(
        burn(2_000, 4_000, &thresholds),
        Burn {
            percent: 50,
            crossed: Some(50)
        }
    );
    assert_eq!(
        burn(3_999, 4_000, &thresholds),
        Burn {
            percent: 99,
            crossed: Some(80)
        }
    );
    assert_eq!(
        burn(5_000, 4_000, &thresholds),
        Burn {
            percent: 125,
            crossed: Some(100)
        }
    );
    assert_eq!(
        burn(10, 0, &thresholds),
        Burn {
            percent: 0,
            crossed: None
        },
        "no budget"
    );
}

proptest! {
    #[test]
    fn cost_never_falls_as_minutes_grow(
        minutes in prop::collection::vec(0_u32..1_440, 0..40),
        extra in 0_u32..1_440,
        per_hour in 0_i64..10_000_000,
    ) {
        let rates = [rate(1, None, per_hour, 0)];
        let entries: Vec<Work> = minutes.iter().map(|&m| work(1, 1, m)).collect();
        let before = labor_cost(usd(), project(1), &entries, &rates).total;
        let mut more = entries.clone();
        more.push(work(1, 1, extra));
        let after = labor_cost(usd(), project(1), &more, &rates).total;
        prop_assert!(before.minor() >= 0);
        prop_assert!(after.minor() >= before.minor());
    }

    #[test]
    fn parsing_any_amount_never_panics(text in "\\PC{0,30}") {
        if let Ok(money) = parse_money(&text, usd()) {
            prop_assert!(money.minor() >= 0);
        }
    }
}

#[test]
fn a_huge_cost_saturates_and_huge_rates_are_refused() {
    let rates = [rate(1, None, i64::MAX, 0)];
    let entries = [work(1, 1, u32::MAX), work(1, 2, u32::MAX)];
    assert_eq!(
        labor_cost(usd(), project(1), &entries, &rates).total,
        m(i64::MAX)
    );
    assert!(parse_cost_rate("100000000", usd()).is_ok());
    assert_eq!(
        parse_cost_rate("100000000.01", usd()),
        Err(DomainError::InvalidAmount)
    );
}

fn spend(minutes: i64, hours: Option<i64>, cost: i64, money: Option<i64>) -> Spend {
    Spend {
        minutes,
        hours_budget: hours,
        cost,
        money_budget: money,
    }
}

#[test]
fn a_portfolio_sums_spend_and_counts_only_budgeted_work_against_budgets() {
    let all = [
        // 30h of a 40h budget; 600.00 of 1000.00.
        spend(1800, Some(2400), 60_000, Some(100_000)),
        // No budgets: counted in the totals, not against any budget.
        spend(600, None, 20_000, None),
        // Over its hours budget, under its money budget.
        spend(700, Some(600), 5_000, Some(50_000)),
    ];
    let total = portfolio(&all);
    assert_eq!(total.minutes, 3100);
    assert_eq!(total.cost, 85_000);
    assert_eq!((total.budgeted_minutes, total.hours_budget), (2500, 3000));
    assert_eq!((total.budgeted_cost, total.money_budget), (65_000, 150_000));
    assert_eq!(total.over, [2]);
}

#[test]
fn an_empty_portfolio_is_all_zero() {
    let total = portfolio(&[]);
    assert_eq!(
        (
            total.minutes,
            total.cost,
            total.hours_budget,
            total.money_budget
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(total.over, Vec::<usize>::new());
}

proptest! {
    #[test]
    fn a_project_is_over_only_past_a_whole_budget(
        minutes in 0_i64..100_000,
        budget in 1_i64..100_000,
    ) {
        let total = portfolio(&[spend(minutes, Some(budget), 0, None)]);
        prop_assert_eq!(total.over.is_empty(), minutes <= budget);
    }
}

#[test]
fn budget_used_is_the_larger_share_of_a_set_budget() {
    // 70% of hours, 120% of money.
    assert_eq!(
        spend(420, Some(600), 12_000, Some(10_000)).used_percent(),
        Some(120)
    );
    // Hours only.
    assert_eq!(spend(300, Some(600), 0, None).used_percent(), Some(50));
    assert_eq!(spend(300, None, 500, None).used_percent(), None);
}

#[test]
fn a_zero_budget_counts_as_none() {
    let zero = spend(60, Some(0), 100, Some(0));
    assert_eq!(zero.used_percent(), None);
    let total = portfolio(&[zero]);
    assert_eq!(total.over, Vec::<usize>::new());
    assert_eq!((total.hours_budget, total.money_budget), (0, 0));
}

#[test]
fn a_spread_sums_exactly_and_favours_the_largest_remainders() {
    assert_eq!(spread(100, &[1, 1, 1]), vec![34, 33, 33]);
    assert_eq!(spread(10, &[3, 1]), vec![8, 2]);
    assert_eq!(spread(0, &[1, 2]), vec![0, 0]);
    assert_eq!(spread(5, &[]), Vec::<i64>::new());
    assert_eq!(spread(5, &[0, 0]), vec![5, 0]);
    assert_eq!(spread(-7, &[1, 1]), vec![-3, -4]);
}

proptest! {
    #[test]
    fn a_spread_never_loses_a_unit(total in -1_000_000_i64..1_000_000, weights in prop::collection::vec(0_u32..1000, 1..12)) {
        let parts = spread(total, &weights);
        prop_assert_eq!(parts.len(), weights.len());
        prop_assert_eq!(parts.iter().sum::<i64>(), total);
        let sum: u64 = weights.iter().map(|w| u64::from(*w)).sum();
        if sum > 0 {
            for (part, weight) in parts.iter().zip(&weights) {
                if *weight == 0 {
                    prop_assert_eq!(*part, 0);
                }
            }
        }
    }
}

fn expense(minor: i64, billable: bool) -> Expense {
    Expense {
        amount: m(minor),
        billable,
    }
}

fn billable_work(who: u8, minutes: u32) -> Work {
    Work {
        user: user(who),
        day: day(10),
        minutes,
        billable_minutes: minutes,
    }
}

#[test]
fn profitability_is_revenue_less_labour_and_expenses() {
    let expenses = [expense(2_000, true), expense(1_000, false)];
    let input = ProfitInput {
        labor_cost: m(10_000),
        time_revenue: m(20_000),
        expenses: &expenses,
        issues: &[],
        billing: Billing::TimeMaterials,
        fee: None,
    };
    let profit = profitability(usd(), &input);
    assert_eq!(profit.revenue, m(22_000));
    assert_eq!(profit.labor_cost, m(10_000));
    assert_eq!(profit.expenses, m(3_000));
    assert_eq!(profit.total_cost(), m(13_000));
    assert_eq!(profit.profit(), m(9_000));
    assert_eq!(profit.margin_percent(), Some(41));
}

#[test]
fn a_non_billable_project_earns_only_its_billable_expenses() {
    let expenses = [expense(500, true), expense(500, false)];
    let input = ProfitInput {
        labor_cost: m(1_000),
        time_revenue: m(2_000),
        expenses: &expenses,
        issues: &[],
        billing: Billing::NonBillable,
        fee: None,
    };
    let profit = profitability(usd(), &input);
    assert_eq!(profit.revenue, m(500));
    assert_eq!(profit.margin_percent(), Some(-300));
}

#[test]
fn a_fixed_fee_is_earned_as_the_issues_finish_and_ends_exactly_at_the_fee() {
    let issues = [
        IssueWork {
            minutes: 60,
            done: false,
        },
        IssueWork {
            minutes: 30,
            done: true,
        },
        IssueWork {
            minutes: 10,
            done: true,
        },
    ];
    let input = ProfitInput {
        labor_cost: m(0),
        time_revenue: m(0),
        expenses: &[],
        issues: &issues,
        billing: Billing::FixedFee,
        fee: Some(m(10_000)),
    };
    assert_eq!(profitability(usd(), &input).revenue, m(4_000));
    let all_done: Vec<IssueWork> = issues
        .iter()
        .map(|i| IssueWork { done: true, ..*i })
        .collect();
    let input = ProfitInput {
        issues: &all_done,
        ..input
    };
    assert_eq!(profitability(usd(), &input).revenue, m(10_000));
}

#[test]
fn billable_time_is_valued_at_its_bill_rate() {
    let entries = [billable_work(1, 90)];
    let without = [Rate {
        user: user(1),
        project: None,
        per_hour: 1_000,
        bill: None,
        from: day(0),
    }];
    let billed = billable_value(usd(), project(1), &entries, &without);
    assert_eq!(billed.value, m(0));
    assert_eq!(billed.unrated_minutes, 90);
    let with = [Rate {
        user: user(1),
        project: None,
        per_hour: 1_000,
        bill: Some(10_000),
        from: day(0),
    }];
    assert_eq!(
        billable_value(usd(), project(1), &entries, &with).value,
        m(15_000)
    );
}

#[test]
fn the_forecast_scales_by_progress_once_there_is_enough() {
    let profit = Profit {
        labor_cost: m(10_000),
        expenses: m(2_000),
        revenue: m(18_000),
    };
    let early = forecast(&profit, 5, None);
    assert_eq!((early.cost, early.revenue), (m(12_000), m(18_000)));
    let half = forecast(&profit, 50, None);
    assert_eq!((half.cost, half.revenue), (m(24_000), m(36_000)));
    assert_eq!(half.profit(), m(12_000));
    let at_fee = forecast(&profit, 50, Some(m(40_000)));
    assert_eq!(at_fee.revenue, m(40_000));
}
#[test]
fn short_amounts_round_to_whole_units_behind_a_symbol() {
    let money = |minor, code: &str| Money::new(minor, code.parse().unwrap());
    assert_eq!(money(1_842_000, "USD").short(), "$18,420");
    assert_eq!(
        money(1_842_050, "USD").short(),
        "$18,421",
        "half a unit rounds up"
    );
    assert_eq!(money(1_842_049, "USD").short(), "$18,420");
    assert_eq!(money(-110_000, "USD").short(), "-$1,100");
    assert_eq!(money(99, "EUR").short(), "€1");
    assert_eq!(money(125_000, "GBP").short(), "£1,250");
    assert_eq!(money(1_250, "JPY").short(), "¥1,250");
    assert_eq!(
        money(125_000, "NPR").short(),
        "1,250 NPR",
        "no symbol: the code"
    );
    assert_eq!(money(0, "USD").short(), "$0");
}

#[test]
fn nearest_percent_rounds_half_up_and_may_pass_100() {
    assert_eq!(
        nearest_percent(1_842_000, 3_200_000),
        58,
        "57.56 % shows as 58"
    );
    assert_eq!(nearest_percent(1, 200), 1, "0.5 % rounds up");
    assert_eq!(nearest_percent(1, 201), 0);
    assert_eq!(nearest_percent(3_300_000, 3_200_000), 103);
    assert_eq!(nearest_percent(-5, 100), 0, "nothing spent");
    assert_eq!(nearest_percent(5, 0), 0, "no budget");
}

#[test]
fn a_budget_is_over_once_more_than_all_of_it_shows() {
    let over = |spent| {
        let used = Used {
            money: true,
            spent,
            budget: 1000,
        };
        used.is_over()
    };
    assert!(!over(1000));
    assert!(!over(1004), "still shown as 100%");
    assert!(over(1005));
}

#[test]
fn budget_percent_rounds_to_nearest_and_prefers_money() {
    let spend = |minutes, hours_budget, cost, money_budget| Spend {
        minutes,
        hours_budget,
        cost,
        money_budget,
    };
    // `Dashboard.dc.html:159`: 18420 of 32000 is 57.56%, shown as 58%.
    assert_eq!(
        spend(0, None, 1_842_000, Some(3_200_000)).budget_percent(),
        Some(58)
    );
    assert_eq!(
        spend(0, None, 468_000, Some(450_000)).budget_percent(),
        Some(104)
    );
    assert_eq!(
        spend(600, Some(60), 0, Some(1000)).budget_percent(),
        Some(0),
        "money first"
    );
    assert_eq!(spend(90, Some(60), 0, None).budget_percent(), Some(150));
    assert_eq!(
        spend(90, Some(0), 5, Some(0)).budget_percent(),
        None,
        "zero is no budget"
    );
}

#[test]
fn exact_money_keeps_its_minor_units_behind_the_symbol() {
    // `Settings.dc.html:139`.
    assert_eq!(m(4_500).exact(), "$45.00");
    assert_eq!(m(-123_405).exact(), "-$1,234.05");
    let of = |minor, code: &str| Money::new(minor, code.parse().unwrap()).exact();
    assert_eq!(of(500, "JPY"), "¥500");
    assert_eq!(of(1_234_567, "NPR"), "12,345.67 NPR");
}

#[test]
fn rate_margin_is_what_the_bill_leaves_over_the_cost() {
    // `Settings.dc.html:139-142, 145`.
    assert_eq!(rate_margin(4_500, 8_500), Some(47));
    assert_eq!(rate_margin(3_667, 7_000), Some(48));
    assert_eq!(rate_margin(9_000, 6_000), Some(-50), "billed under cost");
    assert_eq!(rate_margin(0, 6_000), Some(100));
    assert_eq!(rate_margin(4_500, 0), None);
}

#[test]
fn a_members_default_rate_is_the_latest_started_not_for_one_project() {
    let (ada, bob) = (
        UserId::from_uuid(uuid::Uuid::from_u128(1)),
        UserId::from_uuid(uuid::Uuid::from_u128(2)),
    );
    let project = ProjectId::from_uuid(uuid::Uuid::from_u128(3));
    let day = |day| Day::from_ymd(2026, 7, day).unwrap();
    let rate = |user, project, per_hour, from| Rate {
        user,
        project,
        per_hour,
        bill: None,
        from: day(from),
    };
    let rates = [
        rate(ada, None, 40, 1),
        rate(ada, None, 50, 10),
        rate(ada, None, 60, 20),
        rate(ada, Some(project), 99, 11),
        rate(bob, None, 70, 1),
    ];
    let at = |user, on| default_rate(user, day(on), &rates).map(|rate| rate.per_hour);
    assert_eq!(at(ada, 15), Some(50));
    assert_eq!(at(ada, 20), Some(60), "from its own day on");
    assert_eq!(at(bob, 15), Some(70));
    assert_eq!(default_rate(ada, day(1).plus(-1), &rates), None);
}

#[test]
fn brief_money_counts_whole_thousands() {
    let money = |amount, code: &str| Money::new(amount, code.parse().unwrap());
    assert_eq!(money(6_000_000, "USD").brief(), "$60k");
    assert_eq!(money(6_050_000, "USD").brief(), "$60,500");
    assert_eq!(money(0, "USD").brief(), "$0");
    assert_eq!(money(-200_000, "USD").brief(), "-$2k");
}

#[test]
fn a_form_takes_a_cost_a_billed_rate_and_an_amount() {
    let bad = Err(DomainError::InvalidAmount);
    assert_eq!(parse_cost_rate("75.50", usd()), Ok(m(7_550)));
    assert_eq!(
        parse_cost_rate("0", usd()),
        Ok(m(0)),
        "a volunteer costs nothing"
    );
    assert_eq!(parse_cost_rate("", usd()), bad);
    assert_eq!(parse_bill_rate("120", usd()), Ok(Some(m(12_000))));
    assert_eq!(parse_bill_rate("  ", usd()), Ok(None));
    for text in ["0", "0.00", "-5", "abc", "100000000.01"] {
        assert_eq!(
            parse_bill_rate(text, usd()),
            Err(DomainError::InvalidAmount),
            "{text}"
        );
    }
    assert_eq!(parse_spend("5,000", usd()), Ok(m(500_000)));
    assert_eq!(parse_spend("0", usd()), bad);
}

#[test]
fn a_projects_own_rate_comes_before_the_default() {
    let rates = [
        rate(1, None, 6_000, 0),
        rate(1, Some(1), 9_000, 10),
        rate(1, None, 7_000, 20),
    ];
    let on = |p: u8, d: i32| project_rate(project(p), user(1), day(d), &rates).map(|r| r.per_hour);
    assert_eq!(on(1, 5), Some(6_000), "its own has not started");
    assert_eq!(on(1, 25), Some(9_000), "its own wins over a newer default");
    assert_eq!(on(2, 25), Some(7_000));
    assert_eq!(on(2, -1), None);
}

#[test]
fn expenses_come_to_their_sum_and_stop_at_the_largest_amount() {
    let of = |amounts: &[i64]| {
        let amounts = amounts.iter().map(|minor| Money::new(*minor, usd()));
        expense_total(amounts, usd()).minor()
    };
    assert_eq!(of(&[]), 0);
    assert_eq!(of(&[12_900, 6_450]), 19_350);
    assert_eq!(of(&[i64::MAX, 1]), i64::MAX);
}

#[test]
fn compact_money_keeps_a_tenth_of_a_thousand() {
    let money = |amount, code: &str| Money::new(amount, code.parse().unwrap()).compact();
    assert_eq!(money(4_550_000, "USD"), "$45.5k");
    assert_eq!(money(6_000_000, "USD"), "$60k");
    assert_eq!(money(94_200, "USD"), "$942");
    assert_eq!(money(99_996_000, "USD"), "$1M", "never $1,000k");
    assert_eq!(money(123_400_000, "USD"), "$1.2M");
    assert_eq!(money(-150_000, "USD"), "-$1.5k");
    assert_eq!(money(12_300, "JPY"), "¥12.3k");
    assert_eq!(money(0, "USD"), "$0");
    assert_eq!(money(450_000, "NPR"), "4.5k NPR");
}

#[test]
fn a_project_is_measured_against_money_first() {
    let spend = Spend {
        minutes: 90,
        hours_budget: Some(60),
        cost: 5,
        money_budget: Some(10),
    };
    let used = |money, spent, budget| {
        Some(Used {
            money,
            spent,
            budget,
        })
    };
    assert_eq!(spend.used(), used(true, 5, 10));
    let hours = Spend {
        money_budget: Some(0),
        ..spend
    };
    assert_eq!(hours.used(), used(false, 90, 60));
    let none = Spend {
        hours_budget: None,
        ..hours
    };
    assert_eq!(none.used(), None);
}

#[test]
fn an_expense_is_of_today_or_before() {
    let today: Day = "2026-12-24".parse().unwrap();
    assert!(spent_on(today, today));
    assert!(spent_on(today.plus(-900), today));
    assert!(!spent_on(today.plus(1), today));
}
