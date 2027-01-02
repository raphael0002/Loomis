use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use domain::UserId;
use uuid::Uuid;
use voice::Connection;

use super::{Alone, Quality, Screen, Seat, Spot};
use crate::views::chat::Who;

fn user(n: u128) -> UserId {
    UserId::from_uuid(Uuid::from_u128(n))
}

fn users(ids: impl IntoIterator<Item = u128>) -> Vec<UserId> {
    ids.into_iter().map(user).collect()
}

#[test]
fn people_keep_their_place_and_new_ones_come_last() {
    let (mut screen, now) = (Screen::default(), Instant::now());
    let nobody = BTreeMap::new();
    screen.arrange(&users([2, 1]), &nobody, None, now);
    screen.arrange(&users([1, 2, 3]), &nobody, None, now);
    assert_eq!(screen.order, users([2, 1, 3]));
    screen.arrange(&users([1, 3]), &nobody, None, now);
    assert_eq!(screen.order, users([1, 3]));
}

#[test]
fn who_speaks_out_of_sight_comes_to_the_front_now_and_then() {
    let (mut screen, now) = (Screen::default(), Instant::now());
    let all = users(1..=9);
    let speaks = |n| BTreeMap::from([(user(n), 2)]);
    screen.arrange(&all, &speaks(2), Some(4), now);
    assert_eq!(screen.order, all, "in sight already");
    screen.arrange(&all, &speaks(7), Some(4), now);
    assert_eq!(screen.order[0], user(7));
    screen.arrange(&all, &speaks(9), Some(4), now + Duration::from_secs(2));
    assert_eq!(screen.order[0], user(7), "nothing hops about");
    screen.arrange(&all, &speaks(9), Some(4), now + Duration::from_secs(6));
    assert_eq!(screen.order[0], user(9));
}

#[test]
fn the_large_one_goes_with_its_person() {
    let mut screen = Screen {
        large: Some(Spot::Person(user(2))),
        ..Screen::default()
    };
    screen.arrange(&users([1]), &BTreeMap::new(), None, Instant::now());
    assert_eq!(screen.large, None);
}

#[test]
fn someone_forgotten_in_a_call_is_asked_and_then_let_out() {
    let (mut screen, now) = (Screen::default(), Instant::now());
    let after = |minutes| now + Duration::from_mins(minutes);
    assert_eq!(screen.count(0, now), Alone::Fine);
    assert_eq!(screen.count(0, after(4)), Alone::Fine);
    assert_eq!(screen.count(0, after(5)), Alone::Ask);
    screen.stay();
    assert_eq!(screen.count(0, after(6)), Alone::Fine);
    assert_eq!(screen.count(0, after(11)), Alone::Ask);
    assert_eq!(screen.count(1, after(11)), Alone::Fine);
    assert_eq!(screen.count(0, after(12)), Alone::Fine, "counted anew");
    assert_eq!(screen.count(0, after(18)), Alone::Leave);
}

#[test]
fn the_connection_in_words() {
    let of = |delay, loss| Quality::of(Connection { delay, loss });
    assert_eq!(of(41, 0), Quality::Good);
    assert_eq!(of(180, 0), Quality::Weak);
    assert_eq!(of(40, 5), Quality::Weak);
    assert_eq!(of(400, 0), Quality::Bad);
    assert_eq!(of(20, 30), Quality::Bad);
}

#[test]
fn a_tile_says_how_someone_is() {
    let seat = Seat {
        user: user(1),
        who: Who {
            name: "Ravi Shah".to_owned(),
            slot: None,
        },
        me: false,
        speaks: 0,
        muted: true,
        deaf: false,
        by: None,
        silenced: true,
        weak: true,
        shows: domain::Shows::default(),
        state: None,
        loud: false,
        rung: None,
    };
    assert_eq!(
        seat.label(),
        "Ravi Shah, muted, muted for you, bad connection"
    );
    let me = Seat {
        me: true,
        deaf: true,
        silenced: false,
        weak: false,
        state: Some("connecting"),
        ..seat
    };
    assert_eq!(me.label(), "Ravi Shah (you), sound off, connecting");
}
