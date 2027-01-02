use super::*;

fn event(delta: ScrollDelta) -> ScrollEvent {
    ScrollEvent {
        delta,
        ..ScrollEvent::default()
    }
}

#[test]
fn only_whole_steps_of_a_wheel_are_taken() {
    assert!(takes(&event(ScrollDelta::Lines(point(0., -3.)))));
    assert!(
        !takes(&event(ScrollDelta::Lines(point(0., 0.2)))),
        "a touchpad"
    );
    let pixels = point(px(0.), px(40.));
    assert!(!takes(&event(ScrollDelta::Pixels(pixels))));
    let mut zoom = event(ScrollDelta::Lines(point(0., 3.)));
    zoom.modifiers.control = true;
    assert!(!takes(&zoom));
}

#[test]
fn a_step_is_gone_in_a_quarter_of_a_second_and_goes_all_the_way() {
    let (mut left, mut done, mut frames) = (90., 0., 0);
    while left != 0. {
        let by = part(left, Duration::from_millis(16));
        (left, done, frames) = (left - by, done + by, frames + 1);
        assert!(frames < 100);
    }
    assert!((done - 90.).abs() < 0.01);
    assert!((10..=17).contains(&frames), "{frames}");
}

#[test]
fn turning_back_is_not_held_up() {
    assert!((joined(80., 30.) - 110.).abs() < f32::EPSILON);
    assert!((joined(80., -30.) + 30.).abs() < f32::EPSILON);
}
