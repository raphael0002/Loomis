use domain::ChannelId;

use super::*;

fn poll(question: &str, options: &[&str]) -> NewPoll {
    NewPoll {
        channel: ChannelId::from_uuid(Uuid::nil()),
        thread: None,
        question: question.into(),
        options: options.iter().map(|&option| option.into()).collect(),
        many: false,
        secret: false,
        ends_ms: None,
    }
}

#[test]
fn a_tap_chooses_and_takes_back() {
    assert_eq!(after_tap(vec![], 1, false), [1]);
    assert_eq!(after_tap(vec![1], 2, false), [2]);
    assert_eq!(after_tap(vec![1], 1, false), [] as [u8; 0]);
    assert_eq!(after_tap(vec![2], 0, true), [0, 2]);
    assert_eq!(after_tap(vec![0, 2], 0, true), [2]);
}

#[test]
fn a_poll_says_what_is_missing() {
    let wrong = |poll: NewPoll| post_poll(&poll, None, 1000).unwrap_err();
    assert_eq!(wrong(poll(" ", &["a", "b"])), "Write a question.");
    assert_eq!(wrong(poll("Q", &["a", " "])), "Write at least two options.");
    assert_eq!(wrong(poll("Q", &["a", "A "])), "Two options say the same.");
    assert_eq!(
        wrong(poll("Q", &["a", &"b".repeat(101)])),
        "An option can have at most 100 letters."
    );
    let ends = |at| NewPoll {
        ends_ms: Some(at),
        ..poll("Q", &["a", "b"])
    };
    assert_eq!(
        wrong(ends(1000)),
        "The end is over already. Choose another."
    );
    assert_eq!(wrong(ends(i64::MAX)), "Choose a time within a year.");
    let Op::PostPoll {
        question, options, ..
    } = post_poll(&poll(" Q ", &["a ", "", "b"]), None, 0).unwrap()
    else {
        panic!("not a poll");
    };
    assert_eq!((question.as_str(), options.len()), ("Q", 2));
}

#[test]
fn what_waits_waits_for_a_time_to_come() {
    assert!(check_time(1001, 1000).is_ok());
    assert_eq!(
        check_time(1000, 1000).unwrap_err(),
        "Choose a time that is still to come."
    );
    assert_eq!(
        check_time(i64::MAX, 1000).unwrap_err(),
        "Choose a time within a year."
    );
    assert!(full(100, SCHEDULED_MAX));
    assert!(!full(99, SCHEDULED_MAX));
}
