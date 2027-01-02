use uuid::Uuid;

use super::*;

fn id(n: u128) -> UserId {
    UserId::from_uuid(Uuid::from_u128(n))
}

fn named(n: u128, name: &str, handle: &str) -> Named {
    Named {
        user: id(n),
        name: name.into(),
        handle: Some(handle.into()),
    }
}

/// What a text comes to on the wire, whom it names there, and what the app shows of it.
fn there_and_back(text: &str, people: &[Named]) -> (String, String, Vec<UserId>) {
    let (sent, _) = to_handles(text, people);
    let (shown, named) = to_names(&sent, |handle| {
        let person = people
            .iter()
            .find(|person| person.handle.as_deref() == Some(handle))?;
        Some((person.user, person.name.clone()))
    });
    (sent, shown, named)
}

#[test]
fn names_become_handles_and_come_back() {
    let people = [named(1, "Rohan", "rohan.k"), named(2, "José", "jose")];
    let text = "Hi @Rohan, can you and @José look? Thanks @Rohan.";
    let (sent, shown, named) = there_and_back(text, &people);
    assert_eq!(
        sent,
        "Hi @rohan.k, can you and @jose look? Thanks @rohan.k."
    );
    assert_eq!(shown, text);
    assert_eq!(named, [id(1), id(2), id(1)]);
}

#[test]
fn one_first_name_for_two_people_goes_by_the_order_of_the_ids() {
    let (a, b) = (named(1, "Rohan", "rohan.k"), named(2, "Rohan", "rohan.s"));
    let text = "@Rohan and @Rohan";
    let (sent, shown, ids) = there_and_back(text, &[b.clone(), a.clone()]);
    assert_eq!(sent, "@rohan.s and @rohan.k");
    assert_eq!(shown, text);
    assert_eq!(ids, [id(2), id(1)]);
    // Only one of them is meant, however often.
    let (sent, ..) = there_and_back(text, std::slice::from_ref(&a));
    assert_eq!(sent, "@rohan.k and @rohan.k");
    // What came back is what an edit starts from.
    let (again, ..) = there_and_back(&shown, &[b, a]);
    assert_eq!(again, "@rohan.s and @rohan.k");
}

#[test]
fn only_a_whole_name_after_a_free_at_sign_is_a_mention() {
    let people = [named(1, "Ann", "ann"), named(2, "Anna", "anna.b")];
    let sent = |text: &str| to_handles(text, &people).0;
    assert_eq!(sent("@Anna, @Ann"), "@anna.b, @ann");
    for text in ["ann@Ann", "@Annabel", "@Ann-Marie", "@ Ann", "@"] {
        assert_eq!(sent(text), text);
    }
}

#[test]
fn someone_no_handle_can_mention_stays_by_name() {
    let person = Named {
        user: id(1),
        name: "Rohan".into(),
        handle: None,
    };
    let (text, named) = to_handles("@Rohan hi", std::slice::from_ref(&person));
    assert_eq!((text.as_str(), named), ("@Rohan hi", vec![person]));
}

#[test]
fn a_handle_nobody_has_is_left_alone() {
    let (text, named) = to_names("@nobody, a@rohan.k and @Rohan.K", |handle| {
        (handle == "rohan.k").then(|| (id(1), "Rohan".into()))
    });
    assert_eq!(text, "@nobody, a@rohan.k and @Rohan");
    assert_eq!(named, [id(1)]);
}
