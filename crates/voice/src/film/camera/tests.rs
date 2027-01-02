use livekit::webrtc::prelude::VideoBuffer;

use nokhwa::utils::{CameraFormat, FrameFormat, Resolution};

use super::*;

fn format(wide: u32, high: u32, kind: FrameFormat, rate: u32) -> CameraFormat {
    CameraFormat::new(Resolution::new(wide, high), kind, rate)
}

#[test]
fn a_camera_runs_in_720_and_smooth_if_it_can() {
    use FrameFormat::{MJPEG, NV12, YUYV};
    let usual = [
        format(640, 480, YUYV, 30),
        format(1280, 720, YUYV, 10),
        format(1280, 720, MJPEG, 30),
        format(1920, 1080, MJPEG, 30),
    ];
    assert_eq!(best(&usual), Some(usual[2]), "ten a second is not smooth");
    let good = [usual[2], format(1280, 720, NV12, 30), usual[3]];
    assert_eq!(best(&good), Some(good[1]), "nothing to unpack");
    let small = [format(320, 240, YUYV, 30), format(640, 480, YUYV, 30)];
    assert_eq!(best(&small), Some(small[1]));
    let large = [format(1920, 1080, MJPEG, 30), format(3840, 2160, MJPEG, 30)];
    assert_eq!(best(&large), Some(large[0]), "made smaller here");
    assert_eq!(best(&[format(640, 480, FrameFormat::GRAY, 30)]), None);
    assert_eq!(best(&[]), None);
}

#[test]
fn what_a_camera_sends_becomes_one_kind_of_picture() {
    let size = (4, 2);
    // Two pixels of brightness with one pair of colours between.
    let yuyv: Vec<u8> = [200, 90, 201, 160].repeat(4);
    let frame = unpack(&yuyv, FrameFormat::YUYV, size).unwrap();
    assert_eq!((frame.width(), frame.height()), size);
    let (y, u, v) = frame.data();
    assert_eq!((y[0], y[1], u[0], v[0]), (200, 201, 90, 160));

    let nv12 = [vec![180; 8], [90, 160].repeat(2)].concat();
    let frame = unpack(&nv12, FrameFormat::NV12, size).unwrap();
    let (y, u, v) = frame.data();
    assert_eq!((y[0], u[0], v[0]), (180, 90, 160));

    // Less than a camera promised, and what is no picture.
    for kind in [FrameFormat::YUYV, FrameFormat::NV12, FrameFormat::MJPEG] {
        assert!(unpack(&[1, 2, 3], kind, size).is_none(), "{kind:?}");
    }
}

#[test]
fn a_packed_picture_is_unpacked() {
    let mut jpeg = Vec::new();
    let white = image::RgbImage::from_pixel(16, 16, image::Rgb([255, 255, 255]));
    white
        .write_to(
            &mut std::io::Cursor::new(&mut jpeg),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
    let frame = unpack(&jpeg, FrameFormat::MJPEG, (16, 16)).unwrap();
    assert!(frame.data().0.iter().all(|y| *y > 230));
    assert!(unpack(&jpeg, FrameFormat::MJPEG, (32, 32)).is_none());
}

#[test]
fn a_camera_without_a_picture_is_given_up() {
    let wait = Duration::from_millis(60);
    let (dark, ended) = Feed::new(None);
    limit(&dark, wait);
    let (good, still) = Feed::new(None);
    limit(&good, wait);
    assert!(good.give(I420Buffer::new_black(4, 4)));
    thread::sleep(wait * 5);
    assert_eq!(*ended.borrow(), Some(NotShown::Refused));
    assert!(dark.is_stopped());
    assert_eq!(*still.borrow(), None);
    assert!(!good.is_stopped(), "it has shown something");
}

/// Another program of this computer, which looks at the camera and keeps nothing. `Ok` when it got
/// pictures.
fn other_program(camera: &str, pictures: u32) -> Result<(), String> {
    let input = format!("video={camera}");
    let count = pictures.to_string();
    let said = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-f", "dshow", "-i"])
        .args([&input, "-frames:v", &count, "-f", "null", "-"])
        .output()
        .unwrap();
    let words = String::from_utf8_lossy(&said.stderr).into_owned();
    if said.status.success() && !words.contains("rror") {
        Ok(())
    } else {
        Err(words)
    }
}

fn shows(feed: &Feed, within: Duration) -> bool {
    let start = std::time::Instant::now();
    while feed.size.borrow().is_none() && start.elapsed() < within {
        thread::sleep(Duration::from_millis(20));
    }
    feed.size.borrow().is_some()
}

#[test]
#[ignore = "turns this computer's camera on for a few seconds; keeps no picture"]
fn another_program_can_use_the_camera_too() {
    let name = cameras().first().unwrap().name.clone();
    println!("alone: {:?}", other_program(&name, 5));
    let (ours, ended) = Feed::new(None);
    start(None, &ours);
    let shown = shows(&ours, FIRST_LIMIT);
    println!(
        "ours: {shown} {:?} {:?}",
        *ours.size.borrow(),
        *ended.borrow()
    );
    let meanwhile = other_program(&name, 5);
    println!("while ours runs: {meanwhile:?}");
    let still = !ours.is_stopped();
    ours.stop();
    let stopped = std::time::Instant::now();
    let mut after = other_program(&name, 5);
    while after.is_err() && stopped.elapsed() < Duration::from_secs(15) {
        thread::sleep(Duration::from_millis(300));
        after = other_program(&name, 5);
    }
    println!("after ours: {after:?} within {:?}", stopped.elapsed());

    // The other program had it first.
    let first = thread::spawn(move || other_program(&name, 150));
    thread::sleep(Duration::from_secs(3));
    let (late, why) = Feed::new(None);
    start(None, &late);
    let late_shown = shows(&late, FIRST_LIMIT);
    println!("ours as the second: {late_shown} {:?}", *why.borrow());
    late.stop();
    let first = first.join().unwrap();
    println!("the first: {first:?}");
    assert!(shown && still && late_shown);
    assert_eq!((meanwhile, after, first), (Ok(()), Ok(()), Ok(())));
}
