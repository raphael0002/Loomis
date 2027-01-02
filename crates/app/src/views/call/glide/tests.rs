use std::time::{Duration, Instant};

use super::{Glide, Place};

const LEFT: Place = [0., 0., 100., 100.];
const RIGHT: Place = [200., 0., 100., 100.];

fn at(glide: &Glide<u8, &'static str>, now: Instant) -> Vec<(&'static str, Place, f32, bool)> {
    let shown = glide.shown(now).into_iter();
    shown
        .map(|tile| (tile.what, tile.place, tile.seen, tile.left))
        .collect()
}

#[test]
fn the_first_tiles_are_simply_there() {
    let now = Instant::now();
    let mut glide = Glide::default();
    glide.go([(1, "a", LEFT)], now, false);
    assert!(!glide.moves(now));
    assert_eq!(at(&glide, now), [("a", LEFT, 1., false)]);
}

#[test]
fn others_glide_while_one_grows_in_and_one_fades() {
    let now = Instant::now();
    let mut glide = Glide::default();
    glide.go([(1, "a", LEFT), (2, "b", RIGHT)], now, false);
    glide.go([(1, "a", RIGHT), (3, "c", LEFT)], now, false);
    assert!(glide.moves(now));
    // The larger ones are over the one that still grows.
    let start = at(&glide, now);
    assert_eq!(start.iter().map(|tile| tile.0).collect::<String>(), "cab");
    assert!(start[0].2 < 0.01 && start[0].1[2] < 100.);
    assert!(super::same(start[1].1, LEFT), "from where it stood");
    assert_eq!((start[2].2, start[2].3), (1., true));

    // Asked again on the next picture, nothing starts over.
    let later = now + Duration::from_millis(100);
    glide.go([(1, "a", RIGHT), (3, "c", LEFT)], later, false);
    let half = at(&glide, later);
    let moving = half.iter().find(|tile| tile.0 == "a").unwrap();
    assert!(moving.1[0] > 0. && moving.1[0] < 200.);

    let end = now + Duration::from_millis(250);
    glide.go([(1, "a", RIGHT), (3, "c", LEFT)], end, false);
    assert!(!glide.moves(end));
    assert_eq!(
        at(&glide, end),
        [("a", RIGHT, 1., false), ("c", LEFT, 1., false)]
    );
}

#[test]
fn turning_round_starts_from_where_it_is() {
    let now = Instant::now();
    let mut glide = Glide::default();
    glide.go([(1, "a", LEFT)], now, false);
    glide.go([(1, "a", RIGHT)], now, false);
    let half = now + Duration::from_millis(60);
    let there = at(&glide, half)[0].1;
    glide.go([(1, "a", LEFT)], half, false);
    assert!(super::same(at(&glide, half)[0].1, there));
}

#[test]
fn without_motion_everything_is_in_place_at_once() {
    let now = Instant::now();
    let mut glide = Glide::default();
    glide.go([(1, "a", LEFT), (2, "b", RIGHT)], now, false);
    glide.go([(1, "a", RIGHT)], now, true);
    assert!(!glide.moves(now));
    assert_eq!(at(&glide, now), [("a", RIGHT, 1., false)]);
}
