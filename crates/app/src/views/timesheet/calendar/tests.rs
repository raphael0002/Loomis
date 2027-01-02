use super::*;
use crate::views::timeline::task_colour;

/// WCAG contrast of two opaque colours.
fn contrast(a: Rgba, b: Rgba) -> f32 {
    let linear = |x: f32| {
        if x <= 0.040_45 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    let light = |c: Rgba| 0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b) + 0.05;
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

#[test]
fn entries_that_touch_share_the_width_and_others_keep_it() {
    let day = [
        (540, 660),
        (600, 720),
        (660, 690),
        (720, 780),
        (720, 735),
        (900, 960),
    ];
    // The third takes the first one's lane as soon as it is free; the fourth starts a new run.
    let expected = [(0, 2), (1, 2), (0, 2), (0, 2), (1, 2), (0, 1)];
    assert_eq!(lanes(&day), expected);
    assert_eq!(lanes(&[]), []);
}

#[test]
fn three_at_once_stand_in_three_lanes() {
    let day = [(540, 600), (545, 600), (550, 600), (600, 660)];
    assert_eq!(lanes(&day), [(0, 3), (1, 3), (2, 3), (0, 1)]);
}

#[test]
fn soft_colours_keep_text_readable_in_both_modes() {
    for mode in [theme::Mode::Light, theme::Mode::Dark] {
        let p = theme::Palette::new(mode);
        let page = tokens::page(mode);
        let own = (0..7).map(|number| task_colour(None, number));
        let picked = [
            "#6366F1", "#EF4444", "#EAB308", "#22C55E", "#0EA5E9", "#000000",
        ]
        .map(|colour| task_colour(Some(colour), 0));
        for colour in own.chain(picked) {
            let fill = soft(colour, &p);
            for ink in [page.tx, page.tx3] {
                let ratio = contrast(ink, fill);
                assert!(ratio >= 4.5, "{colour:?} {mode:?}: {ratio}");
            }
        }
    }
}
