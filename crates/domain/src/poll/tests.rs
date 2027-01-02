use super::*;

#[test]
fn a_poll_needs_two_different_options() {
    assert_eq!(poll_options(&["Mon", " Tue ", ""]).unwrap(), ["Mon", "Tue"]);
    assert_eq!(poll_options(&["Mon"]), Err(DomainError::EmptyName));
    assert_eq!(
        poll_options(&["Mon", "mon"]),
        Err(DomainError::SameOptionTwice)
    );
    let many: Vec<String> = (0..=POLL_OPTIONS_MAX).map(|n| n.to_string()).collect();
    assert_eq!(poll_options(&many), Err(DomainError::NameTooLong));
}

#[test]
fn a_vote_names_options_that_are_there_and_one_unless_many_are_allowed() {
    assert!(is_vote(&[], 3, false));
    assert!(is_vote(&[2], 3, false));
    assert!(!is_vote(&[3], 3, false));
    assert!(!is_vote(&[0, 1], 3, false));
    assert!(is_vote(&[0, 1], 3, true));
    assert!(!is_vote(&[1, 1], 3, true));
}

#[test]
fn a_poll_takes_votes_until_it_ends() {
    assert!(poll_open(false, None, 10));
    assert!(poll_open(false, Some(11), 10));
    assert!(!poll_open(false, Some(10), 10));
    assert!(!poll_open(true, None, 10));
}

#[test]
fn a_time_to_wait_until_is_ahead_but_not_years() {
    assert!(can_wait_until(11, 10));
    assert!(!can_wait_until(10, 10));
    assert!(!can_wait_until(10 + LATER_MAX_MS + 1, 10));
}

#[test]
fn a_channel_group_has_a_name() {
    assert_eq!(channel_group_name(" Clients "), Ok("Clients"));
    assert!(channel_group_name("  ").is_err());
    assert!(channel_group_name(&"x".repeat(CHANNEL_GROUP_NAME_MAX + 1)).is_err());
}
