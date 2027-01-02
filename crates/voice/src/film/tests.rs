use livekit::webrtc::video_frame::I420Buffer;
use uuid::Uuid;

use super::*;

fn person(n: u128) -> UserId {
    UserId::from_uuid(Uuid::from_u128(n))
}

const fn screen(who: UserId) -> Film {
    Film {
        who,
        show: Show::Screen,
    }
}

/// White on the left half, black on the right.
fn halves(wide: u32, high: u32) -> I420Buffer {
    let mut buffer = I420Buffer::new_black(wide, high);
    let stride = buffer.strides().0 as usize;
    for row in buffer.data_mut().0.chunks_mut(stride) {
        row[..wide as usize / 2].fill(235);
    }
    buffer
}

fn is_white(picture: &Picture, x: u32, y: u32) -> bool {
    let at = ((y * picture.wide + x) * 4) as usize;
    let pixel = &picture.pixels[at..at + 4];
    assert_eq!(pixel[3], 255, "nothing shines through");
    pixel[..3].iter().all(|part| *part > 200)
}

#[test]
fn a_picture_fits_and_is_never_made_larger() {
    let full = (1920, 1080);
    assert_eq!(fit((1920, 1080), full), (1920, 1080));
    assert_eq!(fit((2560, 1600), full), (1728, 1080));
    assert_eq!(fit((3840, 1080), full), (1920, 540));
    assert_eq!(
        fit((800, 601), full),
        (800, 600),
        "the packing needs even sides"
    );
    assert_eq!(fit((5000, 3), full), (1920, 2));
    assert_eq!(fit((1, 1), full), (2, 2));
}

#[tokio::test]
async fn only_the_newest_picture_waits() {
    let pictures = Pictures::default();
    let (ravi, mara) = (screen(person(1)), screen(person(2)));
    for wide in [2, 4, 6] {
        pictures.put(ravi, Frame::own(I420Buffer::new_black(wide, 2), false));
    }
    pictures.put(mara, Frame::own(I420Buffer::new_black(8, 2), false));
    let came = pictures.next().await;
    let sizes: Vec<_> = came
        .iter()
        .map(|(film, frame)| (*film, frame.picture(None).wide))
        .collect();
    assert_eq!(sizes, [(ravi, 6), (mara, 8)]);

    // Taken once; the next one is waited for.
    let waits = pictures.clone();
    let next = tokio::spawn(async move { waits.next().await.len() });
    tokio::task::yield_now().await;
    assert!(!next.is_finished());
    pictures.put(ravi, Frame::own(I420Buffer::new_black(2, 2), false));
    assert_eq!(next.await.unwrap(), 1);
}

#[test]
fn a_frame_becomes_pixels_and_ones_own_is_mirrored() {
    let seen = Frame::own(halves(64, 32), false).picture(None);
    assert_eq!((seen.wide, seen.high), (64, 32));
    assert_eq!(seen.pixels.len(), 64 * 32 * 4);
    assert!(is_white(&seen, 5, 5) && !is_white(&seen, 60, 5));
    let own = Frame::own(halves(64, 32), true).picture(None);
    assert!(!is_white(&own, 5, 5) && is_white(&own, 60, 5));
}

#[test]
fn a_frame_shrinks_to_where_it_is_shown() {
    let frame = Frame::own(halves(1280, 720), false);
    let small = frame.picture(Some((320, 200)));
    assert_eq!((small.wide, small.high), (320, 180));
    assert!(is_white(&small, 10, 90) && !is_white(&small, 310, 90));
    let large = frame.picture(Some((2000, 2000)));
    assert_eq!((large.wide, large.high), (1280, 720));
}

#[test]
fn a_phone_held_upright_is_seen_upright() {
    use VideoRotation::{VideoRotation90, VideoRotation180, VideoRotation270};
    let seen = |turned, room| Frame::new(Box::new(halves(64, 32)), turned).picture(room);
    let right = seen(VideoRotation90, None);
    assert_eq!((right.wide, right.high), (32, 64));
    assert!(
        is_white(&right, 5, 5) && !is_white(&right, 5, 60),
        "left goes up"
    );
    let over = seen(VideoRotation180, None);
    assert!(!is_white(&over, 5, 5) && is_white(&over, 60, 5));
    let left = seen(VideoRotation270, Some((16, 100)));
    assert_eq!((left.wide, left.high), (16, 32), "it fits as it is seen");
    assert!(!is_white(&left, 3, 3) && is_white(&left, 3, 28));
}

#[test]
fn a_feed_that_was_stopped_takes_nothing_more() {
    let (feed, ended) = Feed::new(None);
    assert!(feed.give(I420Buffer::new_black(4, 4)));
    assert_eq!(*feed.size.borrow(), Some((4, 4)));
    feed.stop();
    assert!(!feed.give(I420Buffer::new_black(4, 4)));
    feed.fail(NotShown::Gone);
    assert!(
        ended.has_changed().is_ok_and(|told| !told),
        "whoever stopped it knows"
    );

    let (feed, ended) = Feed::new(None);
    feed.fail(NotShown::Gone);
    assert_eq!(*ended.borrow(), Some(NotShown::Gone));
    assert!(!feed.give(I420Buffer::new_black(4, 4)));
}
