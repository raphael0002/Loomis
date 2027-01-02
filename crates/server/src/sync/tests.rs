use std::time::Duration;

use tokio::time::Instant;

use domain::UserId;
use uuid::Uuid;

use super::{BURST, Hub, LIVE_BUFFER, LIVE_BYTES, PACE, Recent, hold};

/// A full offline queue goes through at once; a flood after it is held to the pace; a quiet
/// spell earns the burst back.
#[test]
fn a_flood_is_held_to_the_pace_and_a_full_queue_is_not() {
    let start = Instant::now();
    let mut paid = start;
    for at in 0..BURST {
        assert_eq!(hold(&mut paid, start), Duration::ZERO, "message {at}");
    }
    assert_eq!(hold(&mut paid, start), PACE);
    assert_eq!(hold(&mut paid, start + PACE), PACE, "one more each pace");
    let later = start + PACE * (BURST + 5);
    for _ in 0..BURST {
        assert_eq!(hold(&mut paid, later), Duration::ZERO);
    }
    assert_eq!(hold(&mut paid, later), PACE);
}

#[test]
fn the_newest_status_stands_whenever_it_arrives() {
    let hub = Hub::new(None, None);
    let [ada, ben] = [1, 2].map(|n| UserId::from_uuid(Uuid::from_u128(n)));
    assert!(hub.takes_status(ada, 100));
    assert!(hub.takes_status(ada, 100), "said again");
    assert!(!hub.takes_status(ada, 99), "chosen before, offline");
    assert!(hub.takes_status(ben, 99), "someone else");
    assert!(hub.takes_status(ada, 101));
}

#[test]
fn what_is_kept_for_those_who_are_behind_has_a_limit_in_bytes() {
    use std::sync::Arc;

    let recent = Recent::default();
    // Rows of a tenth of a megabyte.
    let keep = |count: usize| {
        let row = protocol::Row::Label(protocol::LabelRow {
            id: domain::LabelId::from_uuid(Uuid::nil()),
            project: domain::ProjectId::from_uuid(Uuid::nil()),
            name: "x".repeat(100_000),
            color: "#000000".into(),
            archived: false,
        });
        let change = protocol::Change { sync_id: 1, row };
        let batch: Arc<[protocol::Change]> = vec![change; count].into();
        let seen = Arc::downgrade(&batch);
        recent.keep(batch);
        seen
    };
    let half = LIVE_BYTES / 2 / 100_100;
    let (first, second) = (keep(half), keep(half));
    assert!(first.upgrade().is_some() && second.upgrade().is_some());
    let third = keep(2);
    assert!(first.upgrade().is_none());
    assert!(second.upgrade().is_some() && third.upgrade().is_some());
    // One that is larger than all of it is still sent.
    let huge = keep(half * 3);
    assert!(third.upgrade().is_none() && huge.upgrade().is_some());
    let small = keep(1);
    assert!(huge.upgrade().is_none());
    for _ in 0..LIVE_BUFFER {
        keep(0);
    }
    assert!(small.upgrade().is_none());
}
