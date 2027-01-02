use std::sync::Arc;

use gpui_kit::{Image, px as raw};

use super::*;

impl Viewer {
    /// As if the server had sent the large copy of the open picture. What it really answers comes
    /// too late then.
    pub(in crate::views::files) fn sent(&mut self, image: Image) {
        let art = Art::Here(Arc::new(image));
        self.art.insert(Key::Screen, (self.drawn, art));
    }
}

fn item(mime: &str, bytes: u64) -> Item {
    Item {
        id: AttachmentId::from_uuid(uuid::Uuid::now_v7()),
        name: "a".into(),
        size: bytes,
        kind: FileKind::of_type(mime),
        mime: mime.to_owned(),
        home: Home::Chat(domain::MessageId::from_uuid(uuid::Uuid::nil())),
        by: None,
        at_ms: None,
        voice: None,
    }
}

fn about(width: u32, height: u32) -> FileDetails {
    FileDetails {
        kind: FileKind::Picture,
        size: 1,
        copies: FileState::Ready,
        words: FileState::Ready,
        width: Some(width),
        height: Some(height),
        pages: None,
        located: false,
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.001
}

#[test]
fn a_picture_fits_its_stage_and_a_small_one_keeps_its_size() {
    assert!(close(fit(size(4000., 1000.), size(1000., 800.)), 0.25));
    assert!(close(fit(size(100., 3200.), size(1000., 800.)), 0.25));
    assert!(close(fit(size(64., 64.), size(1000., 800.)), 1.));
    assert!(close(fit(size(0., 10.), size(1000., 800.)), 1.));
}

#[test]
fn zoom_goes_step_by_step_and_stops_at_its_ends() {
    assert!(close(zoomed(0.42, true), 0.5));
    assert!(close(zoomed(0.42, false), 0.33));
    assert!(close(zoomed(1., true), 1.25));
    assert!(close(zoomed(8., true), 8.));
    assert!(close(zoomed(0.02, false), 0.02));
}

#[test]
fn the_point_under_the_pointer_stays_and_the_picture_never_leaves_the_stage() {
    let at = point(raw(100.), raw(-40.));
    let moved = zoom_at(Point::default(), at, (1., 2.));
    assert_eq!(moved, point(raw(-100.), raw(40.)));
    let room = size(raw(800.), raw(600.));
    let far = point(raw(9999.), raw(-9999.));
    let held = hold(far, size(raw(1000.), raw(500.)), room);
    assert_eq!(held, point(raw(100.), raw(0.)));
}

#[test]
fn the_original_is_only_fetched_when_the_copies_are_too_small_and_it_can_be_drawn() {
    let photo = item("image/jpeg", 9_000_000);
    let large = about(6000, 4000);
    assert_eq!(sharp(900., &photo, Some(&large)), Key::Screen);
    assert_eq!(sharp(2500., &photo, Some(&large)), Key::Large);
    assert_eq!(sharp(6000., &photo, Some(&large)), Key::Whole);
    assert_eq!(
        sharp(6000., &photo, None),
        Key::Large,
        "its size is not known"
    );
    let huge = about(20_000, 1000);
    assert_eq!(sharp(20_000., &photo, Some(&huge)), Key::Large);
    let heavy = item("image/jpeg", DRAWN_MAX_BYTES + 1);
    assert_eq!(sharp(6000., &heavy, Some(&large)), Key::Large);
    // An SVG is a text here and never a picture; a moving picture can hold any number of them.
    assert_eq!(
        sharp(6000., &item("image/svg+xml", 10), Some(&large)),
        Key::Large
    );
    for moving in ["image/gif", "image/webp"] {
        let moving = item(moving, 10);
        assert_eq!(sharp(6000., &moving, Some(&large)), Key::Large);
        assert_eq!(sharp(300., &moving, Some(&about(300, 300))), Key::Screen);
    }
}
