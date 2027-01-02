use super::*;
use crate::DomainError;

#[test]
fn priority_u8_roundtrip() {
    let all = [
        Priority::None,
        Priority::Urgent,
        Priority::High,
        Priority::Medium,
        Priority::Low,
    ];
    for (n, p) in (0_u8..).zip(all) {
        assert_eq!(p.as_u8(), n);
        assert_eq!(Priority::try_from(n), Ok(p));
    }
    assert_eq!(Priority::try_from(5), Err(DomainError::InvalidPriority));
}

#[test]
fn default_states_cover_every_category_in_order() {
    let names: Vec<&str> = DEFAULT_STATES.iter().map(|s| s.name).collect();
    assert_eq!(
        names,
        [
            "Backlog",
            "Todo",
            "In progress",
            "In review",
            "Done",
            "Canceled"
        ]
    );
    let in_review = DEFAULT_STATES
        .iter()
        .find(|s| s.name == "In review")
        .unwrap();
    assert_eq!(in_review.category, StatusCategory::InProgress);
    assert!(
        DEFAULT_STATES
            .windows(2)
            .all(|w| w[0].category <= w[1].category)
    );
    for c in [
        StatusCategory::Backlog,
        StatusCategory::Todo,
        StatusCategory::InProgress,
        StatusCategory::Done,
        StatusCategory::Canceled,
    ] {
        assert!(DEFAULT_STATES.iter().any(|s| s.category == c), "{c:?}");
    }
}

#[test]
fn entering_a_category_stamps_the_lifecycle() {
    use Stamp::{Clear, Keep, SetIfEmpty};
    let expected = [
        (StatusCategory::Backlog, Keep, Clear, Clear),
        (StatusCategory::Todo, Keep, Clear, Clear),
        (StatusCategory::InProgress, SetIfEmpty, Clear, Clear),
        (StatusCategory::Done, SetIfEmpty, SetIfEmpty, Clear),
        (StatusCategory::Canceled, Keep, Clear, SetIfEmpty),
    ];
    for (category, started, completed, canceled) in expected {
        assert_eq!(
            category.lifecycle(),
            Lifecycle {
                started,
                completed,
                canceled
            },
            "{category:?}"
        );
    }
}

#[test]
fn a_title_is_trimmed_and_between_one_and_500_characters() {
    assert_eq!(issue_title("  Fix login \n"), Ok("Fix login"));
    assert_eq!(issue_title(" \t "), Err(DomainError::EmptyTitle));
    // Characters, not bytes: the database counts the same way.
    let longest = "é".repeat(TITLE_MAX);
    assert_eq!(issue_title(&longest), Ok(longest.as_str()));
    let longer = format!("{longest}e");
    assert_eq!(issue_title(&longer), Err(DomainError::TitleTooLong));
}

#[test]
fn mark_done_and_reopen_pick_the_first_status_of_their_kind() {
    use StatusCategory::{Backlog, Canceled, Done, InProgress, Todo};
    let states = [
        (1, Backlog),
        (2, Todo),
        (3, InProgress),
        (4, InProgress),
        (5, Done),
        (6, Done),
        (7, Canceled),
    ];
    assert_eq!(done_toggle(&states, 2), Some(5), "to do is marked done");
    assert_eq!(done_toggle(&states, 7), Some(5), "canceled is marked done");
    assert_eq!(done_toggle(&states, 6), Some(3), "done reopens in progress");
    let no_progress = [(1, Todo), (2, Done)];
    assert_eq!(done_toggle(&no_progress, 2), Some(1), "else back to to do");
    assert_eq!(done_toggle(&[(1, Todo)], 1), None, "nowhere to finish");
}

#[test]
fn new_work_starts_in_the_first_to_do_status() {
    use StatusCategory::{Backlog, Done, Todo};
    assert_eq!(start_state(&[(1, Backlog), (2, Todo), (3, Todo)]), Some(2));
    assert_eq!(
        start_state(&[(1, Backlog), (2, Done)]),
        Some(1),
        "else the first"
    );
    assert_eq!(start_state::<u8>(&[]), None);
}

#[test]
fn bulk_moves_go_to_the_first_done_status_and_the_review_status() {
    use StatusCategory::{Done, InProgress, Todo};
    let states = [
        (1, Todo, "To do"),
        (2, InProgress, "In progress"),
        (3, InProgress, REVIEW_STATE),
        (4, Done, "Shipped"),
        (5, Done, "Done"),
    ];
    assert_eq!(bulk_target(&states, BulkMove::Done), Some(4));
    assert_eq!(bulk_target(&states, BulkMove::Review), Some(3));
    let plain = [(1, Todo, "To do"), (2, InProgress, REVIEW_STATE)];
    assert_eq!(
        bulk_target(&plain, BulkMove::Done),
        None,
        "nowhere to finish"
    );
    let renamed = [(1, Todo, REVIEW_STATE), (2, Done, "Done")];
    assert_eq!(
        bulk_target(&renamed, BulkMove::Review),
        None,
        "review is an in-progress status"
    );
}

#[test]
fn a_task_presses_the_earlier_the_higher_its_priority() {
    let today = Day::from_days(100);
    let presses = |priority, left: Option<i32>| {
        let due = left.map(|left| today.plus(left));
        urgency(priority, false, due, today).map(|urgency| urgency.pressing)
    };
    for (priority, left, expected) in [
        (Priority::Urgent, None, true),
        (Priority::Urgent, Some(30), true),
        (Priority::High, None, false),
        (Priority::High, Some(3), false),
        (Priority::High, Some(2), true),
        (Priority::High, Some(-5), true),
        (Priority::Medium, Some(1), false),
        (Priority::Medium, Some(0), true),
        (Priority::Low, Some(-5), false),
    ] {
        assert_eq!(
            presses(priority, left),
            Some(expected),
            "{priority:?} {left:?}"
        );
    }
    assert_eq!(presses(Priority::None, Some(-5)), None);
    let closed = urgency(Priority::Urgent, true, Some(today), today);
    assert_eq!(closed, None, "a closed task asks for nothing");
}
