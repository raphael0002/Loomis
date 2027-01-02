#![allow(clippy::unreadable_literal)]

use std::time::{Duration, Instant};

use gpui_kit::{Bounds, BoxShadow, Hsla, point, px, size};

use super::{Slide, near, raised};
use crate::{theme::Mode, ui::tokens::argb};

fn shadow(y: f32, blur: f32, spread: f32, color: u32) -> BoxShadow {
    BoxShadow::new(px(0.), px(y), Hsla::from(argb(color)))
        .blur_radius(px(blur))
        .spread_radius(px(spread))
}

/// The raised tab stands apart from its track by `segSh`'s ring (and, in light, a soft drop),
/// not by fill contrast: white on #F4F4F5 is only 1.1:1.
#[test]
fn the_raised_tab_draws_the_designs_ring_and_shadow() {
    assert_eq!(
        raised(Mode::Light),
        [
            shadow(1., 2., 0., 0x10101414),
            shadow(0., 0., 1., 0xE7E7EAFF)
        ]
    );
    assert_eq!(raised(Mode::Dark), [shadow(0., 0., 1., 0x34343CFF)]);
}

/// The background goes from the tab left to the tab chosen, and grows to its width on the way.
#[test]
fn the_background_slides_to_the_chosen_tab() {
    let place = |x: f32, width: f32| Bounds::new(point(px(x), px(3.)), size(px(width), px(30.)));
    let began = Instant::now();
    let slide = Slide {
        from: place(3., 90.),
        to: place(95., 110.),
        track: px(210.),
        began,
    };
    assert_eq!(slide.at(0.), slide.from);
    assert!(near(slide.at(0.5), place(49., 100.)), "{:?}", slide.at(0.5));
    assert!(near(slide.at(1.), slide.to));
    assert!(!near(slide.from, slide.to));
    assert!(slide.part(began) < 0.01);
    assert!((slide.part(began + Duration::from_millis(100)) - 0.5).abs() < 0.01);
    assert!((slide.part(began + Duration::from_secs(9)) - 1.).abs() < 0.01);
}
