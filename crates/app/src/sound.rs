//! The sounds of Loomis: short ones for what happens in calls and chats, and the ringtone.
use std::{
    collections::BTreeSet,
    num::{NonZeroU16, NonZeroU32},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::Duration,
};

use rodio::{
    DeviceSinkBuilder, MixerDeviceSink, Source,
    buffer::SamplesBuffer,
    cpal::{
        self,
        traits::{DeviceTrait, HostTrait},
    },
};

/// The loudspeaker is given back this long after the last sound, so that the computer can sleep.
const IDLE: Duration = Duration::from_secs(10);
/// Our files are all written like this, by one script.
const RATE: u32 = 24_000;
const HEAD: usize = 44;
/// In a call with more people than this, nobody is heard coming or leaving.
const MANY: usize = 8;

macro_rules! sounds {
    ($($name:ident, $file:literal, $text:literal;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub(crate) enum Sound { $($name),* }

        impl Sound {
            pub(crate) const ALL: &[Self] = &[$(Self::$name),*];

            /// What it is kept under in the settings.
            pub(crate) const fn id(self) -> &'static str {
                match self { $(Self::$name => $file),* }
            }

            /// When it is heard, as the settings say it.
            pub(crate) const fn text(self) -> &'static str {
                match self { $(Self::$name => $text),* }
            }

            const fn file(self) -> &'static [u8] {
                match self {
                    $(Self::$name => include_bytes!(concat!("../assets/sounds/", $file, ".wav"))),*
                }
            }
        }
    };
}

sounds! {
    Join, "join", "You join a call";
    Leave, "leave", "You leave a call";
    SomeoneJoins, "someone-joins", "Someone joins your call";
    SomeoneLeaves, "someone-leaves", "Someone leaves your call";
    Mute, "mute", "Your microphone is turned off";
    Unmute, "unmute", "Your microphone is turned on";
    DeafOn, "sound-off", "You turn the sound off";
    DeafOff, "sound-on", "You turn the sound on";
    Talk, "talk", "You press the talk key";
    TalkEnd, "talk-end", "You let go of the talk key";
    Lost, "lost", "The connection is lost";
    Moved, "moved", "A moderator moves, mutes or disconnects you";
    Message, "message", "A new message or notice";
    Mention, "mention", "Someone mentions you";
}

impl Sound {
    /// Whether it belongs to calls, and is only heard in one.
    pub(crate) const fn of_calls(self) -> bool {
        !matches!(self, Self::Message | Self::Mention)
    }

    fn samples(self) -> Vec<f32> {
        let data = self.file().get(HEAD..).unwrap_or_default();
        let pairs = data.as_chunks::<2>().0.iter();
        pairs
            .map(|pair| f32::from(i16::from_le_bytes(*pair)) / f32::from(i16::MAX))
            .collect()
    }

    /// The sound of a call whose people were `before` and are `now`. None in a large call, where
    /// it would never stop.
    pub(crate) fn between<T: Ord>(before: &BTreeSet<T>, now: &BTreeSet<T>) -> Option<Self> {
        let came = now.difference(before).count();
        let left = before.difference(now).count();
        match (came, left) {
            _ if before.len().max(now.len()) > MANY => None,
            (0, 0) => None,
            (0, _) => Some(Self::SomeoneLeaves),
            _ => Some(Self::SomeoneJoins),
        }
    }
}

/// How it is played: loudness from 0 to 1, and the loudspeaker, `None` for the computer's.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Way {
    pub(crate) loud: f32,
    pub(crate) speaker: Option<String>,
}

/// Plays on a thread of its own, which starts with the first sound: opening a loudspeaker can
/// take a while.
#[derive(Default)]
pub(crate) struct Sounds {
    to: Option<Sender<(Sound, Way)>>,
}

impl Sounds {
    pub(crate) fn play(&mut self, sound: Sound, way: Way) {
        if way.loud <= 0. {
            return;
        }
        let again = match &self.to {
            Some(to) => to.send((sound, way)).err().map(|unsent| unsent.0),
            None => Some((sound, way)),
        };
        // No thread yet, or it ended: a new one. Without one this stays silent.
        if let Some(again) = again {
            let (to, from) = channel();
            let started = std::thread::Builder::new()
                .name("sounds".to_owned())
                .spawn(move || run(&from));
            self.to = started.ok().and_then(|_| to.send(again).ok().map(|()| to));
        }
    }
}

/// An open loudspeaker.
struct Speaker {
    sink: MixerDeviceSink,
    wanted: Option<String>,
    /// It was unplugged, or the computer took it away.
    gone: Arc<AtomicBool>,
}

fn run(from: &Receiver<(Sound, Way)>) {
    let mut open: Option<Speaker> = None;
    loop {
        match from.recv_timeout(IDLE) {
            Ok((sound, way)) => {
                open = open.filter(|speaker| {
                    speaker.wanted == way.speaker && !speaker.gone.load(Ordering::Relaxed)
                });
                if open.is_none() {
                    open = Speaker::open(way.speaker.as_deref());
                }
                if let Some(speaker) = &open {
                    speaker.play(sound, way.loud);
                }
            }
            Err(RecvTimeoutError::Timeout) => open = None,
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

impl Speaker {
    /// The one that was picked, or else the computer's.
    fn open(wanted: Option<&str>) -> Option<Self> {
        let host = cpal::default_host();
        // The library writes the sound system's name before the id.
        let is_it = |device: &cpal::Device| {
            let id = device.id().map(|id| id.to_string()).ok();
            let id = id.as_deref().and_then(|id| id.split_once(':'));
            id.is_some_and(|(_, id)| Some(id) == wanted)
        };
        let picked = wanted.and_then(|_| host.output_devices().ok()?.find(is_it));
        let device = picked.or_else(|| host.default_output_device())?;
        let gone = Arc::new(AtomicBool::new(false));
        let told = Arc::clone(&gone);
        let mut sink = DeviceSinkBuilder::from_device(device)
            .ok()?
            .with_error_callback(move |_| told.store(true, Ordering::Relaxed))
            .open_stream()
            .ok()?;
        sink.log_on_drop(false);
        Some(Self {
            sink,
            wanted: wanted.map(str::to_owned),
            gone,
        })
    }

    fn play(&self, sound: Sound, loud: f32) {
        let rate = NonZeroU32::new(RATE).unwrap_or(NonZeroU32::MIN);
        let samples = SamplesBuffer::new(NonZeroU16::MIN, rate, sound.samples());
        self.sink.mixer().add(samples.amplify(loud));
    }
}

#[cfg(test)]
mod tests;
