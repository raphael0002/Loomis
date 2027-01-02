use super::{Device, Line, Move};

fn devices(ids: &[&str]) -> Vec<Device> {
    let device = |id: &&str| Device {
        id: (*id).to_owned(),
        name: format!("The {id}"),
    };
    ids.iter().map(device).collect()
}

/// A line that `wanted` something among `before` and was given it.
fn settled(wanted: Option<&str>, before: &[&str]) -> Line {
    let mut line = Line::default();
    if let Move::To(id) = line.next(wanted, &devices(before)) {
        line.used = Some(id);
    }
    line
}

#[test]
fn a_chosen_device_is_used_once() {
    let mut line = Line::default();
    let here = devices(&["speakers", "headset"]);
    assert_eq!(
        line.next(Some("headset"), &here),
        Move::To("headset".to_owned())
    );
    line.used = Some("headset".to_owned());
    assert_eq!(line.next(Some("headset"), &here), Move::Stay);
}

#[test]
fn a_device_that_could_not_be_opened_is_tried_again() {
    let mut line = Line::default();
    let here = devices(&["speakers", "headset"]);
    let to = Move::To("headset".to_owned());
    assert_eq!(line.next(Some("headset"), &here), to);
    assert_eq!(line.next(Some("headset"), &here), to);
}

#[test]
fn without_a_choice_the_computer_decides_again_when_a_device_comes_or_goes() {
    let mut line = settled(None, &["speakers"]);
    assert_eq!(line.next(None, &devices(&["speakers"])), Move::Stay);
    let both = devices(&["speakers", "headset"]);
    assert_eq!(line.next(None, &both), Move::Again);
    assert_eq!(line.next(None, &both), Move::Stay);
    assert_eq!(line.next(None, &devices(&["speakers"])), Move::Again);
}

#[test]
fn a_chosen_headset_that_is_pulled_out_gives_way_and_is_taken_up_again() {
    let mut line = settled(Some("headset"), &["speakers", "headset"]);
    let without = devices(&["speakers"]);
    assert_eq!(
        line.next(Some("headset"), &without),
        Move::To("speakers".to_owned())
    );
    line.used = Some("speakers".to_owned());
    assert_eq!(line.next(Some("headset"), &without), Move::Stay);
    assert_eq!(
        line.next(Some("headset"), &devices(&["speakers", "headset"])),
        Move::To("headset".to_owned())
    );
}

#[test]
fn a_saved_device_that_is_not_here_leaves_it_to_the_computer() {
    let mut line = Line::default();
    assert_eq!(
        line.next(Some("headset"), &devices(&["speakers"])),
        Move::Again
    );
    assert_eq!(
        line.next(Some("headset"), &devices(&["speakers"])),
        Move::Stay
    );
}

#[test]
fn the_only_device_is_opened_again_when_it_comes_back() {
    let mut line = settled(Some("headset"), &["headset"]);
    assert_eq!(line.next(Some("headset"), &[]), Move::Stay);
    assert_eq!(
        line.next(Some("headset"), &devices(&["headset"])),
        Move::To("headset".to_owned())
    );
}

#[test]
fn a_line_that_did_not_start_again_is_started_at_every_look() {
    let never = || -> bool { panic!("it must not be started") };
    let mut line = Line::default();
    line.moved(false, false, never);
    line.moved(true, true, never);
    // The new device does not open at once.
    line.moved(true, false, || false);
    line.moved(false, false, || false);
    line.moved(false, false, || true);
    line.moved(false, false, never);
}

#[test]
fn a_new_default_of_the_computer_is_taken_up_unless_a_device_was_chosen() {
    let both = ["speakers", "headset"];
    let mut line = settled(None, &both);
    line.turned();
    assert_eq!(line.next(None, &devices(&both)), Move::Again);
    assert_eq!(line.next(None, &devices(&both)), Move::Stay);

    let mut line = settled(Some("headset"), &both);
    line.turned();
    assert_eq!(line.next(Some("headset"), &devices(&both)), Move::Stay);
}

#[cfg(windows)]
#[test]
fn windows_tells_of_changes_so_that_nobody_has_to_look() {
    use livekit::webrtc::sound_changes::SoundChanges;
    let first = SoundChanges::now().expect("Windows tells");
    let begun = std::time::Instant::now();
    for _ in 0..100 {
        assert_eq!(SoundChanges::now(), Some(first), "nothing was plugged in");
    }
    assert!(begun.elapsed() < std::time::Duration::from_millis(20));
}
