use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use super::{FADE, HEAD, PAUSE, RATE, Rings, Sound, Sounds, Way};

fn people(ids: impl IntoIterator<Item = u32>) -> BTreeSet<u32> {
    ids.into_iter().collect()
}

#[test]
fn every_sound_is_a_file_the_player_reads() {
    for sound in Sound::ALL {
        let file = sound.file();
        assert_eq!(&file[..4], b"RIFF", "{}", sound.id());
        assert_eq!(&file[HEAD - 8..HEAD - 4], b"data", "{}", sound.id());
        assert_eq!(file[22..24], 1_u16.to_le_bytes(), "one line of sound");
        assert_eq!(file[24..28], RATE.to_le_bytes());
        assert_eq!(file[34..36], 16_u16.to_le_bytes());
        let samples = sound.samples();
        assert_eq!(samples.len() * 2, file.len() - HEAD);
        let loudest = samples.iter().fold(0_f32, |loud, it| loud.max(it.abs()));
        assert!((0.05..=1.).contains(&loudest), "{}: {loudest}", sound.id());
    }
}

#[test]
fn names_are_kept_in_settings_and_so_never_double() {
    let ids: BTreeSet<_> = Sound::ALL.iter().map(|sound| sound.id()).collect();
    assert_eq!(ids.len(), Sound::ALL.len());
}

#[test]
fn people_are_heard_coming_and_leaving_but_not_in_a_large_call() {
    let between = |before, now| Sound::between(&before, &now);
    assert_eq!(between(people([1]), people([1])), None);
    assert_eq!(
        between(people([1]), people([1, 2])),
        Some(Sound::SomeoneJoins)
    );
    assert_eq!(
        between(people([1, 2]), people([1])),
        Some(Sound::SomeoneLeaves)
    );
    assert_eq!(
        between(people([1, 2]), people([1, 3])),
        Some(Sound::SomeoneJoins),
        "one sound for both"
    );
    assert_eq!(between(people(0..8), people(0..9)), None);
    assert_eq!(between(people(0..9), people(0..8)), None);
}

#[test]
fn a_silent_sound_starts_nothing() {
    let mut sounds = Sounds::default();
    let way = Way {
        loud: 0.,
        speaker: None,
    };
    sounds.play(Sound::Mute, way);
    assert!(sounds.to.is_none());
}

/// Plays them all on this computer's loudspeaker, very quietly.
#[test]
#[ignore = "needs a loudspeaker"]
fn the_loudspeaker_opens_and_plays() {
    let mut sounds = Sounds::default();
    for (sound, speaker) in Sound::ALL.iter().zip([None, Some("not there".to_owned())]) {
        sounds.play(
            *sound,
            Way {
                loud: 0.02,
                speaker,
            },
        );
        std::thread::sleep(Duration::from_millis(400));
    }
    let speaker = super::Speaker::open(None).expect("a loudspeaker");
    assert!(!speaker.gone.load(std::sync::atomic::Ordering::Relaxed));
    assert!(speaker.is_still(None), "nothing was plugged in");
    assert!(!speaker.is_still(Some("another")));
    std::thread::sleep(super::WAKES);
    assert_eq!(
        speaker.wakes(),
        Duration::ZERO,
        "the next one is heard at once"
    );
}

#[test]
fn every_sound_begins_at_once_and_ends_quietly() {
    for sound in Sound::ALL {
        let samples = sound.samples();
        let most = samples.iter().fold(0_f32, |most, s| most.max(s.abs()));
        let begins = samples.iter().position(|s| s.abs() > most * 0.3).unwrap();
        assert!(begins < RATE as usize / 200, "{}: {begins}", sound.id());
        assert!(
            samples.last().unwrap().abs() < 0.002,
            "{} clicks",
            sound.id()
        );
    }
}

/// How long a sound takes until its thread has it in the loudspeaker.
#[test]
#[ignore = "needs a loudspeaker"]
fn an_open_loudspeaker_plays_at_once() {
    let begun = std::time::Instant::now();
    let speaker = super::Speaker::open(None).expect("a loudspeaker");
    println!("SOUND opened after {:.0?}", begun.elapsed());
    std::thread::sleep(super::WAKES);
    for _ in 0..5 {
        let begun = std::time::Instant::now();
        assert!(speaker.is_still(None));
        speaker.play(Sound::Mute, 0.02);
        println!("SOUND played after {:.1?}", begun.elapsed());
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[test]
fn a_ringtone_rises_comes_again_and_fades_when_it_is_stopped() {
    let over = Arc::new(AtomicBool::new(false));
    let mut rings = Rings::new(Sound::Ringtone, 1., Arc::clone(&over));
    let round = Sound::Ringtone.samples().len() + PAUSE;
    let loudest = |samples: Vec<f32>| samples.into_iter().fold(0_f32, |most, s| most.max(s.abs()));
    let first = loudest(rings.by_ref().take(round).collect());
    let second = loudest(rings.by_ref().take(round).collect());
    let third = loudest(rings.by_ref().take(round).collect());
    let whole = loudest(Sound::Ringtone.samples());
    assert!(0. < first && first < second, "{first} {second}");
    // It is as loud as it gets in its second round.
    assert!((second - whole).abs() < 1e-3 && (third - whole).abs() < 1e-3);
    over.store(true, Ordering::Relaxed);
    assert_eq!(
        rings.count(),
        FADE,
        "a hundredth of a second or two, no click"
    );
}

#[test]
fn what_rings_stops_when_it_is_dropped() {
    let mut sounds = Sounds::default();
    let way = |loud| Way {
        loud,
        speaker: Some("not there".to_owned()),
    };
    assert!(sounds.ring(Sound::Ringtone, way(0.)).is_none());
    let ringing = sounds.ring(Sound::Ringtone, way(0.0001)).unwrap();
    let over = Arc::clone(&ringing.over);
    assert!(!over.load(Ordering::Relaxed));
    drop(ringing);
    assert!(over.load(Ordering::Relaxed));
}
