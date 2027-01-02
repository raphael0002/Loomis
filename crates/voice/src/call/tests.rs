use std::{
    io::Write as _,
    time::{Duration, Instant},
};

use domain::UserId;
use livekit::{
    DisconnectReason,
    prelude::{RemoteTrack, TrackSid},
    webrtc::stats::RtcStats,
};
use protocol::VoicePass;
use tokio::{sync::watch, task::JoinHandle, time::timeout};

use super::{
    Events, LOOK, Lost, Missing, PATIENCE, Shows, Stopped, Talk, connect, end, loudness, run,
};
use crate::{
    End, Pictures, Setup, Stage, State, Talking,
    sound::Sound,
    tests::{Server, made, on_a_call_thread, pass, somebody, tone},
};

mod film;

const WAIT: Duration = Duration::from_secs(15);

fn sid(name: &str) -> TrackSid {
    format!("TR_{name}").try_into().unwrap()
}

#[test]
fn each_reason_has_its_end() {
    assert_eq!(end(DisconnectReason::DuplicateIdentity), End::Elsewhere);
    assert_eq!(end(DisconnectReason::ParticipantRemoved), End::TakenOut);
    assert_eq!(end(DisconnectReason::RoomDeleted), End::TakenOut);
    assert_eq!(end(DisconnectReason::ServerShutdown), End::Lost);
    assert_eq!(end(DisconnectReason::SignalClose), End::Lost);
}

#[test]
fn a_voice_that_does_not_arrive_is_asked_for_again_and_again() {
    let mut missing = Missing::default();
    for _ in 0..2 {
        for _ in 0..PATIENCE {
            assert_eq!(missing.next(sid("a"), false), None);
        }
        assert_eq!(missing.next(sid("a"), false), Some(false));
        assert_eq!(missing.next(sid("a"), false), Some(true));
    }
}

#[test]
fn a_voice_that_arrives_late_is_left_alone() {
    let mut missing = Missing::default();
    for _ in 0..PATIENCE {
        assert_eq!(missing.next(sid("a"), false), None);
    }
    assert_eq!(missing.next(sid("a"), true), None);
    assert_eq!(missing.next(sid("a"), false), None);
    assert_eq!(missing.next(sid("b"), false), None);
}

#[test]
fn a_microphone_that_is_off_while_muted_is_not_refused() {
    let mut stopped = Stopped::default();
    for _ in 0..20 {
        assert!(!stopped.look(false, false), "muted: it does not run");
    }
    // Speaking again: it takes a moment until it runs.
    assert!(!stopped.look(true, false));
    assert!(!stopped.look(true, true));
    let looks = [(); 4].map(|()| stopped.look(true, false));
    assert_eq!(
        looks,
        [false, false, true, true],
        "it should run and does not"
    );
    assert!(!stopped.look(true, true), "allowed again");
}

#[test]
fn loss_counts_since_the_last_look() {
    let mut lost = Lost::default();
    assert_eq!(lost.look(0, 0), 0);
    assert_eq!(lost.look(90, 10), 10);
    assert_eq!(lost.look(190, 10), 0, "what was lost before is over");
    assert_eq!(lost.look(190, 20), 100, "nothing came any more");
    assert_eq!(
        lost.look(40, 2),
        0,
        "somebody left and took their numbers along"
    );
    assert_eq!(lost.look(70, 12), 25);
}

#[test]
fn loudness_has_three_steps() {
    let steps = [0., 0.049, 0.05, 0.19, 0.2, 1.].map(loudness);
    assert_eq!(steps, [1, 1, 2, 2, 3, 3]);
}

fn no_films() -> Shows {
    Shows::new(Pictures::default()).0
}

fn speaks() -> Setup {
    Setup {
        speak: true,
        ..Setup::default()
    }
}

/// Somebody in a call, with a tone for a voice.
struct Person {
    setup: watch::Sender<Setup>,
    state: watch::Receiver<State>,
    call: JoinHandle<Option<End>>,
}

impl Person {
    fn join(who: UserId, room: &str, setup: Setup) -> Self {
        let pass = pass(who, room);
        let (setup, wanted) = watch::channel(setup);
        let (told, state) = watch::channel(State::default());
        let call = tokio::spawn(async move {
            Box::pin(run(&pass, wanted, &told, made(true), Pictures::default())).await
        });
        Self { setup, state, call }
    }

    async fn until(&mut self, what: &str, is: impl FnMut(&State) -> bool) {
        let state = self.state.clone();
        let done = timeout(WAIT, self.state.wait_for(is)).await.is_ok();
        assert!(done, "waiting for {what}: {:?}", state.borrow());
    }
}

#[test]
#[ignore = "needs the LiveKit of the trial"]
fn a_real_call() {
    on_a_call_thread(async || {
        let mut server = Server::start().await;
        let (one, two) = (somebody(), somebody());
        let mut ada = Person::join(one, "real", speaks());
        let muted = Setup {
            muted: true,
            ..speaks()
        };
        let mut ben = Person::join(two, "real", muted);
        ada.until("Ada in", |state| state.stage == Stage::In).await;
        ben.until("Ben in", |state| state.stage == Stage::In).await;
        ben.until("Ada speaking", |state| state.speaking.contains_key(&one))
            .await;
        assert!(
            !ada.state.borrow().speaking.contains_key(&two),
            "Ben is muted"
        );

        ben.setup.send_replace(speaks());
        ada.until("Ben speaking", |state| state.speaking.contains_key(&two))
            .await;
        let deaf = Setup {
            deaf: true,
            ..speaks()
        };
        ben.setup.send_replace(deaf);
        ada.until("Ben quiet, as his sound is off", |state| {
            !state.speaking.contains_key(&two)
        })
        .await;

        // Ben again, from a second device.
        let mut second = Person::join(two, "real", speaks());
        second.until("in", |state| state.stage == Stage::In).await;
        let end = timeout(WAIT, ben.call).await.unwrap().unwrap();
        assert_eq!(end, Some(End::Elsewhere));

        // Leaving is dropping the setup.
        drop(second.setup);
        let end = timeout(WAIT, second.call).await.unwrap().unwrap();
        assert_eq!(end, None);
        ada.until("Ben gone", |state| !state.speaking.contains_key(&two))
            .await;

        server.stop();
        ada.until("a lost connection", |state| {
            state.stage == Stage::Reconnecting
        })
        .await;
        let _back = Server::start().await;
        ada.until("Ada back", |state| state.stage == Stage::In)
            .await;
    });
}

#[test]
#[ignore = "takes up to 20 s"]
fn no_server_is_an_error_and_not_a_wait_without_end() {
    on_a_call_thread(async || {
        let mut pass = pass(somebody(), "nowhere");
        pass.url = "ws://127.0.0.1:9".to_owned();
        let (_setup, wanted) = watch::channel(speaks());
        let (told, _state) = watch::channel(State::default());
        let begun = Instant::now();
        let end = Box::pin(run(&pass, wanted, &told, made(false), Pictures::default())).await;
        assert!(matches!(end, Some(End::Unreachable | End::Blocked)));
        assert!(begun.elapsed() < Duration::from_secs(21));
    });
}

/// Whether sound arrives from everyone else, not only a track.
async fn hears(talk: &Talk<'_>) -> bool {
    let voices = talk.voices();
    for (_, voice) in &voices {
        let Some(RemoteTrack::Audio(track)) = voice.track() else {
            return false;
        };
        let stats = track.get_stats().await.unwrap_or_default();
        let loud = stats.iter().any(|stat| match stat {
            RtcStats::InboundRtp(stat) => stat.inbound.audio_level > 0.05,
            _ => false,
        });
        if !loud {
            return false;
        }
    }
    !voices.is_empty()
}

/// Joins two people at the same moment; how many milliseconds passed until both heard the other,
/// with the looks that a call takes.
async fn both_hear(room: &str) -> u128 {
    let (_setup, wanted) = watch::channel(speaks());
    let (told, _state) = watch::channel(State::default());
    let (one, two) = (pass(somebody(), room), pass(somebody(), room));
    let begun = Instant::now();
    let (one, two) = tokio::join!(
        Talk::join(&one, wanted.clone(), &told, made(true), no_films()),
        Talk::join(&two, wanted.clone(), &told, made(true), no_films()),
    );
    let ((mut one, _a), (mut two, _b)) = (one.ok().unwrap(), two.ok().unwrap());
    let mut look = Instant::now();
    while !(hears(&one).await && hears(&two).await) {
        assert!(begun.elapsed() < Duration::from_secs(40), "{room}");
        tokio::time::sleep(Duration::from_millis(20)).await;
        if look.elapsed() > LOOK {
            look = Instant::now();
            one.look().await;
            two.look().await;
        }
    }
    let took = begun.elapsed().as_millis();
    one.room.close().await.unwrap();
    two.room.close().await.unwrap();
    took
}

/// How long a voice waits at the other end, in milliseconds.
async fn waits(talk: &Talk<'_>) -> f64 {
    let (_, voice) = talk.voices().swap_remove(0);
    let Some(RemoteTrack::Audio(track)) = voice.track() else {
        panic!("no voice");
    };
    let stats = track.get_stats().await.unwrap();
    let waited = stats.iter().find_map(|stat| match stat {
        RtcStats::InboundRtp(stat) => {
            let heard = u32::try_from(stat.inbound.jitter_buffer_emitted_count).unwrap();
            Some(stat.inbound.jitter_buffer_delay / f64::from(heard))
        }
        _ => None,
    });
    waited.unwrap() * 1_000.0
}

/// Run with `LOOMIS_FILM_LEAST=100 LOOMIS_FILM_MOST=400`, as the server asks for.
#[test]
#[ignore = "needs the LiveKit of the trial"]
fn a_voice_does_not_wait_like_a_picture() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let (_setup, wanted) = watch::channel(speaks());
        let (told, _state) = watch::channel(State::default());
        let (one, two) = (pass(somebody(), "waits"), pass(somebody(), "waits"));
        let (one, two) = tokio::join!(
            Talk::join(&one, wanted.clone(), &told, made(true), no_films()),
            Talk::join(&two, wanted.clone(), &told, made(true), no_films()),
        );
        let ((one, _a), (two, _b)) = (one.ok().unwrap(), two.ok().unwrap());
        tokio::time::sleep(Duration::from_secs(8)).await;
        assert!(hears(&one).await && hears(&two).await);
        let late = waits(&one).await;
        println!("TRY a voice waits {late:.0} ms");
        assert!(late < 90.0);
        one.room.close().await.unwrap();
        two.room.close().await.unwrap();
    });
}

/// How often a voice is late, shown with `--nocapture`; it has to come in the end.
#[test]
#[ignore = "needs the LiveKit of the trial"]
fn two_people_who_join_at_once_hear_each_other() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let (mut late, mut all) = (Vec::new(), Vec::new());
        for round in 0..48 {
            let took = Box::pin(both_hear(&format!("together-{round}"))).await;
            all.push(took);
            if took > 2_000 {
                late.push(took);
            }
        }
        all.sort_unstable();
        let line = format!("late, of 48: {late:?} ms; median {} ms\n", all[24]);
        std::io::stderr().write_all(line.as_bytes()).unwrap();
    });
}

#[test]
#[ignore = "needs the LiveKit of the trial"]
fn a_voice_that_got_lost_is_brought_back() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let (_setup, wanted) = watch::channel(speaks());
        let (told, _state) = watch::channel(State::default());
        let (one, two) = (pass(somebody(), "lost"), pass(somebody(), "lost"));
        let (mut one, _a) = Talk::join(&one, wanted.clone(), &told, made(true), no_films())
            .await
            .ok()
            .unwrap();
        let (_two, _b) = Talk::join(&two, wanted, &told, made(true), no_films())
            .await
            .ok()
            .unwrap();
        let begun = Instant::now();
        while !hears(&one).await {
            assert!(begun.elapsed() < WAIT, "not heard at first");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        for (_, voice) in one.voices() {
            voice.set_subscribed(false);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!hears(&one).await, "still heard");
        for _ in 0..=PATIENCE + 1 {
            one.look().await;
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let begun = Instant::now();
        while !hears(&one).await {
            assert!(begun.elapsed() < WAIT, "not brought back");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
}

/// For a try by hand, beside `a_robot_is_in_the_call` of the app: a tone that comes and goes in
/// the call whose pass is in `LOOMIS_TRY`.
#[test]
#[ignore = "part of a try by hand"]
fn a_robot_speaks() {
    on_a_call_thread(async || {
        let folder = std::path::PathBuf::from(std::env::var("LOOMIS_TRY").unwrap());
        let seconds: u64 = std::env::var("LOOMIS_TRY_SECONDS")
            .unwrap()
            .parse()
            .unwrap();
        let text = std::fs::read_to_string(folder.join("pass")).unwrap();
        let (url, pass) = text.trim().split_once('\n').unwrap();
        let pass = protocol::VoicePass {
            url: url.to_owned(),
            pass: protocol::Secret::new(pass.to_owned()),
        };
        let (setup, wanted) = watch::channel(speaks());
        let (told, mut state) = watch::channel(State::default());
        let call = tokio::spawn(async move {
            Box::pin(run(&pass, wanted, &told, tone(1_500.), Pictures::default())).await
        });
        let is_in = state.wait_for(|state| state.stage == Stage::In);
        timeout(WAIT, is_in).await.unwrap().unwrap();
        let end = Instant::now() + Duration::from_secs(seconds);
        let mut muted = false;
        while Instant::now() < end {
            tokio::time::sleep(Duration::from_secs(4)).await;
            muted = !muted;
            setup.send_replace(Setup { muted, ..speaks() });
        }
        drop(setup);
        call.await.unwrap();
    });
}

/// How much of the voices was played within a second.
async fn played(talk: &Talk<'_>) -> f64 {
    let energy = async || {
        let stats = talk.room.get_stats().await.unwrap();
        let all = stats.subscriber_stats.iter().chain(&stats.publisher_stats);
        all.filter_map(|stat| match stat {
            RtcStats::InboundRtp(voice) => Some(voice.inbound.total_audio_energy),
            _ => None,
        })
        .sum::<f64>()
    };
    let before = energy().await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    (energy().await - before).sqrt()
}

/// Plays on the real loudspeakers, almost silent.
#[test]
#[ignore = "needs the LiveKit of the trial and loudspeakers"]
fn one_person_is_made_louder_and_softer() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let quiet = Setup {
            speak: false,
            ..speaks()
        };
        let (setup, wanted) = watch::channel(quiet.clone());
        let (_other, loud) = watch::channel(speaks());
        let (told, _state) = watch::channel(State::default());
        let speaker = somebody();
        let (ear, mouth) = (pass(somebody(), "volume"), pass(speaker, "volume"));
        let sound = Sound::open().unwrap();
        let (mut ear, mut events) = Talk::join(&ear, wanted, &told, sound, no_films())
            .await
            .ok()
            .unwrap();
        let (_mouth, _events) = Talk::join(&mouth, loud, &told, tone(300.), no_films())
            .await
            .ok()
            .unwrap();
        let begun = Instant::now();
        while !ear
            .voices()
            .iter()
            .any(|(_, voice)| voice.track().is_some())
        {
            assert!(begun.elapsed() < WAIT, "no voice comes");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        while let Ok(event) = events.try_recv() {
            assert!(ear.hear(event).is_none());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        let whole = played(&ear).await;
        assert!(whole > 0., "nothing is played");
        for percent in [50_u16, 200, 0, 100, 900] {
            setup.send_replace(Setup {
                volumes: [(speaker, percent)].into(),
                ..quiet.clone()
            });
            ear.apply().await;
            // The look that comes every two seconds must not set it back.
            ear.look().await;
            tokio::time::sleep(Duration::from_millis(700)).await;
            let heard = played(&ear).await / whole;
            let right = f64::from(percent.min(200)) / 100.;
            assert!((heard - right).abs() < 0.1, "{percent} %: {heard:.2}");
        }
    });
}

/// Opens the real microphone and keeps nothing of it.
#[test]
#[ignore = "needs the LiveKit of the trial and a microphone"]
fn a_talk_key_keeps_the_microphone_ready() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let with = |held| Setup {
            talking: Talking::Key { held },
            ..speaks()
        };
        let (setup, wanted) = watch::channel(with(false));
        let (told, _state) = watch::channel(State::default());
        let pass = pass(somebody(), "key");
        let sound = Sound::open().unwrap();
        let (mut talk, _events) = Talk::join(&pass, wanted, &told, sound, no_films())
            .await
            .ok()
            .unwrap();
        let sent = async |talk: &Talk<'_>| {
            let stats = talk.voice.as_ref().unwrap().get_stats().await.unwrap();
            let sent = stats.iter().find_map(|stat| match stat {
                RtcStats::OutboundRtp(out) => Some((out.sent.packets_sent, out.sent.bytes_sent)),
                _ => None,
            });
            sent.unwrap_or((0, 0))
        };
        for _ in 0..5 {
            setup.send_replace(with(false));
            talk.apply().await;
            tokio::time::sleep(Duration::from_secs(2)).await;
            let before = sent(&talk).await;
            tokio::time::sleep(Duration::from_secs(1)).await;
            let after = sent(&talk).await;
            let (packets, bytes) = (after.0 - before.0, after.1 - before.1);
            // Speech is 4,000 bytes; silence a few now and then, so that the line stays open.
            assert!(
                packets < 10 && bytes < 400,
                "{packets} packets, {bytes} bytes"
            );
            assert!(talk.sound.records(), "the microphone has to be ready");
            let begun = Instant::now();
            setup.send_replace(with(true));
            talk.apply().await;
            let took = begun.elapsed();
            // The devices are looked at too, once the microphone is on.
            assert!(took < Duration::from_millis(150), "{took:?}");
            assert!(!talk.voice.as_ref().unwrap().is_muted());
            assert!(talk.sound.records());
        }
        setup.send_replace(speaks());
        talk.apply().await;
        assert!(talk.ready.is_none());
        // The mute button stops it, so that the computer's sign for a used microphone goes off.
        setup.send_replace(Setup {
            muted: true,
            ..with(true)
        });
        talk.apply().await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(!talk.sound.records());
    });
}

/// How long people wait when they join, leave and join again, with a `LiveKit` beside them.
#[test]
#[ignore = "needs the LiveKit of the trial"]
fn joining_and_leaving_take_little_time() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let (one, two) = (somebody(), somebody());
        let mut ada = Person::join(one, "times", speaks());
        ada.until("Ada in", |state| state.stage == Stage::In).await;
        for round in 0..4 {
            let begun = Instant::now();
            let mut ben = Person::join(two, "times", speaks());
            ben.until("Ben in", |state| state.stage == Stage::In).await;
            let joined = begun.elapsed();
            ada.until("Ben speaking", |state| state.speaking.contains_key(&two))
                .await;
            let heard = begun.elapsed();
            let begun = Instant::now();
            drop(ben.setup);
            ben.call.await.unwrap();
            let left = begun.elapsed();
            println!("{round}: in after {joined:?}, heard after {heard:?}, left after {left:?}");
            ada.until("Ben gone", |state| !state.speaking.contains_key(&two))
                .await;
        }
    });
}

#[test]
#[ignore = "looks at this computer"]
fn looking_at_the_devices_takes_little_time() {
    let begun = Instant::now();
    let mut sound = Sound::open().unwrap();
    println!("open {:?}", begun.elapsed());
    for _ in 0..5 {
        let begun = Instant::now();
        sound.follow(&Setup::default());
        println!("follow {:?}", begun.elapsed());
    }
}

fn holds_a_key() -> Setup {
    Setup {
        talking: Talking::Key { held: false },
        ..speaks()
    }
}

/// Leaves at every moment of joining, comes straight back, and is there once and for good.
#[test]
#[ignore = "needs the LiveKit of the trial"]
fn who_leaves_while_joining_and_comes_back_is_there_once() {
    use livekit::prelude::{Room, RoomOptions};
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let (one, two) = (somebody(), somebody());
        let watcher = pass(one, "hasty");
        let (room, _events) =
            Room::connect(&watcher.url, watcher.pass.expose(), RoomOptions::default())
                .await
                .unwrap();
        for wait in [0, 5, 20, 40, 60, 80, 100, 130, 160] {
            let hasty = Person::join(two, "hasty", speaks());
            tokio::time::sleep(Duration::from_millis(wait)).await;
            drop(hasty.setup);
            let begun = Instant::now();
            let end = timeout(WAIT, hasty.call).await.unwrap().unwrap();
            let left = begun.elapsed();
            assert_eq!(end, None, "after {wait} ms");
            let begun = Instant::now();
            while !room.remote_participants().is_empty() && begun.elapsed() < WAIT {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let gone = begun.elapsed();
            assert!(
                gone < Duration::from_secs(1),
                "a ghost after {wait} ms: {gone:?}"
            );
            let mut back = Person::join(two, "hasty", speaks());
            back.until("back", |state| state.stage == Stage::In).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert_eq!(room.remote_participants().len(), 1);
            println!("{wait} ms: left after {left:?}, unseen after {gone:?}");
            drop(back.setup);
            back.call.await.unwrap();
        }
    });
}

#[test]
#[ignore = "needs the LiveKit of the trial"]
fn a_talk_key_does_not_hold_up_joining() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        for setup in [speaks(), holds_a_key()] {
            let begun = Instant::now();
            let mut ada = Person::join(somebody(), "key", setup.clone());
            ada.until("in", |state| state.stage == Stage::In).await;
            println!("{:?}: in after {:?}", setup.talking, begun.elapsed());
        }
    });
}

#[test]
#[ignore = "needs the LiveKit of the trial"]
fn people_who_join_at_once_all_hear_each_other() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        for round in 0..5 {
            let room = format!("at once {round}");
            let begun = Instant::now();
            let who = [(); 4].map(|()| somebody());
            let mut people = who.map(|who| Person::join(who, &room, speaks()));
            for person in &mut people {
                person
                    .until("everybody speaking", |state| {
                        who.iter().all(|who| state.speaking.contains_key(who))
                    })
                    .await;
            }
            println!("round {round}: all heard after {:?}", begun.elapsed());
        }
    });
}

impl<'a> Talk<'a> {
    /// In the call, with the microphone sent.
    async fn join(
        pass: &VoicePass,
        setup: watch::Receiver<Setup>,
        state: &'a watch::Sender<State>,
        mut sound: Sound,
        shows: Shows,
    ) -> Result<(Self, Events), End> {
        sound.follow(&setup.borrow());
        let (room, events) = connect(pass).await.map_err(|_| End::Unreachable)?;
        let mut talk = Self::new(room, sound, setup, state, shows);
        talk.apply().await;
        Ok((talk, events))
    }
}

/// What somebody does in their first moment in the call, while the microphone is on its way.
#[test]
#[ignore = "needs the LiveKit of the trial"]
fn a_change_right_after_joining_counts_at_once() {
    use crate::{Showing, Source, Style};
    on_a_call_thread(async || {
        let _server = Server::start().await;
        for round in 0..4 {
            let mut ada = Person::join(somebody(), "eager", speaks());
            ada.until("Ada in", |state| state.stage == Stage::In).await;
            tokio::time::sleep(Duration::from_millis(5 * round)).await;
            let begun = Instant::now();
            ada.setup.send_modify(|setup| {
                setup.screen = Some(crate::Share {
                    source: Source {
                        kind: crate::Kind::Window,
                        id: u64::MAX,
                    },
                    style: Style::Text,
                    sound: false,
                    turn: 0,
                });
            });
            ada.until("an answer", |state| {
                matches!(state.screen, Showing::Failed(_))
            })
            .await;
            println!("{round}: {:?}", begun.elapsed());
            assert!(
                begun.elapsed() < Duration::from_millis(900),
                "{:?}",
                begun.elapsed()
            );
            drop(ada.setup);
            ada.call.await.unwrap();
        }
    });
}

/// Only the call itself tells the echo canceller what is played.
#[test]
#[ignore = "needs the LiveKit of the trial"]
fn a_sound_of_loomis_is_played_within_the_call() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let chimes = crate::sound::Chimes::default();
        assert!(!chimes.play(&[0; 480]), "nobody is in a call");
        chimes.turn(true);
        assert!(!chimes.play(&[0; 480]), "nothing is played yet");
        let (one, two) = (somebody(), somebody());
        let ada = Person::join(one, "chimes", speaks());
        let mut ben = Person::join(two, "chimes", speaks());
        ben.until("Ada speaking", |state| state.speaking.contains_key(&one))
            .await;
        assert!(chimes.play(&[0; 4_800]));
        chimes.turn(false);
        assert!(!chimes.play(&[0; 480]), "the call is over");
        drop((ada, ben));
    });
}
