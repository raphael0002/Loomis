use super::{day_text, parse_day, parse_week, week_text};

#[test]
fn a_week_is_typed_in_hours() {
    assert_eq!(parse_week("37.5"), Some(2250));
    assert_eq!(parse_week("168"), Some(10_080));
    assert_eq!(parse_week("169"), None);
    assert_eq!(parse_week("0"), None);
    assert_eq!(week_text(2250), "37.5 hours");
    assert_eq!(week_text(2240), "37h 20m");
    assert_eq!(week_text(60), "1h");
}

#[test]
fn a_usual_day_is_two_times() {
    assert_eq!(parse_day("9:30 - 17:00"), Some((570, 1020)));
    assert_eq!(parse_day("9am–6pm"), Some((540, 1080)));
    assert_eq!(parse_day("22:00-6:00"), Some((1320, 360)));
    assert_eq!(parse_day("9:00-9:00"), None);
    assert_eq!(parse_day("9:00"), None);
    assert_eq!(day_text(Some((540, 750))), "9:00 am – 12:30 pm");
    assert_eq!(day_text(None), "Not set");
}
