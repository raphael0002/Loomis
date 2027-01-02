use uuid::Uuid;

use super::*;

fn recorded(samples: usize) -> PathBuf {
    let path = std::env::temp_dir().join(format!("loomis-voice-{}.pcm", Uuid::now_v7()));
    let one = |at: usize| if at.is_multiple_of(2) { 900i16 } else { -900 };
    let bytes: Vec<u8> = (0..samples).flat_map(|at| one(at).to_le_bytes()).collect();
    fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn a_recording_becomes_a_file_with_its_picture() {
    let raw = recorded(16_000 * 2);
    let voice = made(&raw).unwrap();
    assert!(!raw.exists());
    assert_eq!(voice.voice.ms, 2000);
    assert_eq!(voice.voice.bars.len(), 48);
    assert!(domain::is_voice_note(voice.voice.ms, &voice.voice.bars));
    let file = fs::read(&voice.path).unwrap();
    assert_eq!(voice_note_samples(&file).unwrap().len(), 32_000);
    fs::remove_file(&voice.path).unwrap();
}

#[test]
fn a_slip_of_the_finger_is_not_kept() {
    let raw = recorded(16_000 / 4);
    assert_eq!(made(&raw).unwrap_err(), "Too short: nothing was sent");
    assert!(!raw.exists());
    assert!(!raw.with_extension(MADE).exists());
}

#[test]
fn it_ends_at_five_minutes() {
    let voice = made(&recorded(longest() + 16_000)).unwrap();
    assert_eq!(voice.voice.ms, VOICE_NOTE_MAX_MS);
    fs::remove_file(&voice.path).unwrap();
}

#[test]
fn what_is_gone_is_said() {
    let wrong = made(Path::new("nowhere.pcm")).unwrap_err();
    assert_eq!(
        wrong,
        "“Voice message” was not added: this phone could not keep it."
    );
}
