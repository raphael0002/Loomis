use gpui_kit::size;

use super::*;

const WINDOW: (f32, f32) = (1200., 800.);

fn covered(parts: &[Bounds<Pixels>], x: f32, y: f32) -> usize {
    let at = point(gpui_kit::px(x), gpui_kit::px(y));
    let holds = |part: &&Bounds<Pixels>| {
        at.x >= part.left() && at.x < part.right() && at.y >= part.top() && at.y < part.bottom()
    };
    parts.iter().filter(holds).count()
}

#[test]
fn the_front_reaches_the_farthest_corner() {
    let window = size(px(800.), px(600.));
    assert_eq!(reach(point(px(800.), px(0.)), window), px(1000.));
    assert_eq!(reach(point(px(0.), px(600.)), window), px(1000.));
    assert_eq!(reach(point(px(400.), px(300.)), window), px(500.));
}

/// Every point of the window is in one ring only, and in the one its distance belongs to.
#[test]
fn rings_cover_the_window_once() {
    let area = size(gpui_kit::px(WINDOW.0), gpui_kit::px(WINDOW.1));
    for device in [1., 1.25, 1.5, 2.] {
        for from in [(1080., 24.), (600., 400.), (1080.3, 24.7)] {
            let centre = point(gpui_kit::px(from.0), gpui_kit::px(from.1));
            let radii = [0., 40., 90., 260., 700., f32::INFINITY];
            let rows = rows(centre, 260., area, device);
            let rings: Vec<_> = radii
                .windows(2)
                .map(|pair| ring(centre, pair[0]..pair[1], area.width, device, &rows))
                .collect();
            for step in 0..4000_u16 {
                let x = (f32::from(step) * 7.31 + 0.13) % WINDOW.0;
                let y = (f32::from(step) * 3.77 + 0.21) % WINDOW.1;
                let hits: Vec<usize> = rings.iter().map(|ring| covered(ring, x, y)).collect();
                assert_eq!(hits.iter().sum::<usize>(), 1, "{device} {x} {y}: {hits:?}");
                let ring = hits.iter().position(|hit| *hit == 1).unwrap();
                let away = (x - from.0).hypot(y - from.1);
                let slack = 1.5 * ROW / device;
                assert!(
                    away > radii[ring] - slack && away < radii[ring + 1] + slack,
                    "{away} in {ring}"
                );
            }
        }
    }
}

#[test]
fn what_the_front_has_not_reached_is_a_few_parts() {
    let area = size(gpui_kit::px(WINDOW.0), gpui_kit::px(WINDOW.1));
    let from = point(gpui_kit::px(1080.), gpui_kit::px(24.));
    let rows = rows(from, -160., area, 1.5);
    // Before it starts: the window whole.
    assert_eq!(
        ring(from, -320.0..f32::INFINITY, area.width, 1.5, &rows).len(),
        1
    );
    assert_eq!(ring(from, -320.0..-10., area.width, 1.5, &rows).len(), 0);
}

#[test]
fn a_second_press_turns_the_front_back_from_where_it_is() {
    let since = Instant::now();
    let wave = |out, start, since| Wave {
        from: point(px(700.), px(20.)),
        was: Arc::new(RenderImage::new(Vec::new())),
        area: size(px(1200.), px(800.)),
        to: Mode::Light,
        out,
        start,
        since,
        follow: false,
    };
    let waiting = wave(true, 0., None);
    assert!(waiting.progress(since + RUN).abs() < 1e-4, "not drawn yet");
    let out = wave(true, 0., Some(since));
    assert!((out.progress(since + RUN / 4) - 0.25).abs() < 1e-3);
    assert!(!out.over(0.99) && out.over(1.));
    let back = wave(false, 0.25, Some(since));
    assert_eq!((out.bound(), back.bound()), (Mode::Light, Mode::Dark));
    assert!((back.progress(since) - 0.25).abs() < 1e-4, "no jump");
    assert!((back.progress(since + RUN / 8) - 0.125).abs() < 1e-3);
    assert!(!back.over(0.01) && back.over(back.progress(since + RUN)));
}
