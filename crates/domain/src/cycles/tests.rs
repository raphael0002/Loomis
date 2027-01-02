use proptest::prelude::*;

use super::*;

fn day(n: i32) -> Day {
    Day::from_days(20_000 + n)
}

#[test]
fn a_cycle_lasts_one_to_fifty_six_days() {
    assert!(cycle_dates(day(0), day(0)).is_ok(), "one day");
    assert!(cycle_dates(day(0), day(55)).is_ok(), "eight weeks");
    assert!(cycle_dates(day(0), day(56)).is_err(), "57 days");
    assert!(
        cycle_dates(day(1), day(0)).is_err(),
        "ends before it starts"
    );
}

#[test]
fn cycles_overlap_when_they_share_a_day() {
    assert!(
        overlaps((day(0), day(13)), (day(13), day(20))),
        "shared last day"
    );
    assert!(
        !overlaps((day(0), day(13)), (day(14), day(20))),
        "back to back"
    );
    assert!(overlaps((day(0), day(30)), (day(5), day(6))), "inside");
}

#[test]
fn a_cycle_is_upcoming_current_then_ended() {
    let phase_on = |today| phase(day(1), None, running_since([(day(1), None)], day(today)));
    assert_eq!(phase_on(0), CyclePhase::Upcoming);
    assert_eq!(phase_on(1), CyclePhase::Current);
    assert_eq!(phase_on(400), CyclePhase::Current, "until it is completed");
    let done = phase(day(1), Some(day(3)), None);
    assert_eq!(done, CyclePhase::Ended);
}

#[test]
fn the_oldest_cycle_nobody_completed_runs() {
    let mut cycles = [(day(1), Some(day(2))), (day(20), None), (day(10), None)];
    assert_eq!(running_since(cycles, day(9)), None);
    assert_eq!(running_since(cycles, day(25)), Some(day(10)));
    let next = phase(day(20), None, Some(day(10)));
    assert_eq!(next, CyclePhase::Upcoming, "it waits for the one before");
    cycles[2].1 = Some(day(24));
    assert_eq!(running_since(cycles, day(25)), Some(day(20)));
}

#[test]
fn a_completed_cycle_gives_back_the_days_it_did_not_use() {
    let held = |completed| held_days(day(1), day(9), completed);
    assert_eq!(held(None), Some((day(1), day(9))));
    assert_eq!(held(Some(day(5))), Some((day(1), day(4))));
    assert_eq!(held(Some(day(1))), None, "completed on its first day");
    assert_eq!(held(Some(day(9))), Some((day(1), day(8))));
    assert_eq!(held(Some(day(20))), Some((day(1), day(9))), "after its end");
}

#[test]
fn only_a_cycle_that_started_can_be_completed_and_once() {
    assert!(!can_complete(day(1), None, day(0)), "not started");
    assert!(can_complete(day(1), None, day(1)));
    assert!(can_complete(day(1), None, day(30)), "past its last day");
    assert!(!can_complete(day(1), Some(day(2)), day(3)), "twice");
}

#[test]
fn work_is_unfinished_until_done_or_canceled() {
    use StatusCategory::{Backlog, Canceled, Done, InProgress, Todo};
    assert!([Backlog, Todo, InProgress].into_iter().all(unfinished));
    assert!(![Done, Canceled].into_iter().any(unfinished));
}

#[test]
fn a_cycle_name_and_goal_are_trimmed_short_and_may_be_empty() {
    assert_eq!(cycle_name("  Beta push "), Ok("Beta push"));
    assert_eq!(cycle_name("  "), Ok(""), "back to its number");
    assert!(cycle_name(&"é".repeat(CYCLE_NAME_MAX)).is_ok());
    assert!(cycle_name(&"é".repeat(CYCLE_NAME_MAX + 1)).is_err());
    assert_eq!(cycle_goal(" ship it "), Ok("ship it"));
    assert!(cycle_goal(&"é".repeat(CYCLE_GOAL_MAX)).is_ok());
    assert!(cycle_goal(&"é".repeat(CYCLE_GOAL_MAX + 1)).is_err());
}

#[test]
fn the_ideal_line_runs_from_scope_to_nothing() {
    assert_eq!(ideal_remaining(20, day(0), day(10), day(0)), 20);
    assert_eq!(ideal_remaining(20, day(0), day(10), day(5)), 10);
    assert_eq!(ideal_remaining(20, day(0), day(10), day(10)), 0);
    assert_eq!(
        ideal_remaining(20, day(0), day(0), day(0)),
        0,
        "one-day cycle"
    );
}

#[test]
fn velocity_is_the_mean_of_the_last_three_cycles() {
    assert_eq!(velocity_tenths(&[]), None);
    assert_eq!(velocity_tenths(&[7]), Some(70));
    assert_eq!(
        velocity_tenths(&[100, 10, 20, 30]),
        Some(200),
        "the oldest is left out"
    );
    assert_eq!(velocity_tenths(&[1, 1, 2]), Some(13), "rounded down");
}

proptest! {
    #[test]
    fn the_length_rule_is_exact(start in -400_i32..400, length in -5_i32..70) {
        let ok = cycle_dates(day(start), day(start + length)).is_ok();
        prop_assert_eq!(ok, (0..CYCLE_DAYS_MAX).contains(&length));
    }

    #[test]
    fn overlap_is_a_shared_day(a in 0_i32..60, al in 0_i32..20, b in 0_i32..60, bl in 0_i32..20) {
        let (a, b) = ((day(a), day(a + al)), (day(b), day(b + bl)));
        let shared = (a.0.days()..=a.1.days()).any(|d| (b.0.days()..=b.1.days()).contains(&d));
        prop_assert_eq!(overlaps(a, b), shared);
        prop_assert_eq!(overlaps(a, b), overlaps(b, a));
    }

    #[test]
    fn the_ideal_line_never_rises(scope in 0_i64..10_000, length in 0_i32..56) {
        let (starts, ends) = (day(0), day(length));
        prop_assert_eq!(ideal_remaining(scope, starts, ends, starts), if length == 0 { 0 } else { scope });
        prop_assert_eq!(ideal_remaining(scope, starts, ends, ends), 0);
        let mut last = scope;
        for n in 0..=length {
            let now = ideal_remaining(scope, starts, ends, day(n));
            prop_assert!(now <= last && now >= 0);
            last = now;
        }
    }

    #[test]
    fn velocity_stays_between_the_last_three(done in prop::collection::vec(0_u32..500, 1..10)) {
        let last = &done[done.len().saturating_sub(3)..];
        let tenths = velocity_tenths(&done).unwrap();
        prop_assert!(tenths >= last.iter().min().unwrap() * 10);
        prop_assert!(tenths <= last.iter().max().unwrap() * 10);
    }
}

#[test]
fn a_sprint_counts_points_by_where_its_issues_stand() {
    // `Sprints.dc.html` Sprint 14: 34 committed over 10 tasks, 8 done, 11 in review over 3.
    let mut points = SprintPoints::default();
    for (category, review, estimate) in [
        (StatusCategory::Done, false, Some(5)),
        (StatusCategory::Done, false, Some(3)),
        (StatusCategory::InProgress, true, Some(5)),
        (StatusCategory::InProgress, true, Some(3)),
        (StatusCategory::InProgress, true, Some(3)),
        (StatusCategory::InProgress, false, Some(5)),
        (StatusCategory::InProgress, false, Some(3)),
        (StatusCategory::InProgress, false, Some(2)),
        (StatusCategory::Todo, false, Some(2)),
        (StatusCategory::Todo, false, Some(3)),
        (StatusCategory::Canceled, false, Some(8)),
        (StatusCategory::Todo, false, None),
    ] {
        points.add(category, review, estimate);
    }
    assert_eq!(
        points,
        SprintPoints {
            tasks: 11,
            committed: 34,
            done: 8,
            review_tasks: 3,
            review: 11,
            doing: 10,
        },
        "canceled work counts for nothing; unestimated work is a task of 0 points"
    );
    assert_eq!(points.to_do(), 5, "what is left of 34 after 8, 11 and 10");
    assert_eq!(rounded_percent(8, 34), 24);
    assert_eq!(rounded_percent(5, 14), 36);
    assert_eq!(rounded_percent(1, 0), 0, "nothing to measure against");
    assert_eq!(rounded_percent(9, 4), 100, "at most all");
}

#[test]
fn a_sprint_day_runs_from_one_to_its_length() {
    // Dec 7 to Dec 20; Dec 11 is its fifth day of 14.
    let (starts, ends) = (day(0), day(13));
    assert_eq!(sprint_day(starts, ends, day(4)), (5, 14));
    assert_eq!(sprint_day(starts, ends, day(-3)), (0, 14), "not started");
    assert_eq!(sprint_day(starts, ends, day(30)), (14, 14), "over");
}

#[test]
fn behind_is_what_is_left_over_the_ideal_line_in_tenths() {
    // `Sprints.dc.html`: 34 points over Dec 7 to Dec 20; on Dec 11, 26 left against 23.54.
    let (starts, ends) = (day(0), day(13));
    assert_eq!(behind_tenths(34, 26, starts, ends, day(4)), 25);
    assert_eq!(behind_tenths(34, 20, starts, ends, day(4)), -35, "ahead");
    assert_eq!(behind_tenths(34, 34, starts, ends, day(0)), 0, "first day");
    assert_eq!(behind_tenths(34, 3, starts, ends, day(13)), 30, "last day");
    assert_eq!(
        behind_tenths(10, 4, day(0), day(0), day(0)),
        40,
        "one-day sprint"
    );
    assert_eq!(ideal_tenths(34, starts, ends, day(4)), 235);
}

#[test]
fn a_sprint_is_over_past_its_capacity() {
    assert_eq!(over_capacity(11, 31), None);
    assert_eq!(over_capacity(31, 31), None, "just full");
    assert_eq!(over_capacity(34, 31), Some(3));
}

#[test]
fn the_backlog_puts_urgent_first_and_no_priority_last() {
    use crate::Priority;
    let mut all = [
        Priority::None,
        Priority::Low,
        Priority::Urgent,
        Priority::Medium,
        Priority::High,
    ];
    all.sort_by_key(|p| backlog_rank(*p));
    assert_eq!(
        all,
        [
            Priority::Urgent,
            Priority::High,
            Priority::Medium,
            Priority::Low,
            Priority::None
        ]
    );
}

#[test]
fn the_backlog_holds_open_top_level_issues_outside_the_planned_sprint() {
    use StatusCategory::{Backlog, Canceled, Done, InProgress, Todo};
    for open in [Backlog, Todo, InProgress] {
        assert!(in_backlog(open, true, false));
    }
    assert!(!in_backlog(Done, true, false));
    assert!(!in_backlog(Canceled, true, false));
    assert!(
        !in_backlog(Todo, false, false),
        "sub-issues stay with their parents"
    );
    assert!(!in_backlog(Todo, true, true), "planned");
}

#[test]
fn the_backlog_plans_into_the_next_sprint_else_the_running_one() {
    use CyclePhase::{Current, Ended, Upcoming};
    assert_eq!(
        plan_target(
            &[(1, Ended), (2, Current), (3, Upcoming), (4, Upcoming)],
            |c| { c.1 }
        ),
        Some(&(3, Upcoming))
    );
    assert_eq!(plan_target(&[Ended, Current], |p| *p), Some(&Current));
    assert_eq!(plan_target(&[Ended], |p| *p), None);
}

#[test]
fn a_backlog_reads_by_priority_size_or_age() {
    // Priority, points, number.
    let items = [
        (Priority::Low, Some(8), 1),
        (Priority::Urgent, None, 2),
        (Priority::None, Some(1), 3),
        (Priority::High, Some(3), 0),
    ];
    let read = |order: BacklogOrder| {
        let mut items = items;
        items.sort_by_key(|&(priority, points, number)| order.rank(priority, points, number));
        items.map(|(_, _, number)| number)
    };
    assert_eq!(read(BacklogOrder::Priority), [2, 0, 1, 3]);
    assert_eq!(
        read(BacklogOrder::Smallest),
        [3, 0, 1, 2],
        "no estimate last"
    );
    assert_eq!(
        read(BacklogOrder::Newest),
        [0, 3, 2, 1],
        "not numbered yet first"
    );
}

#[test]
fn backlog_health_counts_both_lists() {
    let mut health = BacklogHealth::default();
    health.add(Priority::Urgent, Some(5), true, false);
    health.add(Priority::Low, None, false, false);
    health.add(Priority::High, Some(3), false, true);
    assert_eq!(
        health,
        BacklogHealth {
            waiting: 2,
            waiting_points: 5,
            planned: 1,
            planned_points: 3,
            high: 2,
            unowned: 2,
        }
    );
    assert_eq!(health.items(), 3);
}

#[test]
fn a_started_sprint_counts_whole() {
    assert_eq!(sprints_left(36, 31), Some(2));
    assert_eq!(sprints_left(31, 31), Some(1));
    assert_eq!(sprints_left(0, 31), Some(0));
    assert_eq!(sprints_left(36, 0), None);
}

#[test]
fn a_new_sprint_follows_the_last_one_or_starts_next_monday() {
    let day = |month, day| crate::Day::from_ymd(2026, month, day).unwrap();
    // A Wednesday.
    let today = day(12, 9);
    let start = |last| super::next_sprint_start(last, today);
    assert_eq!(start(Some(day(12, 20))), day(12, 21));
    assert_eq!(start(Some(today)), day(12, 10), "one that ends today");
    assert_eq!(start(Some(day(12, 1))), day(12, 14), "nothing runs");
    assert_eq!(start(None), day(12, 14));
}

#[test]
fn a_backlog_by_hand_keeps_its_order() {
    let rank = |priority| super::BacklogOrder::Manual.rank(priority, Some(3), 7);
    assert_eq!(rank(crate::Priority::Urgent), rank(crate::Priority::None));
}
