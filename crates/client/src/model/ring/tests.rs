use domain::{ALONE_ASKS_MS, ALONE_MAX_MS, ChannelKind, MembershipStatus, RING_MS, WorkspaceRole};
use protocol::{ChannelMemberRow, ChannelRow, MemberRow, Row};
use uuid::Uuid;

use super::*;

const ME: UserId = UserId::from_uuid(Uuid::from_u128(1));
const OTHER: UserId = UserId::from_uuid(Uuid::from_u128(2));
const THIRD: UserId = UserId::from_uuid(Uuid::from_u128(3));
const ROOM: ChannelId = ChannelId::from_uuid(Uuid::from_u128(50));
/// The clock of this device; the server's is a minute ahead.
const NOW: i64 = 1_000_000;
const AHEAD: i64 = 60_000;

fn member(user: UserId, role: WorkspaceRole) -> Row {
    Row::Member(MemberRow {
        user,
        name: "Someone".into(),
        email: "someone@example.com".into(),
        role,
        status: MembershipStatus::Active,
        invited: false,
        finance: false,
        role_id: None,
        lead: None,
        title: String::new(),
        starts: None,
        ends: None,
        week_minutes: 2400,
        picture: None,
    })
}

fn channel(id: ChannelId, kind: ChannelKind, voice: bool, archived: bool) -> Row {
    Row::Channel(ChannelRow {
        id,
        kind,
        name: "standup".into(),
        topic: String::new(),
        creator: None,
        created_ms: 0,
        archived,
        writers: domain::Writers::Everyone,
        voice,
        call_places: None,
    })
}

fn joined(channel: ChannelId, user: UserId) -> Row {
    Row::ChannelMember(ChannelMemberRow {
        channel,
        user,
        removed: false,
        writes: false,
        manager: false,
    })
}

fn model(mut more: Vec<Row>) -> Model {
    let mut rows = vec![
        member(ME, WorkspaceRole::Member),
        member(OTHER, WorkspaceRole::Member),
        member(THIRD, WorkspaceRole::Member),
    ];
    if more.is_empty() {
        more.push(channel(ROOM, ChannelKind::Public, true, false));
    }
    rows.append(&mut more);
    Model::new(ME, rows, 1)
}

fn coming(by: UserId) -> RingComing {
    RingComing {
        channel: ROOM,
        by,
        until_ms: NOW + AHEAD + RING_MS,
        soft: false,
    }
}

fn going(user: UserId, state: RingState) -> RingGoing {
    RingGoing {
        channel: ROOM,
        user,
        until_ms: NOW + AHEAD + RING_MS,
        state,
        in_call: false,
    }
}

fn told(at: i64, coming: Vec<RingComing>, going: Vec<RingGoing>) -> Rings {
    Rings {
        now_ms: at + AHEAD,
        coming,
        going,
    }
}

#[test]
fn a_ring_ends_by_itself_by_the_corrected_clock() {
    let mut model = model(vec![]);
    assert_eq!(model.server_ahead_ms(), None, "not told yet");
    model.take_rings(told(NOW, vec![coming(OTHER)], vec![]), NOW);
    assert_eq!(model.server_ahead_ms(), Some(AHEAD));
    let card = model.rings_coming_at(NOW);
    assert_eq!(card.len(), 1);
    assert_eq!(card[0].until_ms, NOW + RING_MS, "by this device's clock");
    assert_eq!(model.ring_ends(NOW), Some(NOW + RING_MS));
    assert_eq!(model.rings_coming_at(NOW + RING_MS - 1).len(), 1);
    // Nobody told this device that it is over, and it was offline meanwhile.
    model.forget_presence(0);
    assert_eq!(model.rings_coming_at(NOW + RING_MS - 1).len(), 1);
    assert_eq!(model.rings_coming_at(NOW + RING_MS).len(), 0);
    assert_eq!(model.ring_ends(NOW + RING_MS), None);
}

#[test]
fn whoever_came_and_left_is_not_joining_any_more() {
    let mut model = model(vec![]);
    let accepted = || told(NOW, vec![], vec![going(OTHER, RingState::Accepted)]);
    model.take_rings(accepted(), NOW);
    model.see_voice(OTHER, Some(ROOM));
    assert_eq!(model.rings_going_at(ROOM, NOW).len(), 1);
    model.see_voice(OTHER, None);
    assert_eq!(model.rings_going_at(ROOM, NOW), []);
    model.take_rings(accepted(), NOW);
    assert_eq!(model.rings_going_at(ROOM, NOW), [], "told again");

    // Someone else accepted, and never came.
    model.take_rings(
        told(NOW, vec![], vec![going(THIRD, RingState::Accepted)]),
        NOW,
    );
    let last = NOW + RING_MS + domain::JOIN_MS;
    assert_eq!(model.rings_going_at(ROOM, last - 1).len(), 1);
    assert_eq!(model.rings_going_at(ROOM, last), []);
}

#[test]
fn a_caller_reads_no_answer_when_the_time_is_up() {
    let mut model = model(vec![]);
    let rings = vec![
        going(OTHER, RingState::Ringing),
        going(
            THIRD,
            RingState::Declined {
                said: "In a meeting".into(),
            },
        ),
    ];
    model.take_rings(told(NOW, vec![], rings), NOW);
    let state = |model: &Model, at| {
        let rings = model.rings_going_at(ROOM, at);
        rings.into_iter().map(|ring| ring.state).collect::<Vec<_>>()
    };
    let declined = RingState::Declined {
        said: "In a meeting".into(),
    };
    assert_eq!(state(&model, NOW), [RingState::Ringing, declined.clone()]);
    assert_eq!(
        state(&model, NOW + RING_MS),
        [RingState::NoAnswer, declined]
    );
}

#[test]
fn an_older_answer_changes_nothing() {
    let mut model = model(vec![]);
    model.take_rings(told(NOW + 10, vec![], vec![]), NOW + 10);
    model.take_rings(told(NOW, vec![coming(OTHER)], vec![]), NOW + 11);
    assert_eq!(model.rings_coming_at(NOW + 11).len(), 0);
}

#[test]
fn what_was_answered_here_stays_away_until_the_server_refuses_it() {
    let mut model = model(vec![]);
    let rings = || {
        told(
            NOW,
            vec![coming(OTHER)],
            vec![going(THIRD, RingState::Ringing)],
        )
    };
    model.take_rings(rings(), NOW);
    let hidden = model.hide_rings(ROOM, true, None);
    assert_eq!(model.rings_coming_at(NOW).len(), 0);
    // The server says it again, as it has not taken the answer yet.
    model.take_rings(rings(), NOW);
    assert_eq!(model.rings_coming_at(NOW).len(), 0);
    assert_eq!(model.rings_going_at(ROOM, NOW).len(), 1);
    model.show_rings(&hidden);
    assert_eq!(model.rings_coming_at(NOW).len(), 1);
    // A later ring of the same person is another one.
    model.hide_rings(ROOM, true, None);
    let mut again = coming(OTHER);
    again.until_ms += 5_000;
    model.take_rings(told(NOW + 1, vec![again], vec![]), NOW + 1);
    assert_eq!(model.rings_coming_at(NOW + 1).len(), 1);
}

#[test]
fn the_call_someone_is_in_does_not_ring() {
    let mut model = model(vec![]);
    model.take_rings(told(NOW, vec![coming(OTHER)], vec![]), NOW);
    model.offer_voice();
    model.see_voice(ME, Some(ROOM));
    assert_eq!(model.rings_coming_at(NOW).len(), 0);
}

#[test]
fn who_can_be_rung_where() {
    let direct = direct_channel(ME, OTHER);
    let text = ChannelId::from_uuid(Uuid::from_u128(51));
    let old = ChannelId::from_uuid(Uuid::from_u128(52));
    let private = ChannelId::from_uuid(Uuid::from_u128(53));
    let model = model(vec![
        channel(ROOM, ChannelKind::Public, true, false),
        joined(ROOM, ME),
        channel(text, ChannelKind::Public, false, false),
        joined(text, ME),
        channel(old, ChannelKind::Public, true, true),
        joined(old, ME),
        channel(private, ChannelKind::Private, true, false),
        joined(private, ME),
        joined(private, OTHER),
    ]);
    assert!(model.may_ring(direct, OTHER), "before anybody wrote there");
    assert!(!model.may_ring(direct, THIRD));
    assert!(model.may_ring(ROOM, OTHER));
    assert!(!model.may_ring(text, OTHER));
    assert!(!model.may_ring(old, OTHER));
    assert!(model.may_ring(private, OTHER));
    assert!(!model.may_ring(private, THIRD), "cannot read it");
    assert!(!model.may_ring(ROOM, ME));
}

#[test]
fn too_many_rings_say_when_to_try_again() {
    let mut model = model(vec![]);
    let now = crate::now_ms();
    model.take_rings(
        Rings {
            now_ms: now + AHEAD,
            ..Rings::default()
        },
        now,
    );
    assert_eq!(model.ring_again_at(OTHER), None);
    model.wait_to_ring(&[NotRung {
        user: OTHER,
        why: WhyNotRung::TooOften {
            again_ms: now + AHEAD + 100_000,
        },
    }]);
    assert_eq!(model.ring_again_at(OTHER), Some(now + 100_000));
    assert_eq!(model.ring_again_at(THIRD), None);
}

#[test]
fn the_last_one_in_a_direct_call_is_asked_and_then_leaves() {
    let direct = direct_channel(ME, OTHER);
    let mut model = model(vec![
        channel(direct, ChannelKind::Direct, false, false),
        joined(direct, ME),
        joined(direct, OTHER),
        channel(ROOM, ChannelKind::Public, true, false),
        joined(ROOM, ME),
    ]);
    model.offer_voice();
    model.see_voice(ME, Some(ROOM));
    assert_eq!(
        model.alone(),
        None,
        "a voice channel can be empty but for one"
    );
    model.see_voice(ME, Some(direct));
    model.see_voice(OTHER, Some(direct));
    assert_eq!(model.alone(), None);
    model.see_voice(OTHER, None);
    let (_, since) = model.chat.ringing.alone.unwrap();
    let state = |model: &Model, at| model.alone_at(at).unwrap().1;
    assert_eq!(state(&model, since), Alone::Waits);
    assert_eq!(state(&model, since + ALONE_ASKS_MS), Alone::Asks);
    assert_eq!(state(&model, since + ALONE_MAX_MS), Alone::Leaves);
    // Whoever rings someone waits for them first.
    let ring = RingGoing {
        channel: direct,
        until_ms: since + 50_000,
        ..going(OTHER, RingState::Ringing)
    };
    let rings = Rings {
        now_ms: since,
        coming: vec![],
        going: vec![ring],
    };
    model.take_rings(rings, since);
    assert_eq!(state(&model, since + ALONE_ASKS_MS), Alone::Waits);
    assert_eq!(state(&model, since + 50_000 + ALONE_ASKS_MS), Alone::Asks);
}

/// The ring of a first call is told by another way than its conversation, and may come before it.
#[test]
fn a_first_call_waits_for_its_conversation() {
    let mut model = model(vec![channel(ROOM, ChannelKind::Direct, false, false)]);
    model.take_rings(told(NOW, vec![coming(OTHER)], vec![]), NOW);
    assert_eq!(model.rings_coming_at(NOW), [], "nobody is in it yet");
    model
        .shown
        .channel_members
        .insert((ROOM, OTHER), crate::model::Stands::default());
    assert_eq!(model.rings_coming_at(NOW).len(), 1);
}
