use super::*;

const FRAMES: u16 = 720;

fn second(frame: u16) -> f32 {
    f32::from(frame % FRAMES) / 60.
}

/// What moves, as one list of numbers in wall units.
fn picture(t: f32) -> Vec<f32> {
    let (shot, shape, cards) = (camera(t), hero(t), board(t));
    let mut all = vec![
        shot.x,
        shot.y,
        shot.zoom.ln() * 100.,
        shot.tilt * 100.,
        cards.to_do[0] * STEP,
        cards.to_do[1] * STEP,
    ];
    // Once the tick is on the card, the shape has nothing left to draw.
    if t < 10.3 {
        all.extend([shape.area.x, shape.area.y, shape.area.w, shape.area.h]);
    }
    all
}

#[test]
fn the_camera_is_one_smooth_loop() {
    for frame in 0..FRAMES {
        let [a, b, c] = [frame, frame + 1, frame + 2].map(|f| camera(second(f)));
        let speed = |a: Shot, b: Shot| (b.x - a.x).hypot(b.y - a.y) * a.zoom;
        let zoom = |a: Shot, b: Shot| (b.zoom / a.zoom).ln();
        // Nothing jumps, and no change of speed is sudden, over the seam too.
        assert!(speed(a, b) < 16., "{frame}: {}", speed(a, b));
        assert!((speed(b, c) - speed(a, b)).abs() < 1.6, "{frame}");
        assert!((zoom(b, c) - zoom(a, b)).abs() < 0.004, "{frame}");
        assert!(
            a.zoom > 0.7 && a.zoom < 2.3 && a.tilt > 0.1 && a.tilt < 1.05,
            "{a:?}"
        );
    }
}

#[test]
fn the_shape_never_jumps() {
    for frame in 0..618_u16 {
        let (a, b) = (hero(second(frame)).area, hero(second(frame + 1)).area);
        let moved = (a.center().0 - b.center().0).hypot(a.center().1 - b.center().1);
        assert!(moved < 26., "{frame}: {moved}");
        assert!(
            (a.w - b.w).abs() < 8. && a.w > 0. && a.h > 0.,
            "{frame}: {a:?} {b:?}"
        );
    }
}

#[test]
fn nothing_holds_still_for_long() {
    let mut still = 0;
    for frame in 0..FRAMES {
        let (a, b) = (picture(second(frame)), picture(second(frame + 1)));
        let moved = a.iter().zip(&b).any(|(a, b)| (a - b).abs() > 0.02);
        still = if moved { 0 } else { still + 1 };
        assert!(still < 15, "still up to frame {frame}");
    }
}

/// What the first frame shows is what the last one leaves.
#[test]
fn the_end_is_the_start() {
    let (last, first) = (board(LENGTH - 0.001), board(0.));
    assert!((last.next - 1.).abs() < 0.01 && last.done.abs() < 0.01);
    assert!((last.to_do[0] - first.to_do[0]).abs() < 0.01);
    assert!((last.to_do[1] - first.to_do[1]).abs() < 0.01);
    assert!(last.task.is_some_and(|(_, shown, _)| shown < 0.01));
    assert_eq!(first.task, None);
    assert_eq!(timeline(LENGTH), timeline(0.));
    assert_eq!(timer(LENGTH), timer(0.));
    assert_eq!(faces(LENGTH), faces(0.));
    assert!((share_spent(LENGTH) - share_spent(0.)).abs() < f32::EPSILON);
    assert!(raised(LENGTH).abs() < 0.001 && pointer(LENGTH).1.abs() < 0.001);
}

/// Windows change behind the camera's back only: nothing in them jumps while it is seen.
#[test]
fn numbers_climb_and_never_overshoot() {
    let mut before = 0;
    for frame in 156..FRAMES {
        let t = second(frame);
        let (now, _) = amount(t);
        assert!(now >= before && now <= 18_420, "{t}: {now}");
        before = now;
        assert!((10..=13).contains(&timer(t).0));
    }
    assert_eq!(before, 18_420);
}

#[test]
fn the_line_ends_at_today() {
    let (x, y) = on_line(1.);
    assert!((x - (CHART.x + CHART.w * 0.61)).abs() < 0.01, "{x}");
    assert!((y - (CHART.y + CHART.h * 0.411)).abs() < 0.01, "{y}");
    assert!(on_line(0.).0 - CHART.x < 0.01);
}
