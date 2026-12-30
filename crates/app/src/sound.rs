//! The sounds of Loomis: short ones for what happens in calls and chats, the ringtone, and spoken
//! messages.
mod record;

use std::{
    collections::BTreeSet,
    num::{NonZeroU16, NonZeroU32},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

use rodio::{
    DeviceSinkBuilder, MixerDeviceSink, Source,
    buffer::SamplesBuffer,
    cpal::{
        self, BufferSize,
        traits::{DeviceTrait, HostTrait},
    },
};

pub(crate) use record::{Recorder, Recording};

/// The loudspeaker is given back this long after it was last needed, so that the computer can
/// sleep. Until then a sound is heard at once: opening one takes a good part of a second.
const IDLE: Duration = Duration::from_mins(5);
/// How long most loudspeakers are silent after they were opened. What is played meanwhile is lost,
/// and a click is shorter than that.
const WAKES: Duration = Duration::from_millis(180);
/// What waits in the loudspeaker, in samples at `RATE`: a fiftieth of a second.
const AHEAD: u32 = RATE / 50;
/// Our files are all written like this, by one script.
const RATE: u32 = 48_000;
const HEAD: usize = 44;
/// What rings begins at this part of its loudness and has all of it after `RISE`.
const SOFT: f32 = 0.35;
const RISE: usize = 6 * RATE as usize;
/// The silence before it rings again.
const PAUSE: usize = RATE as usize;
/// Between the ringing tones the caller hears.
const LONG_PAUSE: usize = 3 * RATE as usize;
/// What is stopped fades within this, or it would click.
const FADE: usize = RATE as usize / 50;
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
    Ringtone, "ringtone", "Someone calls you";
    Calling, "calling", "You wait for someone to answer";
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

    /// Its samples at `loud`, from 0 to 1, as a call plays them.
    pub(crate) fn within_a_call(self, loud: f32) -> Vec<i16> {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a cast of a float keeps to the ends"
        )]
        let sample = |sample: f32| (sample * loud * f32::from(i16::MAX)) as i16;
        self.samples().into_iter().map(sample).collect()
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

/// Rings until it is dropped.
#[derive(Debug)]
#[must_use = "it stops when it is dropped"]
pub(crate) struct Ringing {
    over: Arc<AtomicBool>,
}

impl Drop for Ringing {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

/// A spoken message that plays until its end, or until this is dropped.
#[derive(Debug)]
#[must_use = "it stops when it is dropped"]
pub(crate) struct Speaking {
    at: Arc<AtomicUsize>,
    over: Arc<AtomicBool>,
}

impl Speaking {
    /// One that is not heard and stays where it is.
    pub(crate) fn still(from: usize) -> Self {
        Self {
            at: Arc::new(AtomicUsize::new(from)),
            over: Arc::default(),
        }
    }

    /// How many of its samples have been played.
    pub(crate) fn at(&self) -> usize {
        self.at.load(Ordering::Relaxed)
    }

    pub(crate) fn is_over(&self) -> bool {
        self.over.load(Ordering::Relaxed)
    }
}

impl Drop for Speaking {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

enum What {
    /// The loudspeaker is opened, or stays open.
    Ready,
    Once(Sound),
    Rings(Sound, Arc<AtomicBool>),
    Spoken(Spoken),
}

struct Wish {
    what: What,
    way: Way,
}

/// Plays on a thread of its own, which starts with the first sound: opening a loudspeaker can
/// take a while.
#[derive(Default)]
pub(crate) struct Sounds {
    to: Option<Sender<Wish>>,
}

impl Sounds {
    /// Opens the loudspeaker for a sound that may come.
    pub(crate) fn ready(&mut self, way: Way) {
        if way.loud > 0. {
            self.wish(Wish {
                what: What::Ready,
                way,
            });
        }
    }

    pub(crate) fn play(&mut self, sound: Sound, way: Way) {
        if way.loud > 0. {
            self.wish(Wish {
                what: What::Once(sound),
                way,
            });
        }
    }

    /// Plays `sound` again and again, softly at first. None where it is silent.
    pub(crate) fn ring(&mut self, sound: Sound, way: Way) -> Option<Ringing> {
        if way.loud <= 0. {
            return None;
        }
        let over = Arc::new(AtomicBool::new(false));
        self.wish(Wish {
            what: What::Rings(sound, Arc::clone(&over)),
            way,
        });
        Some(Ringing { over })
    }

    /// Plays a spoken message from sample `from` on.
    pub(crate) fn speak(&mut self, samples: Vec<i16>, from: usize, way: Way) -> Speaking {
        let (at, over) = (Arc::new(AtomicUsize::new(from)), Arc::default());
        let spoken = Spoken {
            samples,
            loud: way.loud,
            at: Arc::clone(&at),
            over: Arc::clone(&over),
        };
        self.wish(Wish {
            what: What::Spoken(spoken),
            way,
        });
        Speaking { at, over }
    }

    fn wish(&mut self, wish: Wish) {
        let again = match &self.to {
            Some(to) => to.send(wish).err().map(|unsent| unsent.0),
            None => Some(wish),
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

fn id(device: &cpal::Device) -> Option<String> {
    device.id().map(|id| id.to_string()).ok()
}

/// Whether `device` is the one the voice library calls `wanted`.
fn is_it(device: &cpal::Device, wanted: &str) -> bool {
    // The library writes the sound system's name before the id.
    let id = id(device);
    let id = id.as_deref().and_then(|id| id.split_once(':'));
    id.is_some_and(|(_, id)| id == wanted)
}

/// An open loudspeaker.
struct Speaker {
    sink: MixerDeviceSink,
    wanted: Option<String>,
    /// Which one it is.
    id: Option<String>,
    since: Instant,
    /// It was unplugged, or the computer took it away.
    gone: Arc<AtomicBool>,
}

/// A sound that comes again and again until `over`.
struct Rings {
    samples: Vec<f32>,
    pause: usize,
    loud: f32,
    over: Arc<AtomicBool>,
    at: usize,
    /// How much of the fade is left.
    fade: usize,
}

impl Rings {
    fn new(sound: Sound, loud: f32, over: Arc<AtomicBool>) -> Self {
        Self {
            samples: sound.samples(),
            pause: if sound == Sound::Calling {
                LONG_PAUSE
            } else {
                PAUSE
            },
            loud,
            over,
            at: 0,
            fade: FADE,
        }
    }
}

impl Iterator for Rings {
    type Item = f32;

    #[expect(clippy::cast_precision_loss, reason = "both are below 2^24")]
    fn next(&mut self) -> Option<f32> {
        if self.over.load(Ordering::Relaxed) {
            self.fade = self.fade.checked_sub(1)?;
        }
        let round = self.samples.len() + self.pause;
        let sample = self.samples.get(self.at % round).copied().unwrap_or(0.);
        let risen = self.at.min(RISE) as f32 / RISE as f32;
        self.at += 1;
        let loud = self.loud * SOFT.mul_add(1. - risen, risen);
        Some(sample * loud * (self.fade as f32 / FADE as f32))
    }
}

impl Source for Rings {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> NonZeroU16 {
        NonZeroU16::MIN
    }

    fn sample_rate(&self) -> NonZeroU32 {
        rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

struct Spoken {
    samples: Vec<i16>,
    loud: f32,
    at: Arc<AtomicUsize>,
    over: Arc<AtomicBool>,
}

impl Iterator for Spoken {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.over.load(Ordering::Relaxed) {
            return None;
        }
        let at = self.at.fetch_add(1, Ordering::Relaxed);
        let sample = self.samples.get(at);
        if sample.is_none() {
            self.over.store(true, Ordering::Relaxed);
        }
        sample.map(|sample| f32::from(*sample) / f32::from(i16::MAX) * self.loud)
    }
}

impl Source for Spoken {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> NonZeroU16 {
        NonZeroU16::MIN
    }

    fn sample_rate(&self) -> NonZeroU32 {
        NonZeroU32::new(domain::VOICE_NOTE_RATE).unwrap_or(NonZeroU32::MIN)
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

fn rate() -> NonZeroU32 {
    NonZeroU32::new(RATE).unwrap_or(NonZeroU32::MIN)
}

fn run(from: &Receiver<Wish>) {
    let mut open: Option<Speaker> = None;
    // What goes on for a while, by when it is over.
    let mut lasting: Vec<Arc<AtomicBool>> = Vec::new();
    loop {
        match from.recv_timeout(IDLE) {
            Ok(Wish { what, way }) => {
                open = open.filter(|speaker| speaker.is_still(way.speaker.as_deref()));
                if open.is_none() {
                    open = Speaker::open(way.speaker.as_deref());
                }
                match (what, &open) {
                    (What::Once(sound), Some(speaker)) => speaker.play(sound, way.loud),
                    (What::Rings(sound, over), Some(speaker)) => {
                        lasting.push(Arc::clone(&over));
                        speaker.ring(sound, way.loud, over);
                    }
                    (What::Spoken(spoken), Some(speaker)) => {
                        lasting.push(Arc::clone(&spoken.over));
                        speaker.sink.mixer().add(spoken.delay(speaker.wakes()));
                    }
                    // Without a loudspeaker it is over at once.
                    (What::Spoken(spoken), None) => spoken.over.store(true, Ordering::Relaxed),
                    (What::Ready, _) | (_, None) => {}
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                lasting.retain(|over| !over.load(Ordering::Relaxed));
                open = open.filter(|_| !lasting.is_empty());
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

impl Speaker {
    /// The one that was picked, or else the computer's.
    fn open(wanted: Option<&str>) -> Option<Self> {
        let host = cpal::default_host();
        let picked = wanted.and_then(|id| host.output_devices().ok()?.find(|it| is_it(it, id)));
        let device = picked.or_else(|| host.default_output_device())?;
        let id = id(&device);
        let gone = Arc::new(AtomicBool::new(false));
        let told = Arc::clone(&gone);
        let mut sink = DeviceSinkBuilder::from_device(device)
            .ok()?
            .with_buffer_size(BufferSize::Fixed(AHEAD))
            .with_error_callback(move |_| told.store(true, Ordering::Relaxed))
            .open_stream()
            .ok()?;
        sink.log_on_drop(false);
        Some(Self {
            sink,
            wanted: wanted.map(str::to_owned),
            id,
            since: Instant::now(),
            gone,
        })
    }

    /// Whether it is the right one for `wanted`: also the computer's own changes, when headphones
    /// are plugged in.
    fn is_still(&self, wanted: Option<&str>) -> bool {
        let same = || {
            let now = cpal::default_host().default_output_device();
            self.id == now.as_ref().and_then(id)
        };
        !self.gone.load(Ordering::Relaxed)
            && self.wanted.as_deref() == wanted
            && (wanted.is_some() || same())
    }

    /// How long it is not heard yet.
    fn wakes(&self) -> Duration {
        WAKES.saturating_sub(self.since.elapsed())
    }

    fn play(&self, sound: Sound, loud: f32) {
        let samples = SamplesBuffer::new(NonZeroU16::MIN, rate(), sound.samples());
        let samples = samples.amplify(loud).delay(self.wakes());
        self.sink.mixer().add(samples);
    }

    fn ring(&self, sound: Sound, loud: f32, over: Arc<AtomicBool>) {
        let rings = Rings::new(sound, loud, over).delay(self.wakes());
        self.sink.mixer().add(rings);
    }
}

#[cfg(test)]
mod tests;
