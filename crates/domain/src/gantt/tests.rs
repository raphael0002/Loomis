use proptest::prelude::*;
use uuid::Uuid;

use super::*;
use crate::IssueId;

fn day(n: i32) -> Day {
    Day::from_days(n)
}

fn issue(n: u128) -> IssueId {
    IssueId::from_uuid(Uuid::from_u128(n))
}

#[test]
fn spans_come_from_whichever_dates_exist() {
    let today = day(100);
    assert_eq!(
        Span::from(Some(day(10)), Some(day(15)), today),
        Span {
            start: day(10),
            end: day(15)
        }
    );
    // Stored the wrong way round: shown in order.
    assert_eq!(
        Span::from(Some(day(15)), Some(day(10)), today),
        Span {
            start: day(10),
            end: day(15)
        }
    );
    assert_eq!(
        Span::from(Some(day(10)), None, today),
        Span {
            start: day(10),
            end: day(10)
        }
    );
    assert_eq!(
        Span::from(None, Some(day(10)), today),
        Span {
            start: day(10),
            end: day(10)
        }
    );
    assert_eq!(
        Span::from(None, None, today),
        Span {
            start: today,
            end: today
        }
    );
    assert_eq!(Span::from(Some(day(10)), Some(day(15)), today).days(), 6);
}

#[test]
fn moving_keeps_the_length_and_resizing_never_inverts() {
    let span = Span {
        start: day(10),
        end: day(15),
    };
    assert_eq!(
        span.moved(3),
        Span {
            start: day(13),
            end: day(18)
        }
    );
    assert_eq!(span.moved(3).days(), span.days());
    assert_eq!(
        span.resized(Edge::Start, 2),
        Span {
            start: day(12),
            end: day(15)
        }
    );
    assert_eq!(
        span.resized(Edge::End, -2),
        Span {
            start: day(10),
            end: day(13)
        }
    );
    assert_eq!(
        span.resized(Edge::Start, 99),
        Span {
            start: day(15),
            end: day(15)
        }
    );
    assert_eq!(
        span.resized(Edge::End, -99),
        Span {
            start: day(10),
            end: day(10)
        }
    );
}

proptest! {
    #[test]
    fn a_resize_never_inverts(start in 0..1000_i32, length in 0..100_i32, days in -200..200_i32) {
        let span = Span { start: day(start), end: day(start + length) };
        for edge in [Edge::Start, Edge::End] {
            let resized = span.resized(edge, days);
            prop_assert!(resized.start <= resized.end);
        }
    }

    #[test]
    fn a_move_keeps_the_length(start in 0..1000_i32, length in 0..100_i32, days in -200..200_i32) {
        let span = Span { start: day(start), end: day(start + length) };
        prop_assert_eq!(span.moved(days).days(), span.days());
    }
}

#[test]
fn a_successor_before_its_blocker_ends_is_flagged() {
    let blocker = Span {
        start: day(10),
        end: day(15),
    };
    assert!(violated(
        blocker,
        Span {
            start: day(8),
            end: day(12)
        }
    ));
    assert!(violated(
        blocker,
        Span {
            start: day(15),
            end: day(15)
        }
    ));
    assert!(!violated(
        blocker,
        Span {
            start: day(16),
            end: day(18)
        }
    ));
}

#[test]
fn scales_count_columns_and_zoom_in_steps() {
    let origin = day(0);
    assert_eq!(Scale::Day.column(origin, day(9)), 9);
    assert_eq!(Scale::Week.column(origin, day(9)), 1);
    assert_eq!(Scale::Week.column_start(origin, 2), day(14));
    assert_eq!(Scale::Month.column(origin, day(-1)), -1);
    assert_eq!(Scale::Day.zoomed(-1), Scale::Day);
    assert_eq!(Scale::Day.zoomed(1), Scale::Week);
    assert_eq!(Scale::Quarter.zoomed(1), Scale::Quarter);
}

#[test]
fn a_dependency_that_closes_a_loop_is_refused() {
    let (a, b, c) = (issue(1), issue(2), issue(3));
    let edges = [(a, b), (b, c)];
    assert!(would_cycle(&edges, c, a));
    assert!(!would_cycle(&edges, a, c));
    assert!(!would_cycle(&[], a, b));
}

#[test]
fn a_moved_bar_writes_back_only_the_dates_it_had() {
    let (one, two) = (day(10), day(15));
    assert_eq!(Span::planned(None, None), None);
    let bar = |start, end| Span { start, end };
    assert_eq!(Span::planned(Some(two), Some(one)), Some(bar(one, two)));
    assert_eq!(Span::planned(None, Some(two)), Some(bar(two, two)));
    // A task with a due date alone keeps one until its bar grows past a day.
    assert_eq!(bar(one, one).dates(None, Some(two)), (None, Some(one)));
    assert_eq!(bar(one, one).dates(Some(two), None), (Some(one), None));
    assert_eq!(bar(one, two).dates(None, Some(two)), (Some(one), Some(two)));
    assert_eq!(bar(one, one).dates(None, None), (Some(one), Some(one)));
}

#[test]
fn a_bar_saves_only_in_order_and_on_days_loomis_accepts() {
    let bar = |start, end| Span { start, end };
    let (one, two) = (
        Day::from_ymd(2026, 12, 11).unwrap(),
        Day::from_ymd(2026, 12, 18).unwrap(),
    );
    assert_eq!(bar(one, two).checked(), Ok(bar(one, two)));
    assert!(bar(two, one).checked().is_err());
    assert!(bar(one, Day::from_days(i32::MAX)).checked().is_err());
}

#[test]
fn a_due_date_gives_a_task_a_start() {
    let (soon, today, due) = (day(8), day(10), day(17));
    assert_eq!(start_for(None, due, today), Some(today), "from today on");
    assert_eq!(start_for(None, today, today), Some(today));
    assert_eq!(start_for(None, soon, today), None, "that day is over");
    assert_eq!(
        start_for(Some(soon), due, today),
        Some(soon),
        "its own stays"
    );
    assert_eq!(
        start_for(Some(due), today, today),
        Some(today),
        "never after due"
    );
}

#[test]
fn a_due_date_is_never_before_the_start() {
    assert_eq!(due_for(day(10), Some(day(8))), Some(day(10)));
    assert_eq!(due_for(day(10), Some(day(12))), Some(day(12)));
    assert_eq!(due_for(day(10), None), None);
}
