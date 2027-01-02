use domain::Day;

use super::{day_text, offer_change, running_minutes};

#[test]
fn days_read_as_words_near_today() {
    let today = Day::from_days(20_799);
    assert_eq!(day_text(today, today), "today");
    assert_eq!(day_text(today.plus(-1), today), "yesterday");
    assert!(day_text(today.plus(-5), today).starts_with("on "));
}

#[test]
fn a_running_timer_shows_whole_minutes_and_never_runs_backwards() {
    assert_eq!(running_minutes(None, 1_000), 0);
    assert_eq!(running_minutes(Some(0), 59_999), 0);
    assert_eq!(running_minutes(Some(0), 60_000), 1);
    assert_eq!(running_minutes(Some(0), 125 * 60_000), 125);
    assert_eq!(
        running_minutes(Some(10_000), 0),
        0,
        "a clock set back shows 0"
    );
}

#[test]
fn only_durations_offer_a_change() {
    assert_eq!(offer_change("2h").as_deref(), Some("Change to 2h"));
    assert_eq!(offer_change("90").as_deref(), Some("Change to 1h 30m"));
    // Neither changes, so the row says so instead of dropping them without a word.
    let kept = Some("Change to 2h. The day and note stay as they are");
    assert_eq!(offer_change("2h yesterday").as_deref(), kept);
    assert_eq!(offer_change("2h fixed the login").as_deref(), kept);
    assert_eq!(offer_change("remove"), None);
    assert_eq!(offer_change("0"), None);
}
