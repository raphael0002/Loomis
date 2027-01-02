use uuid::Uuid;

use super::*;
use crate::{RoleKind, UserId, can_read_channel as reads};

const KINDS: [ChannelKind; 4] = [
    ChannelKind::Public,
    ChannelKind::Private,
    ChannelKind::Client,
    ChannelKind::Direct,
];
const MINUTE: i64 = 60_000;

fn person(id: u128, role: RoleKind) -> Actor {
    Actor {
        user: UserId::from_uuid(Uuid::from_u128(id)),
        kind: role,
        rights: role.rights(),
        project_role: None,
        status: MembershipStatus::Active,
        timed_out: false,
    }
}

fn anybody() -> Called {
    Called::default()
}

#[test]
fn a_call_is_possible_in_voice_channels_and_between_two_people() {
    for kind in KINDS {
        assert!(has_calls(kind, true));
        assert_eq!(has_calls(kind, false), kind == ChannelKind::Direct);
    }
}

/// Every role rings every role in every kind of channel, in it or not.
#[test]
fn who_may_ring_whom() {
    for (a, mine) in RoleKind::BUILT_IN.into_iter().enumerate() {
        for theirs in RoleKind::BUILT_IN {
            for kind in KINDS {
                for (inside, other_inside) in [(true, true), (true, false), (false, true)] {
                    let (me, them) = (person(1, mine), person(2, theirs));
                    let (here, there) = (Room::new(kind, inside), Room::new(kind, other_inside));
                    // Guests ring nobody, unless their role was given the right.
                    let expected = a < 4 && reads(&me, here) && reads(&them, there);
                    let what =
                        format!("{mine:?} rings {theirs:?} in {kind:?} {inside} {other_inside}");
                    assert_eq!(can_ring(&me, here, &them, there), expected, "{what}");
                }
            }
        }
    }
}

#[test]
fn nobody_rings_themselves_or_someone_who_is_gone_or_banned_there() {
    let (me, them) = (person(1, RoleKind::Owner), person(2, RoleKind::Member));
    let room = Room::new(ChannelKind::Private, true);
    assert!(can_ring(&me, room, &them, room));
    assert!(!can_ring(&me, room, &me, room));
    assert!(!can_ring(&me, room, &them, room.banned(true)));
    assert!(!can_ring(&me, room.banned(true), &them, room));
    let gone = Actor {
        status: MembershipStatus::Archived,
        ..them
    };
    assert!(!can_ring(&me, room, &gone, room));
    let timed_out = Actor {
        timed_out: true,
        ..me
    };
    assert!(!can_ring(&timed_out, room, &them, room));
    // Whether the one called is timed out is not for the caller to learn.
    let quiet = Actor {
        timed_out: true,
        ..them
    };
    assert!(can_ring(&me, room, &quiet, room));
}

#[test]
fn what_someone_chose_decides_what_their_devices_do() {
    let any = anybody();
    let cases = [
        (any, Ringing::Loud),
        (
            Called {
                in_call: true,
                ..any
            },
            Ringing::Soft,
        ),
        (
            Called {
                hidden: true,
                ..any
            },
            Ringing::Loud,
        ),
        (Called { muted: true, ..any }, Ringing::Silent),
        (
            Called {
                from: RingsFrom::Nobody,
                ..any
            },
            Ringing::Silent,
        ),
        (
            Called {
                from: RingsFrom::Shared,
                ..any
            },
            Ringing::Silent,
        ),
        (
            Called {
                from: RingsFrom::Shared,
                shares_channel: true,
                ..any
            },
            Ringing::Loud,
        ),
        (
            Called {
                muted: true,
                in_call: true,
                ..any
            },
            Ringing::Silent,
        ),
    ];
    for (called, expected) in cases {
        assert_eq!(called.ringing(), expected, "{called:?}");
    }
}

#[test]
fn do_not_disturb_wins_over_everything() {
    for from in [RingsFrom::All, RingsFrom::Shared, RingsFrom::Nobody] {
        for muted in [false, true] {
            for in_call in [false, true] {
                let called = Called {
                    quiet: true,
                    from,
                    muted,
                    in_call,
                    ..anybody()
                };
                assert_eq!(called.ringing(), Ringing::Quiet, "{called:?}");
            }
        }
    }
}

/// The caller hears about another call the same way whether the ring is heard or not, and never
/// about someone who appears offline.
#[test]
fn being_told_of_another_call_gives_nothing_away() {
    for muted in [false, true] {
        let called = Called {
            in_call: true,
            muted,
            ..anybody()
        };
        assert!(called.told_in_call());
        assert!(
            !Called {
                hidden: true,
                ..called
            }
            .told_in_call()
        );
    }
    assert!(!anybody().told_in_call());
}

#[test]
fn three_rings_in_five_minutes_then_a_pause_of_five() {
    let start = 1_000_000;
    assert_eq!(rings_again_at(&[], start), None);
    assert_eq!(
        rings_again_at(&[start, start + MINUTE], start + 2 * MINUTE),
        None
    );
    let three = [start + 2 * MINUTE, start, start + MINUTE];
    let again = start + 7 * MINUTE;
    assert_eq!(rings_again_at(&three, start + 2 * MINUTE + 1), Some(again));
    assert_eq!(rings_again_at(&three, again - 1), Some(again));
    assert_eq!(rings_again_at(&three, again), None);
    // Spread over five minutes they are not too often.
    let slow = [start, start + 3 * MINUTE, start + 5 * MINUTE];
    assert_eq!(rings_again_at(&slow, start + 5 * MINUTE + 1), None);
    // Only the last three count.
    let older = [
        start - 60 * MINUTE,
        start,
        start + MINUTE,
        start + 2 * MINUTE,
    ];
    assert_eq!(rings_again_at(&older, start + 3 * MINUTE), Some(again));
}

#[test]
fn a_short_answer_is_one_short_line() {
    for text in SHORT_ANSWERS {
        assert_eq!(short_answer(text), Ok(text));
    }
    assert_eq!(short_answer("  In a meeting "), Ok("In a meeting"));
    assert_eq!(short_answer(""), Ok(""));
    assert!(short_answer("a\nb").is_err());
    assert!(short_answer(&"x".repeat(SHORT_ANSWER_MAX + 1)).is_err());
}

#[test]
fn a_call_is_over_when_nobody_is_in_it_or_may_still_come() {
    let began = 1_000_000;
    let call = Going {
        began_ms: began,
        ..Going::default()
    };
    // Whoever began it has half a minute to get in.
    assert_eq!(call.open_until(), Some(began + JOIN_MS));
    let rings = Going {
        rings_until_ms: Some(began + 10 * RING_MS),
        ..call
    };
    assert_eq!(rings.open_until(), Some(began + 10 * RING_MS));
    // Stopped before anyone was in it: over at once.
    assert_eq!(
        Going {
            stopped: true,
            ..call
        }
        .open_until(),
        Some(began)
    );
    // Someone is in it: open as long as they are.
    let alive = Going {
        alive: true,
        was_alive: true,
        ..call
    };
    assert_eq!(alive.open_until(), None);
    // The last one left.
    assert_eq!(
        Going {
            alive: false,
            ..alive
        }
        .open_until(),
        Some(began)
    );
    // Someone accepted and is on the way.
    let coming = Going {
        alive: false,
        accepted_ms: Some(began + 5_000),
        ..alive
    };
    assert_eq!(coming.open_until(), Some(began + 5_000 + JOIN_MS));
}

#[test]
fn the_last_one_in_a_direct_call_is_asked_and_then_leaves() {
    let since = 5_000_000;
    assert_eq!(alone(since, since + MINUTE - 1), Alone::Waits);
    assert_eq!(alone(since, since + MINUTE), Alone::Asks);
    assert_eq!(alone(since, since + 5 * MINUTE - 1), Alone::Asks);
    assert_eq!(alone(since, since + 5 * MINUTE), Alone::Leaves);
}
