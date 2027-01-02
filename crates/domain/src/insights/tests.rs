use proptest::prelude::*;
use uuid::Uuid;

use super::*;
use crate::{Currency, DomainError, ProjectId, Rate, UserId, Work, labor_cost};

fn day(n: i32) -> Day {
    Day::from_days(20_000 + n)
}

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn user(n: u8) -> UserId {
    UserId::from_uuid(Uuid::from_u128(u128::from(n)))
}

fn project() -> ProjectId {
    ProjectId::from_uuid(Uuid::from_u128(77))
}

#[test]
fn percentiles_take_the_nearest_rank() {
    assert_eq!(percentile(&[], 50), None);
    assert_eq!(percentile(&[7], 85), Some(7));
    assert_eq!(percentile(&[1, 2, 3, 4, 5], 50), Some(3));
    assert_eq!(percentile(&[1, 2, 3, 4], 50), Some(2));
    assert_eq!(percentile(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10], 85), Some(9));
    assert_eq!(percentile(&[5, 1, 9], 100), Some(9), "sorts its input");
}

#[test]
fn cycle_time_counts_from_the_first_start_and_skips_unstarted() {
    let hour = 3_600_000;
    assert_eq!(cycle_hours(Some(0), Some(30 * hour)), Some(30));
    assert_eq!(
        cycle_hours(Some(0), Some(hour / 2)),
        Some(1),
        "rounds half up"
    );
    assert_eq!(cycle_hours(None, Some(hour)), None);
    assert_eq!(cycle_hours(Some(0), None), None);
    assert_eq!(cycle_hours(Some(hour), Some(0)), Some(0), "never negative");
    assert_eq!(
        cycle_hours(Some(i64::MIN), Some(i64::MAX)),
        None,
        "too long for hours, without overflow"
    );
}

#[test]
fn throughput_counts_completions_per_week_ending_today() {
    let today = day(100);
    let done = [day(100), day(94), day(93), day(80), day(20), day(101)];
    // Week 0 is the oldest: days 73..=79, 80..=86, 87..=93, 94..=100.
    assert_eq!(weekly_throughput(&done, today, 4), vec![0, 1, 1, 2]);
}

#[test]
fn the_weekly_mean_is_in_tenths_rounded_down() {
    assert_eq!(weekly_mean_tenths(&[0, 1, 1, 2]), 10);
    assert_eq!(weekly_mean_tenths(&[1, 0, 0]), 3, "1 / 3 a week is 0.3");
    assert_eq!(weekly_mean_tenths(&[]), 0);
    assert_eq!(weekly_mean_tenths(&[u32::MAX; 2]), u32::MAX, "saturates");
}

#[test]
fn the_plan_runs_straight_from_start_to_target() {
    let (start, target) = (day(0), day(10));
    assert_eq!(plan_at(1_000, start, target, day(-3)), 0);
    assert_eq!(plan_at(1_000, start, target, day(0)), 0);
    assert_eq!(plan_at(1_000, start, target, day(5)), 500);
    assert_eq!(plan_at(1_000, start, target, day(10)), 1_000);
    assert_eq!(plan_at(1_000, start, target, day(40)), 1_000);
    assert_eq!(plan_at(1_000, start, start, day(0)), 1_000, "one-day plan");
}

#[test]
fn cost_by_day_adds_up_to_the_project_cost() {
    let rates = [Rate {
        user: user(1),
        project: None,
        per_hour: 1,
        bill: None,
        from: day(0),
    }];
    // 20 minutes a day at 0.01/h: a third of a cent each day.
    let entries: Vec<Work> = (1..=3)
        .map(|n| Work {
            user: user(1),
            day: day(n),
            minutes: 20,
            billable_minutes: 0,
        })
        .collect();
    let daily = cumulative_cost(project(), &entries, &rates);
    assert_eq!(daily, vec![(day(1), 0), (day(2), 1), (day(3), 1)]);
    assert_eq!(
        daily.last().map(|(_, c)| *c),
        Some(labor_cost(usd(), project(), &entries, &rates).total.minor())
    );
}

#[test]
fn burn_rate_is_the_last_four_weeks_over_four() {
    let today = day(100);
    let daily = [(day(50), 1_000), (day(72), 1_400), (day(90), 5_000)];
    // Cost by day 72 was 1,400; by today 5,000: 3,600 in 28 days.
    assert_eq!(burn_rate(&daily, today), 900);
    assert_eq!(burn_rate(&[], today), 0);
}

#[test]
fn dates_read_as_a_range() {
    let today = day(0);
    assert_eq!(
        parse_dates("2026-01-05 to 2026-03-31", today),
        Ok(Dates {
            start: Some("2026-01-05".parse().unwrap()),
            target: Some("2026-03-31".parse().unwrap()),
        })
    );
    assert_eq!(
        parse_dates("to 2026-03-31", today).map(|d| d.start),
        Ok(None)
    );
    assert_eq!(
        parse_dates("today to 2026-03-31", today).map(|d| d.start),
        Ok(Some(today))
    );
    assert_eq!(
        parse_dates("today to", today),
        Ok(Dates {
            start: Some(today),
            target: None
        }),
        "a start with no target yet"
    );
    assert_eq!(
        parse_dates("clear", today),
        Ok(Dates {
            start: None,
            target: None
        })
    );
    for bad in ["", "soon", "to", "today", "2026-03-31 to 2026-01-05"] {
        assert!(parse_dates(bad, today).is_err(), "{bad}");
    }
    assert_eq!(
        parse_dates("2026-03-31 to 2026-01-05", today),
        Err(DomainError::InvalidDate)
    );
}

proptest! {
    #[test]
    fn percentile_stays_in_range_and_grows_with_p(
        mut values in prop::collection::vec(0u32..10_000, 1..50),
        p in 1u8..=100,
        q in 1u8..=100,
    ) {
        let (lo, hi) = (p.min(q), p.max(q));
        let a = percentile(&values, lo).unwrap();
        let b = percentile(&values, hi).unwrap();
        values.sort_unstable();
        prop_assert!(a <= b);
        prop_assert!(values[0] <= a && b <= values[values.len() - 1]);
    }

    #[test]
    fn cumulative_cost_never_falls_and_ends_at_the_total(
        entries in prop::collection::vec((0u8..3, 0i32..30, 0u32..600), 0..40),
        per_hour in 0i64..100_000,
    ) {
        let rates = [Rate { user: user(0), project: None, per_hour, bill: None, from: day(5) },
                     Rate { user: user(1), project: Some(project()), per_hour: per_hour / 2, bill: None, from: day(0) }];
        let entries: Vec<Work> = entries
            .into_iter()
            .map(|(u, d, minutes)| Work { user: user(u), day: day(d), minutes, billable_minutes: 0 })
            .collect();
        let daily = cumulative_cost(project(), &entries, &rates);
        prop_assert!(daily.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 <= w[1].1));
        let total = labor_cost(usd(), project(), &entries, &rates).total.minor();
        prop_assert_eq!(daily.last().map_or(0, |(_, c)| *c), total);
    }

    #[test]
    fn the_plan_never_falls_and_stays_within_the_budget(
        budget in 0i64..1_000_000_000,
        length in 0i32..2_000,
        a in -100i32..2_100,
        b in -100i32..2_100,
    ) {
        let (start, target) = (day(0), day(length));
        let (lo, hi) = (a.min(b), a.max(b));
        let x = plan_at(budget, start, target, day(lo));
        let y = plan_at(budget, start, target, day(hi));
        prop_assert!(0 <= x && x <= y && y <= budget);
    }

    #[test]
    fn throughput_counts_every_completion_in_the_window(
        done in prop::collection::vec(0i32..200, 0..60),
        weeks in 1u16..20,
    ) {
        let today = day(150);
        let done: Vec<Day> = done.into_iter().map(day).collect();
        let first = today.plus(1 - 7 * i32::from(weeks));
        let inside = done.iter().filter(|d| **d >= first && **d <= today).count();
        let counts = weekly_throughput(&done, today, weeks);
        prop_assert_eq!(counts.len(), usize::from(weeks));
        prop_assert_eq!(counts.iter().map(|c| *c as usize).sum::<usize>(), inside);
    }
}

#[test]
fn hours_read_as_days_to_a_tenth() {
    assert_eq!(days_tenths(0), 0);
    assert_eq!(days_tenths(24), 10);
    assert_eq!(days_tenths(70), 29);
    assert_eq!(days_tenths(1), 0);
    assert_eq!(days_tenths(2), 1);
}

#[test]
fn weekly_medians_take_the_middle_task_of_each_week() {
    let today = day(28);
    // Weeks: days 1-7, 8-14, 15-21, 22-28.
    let points = [
        (day(2), 10),
        (day(3), 30),
        (day(4), 20),
        (day(20), 5),
        (day(28), 7),
        (day(0), 99),
    ];
    assert_eq!(
        weekly_medians(&points, today, 4),
        vec![Some(20), None, Some(5), Some(7)]
    );
}

#[test]
fn a_span_median_comes_from_the_tasks_not_the_weekly_medians() {
    // Week one has 1, 2, 3; week two has 100: averaging the weekly medians (2 and 100) gives
    // 51, but the middle task of the span, by nearest rank, is 2.
    let points = [(day(1), 1), (day(2), 2), (day(3), 3), (day(9), 100)];
    assert_eq!(median_between(&points, day(1), day(14)), Some(2));
    assert_eq!(median_between(&points, day(20), day(30)), None);
}

#[test]
fn weekly_samples_read_each_week_at_its_last_known_day() {
    let samples = [(day(5), 3), (day(7), 4), (day(12), 6), (day(28), 2)];
    assert_eq!(
        weekly_samples(&samples, day(28), 4),
        vec![Some(4), Some(6), Some(6), Some(2)]
    );
    assert_eq!(weekly_samples(&[], day(28), 2), vec![None, None]);
}

#[test]
fn a_change_is_a_whole_percent_of_the_earlier_figure() {
    assert_eq!(
        change(14, 18),
        Some(Change {
            percent: 29,
            up: true
        })
    );
    assert_eq!(
        change(20, 19),
        Some(Change {
            percent: 5,
            up: false
        })
    );
    assert_eq!(
        change(10, 10),
        Some(Change {
            percent: 0,
            up: false
        })
    );
    assert_eq!(change(0, 5), None);
}

#[test]
fn weekly_flow_stacks_finished_in_the_period_under_open_work() {
    let today = day(14);
    // Counts: backlog, to do, in progress, done, canceled.
    let flow = [(day(7), [1, 2, 3, 9, 1]), (day(14), [0, 2, 1, 12, 1])];
    let throughput = [5, 0, 4, 3];
    assert_eq!(
        weekly_flow(&flow, &throughput, today, 2),
        vec![[4, 3, 3], [7, 1, 2]],
        "finished counts from the first shown week, to do takes backlog and to do"
    );
    assert_eq!(weekly_flow(&[], &[], today, 2), vec![[0, 0, 0], [0, 0, 0]]);
}

#[test]
fn stages_share_the_time_after_the_start_and_keep_the_wait_apart() {
    use StatusCategory::{Backlog, Done, InProgress, Todo};
    let project = ProjectId::from_uuid(Uuid::from_u128(1));
    let spent = |category, review, minutes, issues| StageTime {
        project,
        category,
        review,
        minutes,
        issues,
    };
    let all = [
        spent(Backlog, false, 6 * 60, 2),
        spent(Todo, false, 4 * 60, 4),
        spent(InProgress, false, 300, 4),
        spent(InProgress, true, 700, 2),
        spent(Done, false, 9_999, 9),
    ];
    // 10 hours of waiting over the 4 tasks that waited, half up.
    assert_eq!(stage_shares(&all), (Some(30), Some(3)));
    assert_eq!(stage_shares(&all[2..3]), (Some(100), None));
    assert_eq!(stage_shares(&all[3..4]), (Some(0), None));
    assert_eq!(stage_shares(&[]), (None, None));
    // One task in each of two projects waited two days: two days a task, not four.
    let other = ProjectId::from_uuid(Uuid::from_u128(2));
    let waits = [project, other].map(|project| StageTime {
        project,
        ..spent(Todo, false, 48 * 60, 1)
    });
    assert_eq!(stage_shares(&waits), (None, Some(48)));
    assert_eq!(
        stage_shares(&[spent(InProgress, false, 0, 1)]),
        (None, None)
    );
}

#[test]
fn a_change_of_ten_percent_or_a_slow_review_is_worth_a_look() {
    let by = |percent| Change { percent, up: true };
    assert!(stands_out(by(10)) && !stands_out(by(9)));
    assert!(review_is_slowest(49) && !review_is_slowest(50));
}

#[test]
fn a_running_total_reads_by_week() {
    let today = Day::from_days(100);
    let at = |days, total| (Day::from_days(days), total);
    let spent = [at(80, 10), at(86, 25), at(87, 40), at(99, 70)];
    assert_eq!(weekly_totals(&spent, today, 3), [25, 40, 70]);
    assert_eq!(weekly_gains(&spent, today, 3), [25, 15, 30]);
    assert_eq!(weekly_totals(&[], today, 2), [0, 0]);
    assert_eq!(weekly_gains(&spent, today, 0), Vec::<i64>::new());
}

#[test]
fn a_budget_lasts_until_its_last_unit_goes() {
    let today = Day::from_days(100);
    assert_eq!(
        lasts_until(100, 50, 25, today),
        Lasts::Until(today.plus(14))
    );
    assert_eq!(
        lasts_until(100, 99, 14, today),
        Lasts::Until(today.plus(1)),
        "half a day is a day"
    );
    assert_eq!(lasts_until(100, 100, 25, today), Lasts::UsedUp);
    assert_eq!(lasts_until(100, 140, 0, today), Lasts::UsedUp);
    assert_eq!(lasts_until(100, 50, 0, today), Lasts::Open);
    assert_eq!(lasts_until(i64::MAX, 0, 1, today), Lasts::Open);
}

#[test]
fn an_axis_ends_on_a_round_number_over_its_values() {
    for (most, top) in [
        (0, 4),
        (3, 4),
        (4, 8),
        (21, 24),
        (22, 24),
        (100, 120),
        (4_551_000, 6_000_000),
    ] {
        assert_eq!(axis_top(most), top, "{most}");
    }
    assert_eq!(axis_top(u64::MAX), u64::MAX);
}

#[test]
fn weekly_sums_put_each_amount_in_its_week() {
    let today = day(100);
    let amounts = [
        (day(101), 9),
        (day(100), 1),
        (day(94), 2),
        (day(93), 4),
        (day(79), 8),
        (day(10), 16),
    ];
    assert_eq!(weekly_sums(&amounts, today, 3), [0, 4, 3]);
    assert_eq!(weekly_sums(&amounts, today, 4), [8, 0, 4, 3]);
    assert_eq!(weekly_sums(&amounts, today, 0), [0_u32; 0]);
}

#[test]
fn open_tasks_are_read_at_the_end_of_each_week() {
    let flow = [
        (day(3), [1, 2, 3, 40, 5]),
        (day(9), [2, 2, 1, 41, 5]),
        (day(21), [0, 1, 1, 44, 5]),
    ];
    assert_eq!(
        weekly_open(&flow, day(21), 3),
        [Some(6), Some(5), Some(2)],
        "finished and canceled tasks are not open"
    );
    assert_eq!(weekly_open(&[], day(21), 2), [None, None]);
}

#[test]
fn days_are_counted_one_by_one() {
    let days = [day(4), day(2), day(4), day(1), day(7)];
    assert_eq!(daily_counts(&days, day(2), day(5)), [1, 0, 2, 0]);
    assert_eq!(daily_counts(&days, day(5), day(4)), [0_u32; 0]);
    assert_eq!([0, 1, 2, 3, 7, 40].map(heat_level), [0, 1, 1, 2, 4, 4]);
}
