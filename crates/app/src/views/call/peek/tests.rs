use domain::MessageId;
use uuid::Uuid;

use super::*;

fn ids(count: usize) -> Vec<(MessageId, bool)> {
    let next = |_| (MessageId::from_uuid(Uuid::now_v7()), true);
    (0..count).map(next).collect()
}

fn shown(peek: &Peek) -> Vec<(MessageId, bool)> {
    peek.shown.iter().map(|(id, _)| (*id, true)).collect()
}

#[test]
fn only_what_comes_later_shows_and_for_five_seconds() {
    let (ids, now) = (ids(3), Instant::now());
    let mut peek = Peek::default();
    peek.look(&ids[..1], true, now);
    assert_eq!(shown(&peek), [], "it was there before");
    peek.look(&ids[..2], true, now);
    assert_eq!(shown(&peek), ids[1..2]);
    let later = now + Duration::from_secs(3);
    peek.look(&ids, true, later);
    assert_eq!(shown(&peek), ids[1..3]);
    peek.look(&ids, true, now + SHOWN);
    assert_eq!(shown(&peek), ids[2..3]);
    peek.look(&ids, true, later + SHOWN);
    assert_eq!(shown(&peek), []);
}

#[test]
fn the_first_message_of_a_channel_shows_too() {
    let (ids, now) = (ids(1), Instant::now());
    let mut peek = Peek::default();
    peek.look(&[], true, now);
    peek.look(&ids, true, now);
    assert_eq!(shown(&peek), ids);
    // Deleted meanwhile.
    peek.look(&[], true, now);
    assert_eq!(shown(&peek), []);
}

#[test]
fn many_at_once_leave_the_people_in_view() {
    let (ids, now) = (ids(9), Instant::now());
    let mut peek = Peek::default();
    peek.look(&ids[..1], true, now);
    peek.look(&ids[..3], true, now);
    peek.look(&ids, true, now);
    assert_eq!(shown(&peek), ids[6..]);
}

#[test]
fn read_beside_the_people_they_do_not_show() {
    let (ids, now) = (ids(3), Instant::now());
    let mut peek = Peek::default();
    peek.look(&ids[..1], true, now);
    peek.look(&ids[..2], false, now);
    assert_eq!(shown(&peek), []);
    peek.look(&ids[..2], true, now);
    assert_eq!(shown(&peek), [], "they were read");
    peek.look(&ids, true, now);
    assert_eq!(shown(&peek), ids[2..]);
}

#[test]
fn a_deleted_message_brings_back_none_before_it() {
    let (ids, now) = (ids(3), Instant::now());
    let mut peek = Peek::default();
    peek.look(&ids, true, now);
    peek.look(&ids[..2], true, now);
    assert_eq!(shown(&peek), []);
}

#[test]
fn old_messages_that_are_loaded_late_do_not_show() {
    let (mut ids, now) = (ids(2), Instant::now());
    ids[0].1 = false;
    let mut peek = Peek::default();
    peek.look(&[], true, now);
    peek.look(&ids, true, now);
    assert_eq!(shown(&peek), ids[1..]);
}
