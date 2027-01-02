use gpui_kit::{Bounds, point, px, size};

use super::within;

#[test]
fn a_window_stays_on_its_screen() {
    let screen = Bounds::new(point(px(1920.), px(0.)), size(px(1280.), px(720.)));
    let room = size(px(300.), px(200.));
    let put = |x: f32, y: f32| {
        let at = within(point(px(x), px(y)), room, screen);
        (f32::from(at.x), f32::from(at.y))
    };
    assert_eq!(put(2000., 100.), (2000., 100.));
    assert_eq!(put(3190., 700.), (2900., 520.), "back from the lower right");
    assert_eq!(put(1700., -40.), (1920., 0.), "and from the upper left");
}

#[test]
fn a_window_too_large_for_its_screen_shows_its_start() {
    let screen = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(100.)));
    let at = within(point(px(50.), px(50.)), size(px(300.), px(200.)), screen);
    assert_eq!(at, point(px(0.), px(0.)));
}
