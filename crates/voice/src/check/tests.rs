use std::time::Duration;

use livekit::prelude::LocalAudioTrack;
use tokio::{sync::watch, time::timeout};

use super::{Heard, Line, run};
use crate::{
    Setup,
    tests::{made, on_a_call_thread},
};

const WAIT: Duration = Duration::from_secs(10);

async fn level_of(loud: bool) -> f32 {
    let sound = made(loud);
    let voice = LocalAudioTrack::create_audio_track("check", sound.source());
    let line = timeout(WAIT, Line::open(&voice)).await.unwrap().unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    line.level().await.unwrap()
}

#[test]
fn a_loud_microphone_moves_the_level_and_a_silent_one_does_not() {
    on_a_call_thread(async || {
        let (loud, silent) = (level_of(true).await, level_of(false).await);
        assert!(loud > 0.1, "{loud}");
        assert!(silent < 0.01, "{silent}");
    });
}

#[test]
fn the_test_tells_levels_until_it_is_dropped() {
    on_a_call_thread(async || {
        let (setup, wanted) = watch::channel(Setup::default());
        let (told, mut heard) = watch::channel(Heard::default());
        let running = tokio::spawn(async move { run(wanted, &told, made(true)).await });
        let level = |heard: &Heard| matches!(heard, Heard::Level(level) if *level > 0.1);
        timeout(WAIT, heard.wait_for(level)).await.unwrap().unwrap();
        drop(setup);
        let end = timeout(WAIT, running).await.unwrap().unwrap();
        assert_eq!(end, Heard::Starting);
    });
}
