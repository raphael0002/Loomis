use super::*;

fn day(year: i32, month: u32, date: u32) -> Day {
    Day::from_ymd(year, month, date).unwrap()
}

fn task(start: Option<Day>, due: Option<Day>) -> Dated {
    Dated {
        start,
        due,
        made: day(2026, 11, 3),
        unfinished: true,
    }
}

#[test]
fn a_week_runs_from_monday_to_sunday_and_over_the_new_year() {
    let week = Period::holding(Every::Week, day(2026, 12, 30));
    assert_eq!(
        (week.first(), week.last()),
        (day(2026, 12, 28), day(2027, 1, 3))
    );
    assert_eq!(week.next().first(), day(2027, 1, 4));
    assert_eq!(week.next().previous(), week);
}

#[test]
fn months_are_whole_whatever_their_length() {
    let mut month = Period::holding(Every::Month, day(2028, 1, 31));
    let lasts: Vec<_> = std::iter::repeat_with(|| {
        let last = month.last();
        month = month.next();
        last.ymd()
    })
    .take(14)
    .collect();
    assert_eq!(lasts[0], (2028, 1, 31));
    assert_eq!(lasts[1], (2028, 2, 29), "a leap year");
    assert_eq!(lasts[3], (2028, 4, 30));
    assert_eq!(lasts[13], (2029, 2, 28));
    for _ in 0..14 {
        month = month.previous();
    }
    assert_eq!(month.first(), day(2028, 1, 1));
}

#[test]
fn a_task_shows_in_every_week_it_is_planned_for() {
    let today = day(2026, 12, 30);
    let this = Period::holding(Every::Week, today);
    let long = task(Some(day(2026, 12, 23)), Some(day(2027, 1, 12)));
    let shows = |period: Period, task: &Dated| period.shows(task, CountBy::Plan, today);
    assert!(shows(this.previous(), &long) && shows(this, &long) && shows(this.next(), &long));
    assert!(!shows(this.previous().previous(), &long));
    assert!(shows(this.next().next(), &long), "until January 12");
    assert!(!shows(this.next().next().next(), &long));

    for only in [day(2026, 12, 28), day(2027, 1, 3)] {
        assert!(shows(this, &task(None, Some(only))), "both ends count");
        assert!(shows(this, &task(Some(only), None)));
    }
    assert!(!shows(this, &task(None, Some(day(2027, 1, 4)))));
}

#[test]
fn by_its_due_date_a_long_task_shows_once() {
    let today = day(2026, 12, 30);
    let this = Period::holding(Every::Week, today);
    let long = task(Some(today), Some(day(2027, 1, 12)));
    let mut week = this;
    let shown = std::iter::repeat_with(|| {
        let shows = week.shows(&long, CountBy::Due, today);
        week = week.next();
        shows
    });
    assert_eq!(
        shown.take(4).collect::<Vec<_>>(),
        [false, false, true, false]
    );
    let begun = task(Some(today), None);
    assert!(this.shows(&begun, CountBy::Due, today));
}

#[test]
fn what_is_late_stays_in_sight_until_it_is_finished() {
    let today = day(2026, 12, 30);
    let this = Period::holding(Every::Week, today);
    let mut late = task(None, Some(day(2026, 12, 1)));
    assert!(this.shows(&late, CountBy::Plan, today));
    assert!(!this.next().shows(&late, CountBy::Plan, today));
    assert!(!this.previous().shows(&late, CountBy::Plan, today));
    late.unfinished = false;
    assert!(!this.shows(&late, CountBy::Plan, today));
}

#[test]
fn a_task_without_dates_counts_by_the_day_it_was_made() {
    let today = day(2026, 12, 30);
    let november = Period::holding(Every::Month, day(2026, 11, 20));
    assert!(november.shows(&task(None, None), CountBy::Plan, today));
    assert!(
        !november
            .next()
            .shows(&task(None, None), CountBy::Plan, today)
    );
    let planned = task(None, Some(day(2027, 2, 1)));
    assert!(november.shows(&planned, CountBy::Made, today));
    assert!(!november.shows(&planned, CountBy::Plan, today));
}

#[test]
fn dates_the_wrong_way_round_lose_no_task() {
    let today = day(2026, 12, 30);
    let this = Period::holding(Every::Week, today);
    let odd = task(Some(day(2027, 1, 20)), Some(today));
    assert!(this.shows(&odd, CountBy::Plan, today));
}
