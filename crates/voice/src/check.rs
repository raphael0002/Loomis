//! The microphone test: how loud this person is, heard by nobody.
use std::time::Duration;

use livekit::{
    prelude::LocalAudioTrack,
    rtc_engine::lk_runtime::LkRuntime,
    webrtc::{
        RtcError,
        ice_candidate::IceCandidate,
        media_stream_track::MediaStreamTrack,
        peer_connection::{AnswerOptions, OfferOptions, PeerConnection, PeerConnectionState},
        peer_connection_factory::RtcConfiguration,
        stats::RtcStats,
    },
};
use tokio::{
    sync::{mpsc, watch},
    time::{MissedTickBehavior, interval, timeout},
};

use crate::{Setup, call::gone, on_own_thread, sound::Sound};

const LOOK: Duration = Duration::from_millis(80);
/// Looks between two looks at the devices.
const DEVICES: u8 = 25;
const START_LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Heard {
    #[default]
    Starting,
    /// From 0, silence, to 1.
    Level(f32),
    /// No microphone is plugged in.
    Missing,
    /// The computer does not let Loomis use it.
    Refused,
}

/// A running test. Dropping it ends the test.
pub struct Check {
    setup: watch::Sender<Setup>,
    heard: watch::Receiver<Heard>,
}

impl Check {
    pub fn start(setup: Setup) -> Self {
        let (setup, wanted) = watch::channel(setup);
        let (told, heard) = watch::channel(Heard::default());
        let started = on_own_thread("voice-check", async move || {
            let sound = Sound::open();
            let end = match sound {
                Some(sound) => run(wanted, &told, sound).await,
                None => Heard::Missing,
            };
            told.send_replace(end);
        });
        // A thread that could not start dropped `told`, which ends the test.
        drop(started);
        Self { setup, heard }
    }

    pub fn set(&self, setup: Setup) {
        self.setup.send_replace(setup);
    }

    pub fn watch(&self) -> watch::Receiver<Heard> {
        self.heard.clone()
    }

    /// A test of the microphone that a test plays.
    #[cfg(feature = "test-support")]
    pub fn played() -> (Self, watch::Sender<Heard>) {
        let (setup, _) = watch::channel(Setup::default());
        let (told, heard) = watch::channel(Heard::default());
        (Self { setup, heard }, told)
    }
}

/// Runs until the other end of `setup` is dropped, or the microphone cannot be used.
async fn run(
    mut setup: watch::Receiver<Setup>,
    told: &watch::Sender<Heard>,
    mut sound: Sound,
) -> Heard {
    sound.follow(&setup.borrow_and_update());
    if !sound.has_microphone() {
        return Heard::Missing;
    }
    let voice = LocalAudioTrack::create_audio_track("check", sound.source());
    let mut left = setup.clone();
    let line = tokio::select! {
        line = timeout(START_LIMIT, Line::open(&voice)) => line,
        () = gone(&mut left) => return Heard::Starting,
    };
    let Ok(Ok(line)) = line else {
        return Heard::Refused;
    };
    let mut look = interval(LOOK);
    look.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut looks = 0;
    loop {
        tokio::select! {
            changed = setup.changed() => {
                if changed.is_err() {
                    return Heard::Starting;
                }
                sound.follow(&setup.borrow_and_update());
            }
            _ = look.tick() => {
                looks += 1;
                if looks == DEVICES {
                    looks = 0;
                    sound.follow(&setup.borrow());
                    if !sound.has_microphone() {
                        return Heard::Missing;
                    }
                    if !sound.records() {
                        return Heard::Refused;
                    }
                }
                if let Some(level) = line.level().await {
                    told.send_replace(Heard::Level(level));
                }
            }
        }
    }
}

/// `LiveKit` measures only a voice that is sent, so the test sends it to itself, within this
/// computer, and does not play it.
pub(crate) struct Line {
    from: PeerConnection,
    to: PeerConnection,
}

impl Line {
    pub(crate) async fn open(voice: &LocalAudioTrack) -> Result<Self, RtcError> {
        let runtime = LkRuntime::instance();
        let factory = runtime.pc_factory();
        let line = Self {
            from: factory.create_peer_connection(RtcConfiguration::default())?,
            to: factory.create_peer_connection(RtcConfiguration::default())?,
        };
        let mut ways_to = ways(&line.from);
        let mut ways_from = ways(&line.to);
        line.to.on_track(Some(Box::new(|event| {
            if let MediaStreamTrack::Audio(voice) = event.track {
                voice.set_enabled(false);
            }
        })));
        let voice = MediaStreamTrack::Audio(voice.rtc_track());
        line.from.add_track(voice, &["check"])?;
        let offer = line.from.create_offer(OfferOptions::default()).await?;
        line.from.set_local_description(offer.clone()).await?;
        line.to.set_remote_description(offer).await?;
        let answer = line.to.create_answer(AnswerOptions::default()).await?;
        line.to.set_local_description(answer.clone()).await?;
        line.from.set_remote_description(answer).await?;
        while line.from.connection_state() != PeerConnectionState::Connected {
            tokio::select! {
                Some(way) = ways_to.recv() => line.to.add_ice_candidate(way).await?,
                Some(way) = ways_from.recv() => line.from.add_ice_candidate(way).await?,
                () = tokio::time::sleep(LOOK) => {}
            }
        }
        Ok(line)
    }

    async fn level(&self) -> Option<f32> {
        let stats = self.from.get_stats().await.ok()?;
        stats.into_iter().find_map(|stat| match stat {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a level is between 0 and 1"
            )]
            RtcStats::MediaSource(source) => Some(source.audio.audio_level as f32),
            _ => None,
        })
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.from.close();
        self.to.close();
    }
}

/// The ways to reach `line`, as it finds them.
fn ways(line: &PeerConnection) -> mpsc::UnboundedReceiver<IceCandidate> {
    let (found, ways) = mpsc::unbounded_channel();
    line.on_ice_candidate(Some(Box::new(move |way| {
        let _ = found.send(way);
    })));
    ways
}

#[cfg(test)]
mod tests;
