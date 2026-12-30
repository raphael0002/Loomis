//! What a shared screen or window plays.
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use futures_util::FutureExt;
#[cfg(windows)]
use livekit::webrtc::sound_capturer::SoundCapturer;
use livekit::webrtc::{audio_frame::AudioFrame, audio_source::native::NativeAudioSource};

#[cfg(windows)]
use super::screen::Kind;
use super::screen::Source;

pub(crate) const RATE: u32 = 48_000;
pub(crate) const CHANNELS: u32 = 2;
/// 10 ms, which is what a call takes at a time.
const PART: u32 = RATE / 100;
#[cfg(windows)]
const WAIT_MS: u32 = 100;
/// Until it is tried again after it ended: a loudspeaker was unplugged.
const AGAIN: Duration = Duration::from_millis(500);

/// Whether this computer can share the sound of a screen or window. Only Windows can so far.
pub fn shares_sound() -> bool {
    #[cfg(windows)]
    return SoundCapturer::is_supported();
    #[cfg(not(windows))]
    false
}

/// Listens until it is dropped.
pub(crate) struct Listening(Arc<AtomicBool>);

impl Drop for Listening {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Gives `to` what `source` plays: the program of a window, or for a screen all programs but
/// Loomis, whose sounds are the voices of the others.
pub(crate) fn start(source: Source, to: NativeAudioSource) -> Listening {
    let over = Arc::new(AtomicBool::new(false));
    let ends = over.clone();
    let thread = thread::Builder::new().name("shared sound".to_owned());
    // Without a thread the pictures go on in silence.
    let _ = thread.spawn(move || {
        while !ends.load(Ordering::Acquire) {
            listen(source, &ends, |part| {
                let part = AudioFrame {
                    data: part.into(),
                    sample_rate: RATE,
                    num_channels: CHANNELS,
                    samples_per_channel: PART,
                };
                // It has no queue and so never waits; what nobody takes is left out.
                let _ = to.capture_frame(&part).now_or_never();
            });
            thread::sleep(AGAIN);
        }
    });
    Listening(over)
}

/// Gives `give` every 10 ms of what `source` plays, until that ends.
#[cfg(windows)]
fn listen(source: Source, ends: &AtomicBool, mut give: impl FnMut(&[i16])) {
    let window = (source.kind == Kind::Window).then_some(source.id);
    let Some(mut capturer) = SoundCapturer::new(window) else {
        return;
    };
    let mut part = [0; (PART * CHANNELS) as usize];
    while !ends.load(Ordering::Acquire) && !capturer.is_over() {
        if capturer.next(&mut part, WAIT_MS) {
            give(&part);
        }
    }
}

#[cfg(not(windows))]
fn listen(_source: Source, _ends: &AtomicBool, _give: impl FnMut(&[i16])) {}

#[cfg(test)]
mod tests;
