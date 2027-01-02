use super::super::*;
use crate::mail::now_ms;

fn user() -> UserId {
    UserId::from_uuid(Uuid::now_v7())
}

fn channel() -> ChannelId {
    ChannelId::from_uuid(Uuid::now_v7())
}

fn free(channel: ChannelId) -> (ChannelId, Limits) {
    (channel, Limits::default())
}

/// Makes everything that was lost as old as it takes to be forgotten.
fn wait(board: &Board) {
    let calls = &mut board.state().calls;
    let past = Instant::now().checked_sub(AGAIN).unwrap();
    for lost in calls.lost.values_mut() {
        lost.0 = past;
    }
    for call in calls.going.values_mut() {
        call.lost = call.lost.map(|_| past);
    }
}

#[test]
fn a_call_begins_with_the_first_and_ends_with_the_last() {
    let (board, a, b, room) = (Board::new(), user(), user(), channel());
    assert_eq!(board.calls(None), []);
    board.talk(1, a, Some(free(room)));
    let began = board.calls(Some(room)).pop().unwrap().began_ms;
    assert!(began.is_some());
    board.set_about(room, "the plan");
    board.talk(2, b, Some(free(room)));
    board.talk(1, a, None);
    let still = board.calls(Some(room)).pop().unwrap();
    assert_eq!((still.began_ms, still.about.as_str()), (began, "the plan"));
    board.talk(2, b, None);
    assert_eq!(board.calls(None), []);
    board.talk(1, a, Some(free(room)));
    assert_eq!(board.calls(Some(room)).pop().unwrap().about, "");
}

#[test]
fn nothing_is_said_about_a_call_that_does_not_go_on() {
    let (board, room) = (Board::new(), channel());
    board.set_about(room, "x");
    assert_eq!(board.calls(None), []);
}

#[test]
fn a_lost_connection_goes_on_where_it_was() {
    let (board, a, room) = (Board::new(), user(), channel());
    board.talk(1, a, Some(free(room)));
    board.set_about(room, "the plan");
    let before = board.in_call(a).unwrap().since_ms;
    board.state().calls.talkers.get_mut(&a).unwrap().since_ms = before - 5_000;
    board.leave(1, a, now_ms());
    assert!(board.in_call(a).is_none() && board.calls(None).is_empty());
    board.talk(2, a, Some(free(room)));
    assert_eq!(board.in_call(a).unwrap().since_ms, before - 5_000);
    assert_eq!(board.calls(Some(room)).pop().unwrap().about, "the plan");

    board.leave(2, a, now_ms());
    wait(&board);
    board.talk(3, a, Some(free(room)));
    assert!(board.in_call(a).unwrap().since_ms >= before);
    assert_eq!(board.calls(Some(room)).pop().unwrap().about, "", "too late");
}

#[test]
fn only_the_device_in_the_call_says_how_it_is() {
    let (board, a, b, room) = (Board::new(), user(), user(), channel());
    board.talk(1, a, Some(free(room)));
    board.tell(2, a, true, true);
    assert!(!board.in_call(a).unwrap().muted);
    board.tell(1, a, true, false);
    let how = board.in_call(a).unwrap();
    assert!(how.muted && !how.sound_off);
    let limits = Limits {
        muted_by: Some(b),
        sound_off_by: None,
    };
    board.limit(a, channel(), limits);
    assert_eq!(board.in_call(a).unwrap().muted_by, None, "another call");
    board.limit(a, room, limits);
    assert_eq!(board.in_call(a).unwrap().muted_by, Some(b));
    // The same news twice is one message.
    let mut moves = board.subscribe();
    board.limit(a, room, limits);
    board.tell(1, a, true, false);
    assert!(moves.try_recv().is_err());
}

#[test]
fn only_an_app_that_knows_moves_is_sent_on() {
    let (board, a, by) = (Board::new(), user(), user());
    let (one, two) = (channel(), channel());
    let mut moves = board.subscribe();
    board.talk(1, a, Some(free(one)));
    assert_eq!(board.send_on(a, (one, two), by), None);
    board.tell(1, a, false, false);
    assert_eq!(board.send_on(a, (two, one), by), None, "not in that call");
    let since = board.send_on(a, (one, two), by).unwrap();
    let mut told = Vec::new();
    while let Ok(news) = moves.try_recv() {
        told.push(news);
    }
    let last = told.last().unwrap();
    assert!(matches!(last, Move::Moved { socket: 1, from, to, .. } if (*from, *to) == (one, two)));

    // Whoever came back of their own will is left alone.
    assert!(!board.take_out(a, one, Some(since + 1)));
    assert!(!board.take_out(a, two, None));
    assert!(board.take_out(a, one, Some(since)));
    assert!(board.in_call(a).is_none());
}

#[test]
fn a_person_is_in_one_call_on_one_device() {
    let (board, a) = (Board::new(), user());
    let (one, two) = (channel(), channel());
    board.talk(1, a, Some(free(one)));
    assert_eq!(
        board.talk(2, a, Some(free(two))),
        Some(one),
        "the other device's"
    );
    assert_eq!(board.talk(1, a, None), None);
    assert_eq!(board.talks_at(2, a), Some(two));
    assert_eq!(
        board.talk(2, a, Some(free(one))),
        None,
        "the same device went over"
    );
    assert_eq!(board.calls(None).len(), 1);
}

#[test]
fn whoever_appears_offline_is_still_shown_in_a_call() {
    let (board, a, room) = (Board::new(), user(), channel());
    let offline = ChosenStatus {
        choice: domain::Choice::AppearOffline,
        ..ChosenStatus::default()
    };
    board.choose(a, offline, now_ms());
    let mut moves = board.subscribe();
    board.talk(1, a, Some(free(room)));
    let told: Vec<Move> = std::iter::from_fn(|| moves.try_recv().ok()).collect();
    let shown = |m: &Move| matches!(m, Move::Talks(talk) if talk.channel == Some(room));
    assert!(told.iter().any(shown), "nobody listens unseen");
    assert_eq!(board.calls(None).len(), 1);
}
