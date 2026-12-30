//! Voice calls through `LiveKit`, which nothing else in Loomis knows. None of it runs before the
//! first call, or before somebody looks at the microphones.
mod call;
mod check;
mod film;
mod sound;

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::{Mutex, PoisonError},
    thread,
};

use domain::UserId;
use protocol::VoicePass;
use tokio::sync::watch;

pub use check::{Check, Heard};
pub use film::{
    Film, Frame, NotShown, Picture, Pictures, Preview, Showing, Size,
    camera::cameras,
    screen::{Kind, Offer, Source, Style, offers},
    sound::shares_sound,
};
pub use sound::{Device, Devices, devices};

use sound::{Chimes, Sound};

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
    pub talking: Talking,
    /// Hears nobody. Nobody hears them either, so that nobody talks to people they cannot hear.
    pub deaf: bool,
    /// The devices to use, by their id; `None` leaves it to the computer.
    pub microphone: Option<String>,
    pub speaker: Option<String>,
    /// How loud others are played, in percent of how they send.
    /// At 0 nothing of them is sent here.
    pub volumes: BTreeMap<UserId, u16>,
    /// The same for everybody who is not named.
    pub volume: Option<u16>,
    /// What is watched, and how large. Nothing else is sent here.
    pub watched: BTreeMap<Film, Size>,
    /// Whose shared screens are not heard. Watched or not, all others are.
    pub quiet_screens: BTreeSet<UserId>,
    /// What this person shows. The server has to allow it before it is set.
    pub screen: Option<Share>,
    pub camera: Option<Camera>,
}

/// A screen or window that is shared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Share {
    pub source: Source,
    pub style: Style,
    /// Whether what it plays is heard as well.
    pub sound: bool,
    /// Another number for each time something is shared: what ended before says nothing about it,
    /// also when it is the same screen again.
    pub turn: u32,
}

/// A camera by its id; `None` takes the first one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Camera {
    pub device: Option<String>,
    /// Another number for each time one is turned on.
    pub turn: u32,
}

/// The loudest a person can be made, in percent.
pub const LOUDEST: u16 = 200;

/// When the microphone is heard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Talking {
    #[default]
    Always,
    /// Only while the talk key is held.
    Key { held: bool },
}

impl Setup {
    pub fn silent(&self) -> bool {
        !self.speak
            || self.muted
            || self.deaf
            || matches!(self.talking, Talking::Key { held: false })
    }

    /// Whether the microphone runs although nobody hears it: starting one takes a moment, with
    /// Bluetooth a long one, and a talk key would lose the first word.
    fn ready(&self) -> bool {
        self.speak && !self.muted && !self.deaf && matches!(self.talking, Talking::Key { .. })
    }

    fn volume(&self, person: Option<UserId>) -> u16 {
        let named = person.and_then(|person| self.volumes.get(&person));
        let set = named.copied().or(self.volume);
        set.map_or(100, |volume| volume.min(LOUDEST))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub stage: Stage,
    pub microphone: Microphone,
    /// Who speaks at this moment and how loud, from 1 to 3; this person included.
    pub speaking: BTreeMap<UserId, u8>,
    /// Whose connection is bad, this person included.
    pub weak: BTreeSet<UserId>,
    /// How the way to the call server is, once measured.
    pub connection: Option<Connection>,
    /// What the others show.
    pub shown: BTreeSet<Film>,
    /// Whose shared screens have sound.
    pub loud_screens: BTreeSet<UserId>,
    /// How it stands with what this person shows, and with the turns this is about.
    pub screen: Showing,
    pub screen_turn: u32,
    pub camera: Showing,
    pub camera_turn: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Connection {
    /// Milliseconds there and back.
    pub delay: u16,
    /// Percent of the voices of others that got lost on the way here since the last look.
    pub loss: u8,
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
    pictures: Pictures,
    chimes: Chimes,
}

impl Call {
    pub fn join(pass: VoicePass, setup: Setup) -> Self {
        pick_tls();
        let (setup, wanted) = watch::channel(setup);
        let (told, state) = watch::channel(State::default());
        let pictures = Pictures::default();
        let shown = pictures.clone();
        let chimes = Chimes::default();
        let sounds = chimes.clone();
        let call = async move |told: &watch::Sender<State>| {
            let Some(sound) = Sound::open() else {
                return Some(End::NoSound);
            };
            sounds.turn(true);
            let end = Box::pin(call::run(&pass, wanted, told, sound, shown)).await;
            sounds.turn(false);
            end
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
        Self {
            setup,
            state,
            pictures,
            chimes,
        }
    }

    /// Plays a sound of Loomis itself, 48 kHz and one channel, so that the others do not hear it
    /// through this person's microphone. `false` when the call plays nothing: it has to be played
    /// in another way then.
    pub fn play(&self, samples: &[i16]) -> bool {
        self.chimes.play(samples)
    }

    pub fn set(&self, setup: Setup) {
        self.setup.send_replace(setup);
    }

    /// Closed without [`Stage::Over`] when the call broke down.
    pub fn watch(&self) -> watch::Receiver<State> {
        self.state.clone()
    }

    /// The pictures of what is watched, and of this person's own camera.
    pub fn pictures(&self) -> Pictures {
        self.pictures.clone()
    }

    /// A call that a test plays: it tells the state, and sees the setup and the leaving.
    #[cfg(feature = "test-support")]
    pub fn played(setup: Setup) -> (Self, watch::Sender<State>, watch::Receiver<Setup>) {
        let (setup, wanted) = watch::channel(setup);
        let (told, state) = watch::channel(State::default());
        let pictures = Pictures::default();
        let call = Self {
            setup,
            state,
            pictures,
            chimes: Chimes::default(),
        };
        (call, told, wanted)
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
