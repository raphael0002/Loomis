use gpui_kit::px as raw;

use super::*;

#[test]
fn the_strip_keeps_the_open_file_in_view() {
    assert_eq!(around(0, 3, 900.), 0..3);
    let wide = 2. * EDGE + 5. * (THUMB + THUMB_GAP);
    assert_eq!(around(0, 40, wide), 0..5);
    assert_eq!(around(20, 40, wide), 18..23);
    assert_eq!(around(39, 40, wide), 35..40);
    assert_eq!(around(7, 40, 10.), 7..8, "at least the open one");
}

#[test]
fn only_the_pages_in_view_are_drawn() {
    let (height, step) = (raw(800.), raw(1000.));
    assert_eq!(in_view(raw(0.), height, step, 40), 1..=2);
    let far = in_view(raw(10_500.), height, step, 40);
    assert!(far.contains(&11) && far.contains(&12));
    assert!(far.clone().count() <= 4, "{far:?}");
    assert_eq!(in_view(raw(99_999.), height, step, 3), 3..=3);
    assert_eq!(current(raw(0.), height, step, 40), 1);
    assert_eq!(current(raw(1_700.), height, step, 40), 3);
    assert_eq!(current(raw(99_999.), height, step, 40), 40);
}

#[test]
fn a_copy_that_fills_its_frame_stands_for_a_larger_picture() {
    let small = copy_side(CopySize::Small);
    let shown = at_least(size(small, small / 2.));
    assert_eq!(
        shown,
        size(copy_side(CopySize::Large), copy_side(CopySize::Large) / 2.)
    );
    assert_eq!(at_least(size(40., 20.)), size(40., 20.), "its own size");
}
