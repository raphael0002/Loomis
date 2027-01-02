#![expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::float_arithmetic,
    reason = "a tone is made with a sine"
)]
use super::*;

/// A tone of `hertz` for `ms`.
fn tone(hertz: f32, ms: usize) -> Vec<i16> {
    let rate = VOICE_NOTE_RATE as f32;
    (0..ms * 16)
        .map(|at| ((at as f32 * hertz * std::f32::consts::TAU / rate).sin() * 8000.) as i16)
        .collect()
}

fn crossings(samples: &[i16]) -> usize {
    samples
        .windows(2)
        .filter(|pair| pair[0] < 0 && pair[1] >= 0)
        .count()
}

#[test]
fn a_file_gives_its_samples_back() {
    let samples = tone(200., 700);
    let file = voice_note_wav(&samples);
    assert_eq!(voice_note_samples(&file), Some(samples.clone()));
    assert_eq!(voice_note_ms(samples.len()), 700);
    assert_eq!(voice_note_samples(b"RIFF"), None);
    let mut stereo = file;
    stereo[22] = 2;
    assert_eq!(voice_note_samples(&stereo), None);
}

#[test]
fn the_bars_follow_the_voice() {
    let mut samples = vec![0; 16_000];
    samples.extend(tone(300., 1000));
    let bars = voice_bars(&samples);
    assert!(is_voice_note(2000, &bars));
    assert!(bars[..24].iter().all(|bar| *bar == 0));
    assert!(bars[24..].iter().all(|bar| *bar > 80));
    assert!(is_voice_note(500, &voice_bars(&[])), "silence has bars too");
    assert!(!is_voice_note(VOICE_NOTE_MAX_MS + 1, &bars));
    assert!(!is_voice_note(2000, &bars[1..]));
}

#[test]
fn faster_is_shorter_and_as_high() {
    let samples = tone(220., 2000);
    for (percent, ms) in [(150, 1333), (200, 1000)] {
        let fast = voice_hastened(&samples, percent);
        let is = voice_note_ms(fast.len());
        assert!(is.abs_diff(ms) < 90, "{is} ms at {percent} %");
        let hertz = crossings(&fast) * 1000 / is as usize;
        assert!(hertz.abs_diff(220) < 12, "{hertz} Hz at {percent} %");
    }
    assert_eq!(voice_hastened(&samples, 100), samples);
}
