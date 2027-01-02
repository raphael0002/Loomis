use std::time::Duration;

use domain::UserId;
use uuid::Uuid;

use super::{Aside, GAP, SMALL, running, spotlight};

fn users(count: u128) -> Vec<UserId> {
    (1..=count)
        .map(|n| UserId::from_uuid(Uuid::from_u128(n)))
        .collect()
}

#[test]
fn the_messages_go_where_there_is_room() {
    assert_eq!(Aside::of(false, 2000.), Aside::Closed);
    assert_eq!(Aside::of(true, 800.), Aside::Beside);
    assert_eq!(Aside::of(true, 799.), Aside::Instead);
}

#[test]
fn the_clock_of_a_call() {
    let at = |seconds| running(Duration::from_secs(seconds));
    assert_eq!(at(0), "0:00");
    assert_eq!(at(247), "4:07");
    assert_eq!(at(3599), "59:59");
    assert_eq!(at(3847), "1:04:07");
}

#[test]
fn the_large_one_has_the_others_below_in_the_middle() {
    let all = users(3);
    let places = spotlight(&all, all[1], (800., 600.));
    assert_eq!(places.len(), 3);
    let (large, [left, top, width, height]) = places[0];
    assert_eq!(large, all[1]);
    assert_eq!([left, top, width], [0., 0., 800.]);
    let ([first, row, ..], [second, ..]) = (places[1].1, places[2].1);
    assert!(height + GAP <= row, "nothing lies over the large one");
    assert!((row + SMALL.1 - 600.).abs() < 0.01);
    let right = 800. - (second + SMALL.0);
    assert!((first - right).abs() < 0.01, "as much room left as right");
}

#[test]
fn whoever_has_no_place_below_is_left_out() {
    let all = users(12);
    let places = spotlight(&all, all[0], (500., 600.));
    assert_eq!(places.len(), 4, "the large one and three of 132 px");
    for (_, [left, _, width, _]) in &places {
        assert!(*left >= 0. && left + width <= 500.01);
    }
}

#[test]
fn a_low_room_is_all_for_the_large_one() {
    let all = users(3);
    let places = spotlight(&all, all[0], (800., 200.));
    assert_eq!(places, [(all[0], [0., 0., 800., 200.])]);
    let alone = spotlight(&all[..1], all[0], (800., 600.));
    assert_eq!(alone, [(all[0], [0., 0., 800., 600.])]);
}
