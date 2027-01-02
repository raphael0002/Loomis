use std::{sync::Arc, time::SystemTime};

use tokio::runtime::Runtime;
use uuid::Uuid;

use super::*;
use crate::tests::{Ui, app};

#[test]
fn the_mark_comes_together_once_and_then_breathes() {
    let (first, whole) = (pose(0.), pose(TOGETHER));
    let seen = first.tile_alpha.max(first.halves_alpha).max(first.words);
    assert!(seen < 0.001, "{first:?}");
    assert!(first.apart > 0.3);
    assert!(whole.apart.abs() < 0.001 && (whole.tile - 1.).abs() < 0.001);
    let mut before = first;
    for step in 1_u8..=66 {
        let now = pose(f32::from(step) / 100.);
        assert!(
            now.tile >= before.tile && now.apart <= before.apart + 0.001,
            "{now:?}"
        );
        before = now;
    }
    // However long it takes, it never comes apart again, and it starts and ends a breath closed.
    for step in 0_u16..400 {
        let now = pose(TOGETHER + f32::from(step) / 20.);
        assert!((0. ..=0.036).contains(&now.apart), "{now:?}");
    }
    assert!(pose(TOGETHER + BREATH).apart.abs() < 0.001);
}

#[test]
fn every_start_has_a_tip_that_fits() {
    let at = |second: u64| tip(SystemTime::UNIX_EPOCH + Duration::from_secs(second));
    assert_ne!(at(0), at(1));
    assert_eq!(at(0), at(TIPS.len() as u64));
    for tip in TIPS {
        assert!(tip.len() <= 76 && tip.ends_with('.'), "{tip}");
    }
}

#[test]
fn it_gives_way_to_the_sign_in_screen_after_a_second() {
    let runtime = Runtime::new().unwrap();
    let dir = std::env::temp_dir().join(format!("loomis-start-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let store: Arc<keyring_core::CredentialStore> = keyring_core::mock::Store::new().unwrap();
    let server = "http://127.0.0.1:9";
    let handle = runtime.handle().clone();
    let profile = Profile::new("default".into(), dir.clone(), server, store, handle).unwrap();
    let mut app = app();
    let root = app.add_window(|window, cx| Start::new(profile, window, cx));
    let mut ui = Ui::wrap(app, root);
    ui.until("the start", |ui| ui.shows("Status", "Starting Loomis"));
    assert!(ui.shows("Link", "Report a problem"));
    let gone = |ui: &mut Ui<Start>| ui.root.read_with(&ui.app, |start, _| start.gone).unwrap();
    assert!(!gone(&mut ui));
    for _ in 0..200 {
        ui.cx.executor().advance_clock(Duration::from_millis(20));
        ui.cx.run_until_parked();
        if gone(&mut ui) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(gone(&mut ui), "it stays");
    assert!(ui.shows("Button", "Continue with Google"));
    assert!(!ui.shows("Status", "Starting Loomis"));
    std::fs::remove_dir_all(&dir).ok();
}
