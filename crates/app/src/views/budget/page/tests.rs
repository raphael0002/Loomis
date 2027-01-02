use super::{outlook, reports, weeks_of};
use domain::Day;

fn today() -> Day {
    Day::from_ymd(2026, 12, 11).unwrap()
}

fn days(from: i32) -> Vec<(Day, i64)> {
    (from..=0)
        .map(|back| (today().plus(back), i64::from(back - from) * 60))
        .collect()
}

#[test]
fn the_weeks_run_from_the_first_work_to_the_target_with_the_plan_beside_them() {
    let target = today().plus(21);
    let weeks = weeks_of(&days(-41), Some(6_000), (None, Some(target)), today()).unwrap();
    assert_eq!(weeks.actual.len(), 7, "six weeks back and this one");
    assert_eq!(weeks.actual.last(), Some(&(41 * 60)));
    assert_eq!(weeks.days.len(), 10, "and three to come");
    assert_eq!(weeks.days.last(), Some(&target));
    let plan = weeks.plan.unwrap();
    assert_eq!(plan.len(), weeks.days.len());
    assert_eq!(plan.last(), Some(&6_000), "the plan ends at the budget");
    assert!(plan.is_sorted());
}

#[test]
fn no_plan_without_a_target_and_no_weeks_without_time() {
    let weeks = weeks_of(&days(-2), Some(600), (None, None), today()).unwrap();
    assert!(weeks.plan.is_none());
    assert_eq!(
        weeks.actual.len(),
        5,
        "a young project still reads as a line"
    );
    assert!(weeks_of(&[], Some(600), (None, None), today()).is_none());
}

#[test]
fn the_outlook_says_when_the_budget_ends_and_whether_that_is_too_early() {
    let text = |amount: i64| reports::hours(amount);
    let said = |used, budget, target| outlook(&days(-41), (used, budget), target, today(), &text);
    assert_eq!(said(60, None, None), None);
    let (used_up, late) = said(600, Some(600), None).unwrap();
    assert_eq!((used_up.as_str(), late), ("The budget is used up.", true));
    let far = Some(today().plus(400));
    let (early, late) = said(2_460, Some(6_000), far).unwrap();
    assert!(early.contains("before the target date of"), "{early}");
    assert!(late);
    let (fine, late) = said(2_460, Some(6_000), Some(today())).unwrap();
    assert!(!late, "{fine}");
}
