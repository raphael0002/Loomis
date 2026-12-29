//! Recording a spoken message with the microphone.
use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, Sender, channel},
    },
    time::Duration,
};

use domain::{VOICE_NOTE_MAX_MS, VOICE_NOTE_RATE};
use rodio::cpal::{
    self, ErrorKind, FromSample, SampleFormat, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

/// Samples of the longest message.
const MOST: usize = (VOICE_NOTE_MAX_MS / 1000 * VOICE_NOTE_RATE) as usize;
const START_LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Recording {
    #[default]
    Starting,
    Runs,
    /// The longest a message can be is recorded.
    Full,
    /// No microphone, or the computer does not let Loomis use it.
    Refused,
}

#[derive(Default)]
struct Heard {
    samples: Vec<i16>,
    state: Recording,
}

/// Records until it is dropped or finished.
pub(crate) struct Recorder {
    heard: Arc<Mutex<Heard>>,
    /// Closing it ends the thread that holds the microphone.
    _runs: Option<Sender<()>>,
}

fn open(heard: &Mutex<Heard>) -> MutexGuard<'_, Heard> {
    heard.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Recorder {
    /// With the microphone the voice library calls `wanted`, or else the computer's.
    pub(crate) fn start(wanted: Option<String>) -> Self {
        let heard: Arc<Mutex<Heard>> = Arc::default();
        let (runs, over) = channel();
        let to = Arc::clone(&heard);
        let started = std::thread::Builder::new()
            .name("recorder".to_owned())
            .spawn(move || {
                if run(wanted.as_deref(), &to, &over).is_none() {
                    open(&to).state = Recording::Refused;
                }
            });
        if started.is_err() {
            open(&heard).state = Recording::Refused;
        }
        Self {
            heard,
            _runs: Some(runs),
        }
    }

    /// One that heard `samples` and no microphone.
    pub(crate) fn played(samples: Vec<i16>) -> Self {
        let state = Recording::Runs;
        Self {
            heard: Arc::new(Mutex::new(Heard { samples, state })),
            _runs: None,
        }
    }

    pub(crate) fn state(&self) -> Recording {
        open(&self.heard).state
    }

    /// How many samples there are, and how loud the last part is, from 0 to 1.
    pub(crate) fn level(&self, part: usize) -> (usize, f32) {
        let heard = open(&self.heard);
        let last = &heard.samples[heard.samples.len().saturating_sub(part)..];
        let most = last.iter().map(|sample| sample.unsigned_abs()).max();
        let level = f32::from(most.unwrap_or(0)) / f32::from(i16::MAX);
        (heard.samples.len(), level.min(1.))
    }

    pub(crate) fn finish(self) -> Vec<i16> {
        std::mem::take(&mut open(&self.heard).samples)
    }
}

/// `None` when the microphone cannot be used.
fn run(wanted: Option<&str>, heard: &Arc<Mutex<Heard>>, over: &Receiver<()>) -> Option<()> {
    let host = cpal::default_host();
    let picked = wanted.and_then(|id| host.input_devices().ok()?.find(|it| super::is_it(it, id)));
    let device = picked.or_else(|| host.default_input_device())?;
    let config = device.default_input_config().ok()?;
    let stream = match config.sample_format() {
        SampleFormat::F32 => listen::<f32>(&device, &config, heard),
        SampleFormat::I16 => listen::<i16>(&device, &config, heard),
        SampleFormat::I32 => listen::<i32>(&device, &config, heard),
        SampleFormat::U16 => listen::<u16>(&device, &config, heard),
        SampleFormat::U8 => listen::<u8>(&device, &config, heard),
        _ => None,
    }?;
    stream.play().ok()?;
    // Whoever records drops the other end.
    let _ = over.recv();
    Some(())
}

fn listen<T>(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    heard: &Arc<Mutex<Heard>>,
) -> Option<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels()).max(1);
    let mut thinner = Thinner::new(config.sample_rate());
    let (to, lost) = (Arc::clone(heard), Arc::clone(heard));
    let stream = device.build_input_stream::<T, _, _>(
        config.config(),
        move |data, _| {
            let mut heard = open(&to);
            if heard.state == Recording::Full {
                return;
            }
            heard.state = Recording::Runs;
            for frame in data.chunks_exact(channels) {
                let sum: f32 = frame.iter().map(|s| f32::from_sample_(*s)).sum();
                #[expect(clippy::cast_precision_loss, reason = "a handful of channels")]
                if let Some(sample) = thinner.take(sum / channels as f32) {
                    heard.samples.push(sample);
                }
            }
            if heard.samples.len() >= MOST {
                heard.samples.truncate(MOST);
                heard.state = Recording::Full;
            }
        },
        move |error| {
            // It goes on after these.
            if matches!(
                error.kind(),
                ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun
            ) {
                return;
            }
            let mut heard = open(&lost);
            // What was said before the microphone went away is still a message.
            heard.state = if heard.samples.is_empty() {
                Recording::Refused
            } else {
                Recording::Full
            };
        },
        Some(START_LIMIT),
    );
    stream.ok()
}

/// Brings samples to [`VOICE_NOTE_RATE`]: each one is the mean of those in its time.
struct Thinner {
    rate: u32,
    /// How far the next sample is, in parts of `rate`.
    waited: u32,
    sum: f32,
    count: u16,
}

impl Thinner {
    const fn new(rate: u32) -> Self {
        Self {
            rate,
            waited: 0,
            sum: 0.,
            count: 0,
        }
    }

    // ponytail: a rate below ours gives a message that is too short; no microphone has one by
    // default. Repeat samples if one does.
    fn take(&mut self, sample: f32) -> Option<i16> {
        self.sum += sample;
        self.count += 1;
        self.waited += VOICE_NOTE_RATE;
        if self.waited < self.rate {
            return None;
        }
        self.waited -= self.rate;
        let mean = self.sum / f32::from(self.count);
        (self.sum, self.count) = (0., 0);
        #[expect(clippy::cast_possible_truncation, reason = "it is between the ends")]
        Some((mean.clamp(-1., 1.) * f32::from(i16::MAX)) as i16)
    }
}

#[cfg(test)]
mod tests;
