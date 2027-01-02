//! How well a shared window runs, measured: one process sends it, another one watches. Run by hand
//! with a window that moves; what comes out is printed.
use std::process::Command;

use domain::Show;

use super::*;
use crate::{Film, Kind, Share, Size, Source, Style, tests::pass_for};

fn told(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

/// Seconds of processor time this process took so far.
fn worked() -> f64 {
    let ask = format!(
        "(Get-Process -Id {}).TotalProcessorTime.TotalSeconds.ToString([cultureinfo]::InvariantCulture)",
        std::process::id()
    );
    let said = Command::new("powershell")
        .args(["-NoProfile", "-Command", &ask])
        .output()
        .unwrap();
    String::from_utf8(said.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

async fn stats(talk: &Talk<'_>) -> Vec<RtcStats> {
    let stats = talk.room.get_stats().await.unwrap();
    [stats.publisher_stats, stats.subscriber_stats].concat()
}

async fn go_on(talk: &mut Talk<'_>, events: &mut super::super::Events, seconds: u64) {
    let end = tokio::time::Instant::now() + Duration::from_secs(seconds);
    loop {
        tokio::select! {
            () = tokio::time::sleep_until(end) => return,
            Some(event) = events.recv() => assert!(talk.hear(event).is_none()),
        }
    }
}

#[test]
#[ignore = "measures by hand, needs the LiveKit of the trial and a moving window"]
fn a_window_is_sent() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let who = UserId::from_uuid(told("LOOMIS_FILM_WHO").parse().unwrap());
        let seconds: u64 = told("LOOMIS_FILM_SECONDS").parse().unwrap();
        let style = match told("LOOMIS_FILM_STYLE").as_str() {
            "text" => Style::Text,
            _ => Style::Video,
        };
        let id = told("LOOMIS_FILM_WINDOW").parse().unwrap();
        let source = Source {
            kind: Kind::Window,
            id,
        };
        let (_setup, wanted) = watch::channel(Setup {
            screen: Some(Share {
                source,
                style,
                sound: false,
                turn: 0,
            }),
            ..Setup::default()
        });
        let (told, _state) = watch::channel(State::default());
        let pass = pass_for(who, "film", &["screen_share"]);
        let (mut talk, mut events) = Talk::join(&pass, wanted, &told, made(false), no_films())
            .await
            .ok()
            .unwrap();
        // It finds out how much the way takes.
        go_on(&mut talk, &mut events, 12).await;
        let (began, before) = (Instant::now(), worked());
        go_on(&mut talk, &mut events, seconds).await;
        let load = (worked() - before) / began.elapsed().as_secs_f64();
        println!("SENDER processor: {:.0} % of one core", load * 100.);
        for stat in stats(&talk).await {
            if let RtcStats::OutboundRtp(sent) = stat
                && sent.outbound.frames_encoded > 0
            {
                let out = sent.outbound;
                println!(
                    "SENDER {}x{} {:.0}/s, {} encoded, {:.1} ms each, target {:.1} Mbit/s, held back by {:?}, {}",
                    out.frame_width,
                    out.frame_height,
                    out.frames_per_second,
                    out.frames_encoded,
                    out.total_encode_time * 1000. / f64::from(out.frames_encoded),
                    out.target_bitrate / 1e6,
                    out.quality_limitation_reason,
                    out.encoder_implementation,
                );
            }
        }
        // The viewer still counts.
        go_on(&mut talk, &mut events, 6).await;
    });
}

#[test]
#[ignore = "measures by hand, beside a_window_is_sent"]
fn a_window_is_watched() {
    on_a_call_thread(async || {
        tokio::time::sleep(Duration::from_secs(3)).await;
        let who = UserId::from_uuid(told("LOOMIS_FILM_WHO").parse().unwrap());
        let seconds: u64 = told("LOOMIS_FILM_SECONDS").parse().unwrap();
        let film = Film {
            who,
            show: Show::Screen,
        };
        let (_setup, wanted) = watch::channel(Setup {
            watched: [(film, Size::Large)].into(),
            ..Setup::default()
        });
        let (told, _state) = watch::channel(State::default());
        let pictures = Pictures::default();
        let shows = Shows::new(pictures.clone()).0;
        let pass = pass_for(somebody(), "film", &[]);
        let (mut talk, mut events) = Talk::join(&pass, wanted, &told, made(false), shows)
            .await
            .ok()
            .unwrap();
        go_on(&mut talk, &mut events, 9).await;
        let limit = Instant::now() + Duration::from_secs(seconds);
        let count = tokio::spawn(async move {
            let (mut gaps, mut last) = (Vec::new(), Instant::now());
            loop {
                for (_, frame) in pictures.next().await {
                    // As the app draws it.
                    let made =
                        tokio::task::spawn_blocking(move || frame.picture(Some((2560, 1440))));
                    let seen = made.await.unwrap();
                    gaps.push((last.elapsed(), (seen.wide, seen.high)));
                    last = Instant::now();
                    if last > limit {
                        return gaps;
                    }
                }
            }
        });
        let (began, before) = (Instant::now(), worked());
        for _ in 0..seconds / 2 {
            go_on(&mut talk, &mut events, 2).await;
            for stat in stats(&talk).await {
                if let RtcStats::InboundRtp(got) = stat
                    && got.inbound.frames_decoded > 0
                {
                    let got = got.inbound;
                    println!(
                        "SEEN {:.1?} {}x{} {:.0}/s waits {:.2} of {} asked again {} whole {} keys {}",
                        began.elapsed(),
                        got.frame_width,
                        got.frame_height,
                        got.frames_per_second,
                        got.jitter_buffer_delay,
                        got.jitter_buffer_emitted_count,
                        got.nack_count,
                        got.pli_count,
                        got.key_frames_decoded
                    );
                }
            }
        }
        let load = (worked() - before) / began.elapsed().as_secs_f64();
        let gaps = count.await.unwrap();
        let mut at = Duration::ZERO;
        for (gap, _) in &gaps {
            at += *gap;
            if *gap > Duration::from_millis(100) {
                println!("VIEWER waited {gap:.0?} at {at:.1?}");
            }
        }
        let mut times: Vec<f64> = gaps
            .iter()
            .map(|(gap, _)| gap.as_secs_f64() * 1e3)
            .collect();
        times.sort_by(f64::total_cmp);
        #[expect(clippy::cast_precision_loss, reason = "a few thousand")]
        let rate = times.len() as f64 / seconds as f64;
        println!(
            "VIEWER {:?} {rate:.1}/s, gap in the middle {:.0} ms, 95 of 100 under {:.0} ms, longest {:.0} ms, processor {:.0} % of one core",
            gaps.last().map(|(_, size)| *size),
            times[times.len() / 2],
            times[times.len() * 95 / 100],
            times.last().unwrap(),
            load * 100.,
        );
        tell_decoded(&talk).await;
    });
}

async fn tell_decoded(talk: &Talk<'_>) {
    for stat in stats(talk).await {
        if let RtcStats::InboundRtp(got) = stat
            && got.inbound.frames_decoded > 0
        {
            let got = got.inbound;
            #[expect(clippy::cast_precision_loss, reason = "a few thousand")]
            let waits = got.jitter_buffer_delay * 1000. / got.jitter_buffer_emitted_count as f64;
            println!(
                "VIEWER decoded {}, {:.1} ms each, dropped {}, froze {} times, waits {waits:.0} ms",
                got.frames_decoded,
                got.total_decode_time * 1000. / f64::from(got.frames_decoded),
                got.frames_dropped,
                got.freeze_count,
            );
        }
    }
}

/// How long a voice waits before it is played, once the call has settled.
#[test]
#[ignore = "measures by hand, with a LiveKit that runs"]
fn a_voice_waits() {
    on_a_call_thread(async || {
        let (_setup, wanted) = watch::channel(speaks());
        let (told, _state) = watch::channel(State::default());
        let passes = [(); 2].map(|()| pass_for(somebody(), "wait", &[]));
        let mut talks = Vec::new();
        for pass in &passes {
            let shows = Shows::new(Pictures::default()).0;
            let joined = Talk::join(pass, wanted.clone(), &told, made(true), shows).await;
            talks.push(joined.ok().unwrap());
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
        let voice = async || {
            let all = stats(&talks[0].0).await;
            let found = all.into_iter().find_map(|stat| match stat {
                RtcStats::InboundRtp(got) if got.inbound.jitter_buffer_emitted_count > 0 => {
                    Some(got.inbound)
                }
                _ => None,
            });
            found.unwrap()
        };
        let before = voice().await;
        tokio::time::sleep(Duration::from_secs(15)).await;
        let after = voice().await;
        let played = after.jitter_buffer_emitted_count - before.jitter_buffer_emitted_count;
        let queued = after.jitter_buffer_delay - before.jitter_buffer_delay;
        let hidden = after.concealed_samples - before.concealed_samples;
        #[expect(clippy::cast_precision_loss, reason = "a few seconds of sound")]
        let (played, hidden) = (played as f64, hidden as f64);
        println!(
            "VOICE waits {:.0} ms, {:.2} % made up",
            queued * 1000. / played,
            hidden * 100. / played,
        );
    });
}

/// How long it takes until somebody is in a call.
#[test]
#[ignore = "measures by hand, with a LiveKit that runs"]
fn joining_takes() {
    on_a_call_thread(async || {
        for at in 0..25 {
            let (_setup, wanted) = watch::channel(speaks());
            let (told, _state) = watch::channel(State::default());
            let pass = pass_for(somebody(), &format!("join-{at}"), &["microphone"]);
            let begun = Instant::now();
            let joined = Talk::join(&pass, wanted, &told, made(false), no_films()).await;
            let took = begun.elapsed();
            println!("JOIN {at} {} after {took:.0?}", joined.is_ok());
            if let Ok((talk, _events)) = joined {
                talk.room.close().await.ok();
            }
        }
    });
}

/// How long it takes until the first picture of a shared window is packed.
#[test]
#[ignore = "measures by hand, with a LiveKit that runs and a moving window"]
fn sharing_takes() {
    on_a_call_thread(async || {
        let id = told("LOOMIS_FILM_WINDOW").parse().unwrap();
        let kind = Kind::Window;
        let source = Source { kind, id };
        for at in 0..told("LOOMIS_FILM_SECONDS").parse().unwrap() {
            let style = [Style::Text, Style::Video][at % 2];
            let (setup, wanted) = watch::channel(Setup::default());
            let (told, _state) = watch::channel(State::default());
            let pass = pass_for(somebody(), &format!("share-{at}"), &["screen_share"]);
            let (mut talk, mut events) = Talk::join(&pass, wanted, &told, made(false), no_films())
                .await
                .ok()
                .unwrap();
            let begun = Instant::now();
            let screen = Some(Share {
                source,
                style,
                sound: false,
                turn: 0,
            });
            setup.send_modify(|setup| setup.screen = screen);
            talk.apply().await;
            while begun.elapsed() < Duration::from_secs(300) {
                tokio::time::timeout(Duration::from_millis(20), go_on(&mut talk, &mut events, 1))
                    .await
                    .ok();
                let packed = stats(&talk).await.into_iter().any(
                    |stat| matches!(stat, RtcStats::OutboundRtp(sent) if sent.outbound.frames_encoded > 0),
                );
                if packed {
                    break;
                }
            }
            println!("SHARE {at} {style:?} after {:.0?}", begun.elapsed());
            talk.room.close().await.ok();
        }
    });
}

/// Packets and energy of what the others play.
async fn heard(talk: &Talk<'_>) -> (u64, f64) {
    let stats = stats(talk).await.into_iter().filter_map(|stat| match stat {
        RtcStats::InboundRtp(came) if came.stream.kind == "audio" => Some((
            came.received.packets_received,
            came.inbound.total_audio_energy,
        )),
        _ => None,
    });
    stats.fold((0, 0.), |all, one| (all.0 + one.0, all.1 + one.1))
}

#[test]
#[ignore = "needs the LiveKit of the trial and a window that plays the tone"]
fn a_shared_window_is_heard() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let id = told("LOOMIS_FILM_WINDOW").parse().unwrap();
        let kind = Kind::Window;
        let source = Source { kind, id };
        let share = |sound| {
            Some(Share {
                source,
                style: Style::Video,
                sound,
                turn: 0,
            })
        };
        let (ada, ravi) = (somebody(), somebody());
        let (sets, wanted) = watch::channel(Setup {
            screen: share(true),
            ..Setup::default()
        });
        let (tells, _state) = watch::channel(State::default());
        let pass = pass_for(ada, "loud", &["screen_share", "screen_share_audio"]);
        let sends = Talk::join(&pass, wanted, &tells, made(false), no_films());
        let (mut sends, mut events) = sends.await.ok().unwrap();
        let (hears, wanted) = watch::channel(Setup::default());
        let (tells, state) = watch::channel(State::default());
        let pass = pass_for(ravi, "loud", &["microphone"]);
        let watches = Talk::join(&pass, wanted, &tells, made(false), no_films());
        let (mut watches, mut seen) = watches.await.ok().unwrap();
        let mut both = async |sends: &mut Talk<'_>, watches: &mut Talk<'_>, seconds| {
            sends.apply().await;
            watches.apply().await;
            tokio::join!(
                go_on(sends, &mut events, seconds),
                go_on(watches, &mut seen, seconds)
            );
        };
        both(&mut sends, &mut watches, 4).await;
        assert_eq!(state.borrow().loud_screens, [ada].into());
        let first = heard(&watches).await;
        both(&mut sends, &mut watches, 3).await;
        let second = heard(&watches).await;
        println!(
            "HEARD {first:?} {second:?}, speaking {:?}",
            state.borrow().speaking
        );
        assert!(second.0 > first.0 + 100 && second.1 > first.1);

        // Not wanted: it is not even sent here.
        hears.send_modify(|setup| setup.quiet_screens = [ada].into());
        both(&mut sends, &mut watches, 2).await;
        let quiet = heard(&watches).await;
        both(&mut sends, &mut watches, 3).await;
        assert_eq!(heard(&watches).await.0, quiet.0);
        hears.send_modify(|setup| setup.quiet_screens.clear());
        both(&mut sends, &mut watches, 3).await;
        assert!(heard(&watches).await.0 > quiet.0 + 100);

        // The pictures go on without it.
        sets.send_modify(|setup| setup.screen = share(false));
        both(&mut sends, &mut watches, 3).await;
        assert!(state.borrow().loud_screens.is_empty());
        assert_eq!(state.borrow().shown.len(), 1);
    });
}
