#![allow(clippy::unwrap_used, reason = "tests")]
use super::*;

fn day(n: i32) -> Day {
    // Day 4 is a Monday (1970-01-05).
    Day::from_days(4 + n)
}

fn office() -> Calendar {
    Calendar::new([true, true, true, true, true, false, false], [])
}

#[test]
fn a_period_is_whole_weeks_ending_today() {
    assert_eq!(period_start(day(27), 4), day(0));
    let entries = [(day(-1), 500), (day(0), 60), (day(6), 30), (day(27), 15)];
    assert_eq!(minutes_by_week(&entries, day(27), 4), [90, 0, 0, 15]);
    assert_eq!(minutes_by_week(&[(day(28), 60)], day(27), 4), [0; 4]);
}

#[test]
fn hours_compare_with_the_agreed_ones_and_may_pass_them() {
    assert_eq!(agreed_minutes(2_400, 4), 9_600);
    assert_eq!(percent_of(168 * 60, 160 * 60), Some(105));
    assert_eq!(percent_of(1, 0), None);
    assert_eq!(percent_of(1, 200), Some(1), "half up");
}

#[test]
fn a_usual_range_is_the_middle_half_and_needs_enough_people() {
    assert_eq!(usual_range(&[1, 2, 3, 4], 0), None);
    let team = [90, 10, 30, 20, 40];
    assert_eq!(usual_range(&team, 1), None, "it would be theirs");
    assert_eq!(usual_range(&team, 4), None);
    assert!(usual_range(&team, 5).is_some());
    let range = usual_range(&team, 0).unwrap();
    assert_eq!((range.low, range.high), (20, 40));
}

#[test]
fn finished_work_counts_the_period_and_takes_the_middle_task_not_middle_weeks() {
    let task = |completed, due: Option<i32>, hours| FinishedTask {
        completed: day(completed),
        due: due.map(day),
        hours,
    };
    let tasks = [
        task(0, Some(0), Some(10)),
        task(1, Some(0), Some(20)),
        task(2, None, None),
        task(14, Some(20), Some(300)),
        task(-1, Some(0), Some(1)),
        task(28, Some(30), Some(1)),
    ];
    let done = finished_work(&tasks, day(0), day(27));
    assert_eq!((done.finished, done.dated, done.on_time), (4, 3, 2));
    assert_eq!(done.hours, Some(20));
    assert_eq!(done.on_time_percent(), Some(67));
    assert_eq!(FinishedWork::default().on_time_percent(), None);
}

#[test]
fn time_worked_falls_in_the_hours_it_covers_and_passes_midnight() {
    let at = |d, start, minutes| Stretch {
        day: day(d),
        start,
        minutes,
    };
    // Monday 9:30 for 2 h, twice in two weeks; Sunday 23:30 for an hour ends on Monday.
    let grid = clock_grid(&[at(0, 570, 120), at(7, 570, 120), at(6, 1_410, 60)], 2);
    assert_eq!(grid[0][9..12], [30, 60, 30]);
    assert_eq!(grid[6][23], 15);
    assert_eq!(grid[0][0], 15);
    let all: u32 = grid.iter().flatten().map(|m| u32::from(*m)).sum();
    assert_eq!(all, 150);
}

#[test]
fn a_usual_day_is_the_middle_start_and_end_of_enough_days() {
    let at = |d, start, minutes| Stretch {
        day: day(d),
        start,
        minutes,
    };
    let mut days = vec![
        at(0, 540, 60),
        at(0, 900, 120),
        at(1, 570, 450),
        at(2, 600, 420),
        at(3, 560, 460),
    ];
    assert_eq!(usual_day(&days), None);
    days.push(at(4, 660, 300));
    let usual = usual_day(&days).unwrap();
    assert_eq!((usual.starts, usual.ends), (570, 1_020));
    assert_eq!(usual.varies, 30);
}

#[test]
fn time_off_the_working_week_is_weekend_work_but_a_holiday_is_not() {
    let entries = [(day(4), 60), (day(5), 30), (day(6), 15)];
    assert_eq!(weekend_minutes(&entries, &office()), 45);
}

#[test]
fn a_point_takes_the_middle_time_of_enough_finished_tasks() {
    let finished = [(1, 60), (2, 240), (3, 270), (1, 30), (0, 500), (4, 0)];
    assert_eq!(minutes_per_point(&finished), None, "four tasks tell little");
    let more = [(1, 60), (2, 240), (3, 270), (1, 30), (1, 100)];
    assert_eq!(minutes_per_point(&more), Some(90));
}

#[test]
fn open_work_spreads_over_its_working_days_left() {
    let off = Calendar::new([true, true, true, true, true, false, false], [day(2)]);
    let task = |minutes, start: Option<i32>, due: Option<i32>| OpenTask {
        minutes,
        start: start.map(day),
        due: due.map(day),
    };
    let planned = planned_days(
        &[
            // Monday to Friday without Wednesday: four days.
            task(400, Some(-3), Some(4)),
            // Late: all of it today.
            task(60, None, Some(-5)),
            // Starts on Saturday, due on Sunday: the next working day takes it.
            task(30, Some(5), Some(6)),
            // Half of it lies past the two weeks.
            task(200, Some(11), Some(14)),
            task(999, None, None),
        ],
        &office(),
        &off,
        day(0),
    );
    assert_eq!(planned.len(), 10);
    assert_eq!(planned[2].minutes, None, "a day off");
    let minutes: Vec<u32> = planned.iter().map(|d| d.minutes.unwrap_or(0)).collect();
    assert_eq!(minutes, [160, 100, 0, 100, 100, 30, 0, 0, 0, 100]);
    assert_eq!(planned[5].day, day(7));
}

#[test]
fn nothing_planned_is_lost_to_rounding() {
    let task = OpenTask {
        minutes: 100,
        start: Some(day(0)),
        due: Some(day(2)),
    };
    let planned = planned_days(&[task], &office(), &office(), day(0));
    let all: u32 = planned.iter().filter_map(|d| d.minutes).sum();
    assert_eq!(all, 100);
}

#[test]
fn a_day_is_full_near_its_hours_and_over_past_them() {
    assert_eq!(day_load(0, 480), DayLoad::Room);
    assert_eq!(day_load(383, 480), DayLoad::Room);
    assert_eq!(day_load(384, 480), DayLoad::Full);
    assert_eq!(day_load(480, 480), DayLoad::Full);
    assert_eq!(day_load(481, 480), DayLoad::Over);
}

#[test]
fn the_week_shares_its_agreed_hours_among_its_working_days() {
    assert_eq!(agreed_day(2_400, &office()), 480);
    assert_eq!(agreed_day(1_800, &office()), 360);
}

#[test]
fn a_talk_starts_from_facts_about_the_load_only() {
    assert_eq!(worth_a_talk(&[2_400, 2_401, 2_400, 0], 2_400, 0, 3), []);
    assert_eq!(
        worth_a_talk(&[2_500, 2_500, 2_500, 0], 2_400, 2, 4),
        [
            Talk::PastAgreed { weeks: 3 },
            Talk::PlannedOver { days: 2 },
            Talk::ManyAtOnce { tasks: 4 }
        ]
    );
}
