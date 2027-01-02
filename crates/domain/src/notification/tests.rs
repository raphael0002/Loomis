use super::*;

fn user(n: u128) -> UserId {
    UserId::from_uuid(uuid::Uuid::from_u128(n))
}

#[test]
fn only_someone_else_newly_assigned_is_notified() {
    let (me, dana, erin) = (user(1), user(2), user(3));
    assert_eq!(notified_assignee(me, None, Some(dana)), Some(dana));
    assert_eq!(notified_assignee(me, Some(erin), Some(dana)), Some(dana));
    assert_eq!(
        notified_assignee(me, Some(dana), Some(dana)),
        None,
        "unchanged"
    );
    assert_eq!(notified_assignee(me, Some(dana), Some(me)), None, "self");
    assert_eq!(notified_assignee(me, Some(dana), None), None, "cleared");
}

#[test]
fn only_fresh_notifications_toast() {
    let now = 1_000_000_000;
    assert!(toast_worthy(now, now));
    assert!(toast_worthy(now - TOAST_WINDOW_MS, now));
    assert!(!toast_worthy(now - TOAST_WINDOW_MS - 1, now));
    assert!(
        toast_worthy(now + 60_000, now),
        "a client clock behind the server's"
    );
    assert!(!toast_worthy(i64::MIN, i64::MAX));
}

#[test]
fn each_person_hears_once_and_never_of_their_own_work() {
    let (me, dana, erin) = (user(1), user(2), user(3));
    let people = [dana, me, erin, dana];
    assert_eq!(hearers(people, Some(me), &[]), [dana, erin]);
    assert_eq!(hearers(people, Some(me), &[erin]), [dana], "told already");
    assert_eq!(
        hearers(people, None, &[]),
        [me, dana, erin],
        "an integration"
    );
}

#[test]
fn a_week_goes_to_the_lead_or_to_all_who_may_decide() {
    let (dana, erin, finn) = (user(1), user(2), user(3));
    assert_eq!(week_hearers(Some(erin), vec![dana, erin]), [erin]);
    assert_eq!(week_hearers(None, vec![dana, erin]), [dana, erin]);
    assert_eq!(
        week_hearers(Some(finn), vec![dana, erin]),
        [dana, erin],
        "a lead who may not decide"
    );
}

#[test]
fn an_excerpt_is_one_line_cut_at_a_word() {
    assert_eq!(excerpt("  Two\n\n lines "), "Two lines");
    assert_eq!(excerpt(""), "");
    assert_eq!(excerpt("# Plan\n> **ship** `it`"), "Plan ship it");
    assert_eq!(
        excerpt("It is ||a new||, ||red\none||"),
        "It is Hidden text, Hidden text"
    );
    assert_eq!(excerpt("this || that"), "this || that");
    let long = "word ".repeat(100);
    let cut = excerpt(&long);
    assert!(cut.ends_with("word…") && cut.chars().count() <= MAIL_EXCERPT_MAX + 1);
    let unbroken = "ü".repeat(MAIL_EXCERPT_MAX + 5);
    assert_eq!(excerpt(&unbroken).chars().count(), MAIL_EXCERPT_MAX + 1);
}
