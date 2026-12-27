//! Voice calls through `LiveKit`, which nothing else in Loomis knows. None of it runs before the
//! first call, or before somebody looks at the microphones.
mod call;
mod check;
mod sound;

use std::{
    io,
    sync::{Mutex, PoisonError},
    thread,
};

use domain::UserId;
use protocol::VoicePass;
use tokio::sync::watch;

pub use check::{Check, Heard};
pub use sound::{Device, Devices, devices};

use sound::Sound;

/// `LiveKit` needs more than the 1 MB that Windows gives the main thread.
const STACK: usize = 16 << 20;

/// Picks one of the two TLS libraries in the program: with two and no choice, the first secure
/// connection ends it.
fn pick_tls() {
    // An error means that one is picked already.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

/// How this person takes part in a call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Setup {
    /// Whether they may speak; without it no microphone is opened.
    pub speak: bool,
    pub muted: bool,
    /// Hears nobody. Nobody hears them either, so that nobody talks to people they cannot hear.
    pub deaf: bool,
    /// The devices to use, by their id; `None` leaves it to the computer.
    pub microphone: Option<String>,
    pub speaker: Option<String>,
}

impl Setup {
    pub fn silent(&self) -> bool {
        !self.speak || self.muted || self.deaf
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub stage: Stage,
    pub microphone: Microphone,
    /// Who speaks at this moment, this person included.
    pub speaking: Vec<UserId>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Joining,
    In,
    /// The connection is lost and `LiveKit` tries to bring it back.
    Reconnecting,
    /// The last one there is.
    Over(End),
}

/// Why a call ended without this person leaving it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// They joined from another device.
    Elsewhere,
    /// The server took them out.
    TakenOut,
    /// The connection was lost and did not come back.
    Lost,
    /// The network lets no call through.
    Blocked,
    /// The call server does not answer, or refused the pass.
    Unreachable,
    /// This computer has no sound.
    NoSound,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Microphone {
    #[default]
    Fine,
    /// None is plugged in.
    Missing,
    /// The computer does not let Loomis use it.
    Refused,
}

/// A call this person is in, or is joining. Dropping it leaves the call.
pub struct Call {
    setup: watch::Sender<Setup>,
    state: watch::Receiver<State>,
}

impl Call {
    pub fn join(pass: VoicePass, setup: Setup) -> Self {
        pick_tls();
        let (setup, wanted) = watch::channel(setup);
        let (told, state) = watch::channel(State::default());
        let call = async move |told: &watch::Sender<State>| {
            let Some(sound) = Sound::open() else {
                return Some(End::NoSound);
            };
            call::run(&pass, wanted, told, sound).await
        };
        let started = on_own_thread("voice", async move || {
            if let Some(end) = call(&told).await {
                told.send_replace(State {
                    stage: Stage::Over(end),
                    ..State::default()
                });
            }
        });
        // A thread that could not start dropped `told`, which reads as a lost call.
        drop(started);
        Self { setup, state }
    }

    pub fn set(&self, setup: Setup) {
        self.setup.send_replace(setup);
    }

    /// Closed without [`Stage::Over`] when the call broke down.
    pub fn watch(&self) -> watch::Receiver<State> {
        self.state.clone()
    }

    /// A call that a test plays: it tells the state, and sees the setup and the leaving.
    #[cfg(feature = "test-support")]
    pub fn played(setup: Setup) -> (Self, watch::Sender<State>, watch::Receiver<Setup>) {
        let (setup, wanted) = watch::channel(setup);
        let (told, state) = watch::channel(State::default());
        (Self { setup, state }, told, wanted)
    }
}

/// Held by the one call or microphone test that has the devices.
static DEVICES: Mutex<()> = Mutex::new(());

/// Runs `work` on a thread and a runtime of its own; both end with it. It waits until the work
/// before it ended: `LiveKit` keeps the devices that were chosen as long as anyone uses them.
fn on_own_thread<F>(name: &str, work: F) -> io::Result<thread::JoinHandle<()>>
where
    F: AsyncFnOnce() + Send + 'static,
{
    let name = name.to_owned();
    let thread = thread::Builder::new().name(name).stack_size(STACK);
    thread.spawn(move || {
        let _devices = DEVICES.lock().unwrap_or_else(PoisonError::into_inner);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_stack_size(STACK)
            .enable_all()
            .build();
        if let Ok(runtime) = runtime {
            runtime.block_on(work());
        }
    })
}

#[cfg(test)]
mod tests;
