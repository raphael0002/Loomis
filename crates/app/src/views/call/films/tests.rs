use std::time::{Duration, Instant};

use domain::{Show, UserId};
use voice::{Film, Frame, Size};

use super::{Films, covering, shaped, shot};

fn film(show: Show) -> Film {
    let who = UserId::from_uuid(uuid::Uuid::from_u128(1));
    Film { who, show }
}

fn size(shot: &super::Shot) -> (i32, i32) {
    let size = shot.image.size(0);
    (size.width.0, size.height.0)
}

#[test]
fn a_camera_is_cut_to_its_tile_and_a_screen_never() {
    let frame = Frame::plain(1280, 720, 100);
    let camera = shot(film(Show::Camera), &frame, Some((300, 300))).unwrap();
    let (wide, high) = size(&camera);
    assert_eq!(wide, high);
    assert!(wide >= 300, "sharp enough: {wide}");
    let screen = shot(film(Show::Screen), &frame, Some((300, 300))).unwrap();
    assert_eq!(size(&screen), (300, 168));
    let whole = shot(film(Show::Screen), &frame, None).unwrap();
    assert_eq!(size(&whole), (1280, 720));
}

#[test]
fn the_middle_has_the_shape_of_the_room() {
    assert_eq!(shaped((1280, 720), (100, 100)), (720, 720));
    assert_eq!(shaped((640, 480), (160, 90)), (640, 360));
    assert_eq!(shaped((2, 2), (0, 9000)), (1, 2));
    for room in [(300, 300), (320, 180), (100, 400)] {
        let (wide, high) = covering(room);
        assert!(wide >= room.0 && high >= room.1);
    }
}

#[test]
fn only_what_was_drawn_a_moment_ago_is_seen() {
    let now = Instant::now();
    let mut films = Films::default();
    films.rooms.insert(film(Show::Screen), (1200, 700));
    films.rooms.insert(film(Show::Camera), (200, 100));
    assert_eq!(films.seen(now).count(), 0);
    films.drawn = Some(now);
    let seen: Vec<_> = films.seen(now + Duration::from_secs(1)).collect();
    assert_eq!(
        seen,
        [
            (film(Show::Screen), Size::Large),
            (film(Show::Camera), Size::Small)
        ]
    );
    assert_eq!(films.seen(now + Duration::from_secs(3)).count(), 0);
}
