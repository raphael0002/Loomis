use gpui_kit::px as raw;

use super::*;

/// Whether `a` and `b` are the same but for rounding.
fn near(a: gpui_kit::Pixels, b: f32) -> bool {
    (f32::from(a) - b).abs() < 0.01
}

#[test]
fn a_page_shows_its_beginning_and_a_photo_its_middle() {
    let room = Bounds::new(point(raw(10.), raw(20.)), size(raw(160.), raw(80.)));
    // One point of the picture is one pixel here; half of it is outside at every side.
    let photo = covering(size(161., 161.), room, false);
    assert!(near(photo.size.width, 161.) && near(photo.size.height, 161.));
    assert!(near(photo.origin.x, 9.5) && near(photo.origin.y, 20. - 40.5));
    let paper = covering(size(161., 161.), room, true);
    assert!(near(paper.origin.y, 19.5));
    let long = covering(size(161., 900.), room, false);
    assert!(near(long.origin.y, 19.5));
    let wide = covering(size(801., 81.), room, false);
    assert!(near(wide.origin.y, 19.5) && wide.origin.x < room.origin.x);
}
