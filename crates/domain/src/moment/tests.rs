use super::*;

/// A Tuesday, at 14:00.
fn now() -> (Day, u16) {
    (Day::from_ymd(2026, 12, 29).unwrap(), 14 * 60)
}

#[expect(clippy::unnecessary_wraps, reason = "it is compared with what is read")]
fn on(by: i32, hour: u16, minute: u16) -> Option<Moment> {
    Some(Moment::On(now().0.plus(by), hour * 60 + minute))
}

#[test]
fn a_moment_is_read_as_people_type_it() {
    let read = |text| parse_moment(text, now());
    assert_eq!(read("in 2 hours"), Some(Moment::After(120)));
    assert_eq!(read("in 30m"), Some(Moment::After(30)));
    assert_eq!(read("in 3 days"), Some(Moment::After(3 * 24 * 60)));
    assert_eq!(read("tomorrow"), on(1, 9, 0));
    assert_eq!(read("Tomorrow at 3pm"), on(1, 15, 0));
    assert_eq!(read("fri 9:30"), on(3, 9, 30));
    assert_eq!(read("On Monday at 9:00 AM"), on(6, 9, 0));
    assert_eq!(read("tuesday"), on(7, 9, 0), "the next one, not today");
    assert_eq!(read("Thu, Dec 31, 2026 at 5:00 PM"), on(2, 17, 0));
    assert_eq!(read("2026-12-31 17:00"), on(2, 17, 0));
    assert_eq!(read("3pm"), on(0, 15, 0));
    assert_eq!(read("9:00"), on(1, 9, 0), "nine is over today");
}

#[test]
fn what_is_no_moment_to_come_is_refused() {
    for text in [
        "",
        "soon",
        "in 0 hours",
        "in 5",
        "yesterday",
        "in 99999999999999999 days",
        "Dec 28, 2026",
    ] {
        assert_eq!(parse_moment(text, now()), None, "{text}");
    }
}
