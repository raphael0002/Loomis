//! Spoken messages: from what the microphone gave to a file on its way, and back to be heard.
use std::{
    fs,
    path::{Path, PathBuf},
};

use client::FilePart;
use domain::{
    AttachmentId, ChannelId, MessageId, VOICE_NOTE_MAX_MS, VOICE_NOTE_MIN_MS, VOICE_NOTE_NAME,
    VOICE_NOTE_RATE, voice_bars, voice_note_ms, voice_note_samples, voice_note_wav,
};
use protocol::VoiceNote;

use super::{
    Desk, Mail, SIGN_IN, done,
    files::{keep, not_added},
};
use crate::{
    message::{Voice, VoiceMade},
    parcels::{Parcel, To},
    writes::may_upload,
};

const NOT_KEPT: &str = "this phone could not keep it";
/// What every recording and nothing else has at the end of its name.
const MADE: &str = "wav";

impl Desk {
    /// Makes the file of what was just recorded: `path` holds bare samples, and goes.
    pub(super) fn finish_voice(&self, id: i64, path: PathBuf) {
        let mail = self.mail.clone();
        self.runtime.spawn_blocking(move || {
            let _ = mail.send(Mail::Answer(id, made(&path).and_then(done)));
        });
    }

    /// Sends a file that `finish_voice` made.
    pub(super) fn send_voice(
        &self,
        id: i64,
        channel: ChannelId,
        thread: Option<MessageId>,
        path: PathBuf,
    ) -> Result<(), String> {
        let to = To::Chat {
            channel,
            thread,
            reply_to: None,
            quiet: false,
        };
        may_upload(&self.live.as_ref().ok_or(SIGN_IN)?.engine, &to)?;
        let mail = self.mail.clone();
        self.runtime.spawn_blocking(move || {
            let samples = fs::read(&path)
                .ok()
                .and_then(|file| voice_note_samples(&file));
            let _ = mail.send(match samples {
                Some(samples) => {
                    let mut parcel = Parcel::new(to, VOICE_NOTE_NAME.to_owned());
                    parcel.voice = Some(VoiceNote {
                        ms: voice_note_ms(samples.len()),
                        bars: voice_bars(&samples),
                    });
                    Mail::File(id, Box::new(parcel), path)
                }
                None => Mail::Answer(id, Err(not_added("Voice message", NOT_KEPT))),
            });
        });
        Ok(())
    }

    /// Replies with where a spoken message lies on this phone.
    pub(super) fn hear_voice(&self, id: i64, file: AttachmentId) -> Result<(), String> {
        let path = self.shown().join(format!("{file}.{MADE}"));
        if path.exists() {
            let _ = self.mail.send(Mail::Answer(id, done(path)));
            return Ok(());
        }
        self.await_file(
            id,
            |live| live.engine.file(file, FilePart::Whole),
            move |seen| {
                if voice_note_samples(&seen.bytes).is_none() {
                    return Err("Loomis cannot play this voice message.".into());
                }
                keep(Ok(seen), &path)
            },
        )
    }
}

/// The file of the samples at `raw`, which lies beside them.
fn made(raw: &Path) -> Result<VoiceMade, String> {
    let bytes = fs::read(raw).map_err(|_| not_added("Voice message", NOT_KEPT));
    // Its samples are in the file from now on, or are not wanted.
    let _ = fs::remove_file(raw);
    let bytes = bytes?;
    let (pairs, _) = bytes.as_chunks::<2>();
    let mut samples: Vec<_> = pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect();
    samples.truncate(longest());
    let ms = voice_note_ms(samples.len());
    if ms < VOICE_NOTE_MIN_MS {
        return Err("Too short: nothing was sent".into());
    }
    let path = raw.with_extension(MADE);
    fs::write(&path, voice_note_wav(&samples)).map_err(|_| not_added("Voice message", NOT_KEPT))?;
    Ok(VoiceMade {
        path: path.to_string_lossy().into_owned(),
        voice: Voice {
            ms,
            bars: voice_bars(&samples),
        },
    })
}

/// In samples.
fn longest() -> usize {
    let samples = u64::from(VOICE_NOTE_MAX_MS) * u64::from(VOICE_NOTE_RATE) / 1000;
    usize::try_from(samples).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests;
