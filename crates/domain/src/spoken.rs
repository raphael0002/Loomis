//! Spoken messages: 16-bit samples of one voice, as a WAV file, a picture of its loudness, and a
//! faster way to hear it.

pub const VOICE_NOTE_NAME: &str = "Voice message.wav";
pub const VOICE_NOTE_RATE: u32 = 16_000;
pub const VOICE_NOTE_MAX_MS: u32 = 5 * 60 * 1000;
/// Shorter is a slip of the finger.
pub const VOICE_NOTE_MIN_MS: u32 = 500;
/// Bars in the picture of its loudness, each from 0 to 100.
pub const VOICE_NOTE_BARS: usize = 48;

const HEAD: usize = 44;

/// How long `samples` samples last.
pub fn voice_note_ms(samples: usize) -> u32 {
    let ms = samples as u64 * 1000 / u64::from(VOICE_NOTE_RATE);
    u32::try_from(ms).unwrap_or(u32::MAX)
}

/// Whether a picture and a length can be a spoken message's.
pub fn is_voice_note(ms: u32, bars: &[u8]) -> bool {
    (VOICE_NOTE_MIN_MS..=VOICE_NOTE_MAX_MS).contains(&ms)
        && bars.len() == VOICE_NOTE_BARS
        && bars.iter().all(|bar| *bar <= 100)
}

/// How loud each part of it is, the loudest at 100.
pub fn voice_bars(samples: &[i16]) -> Vec<u8> {
    let mut loud = [0u64; VOICE_NOTE_BARS];
    for (at, bar) in loud.iter_mut().enumerate() {
        let part = samples.len() * at / VOICE_NOTE_BARS..samples.len() * (at + 1) / VOICE_NOTE_BARS;
        let part = &samples[part];
        let sum: u64 = part.iter().map(|s| u64::from(s.unsigned_abs())).sum();
        *bar = sum / (part.len() as u64).max(1);
    }
    let most = loud.iter().copied().max().unwrap_or(0).max(1);
    loud.iter()
        .map(|bar| u8::try_from(bar * 100 / most).unwrap_or(100))
        .collect()
}

/// The file of `samples`.
pub fn voice_note_wav(samples: &[i16]) -> Vec<u8> {
    let size = u32::try_from(samples.len() * 2).unwrap_or(u32::MAX - 36);
    let mut file = Vec::with_capacity(HEAD + samples.len() * 2);
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(36 + size).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16u32.to_le_bytes());
    // Plain samples, one channel.
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&VOICE_NOTE_RATE.to_le_bytes());
    file.extend_from_slice(&(VOICE_NOTE_RATE * 2).to_le_bytes());
    file.extend_from_slice(&2u16.to_le_bytes());
    file.extend_from_slice(&16u16.to_le_bytes());
    file.extend_from_slice(b"data");
    file.extend_from_slice(&size.to_le_bytes());
    for sample in samples {
        file.extend_from_slice(&sample.to_le_bytes());
    }
    file
}

/// The samples of such a file; `None` for any other.
pub fn voice_note_samples(file: &[u8]) -> Option<Vec<i16>> {
    let (head, data) = file.split_at_checked(HEAD)?;
    let plain = voice_note_wav(&[]);
    // Between the two sizes stands how it was recorded.
    if head[..4] != plain[..4] || head[8..40] != plain[8..40] {
        return None;
    }
    let (pairs, _) = data.as_chunks::<2>();
    Some(pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect())
}

/// A piece, what two pieces share, and how far the next one may move to fit, in samples.
const PIECE: usize = 640;
const SHARED: usize = 160;
const LOOSE: usize = 160;

/// `samples` at `percent` of their speed, at least 100, in the same voice.
pub fn voice_hastened(samples: &[i16], percent: usize) -> Vec<i16> {
    if percent <= 100 || samples.len() < PIECE {
        return samples.to_vec();
    }
    let mut out = samples[..PIECE].to_vec();
    let step = (PIECE - SHARED) * percent / 100;
    let mut at = step;
    while let Some(near) = samples.get(at..at + LOOSE + PIECE) {
        let joint = out.len() - SHARED;
        let likeness = |by: &usize| -> i64 {
            let next = &near[*by..*by + SHARED];
            let pairs = out[joint..].iter().zip(next).step_by(2);
            pairs.map(|(a, b)| i64::from(*a) * i64::from(*b)).sum()
        };
        let by = (0..LOOSE).step_by(4).max_by_key(likeness).unwrap_or(0);
        let piece = &near[by..by + PIECE];
        for (share, (last, next)) in (0i32..).zip(out[joint..].iter_mut().zip(piece)) {
            let whole = i32::try_from(SHARED).unwrap_or(1);
            let mixed = (i32::from(*last) * (whole - share) + i32::from(*next) * share) / whole;
            *last = i16::try_from(mixed).unwrap_or(*last);
        }
        out.extend_from_slice(&piece[SHARED..]);
        at += step;
    }
    out
}

#[cfg(test)]
mod tests;
