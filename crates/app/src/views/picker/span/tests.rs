use super::*;

fn day(text: &str) -> Day {
    text.parse().unwrap()
}

/// Spans of at most ten days that keep off the 20th.
fn refuse() -> Refuse {
    Rc::new(|from, to| {
        let taken = day("2026-12-20");
        if from <= taken && taken <= to {
            Some("Overlaps".to_owned())
        } else {
            (to.days() - from.days() >= 10).then(|| "Too long".to_owned())
        }
    })
}

#[test]
fn the_first_press_starts_and_the_second_ends() {
    let mut span = Span::new(["First day", "Last day"], (None, None), refuse());
    assert_eq!(span.text(), None);
    assert!(!span.take(day("2026-12-05")));
    assert_eq!(span.text(), None, "one end is not enough");
    assert!(span.take(day("2026-12-09")));
    assert_eq!(span.text().as_deref(), Some("2026-12-05 to 2026-12-09"));
    assert_eq!(span.note(), ("5 days".to_owned(), false));
    // The third press starts again.
    assert!(!span.take(day("2026-12-07")));
    assert!(span.take(day("2026-12-07")));
    assert_eq!(span.note(), ("1 day".to_owned(), false));
}

#[test]
fn a_press_before_the_first_day_becomes_the_first_day() {
    let mut span = Span::new(["First day", "Last day"], (None, None), refuse());
    span.take(day("2026-12-05"));
    assert!(!span.take(day("2026-12-02")));
    assert!(span.take(day("2026-12-04")));
    assert_eq!(span.text().as_deref(), Some("2026-12-02 to 2026-12-04"));
}

#[test]
fn only_days_that_go_with_the_first_are_allowed() {
    let mut span = Span::new(["First day", "Last day"], (None, None), refuse());
    let allowed = span.allowed();
    assert!(allowed(day("2026-12-19")));
    assert!(!allowed(day("2026-12-20")), "taken");
    span.take(day("2026-12-12"));
    let allowed = span.allowed();
    assert!(allowed(day("2026-12-19")));
    assert!(!allowed(day("2026-12-21")), "over the taken day");
    assert!(allowed(day("2026-12-01")), "a new first day");
}

#[test]
fn new_days_replace_the_ones_that_stand() {
    let was = (Some(day("2026-12-01")), Some(day("2026-12-09")));
    let mut span = Span::new(["First day", "Last day"], was, refuse());
    assert_eq!(span.text(), None, "nothing to save");
    assert!(!span.take(day("2026-12-03")));
    assert_eq!(span.to, None, "the old last day goes");
    assert!(span.take(day("2026-12-05")));
    assert_eq!(span.text().as_deref(), Some("2026-12-03 to 2026-12-05"));
}

#[test]
fn an_open_span_saves_with_one_end_or_none() {
    let was = (Some(day("2026-12-01")), Some(day("2026-12-09")));
    let mut span = Span::new(["Start", "Target"], was, Rc::new(|_, _| None)).open();
    span.set(None, was.1);
    assert_eq!(span.text().as_deref(), Some("to 2026-12-09"));
    span.set(was.0, None);
    assert_eq!(span.text().as_deref(), Some("2026-12-01 to"));
    span.set(None, None);
    assert_eq!(span.text().as_deref(), Some("clear"));
}
