use proptest::prelude::*;

use super::*;

fn ymd(year: i32, month: u32, day: u32) -> Day {
    Day::from_ymd(year, month, day).unwrap()
}

#[test]
fn the_week_ends_on_sunday() {
    // Monday 2026-12-07 through Sunday 2026-12-13.
    for day in 7..=13 {
        assert_eq!(week_end(ymd(2026, 12, day)), ymd(2026, 12, 13), "Dec {day}");
    }
    assert_eq!(
        week_end(ymd(2026, 12, 14)),
        ymd(2026, 12, 20),
        "Monday starts a week"
    );
    assert_eq!(
        week_end(ymd(2026, 12, 31)),
        ymd(2027, 1, 3),
        "across the year"
    );
}

#[test]
fn each_focus_tab_holds_what_the_design_filters() {
    // `Dashboard.dc.html:177-180`: today `due <= 0`, this week `due <= 7`, overdue `due < 0`.
    let today = ymd(2026, 12, 11);
    let cases = [
        (Some(today.plus(-1)), [true, true, true]),
        (Some(today), [true, true, false]),
        (Some(today.plus(1)), [false, true, false]),
        (Some(today.plus(7)), [false, true, false]),
        (Some(today.plus(8)), [false, false, false]),
        (None, [false, false, false]),
    ];
    for (due, held) in cases {
        let got = [FocusRange::Today, FocusRange::Week, FocusRange::Overdue]
            .map(|range| range.holds(due, today));
        assert_eq!(got, held, "{due:?}");
    }
}

#[test]
fn a_bar_is_full_only_once_the_task_is_done() {
    assert_eq!(bar_percent(false, 40), 40);
    assert_eq!(bar_percent(false, 100), 95);
    assert_eq!(bar_percent(true, 0), 100);
}

#[test]
fn progress_is_whole_percent_rounded_down() {
    assert_eq!(progress_percent(0, 0), 0);
    assert_eq!(progress_percent(1, 3), 33);
    assert_eq!(progress_percent(2, 3), 66);
    assert_eq!(progress_percent(3, 3), 100);
    assert_eq!(progress_percent(5, 3), 100, "never past full");
    assert_eq!(progress_percent(u32::MAX, u32::MAX), 100);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "timing is for release builds")]
fn ten_thousand_issues_filter_into_a_focus_tab_in_under_2_ms() {
    let today = ymd(2026, 12, 10);
    let issues: Vec<(StatusCategory, Option<Day>)> = (0..10_000)
        .map(|n| {
            let category = [StatusCategory::Todo, StatusCategory::InProgress][n % 2];
            let due = (n % 3 != 0).then(|| today.plus(i32::try_from(n % 21).unwrap() - 7));
            (category, due)
        })
        .collect();
    let started = std::time::Instant::now();
    let shown = issues
        .iter()
        .filter(|(_, due)| FocusRange::Week.holds(*due, today))
        .count();
    let took = started.elapsed();
    assert!(shown > 0);
    assert!(took < std::time::Duration::from_millis(2), "{took:?}");
}

proptest! {
    #[test]
    fn week_end_is_the_sunday_on_or_after(days in -100_000_i32..100_000) {
        let day = Day::from_days(days);
        let end = week_end(day);
        let gap = end.days() - day.days();
        prop_assert!((0..=6).contains(&gap));
        // 1970-01-04 was a Sunday.
        prop_assert_eq!((end.days() - 3).rem_euclid(7), 0);
    }
}

#[test]
fn canceled_work_counts_for_neither_done_nor_total() {
    use StatusCategory::{Backlog, Canceled, Done, InProgress, Todo};
    let steps = [Backlog, Todo, InProgress, Done, Canceled].map(progress_step);
    assert_eq!(steps, [(0, 1), (0, 1), (0, 1), (1, 1), (0, 0)]);
}

#[test]
fn a_week_of_hours_sums_each_day_and_the_billable_share() {
    // Wednesday 2026-12-09; the week is Monday Dec 7 to Sunday Dec 13.
    let today = ymd(2026, 12, 9);
    let entries = [
        (ymd(2026, 12, 7), 60, true),
        (ymd(2026, 12, 7), 30, false),
        (ymd(2026, 12, 9), 120, true),
        (ymd(2026, 12, 13), 15, false),
        // Outside the week: the Sunday before and the Monday after.
        (ymd(2026, 12, 6), 600, true),
        (ymd(2026, 12, 14), 600, true),
    ];
    let week = week_hours(&entries, today);
    assert_eq!(week.monday, ymd(2026, 12, 7));
    assert_eq!(week.days, [90, 0, 120, 0, 0, 0, 15]);
    assert_eq!(week.total, 225);
    assert_eq!(week.billable, 180);
    assert_eq!(week.today, 2, "Wednesday");
}

#[test]
fn an_empty_week_is_all_zero() {
    let week = week_hours(&[], ymd(2026, 12, 13));
    assert_eq!(week.days, [0; 7]);
    assert_eq!((week.total, week.billable, week.today), (0, 0, 6));
}

proptest! {
    #[test]
    fn the_week_total_is_the_sum_of_its_days(
        minutes in proptest::collection::vec((0_i32..21, 0_u16..1440, any::<bool>()), 0..40),
        offset in 0_i32..7,
    ) {
        let monday = ymd(2026, 12, 7);
        let entries: Vec<_> = minutes
            .iter()
            .map(|(day, m, billable)| (monday.plus(*day - 7), *m, *billable))
            .collect();
        let week = week_hours(&entries, monday.plus(offset));
        prop_assert_eq!(week.total, week.days.iter().sum::<u32>());
        prop_assert!(week.billable <= week.total);
    }
}

#[test]
fn home_counts_open_due_soon_and_overdue_work() {
    // Wednesday 2026-12-09.
    let today = ymd(2026, 12, 9);
    let mine = [
        (StatusCategory::Todo, Some(ymd(2026, 12, 8))),
        // Three days out is still soon; four is not (`Dashboard.dc.html` dueSoon: due <= 3).
        (StatusCategory::Todo, Some(ymd(2026, 12, 12))),
        (StatusCategory::InProgress, Some(ymd(2026, 12, 13))),
        (StatusCategory::Backlog, None),
        (StatusCategory::Todo, Some(ymd(2026, 12, 20))),
        (StatusCategory::Done, Some(ymd(2026, 12, 1))),
        (StatusCategory::Canceled, None),
    ];
    assert_eq!(
        home_counts(&mine, today),
        HomeCounts {
            open: 5,
            soon: 2,
            overdue: 1
        }
    );
}

#[test]
fn week_start_is_the_monday_on_or_before() {
    let monday = Day::from_ymd(2026, 12, 7).unwrap();
    for offset in 0..7 {
        assert_eq!(week_start(monday.plus(offset)), monday);
    }
    assert_eq!(week_start(monday.plus(7)), monday.plus(7));
}

#[test]
fn timesheet_sums_each_row_by_day_within_the_week() {
    let monday = Day::from_ymd(2026, 12, 7).unwrap();
    let entries = [
        ('b', monday, 60, true),
        ('a', monday.plus(2), 30, false),
        ('b', monday, 15, false),
        ('b', monday.plus(6), 45, true),
        // Outside the week.
        ('a', monday.plus(-1), 600, true),
        ('c', monday.plus(7), 600, true),
    ];
    let rows = timesheet(&entries, monday);
    assert_eq!(
        rows,
        vec![
            SheetRow {
                key: 'a',
                days: [0, 0, 30, 0, 0, 0, 0],
                total: 30,
                billable: 0,
            },
            SheetRow {
                key: 'b',
                days: [75, 0, 0, 0, 0, 0, 45],
                total: 120,
                billable: 105,
            },
        ]
    );
}

#[test]
fn a_task_goes_by_its_sub_issues_else_its_own_status() {
    use StatusCategory::{Canceled, Done, Todo};
    assert_eq!(task_percent((1, 3), Some(Done)), 33, "sub-issues win");
    assert_eq!(
        task_percent((0, 0), Some(Done)),
        100,
        "no sub-issues: own status"
    );
    assert_eq!(task_percent((0, 0), Some(Todo)), 0);
    assert_eq!(
        task_percent((0, 0), Some(Canceled)),
        0,
        "canceled counts for nothing"
    );
    assert_eq!(task_percent((0, 0), None), 0);
}

#[test]
fn the_next_milestone_is_the_earliest_dated_one_from_today() {
    let today = ymd(2026, 12, 11);
    let targets = [
        Some(ymd(2026, 12, 22)),
        None,
        Some(ymd(2026, 12, 9)),
        Some(ymd(2026, 12, 18)),
        Some(ymd(2026, 12, 18)),
    ];
    assert_eq!(
        next_milestone(&targets, today),
        Some(3),
        "plan order breaks ties"
    );
    assert_eq!(
        next_milestone(&[Some(today)], today),
        Some(0),
        "due today is next"
    );
    assert_eq!(next_milestone(&[Some(ymd(2026, 12, 9)), None], today), None);
    assert_eq!(next_milestone(&[], today), None);
}

#[test]
fn standing_says_over_budget_first_then_health() {
    assert_eq!(
        standing(Some(Health::OnTrack), Some(104)),
        Some(Standing::OverBudget)
    );
    assert_eq!(standing(None, Some(101)), Some(Standing::OverBudget));
    assert_eq!(
        standing(Some(Health::AtRisk), Some(100)),
        Some(Standing::AtRisk)
    );
    assert_eq!(
        standing(Some(Health::OffTrack), None),
        Some(Standing::OffTrack)
    );
    assert_eq!(
        standing(Some(Health::OnTrack), Some(58)),
        Some(Standing::OnTrack)
    );
    assert_eq!(
        standing(None, Some(58)),
        None,
        "no dates, within budget: nothing to say"
    );
    assert_eq!(standing(None, None), None);
}

#[test]
fn due_groups_split_at_today_and_a_week_and_give_their_date() {
    let today = ymd(2026, 12, 11);
    let of = |days: i32| DueGroup::of(Some(today.plus(days)), today);
    assert_eq!(of(-1), DueGroup::Overdue);
    assert_eq!(of(0), DueGroup::Today);
    assert_eq!(of(1), DueGroup::Week);
    assert_eq!(of(7), DueGroup::Week);
    assert_eq!(of(8), DueGroup::Later);
    assert_eq!(DueGroup::of(None, today), DueGroup::Undated);
    // A task that joins a group is found in it; Overdue takes none.
    for group in DueGroup::ALL {
        let expected = match group {
            DueGroup::Overdue => DueGroup::Undated,
            other => other,
        };
        assert_eq!(DueGroup::of(group.date(today), today), expected);
    }
}

#[test]
fn a_workload_counts_open_tasks_and_their_points() {
    let today = ymd(2026, 12, 11);
    let due = |days: i32| Some(today.plus(days));
    let mut load = Workload::default();
    load.add(StatusCategory::InProgress, false, due(-1), Some(5), today);
    load.add(StatusCategory::InProgress, true, due(0), Some(3), today);
    load.add(StatusCategory::Todo, false, due(7), Some(2), today);
    load.add(StatusCategory::Backlog, false, due(8), None, today);
    load.add(StatusCategory::Todo, false, None, Some(1), today);
    load.add(StatusCategory::Done, false, due(0), Some(8), today);
    load.add(StatusCategory::Canceled, false, due(-3), Some(8), today);
    assert_eq!(
        load,
        Workload {
            open: 5,
            overdue: 1,
            today: 1,
            week: 1,
            week_points: 2,
            doing: 5,
            review: 3,
            points: 11,
        }
    );
}

#[test]
fn the_plan_has_today_the_working_days_and_a_day_off_with_work_due() {
    // Friday 11 December 2026.
    let today = Day::from_ymd(2026, 12, 11).unwrap();
    let week = [true, true, true, true, true, false, false];
    let holiday = today.plus(4);
    let calendar = Calendar::new(week, [holiday]);
    let ahead =
        |days: &[Day]| -> Vec<i32> { days.iter().map(|d| d.days() - today.days()).collect() };
    let plan = plan_days(today, &calendar, &[]);
    assert_eq!(ahead(&plan), [0, 3, 5, 6, 7, 10, 11, 12, 13]);
    let sunday = today.plus(9);
    let plan = plan_days(today, &calendar, &[sunday, today.plus(20), today.plus(-3)]);
    assert_eq!(ahead(&plan), [0, 3, 5, 6, 7, 9, 10, 11, 12, 13]);
    // On a day off, today still stands first.
    assert_eq!(plan_days(today.plus(1), &calendar, &[])[0], today.plus(1));

    assert!(planned_on(Some(today.plus(-3)), today, today), "late");
    assert!(planned_on(Some(sunday), sunday, today));
    assert!(!planned_on(Some(today), sunday, today));
    assert!(!planned_on(None, today, today));
}
