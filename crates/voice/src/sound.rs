//! This computer's microphones and loudspeakers, and which of them a call uses.
use std::sync::{Arc, Mutex, PoisonError};

use livekit::{
    PlatformAudio,
    rtc_engine::lk_runtime::LkRuntime,
    webrtc::{
        audio_source::RtcAudioSource,
        peer_connection_factory::native::PeerConnectionFactoryExt as _,
        sound_changes::SoundChanges,
    },
};
use tokio::sync::oneshot;

use crate::Setup;

/// More devices than any computer has: `LiveKit` counts without end where Windows cannot count.
const MOST: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Stays the same when the device is unplugged and comes back.
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Devices {
    pub microphones: Vec<Device>,
    pub speakers: Vec<Device>,
}

/// Looks at what is plugged in, without opening any of it. `None` when the computer has no sound.
pub fn devices() -> oneshot::Receiver<Option<Devices>> {
    let (done, answer) = oneshot::channel();
    // A thread that cannot start drops `done`, which reads as no answer.
    let _ = std::thread::Builder::new()
        .name("voice-devices".to_owned())
        .spawn(move || {
            let found = PlatformAudio::new().ok().map(|audio| list(&audio));
            let _ = done.send(found);
        });
    answer
}

fn list(audio: &PlatformAudio) -> Devices {
    let microphones = audio.recording_devices().take(MOST).map(|device| Device {
        id: device.id.as_str().to_owned(),
        name: device.name,
    });
    let speakers = audio.playout_devices().take(MOST).map(|device| Device {
        id: device.id.as_str().to_owned(),
        name: device.name,
    });
    Devices {
        microphones: microphones.collect(),
        speakers: speakers.collect(),
    }
}

/// What to do about the microphone or the loudspeaker.
#[derive(Debug, PartialEq, Eq)]
enum Move {
    Stay,
    /// Open it again: the computer picks the device then.
    Again,
    To(String),
}

/// The microphone or the loudspeaker of a call.
#[derive(Debug, Default)]
struct Line {
    /// The device it was put on; `None` while the computer decides. `LiveKit` cannot give it back
    /// to the computer within a call.
    used: Option<String>,
    seen: Vec<Device>,
    /// It ran until a move stopped it, and did not start again.
    stopped: bool,
}

impl Line {
    fn next(&mut self, wanted: Option<&str>, now: &[Device]) -> Move {
        let before = std::mem::replace(&mut self.seen, now.to_vec());
        let is_in = |list: &[Device], id: &str| list.iter().any(|device| device.id == id);
        let used = self.used.as_deref();
        let kept = || used.filter(|used| is_in(now, used));
        let to = wanted.filter(|wanted| is_in(now, wanted)).or_else(kept);
        match (to, used, now.first()) {
            (Some(to), ..) if used != Some(to) || !is_in(&before, to) => Move::To(to.to_owned()),
            (None, Some(_), Some(first)) => Move::To(first.id.clone()),
            (None, None, Some(_)) if before != now => Move::Again,
            _ => Move::Stay,
        }
    }

    /// The computer has another default now, which counts where nobody chose a device.
    fn turned(&mut self) {
        if self.used.is_none() {
            self.seen.clear();
        }
    }

    /// Starts it again after a move, now or at a later look: `LiveKit` leaves a line stopped for
    /// good when its new device does not open at once.
    fn moved(&mut self, ran: bool, runs: bool, start: impl FnOnce() -> bool) {
        self.stopped = (ran || self.stopped) && !runs && !start();
    }
}

/// The sound of one call or one microphone test.
pub(crate) enum Sound {
    Devices(Box<Open>),
    /// Made up by a test: no microphone is opened and nothing is played.
    #[cfg(test)]
    Made(livekit::webrtc::audio_source::native::NativeAudioSource),
}

pub(crate) struct Open {
    audio: PlatformAudio,
    runtime: Arc<LkRuntime>,
    /// What was plugged in at the last change. To list it holds up the sound of the call.
    now: Devices,
    changes: Option<SoundChanges>,
    microphone: Line,
    speaker: Line,
}

impl Sound {
    /// `None` when the computer has no sound.
    pub(crate) fn open() -> Option<Self> {
        let audio = PlatformAudio::new().ok()?;
        Some(Self::Devices(Box::new(Open {
            audio,
            runtime: LkRuntime::instance(),
            now: Devices::default(),
            changes: None,
            microphone: Line::default(),
            speaker: Line::default(),
        })))
    }

    /// Goes to the devices that `setup` names, and on when one is unplugged.
    pub(crate) fn follow(&mut self, setup: &Setup) {
        match self {
            Self::Devices(open) => open.follow(setup),
            #[cfg(test)]
            Self::Made(_) => {}
        }
    }

    pub(crate) fn has_microphone(&self) -> bool {
        match self {
            Self::Devices(open) => !open.microphone.seen.is_empty(),
            #[cfg(test)]
            Self::Made(_) => true,
        }
    }

    /// Whether the microphone runs once something asked for it.
    pub(crate) fn records(&self) -> bool {
        match self {
            Self::Devices(open) => open.audio.is_recording_initialized(),
            #[cfg(test)]
            Self::Made(_) => true,
        }
    }

    pub(crate) fn source(&self) -> RtcAudioSource {
        match self {
            Self::Devices(open) => open.audio.rtc_source(),
            #[cfg(test)]
            Self::Made(source) => RtcAudioSource::Native(source.clone()),
        }
    }
}

impl Open {
    fn follow(&mut self, setup: &Setup) {
        // Before the list: what comes while it is made counts at the next look.
        let changes = SoundChanges::now();
        if changes.is_none() || changes != self.changes {
            self.now = list(&self.audio);
        }
        if let (Some(old), Some(new)) = (self.changes, changes) {
            if old.microphone != new.microphone {
                self.microphone.turned();
            }
            if old.speaker != new.speaker {
                self.speaker.turned();
            }
        }
        self.changes = changes;
        let factory = self.runtime.pc_factory();
        let ran = factory.recording_is_initialized();
        match self
            .microphone
            .next(setup.microphone.as_deref(), &self.now.microphones)
        {
            Move::Stay => {}
            Move::Again => {
                if ran {
                    factory.stop_recording();
                }
            }
            Move::To(id) => {
                let mut all = self.audio.recording_devices().take(MOST);
                if let Some(device) = all.find(|device| device.id.as_str() == id)
                    && self.audio.switch_recording_device(&device.id).is_ok()
                {
                    self.microphone.used = Some(id);
                }
            }
        }
        let runs = factory.recording_is_initialized();
        self.microphone.moved(ran, runs, || {
            factory.init_recording() && factory.start_recording()
        });
        let ran = factory.playout_is_initialized();
        match self
            .speaker
            .next(setup.speaker.as_deref(), &self.now.speakers)
        {
            Move::Stay => {}
            Move::Again => {
                if ran {
                    factory.stop_playout();
                }
            }
            Move::To(id) => {
                let mut all = self.audio.playout_devices().take(MOST);
                if let Some(device) = all.find(|device| device.id.as_str() == id)
                    && self.audio.switch_playout_device(&device.id).is_ok()
                {
                    self.speaker.used = Some(id);
                }
            }
        }
        let runs = factory.playout_is_initialized();
        self.speaker.moved(ran, runs, || {
            factory.init_playout() && factory.start_playout()
        });
        if !self.now.speakers.is_empty() {
            // It is tried again at the next look.
            factory.keep_playout(true);
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.runtime.pc_factory().keep_playout(false);
    }
}

/// Plays sounds of Loomis itself within a call, whose echo canceller knows them then. From
/// anywhere else they would go through the microphone to everybody.
#[derive(Clone, Default)]
pub(crate) struct Chimes(Arc<Mutex<Option<Arc<LkRuntime>>>>);

impl Chimes {
    pub(crate) fn turn(&self, on: bool) {
        let runtime = on.then(LkRuntime::instance);
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = runtime;
    }

    /// `false` while the call plays nothing.
    pub(crate) fn play(&self, samples: &[i16]) -> bool {
        let runtime = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        (runtime.as_ref()).is_some_and(|runtime| runtime.pc_factory().play_own_sound(samples))
    }
}

#[cfg(test)]
mod tests;
