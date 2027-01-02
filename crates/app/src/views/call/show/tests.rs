use client::AuthError;
use domain::Show;
use voice::{Kind, NotShown};

use super::{ended, refused};

#[test]
fn every_no_says_what_to_do() {
    let full = refused(Show::Screen, &AuthError::Server(409));
    assert!(full.contains("Two people"), "{full}");
    let full = refused(Show::Camera, &AuthError::Server(409));
    assert!(full.starts_with("Camera is full"), "{full}");
    let offline = refused(Show::Camera, &AuthError::Timeout);
    assert!(offline.contains("offline"), "{offline}");
    assert_ne!(
        refused(Show::Screen, &AuthError::Server(403)),
        refused(Show::Camera, &AuthError::Server(403))
    );
}

#[test]
fn a_closed_window_is_not_a_lost_screen() {
    let window = ended(Show::Screen, Some(Kind::Window), NotShown::Gone);
    assert!(window.contains("window is closed"), "{window}");
    let screen = ended(Show::Screen, Some(Kind::Screen), NotShown::Gone);
    assert!(screen.contains("screen is gone"), "{screen}");
}
