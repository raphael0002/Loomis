use std::time::{Duration, Instant};

use livekit::webrtc::{stats::RtcStats, video_frame::I420Buffer};
use protocol::VoicePass;
use tokio::{sync::watch, task::JoinHandle, time::timeout};

use super::*;
use crate::{
    End, Kind, Source, Stage, Style,
    call::{LOOK, run},
    tests::{Server, made, on_a_call_thread, pass, pass_for, permit, sent, somebody},
};

const WAIT: Duration = Duration::from_secs(15);

fn share(id: u64, style: Style) -> Share {
    let kind = Kind::Window;
    Share {
        source: Source { kind, id },
        style,
        sound: false,
        turn: 0,
    }
}

#[test]
fn text_stays_sharp_and_video_stays_smooth() {
    let text = share(1, Style::Text).options();
    let video = share(1, Style::Video).options();
    assert_eq!(text.source, TrackSource::Screenshare);
    assert_eq!(text.video_encoding.as_ref().unwrap().max_framerate, 30.);
    assert_eq!(video.video_encoding.as_ref().unwrap().max_framerate, 60.);
    assert_eq!(
        text.degradation_preference,
        Some(DegradationPreference::MaintainResolution)
    );
    for shared in [&text, &video] {
        let card = screen::on_card();
        assert_eq!(shared.video_codec == VideoCodec::H264, card);
        assert!(
            !card || shared.simulcast,
            "a small one for weak connections"
        );
    }
    let camera = Camera::default().options();
    assert_eq!(camera.source, TrackSource::Camera);
    assert!(camera.simulcast, "nine of them are taken small");
}

#[test]
fn only_screens_and_cameras_are_films() {
    assert_eq!(show(TrackSource::Screenshare), Some(Show::Screen));
    assert_eq!(show(TrackSource::Camera), Some(Show::Camera));
    assert_eq!(show(TrackSource::ScreenshareAudio), None);
    assert_eq!(show(TrackSource::Microphone), None);
}

/// Somebody in a call who sees what they watch.
struct Person {
    who: UserId,
    setup: watch::Sender<Setup>,
    state: watch::Receiver<State>,
    pictures: Pictures,
    call: JoinHandle<Option<End>>,
}

impl Person {
    async fn join(room: &str) -> Self {
        let who = somebody();
        Self::join_with(who, pass(who, room)).await
    }

    /// One who has every place, as after a yes of the server.
    async fn join_to_show(room: &str) -> Self {
        let who = somebody();
        let sources = ["microphone", "camera", "screen_share", "screen_share_audio"];
        Self::join_with(who, pass_for(who, room, &sources)).await
    }

    async fn join_with(who: UserId, pass: VoicePass) -> Self {
        let (setup, wanted) = watch::channel(Setup::default());
        let (told, state) = watch::channel(State::default());
        let pictures = Pictures::default();
        let seen = pictures.clone();
        let call =
            tokio::spawn(
                async move { Box::pin(run(&pass, wanted, &told, made(false), seen)).await },
            );
        let mut person = Self {
            who,
            setup,
            state,
            pictures,
            call,
        };
        person.until("in", |state| state.stage == Stage::In).await;
        person
    }

    async fn until(&mut self, what: &str, is: impl FnMut(&State) -> bool) {
        let state = self.state.clone();
        let done = timeout(WAIT, self.state.wait_for(is)).await.is_ok();
        assert!(done, "waiting for {what}: {:?}", state.borrow());
    }

    fn watch(&self, film: Film, size: Option<Size>) {
        self.setup.send_modify(|setup| {
            setup.watched.clear();
            setup.watched.extend(size.map(|size| (film, size)));
        });
    }

    /// How wide the pictures of `film` are by now.
    async fn sees(&self, film: Film, wide: impl Fn(u32) -> bool) {
        let begun = Instant::now();
        loop {
            let came = timeout(WAIT, self.pictures.next()).await.unwrap();
            let picture = came[&film].picture(None);
            if wide(picture.wide) {
                return;
            }
            assert!(begun.elapsed() < WAIT, "still {} wide", picture.wide);
        }
    }

    async fn sees_nothing(&self) {
        // What was on its way.
        let _ = timeout(Duration::from_millis(500), self.pictures.next()).await;
        let more = timeout(LOOK * 2, self.pictures.next()).await;
        assert!(more.is_err(), "pictures go on");
    }
}

/// The two windows of `windows.ps1`, by their numbers in `LOOMIS_TRY_WINDOWS`, and a whole screen.
async fn sources() -> [Source; 3] {
    let windows = std::env::var("LOOMIS_TRY_WINDOWS").unwrap();
    let mut windows = windows.trim().split(',').map(|id| Source {
        kind: Kind::Window,
        id: id.parse().unwrap(),
    });
    let whole = screen::offers().recv().await.unwrap().source;
    assert_eq!(whole.kind, Kind::Screen);
    [windows.next().unwrap(), windows.next().unwrap(), whole]
}

impl Person {
    fn share(&self, share: Option<Share>) {
        self.setup.send_modify(|setup| setup.screen = share);
    }

    /// Counts the pictures of `film` that arrive in two seconds, after the first.
    async fn counts(&self, what: &str, film: Film) -> usize {
        let begun = Instant::now();
        while begun.elapsed() < WAIT {
            let came = timeout(WAIT, self.pictures.next()).await;
            let came =
                came.unwrap_or_else(|_| panic!("{what}: nothing came: {:?}", self.state.borrow()));
            if came.contains_key(&film) {
                break;
            }
        }
        let (first, mut count) = (begun.elapsed(), 0);
        let since = Instant::now();
        let mut longest = Duration::ZERO;
        let mut last = Instant::now();
        while since.elapsed() < Duration::from_secs(2) {
            if let Ok(came) = timeout(Duration::from_secs(1), self.pictures.next()).await
                && came.contains_key(&film)
            {
                count += 1;
                longest = longest.max(last.elapsed());
                last = Instant::now();
            }
        }
        println!(
            "TRY {what}: first after {first:.0?}, {} a second, longest gap {longest:.0?}",
            count / 2
        );
        count
    }
}

#[test]
#[ignore = "needs the LiveKit of the trial and two windows"]
fn a_screen_is_shared_again_changed_and_others_are_still_seen() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let [one, two, whole] = sources().await;
        let share = |source, style| Share {
            source,
            style,
            sound: false,
            turn: 0,
        };
        let mut ada = Person::join_to_show("again").await;
        let mut bob = Person::join_to_show("again").await;
        let screen = |who: &Person| Film {
            who: who.who,
            show: Show::Screen,
        };
        let (adas, bobs) = (screen(&ada), screen(&bob));
        ada.watch(bobs, Some(Size::Large));
        bob.watch(adas, Some(Size::Large));
        for round in 0..4 {
            for (name, source, style) in [
                ("one", one, Style::Text),
                ("two", two, Style::Text),
                ("whole", whole, Style::Video),
                ("whole", whole, Style::Text),
                ("one", one, Style::Video),
            ] {
                let what = format!("round {round} {name} {style:?}");
                bob.share(Some(share(source, style)));
                bob.until(&what, |state| state.screen == Showing::On).await;
                assert!(ada.counts(&what, bobs).await > 5, "{what}");
            }
            // The other way at the same time.
            ada.share(Some(share(two, Style::Text)));
            ada.until("the other", |state| state.screen == Showing::On)
                .await;
            assert!(bob.counts("the other", adas).await > 5);
            ada.share(None);
            ada.until("the other is over", |state| state.screen == Showing::Off)
                .await;
            bob.share(None);
            bob.until("over", |state| state.screen == Showing::Off)
                .await;
            if round % 2 == 0 {
                ada.until("nobody", |state| state.shown.is_empty()).await;
            }
        }
        for person in [ada, bob] {
            drop(person.setup);
            assert_eq!(timeout(WAIT, person.call).await.unwrap().unwrap(), None);
        }
    });
}

/// Any other size beside a film cuts off its edges, which a card of NVIDIA got stuck on.
#[test]
fn the_small_size_of_a_screen_is_exactly_half() {
    for (style, size) in [
        (Style::Text, (2560, 1600)),
        (Style::Video, (1920, 1200)),
        (Style::Text, (1366, 768)),
        (Style::Text, (900, 1600)),
    ] {
        let mut layers = share(1, style)
            .options()
            .simulcast_layers
            .unwrap_or_default();
        for small in &mut layers {
            half(small, size);
            assert_eq!((small.width * 2, small.height * 2), size, "{style:?}");
        }
    }
}

/// What packs the pictures that are sent now, by the names `WebRTC` gives them.
async fn packers(room: &Room) -> BTreeSet<String> {
    let stats = room.get_stats().await.unwrap().publisher_stats;
    let names = stats.into_iter().filter_map(|stat| match stat {
        RtcStats::OutboundRtp(sent) if sent.outbound.frames_encoded > 0 => {
            Some(sent.outbound.encoder_implementation)
        }
        _ => None,
    });
    names.filter(|name| !name.is_empty()).collect()
}

/// A graphics card packs a few films at a time. Each that is over has to give its place back.
#[test]
#[ignore = "needs the LiveKit of the trial and a graphics card"]
fn the_twentieth_screen_is_packed_on_the_card_like_the_first() {
    assert!(screen::on_card());
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let ada = Person::join_to_show("twenty").await;
        let who = somebody();
        let pass = pass_for(who, "twenty", &["screen_share"]);
        let options = livekit::RoomOptions::default();
        let (room, _events) = Room::connect(&pass.url, pass.pass.expose(), options)
            .await
            .unwrap();
        ada.watch(
            Film {
                who,
                show: Show::Screen,
            },
            Some(Size::Large),
        );
        let (mut shows, mut news) = Shows::new(Pictures::default());
        for n in 1..=20 {
            let (feed, ended) = Feed::new(None);
            let to = (feed.clone(), ended);
            let shared = shows.send(&room, Show::Screen, share(1, Style::Text), to);
            for at in 0..40 {
                feed.give(drawn(Show::Screen, at));
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert_eq!(news.recv().await.unwrap().1, Showing::On);
            let by = packers(&room).await;
            assert!(!by.is_empty(), "{n}: nothing is sent");
            let card = by.iter().all(|name| name.contains("graphics card"));
            assert!(card, "{n}: {by:?}");
            drop(shared);
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    });
}

/// The first window of `windows.ps1` is two pixels higher than a multiple of four.
#[test]
#[ignore = "needs the LiveKit of the trial and two windows"]
fn both_sizes_of_a_window_with_an_odd_half_are_packed_on_the_card() {
    assert!(screen::on_card());
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let [one, ..] = sources().await;
        let ada = Person::join_to_show("odd").await;
        let who = somebody();
        let pass = pass_for(who, "odd", &["screen_share"]);
        let options = livekit::RoomOptions::default();
        let (room, _events) = Room::connect(&pass.url, pass.pass.expose(), options)
            .await
            .unwrap();
        let film = Film {
            who,
            show: Show::Screen,
        };
        let (mut shows, mut news) = Shows::new(Pictures::default());
        for (size, style) in [
            (Size::Large, Style::Text),
            (Size::Small, Style::Text),
            (Size::Large, Style::Video),
        ] {
            ada.watch(film, Some(size));
            let (feed, ended) = Feed::new(None);
            screen::start(one, style, &feed);
            let shared = shows.send(&room, Show::Screen, share(1, style), (feed, ended));
            assert_eq!(news.recv().await.unwrap().1, Showing::On);
            tokio::time::sleep(Duration::from_secs(4)).await;
            let by = packers(&room).await;
            println!("{style:?} {size:?} by {by:?}");
            assert!(!by.is_empty(), "nothing is sent");
            assert!(by.iter().all(|name| name.contains("graphics card")));
            drop(shared);
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    });
}

#[test]
#[ignore = "needs the LiveKit of the trial and two windows"]
fn a_screen_is_changed_thirty_times() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let [one, two, _] = sources().await;
        let ada = Person::join_to_show("changed").await;
        let mut bob = Person::join_to_show("changed").await;
        let film = Film {
            who: bob.who,
            show: Show::Screen,
        };
        ada.watch(film, Some(Size::Large));
        for n in 0..30 {
            let source = [one, two][n % 2];
            let style = Style::Text;
            bob.share(Some(Share {
                source,
                style,
                sound: false,
                turn: 0,
            }));
            bob.until("on", |state| state.screen == Showing::On).await;
            // The two windows are not as wide.
            ada.sees(film, |wide| (wide < 1000) == (source == two))
                .await;
        }
        assert!(ada.counts("the thirtieth", film).await > 40);
    });
}

/// As the app does it: the server lets them, they share, they stop, the server takes it back.
#[test]
#[ignore = "needs the LiveKit of the trial and two windows"]
fn a_screen_is_shared_and_stopped_many_times_with_the_yes_of_the_server() {
    on_a_call_thread(async || {
        let room = "allowed";
        let _server = Server::start().await;
        let [one, two, _] = sources().await;
        let mut ada = Person::join(room).await;
        let mut bob = Person::join(room).await;
        let film = Film {
            who: bob.who,
            show: Show::Screen,
        };
        ada.watch(film, Some(Size::Large));
        let mic = "MICROPHONE";
        for n in 0..12 {
            permit(bob.who, room, &[mic, "SCREEN_SHARE", "SCREEN_SHARE_AUDIO"]).await;
            let style = [Style::Text, Style::Video][n % 2];
            bob.share(Some(Share {
                source: one,
                style,
                sound: false,
                turn: 0,
            }));
            bob.until("on", |state| state.screen == Showing::On).await;
            ada.sees(film, |wide| wide > 1000).await;
            let first = sent(bob.who, room, "SCREEN_SHARE").await;
            // Another one, sent in another way: that is a second film for a moment.
            let style = [Style::Video, Style::Text][n % 2];
            bob.share(Some(Share {
                source: two,
                style,
                sound: false,
                turn: 0,
            }));
            ada.sees(film, |wide| wide < 1000).await;
            let second = sent(bob.who, room, "SCREEN_SHARE").await;
            tokio::time::sleep(Duration::from_secs(1)).await;
            let settled = sent(bob.who, room, "SCREEN_SHARE").await;
            bob.share(None);
            permit(bob.who, room, &[mic]).await;
            bob.until("off", |state| state.screen == Showing::Off).await;
            let after = sent(bob.who, room, "SCREEN_SHARE").await;
            println!("SEEN {n}: first {first} second {second} settled {settled} after {after}");
            assert!(
                settled == 1 && first <= 2 && second <= 2,
                "the server ends it then"
            );
            ada.until("nothing", |state| state.shown.is_empty()).await;
        }
    });
}

/// A page that is drawn anew puts a film away and takes it out again within a moment.
#[test]
#[ignore = "needs the LiveKit of the trial and two windows"]
fn a_film_that_was_put_away_for_a_moment_comes_back() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let [one, ..] = sources().await;
        let ada = Person::join_to_show("moment").await;
        let mut bob = Person::join_to_show("moment").await;
        let film = Film {
            who: bob.who,
            show: Show::Screen,
        };
        ada.watch(film, Some(Size::Large));
        bob.share(Some(Share {
            source: one,
            style: Style::Text,
            sound: false,
            turn: 0,
        }));
        bob.until("on", |state| state.screen == Showing::On).await;
        ada.sees(film, |wide| wide > 1000).await;
        let mut dark = Vec::new();
        for ms in [0, 1, 2, 5, 10, 20, 30, 50, 80, 120, 200, 400] {
            for _ in 0..3 {
                ada.watch(film, None);
                tokio::time::sleep(Duration::from_millis(ms)).await;
                ada.watch(film, Some(Size::Large));
                tokio::time::sleep(Duration::from_millis(ms)).await;
            }
            // What was on its way.
            let _ = timeout(Duration::from_millis(1), ada.pictures.next()).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            let begun = Instant::now();
            let _ = timeout(Duration::from_millis(1), ada.pictures.next()).await;
            if timeout(Duration::from_secs(5), ada.pictures.next())
                .await
                .is_err()
            {
                dark.push(ms);
            }
            println!("SEEN after {ms} ms: {:.0?}", begun.elapsed());
        }
        assert!(dark.is_empty(), "dark after {dark:?} ms");
    });
}

/// Goes into a call and shows a moving picture that no screen or camera made.
async fn film(
    room: &str,
    size: (u32, u32),
    sources: &[&str],
) -> (Film, Shows, Room, JoinHandle<()>, Arc<Feed>) {
    let who = somebody();
    let pass = pass_for(who, room, sources);
    let (room, _) = Room::connect(
        &pass.url,
        pass.pass.expose(),
        livekit::RoomOptions::default(),
    )
    .await
    .unwrap();
    let (mut shows, _news) = Shows::new(Pictures::default());
    let (feed, ended) = Feed::new(None);
    let own = shows.send(
        &room,
        Show::Screen,
        share(1, Style::Video),
        (feed.clone(), ended),
    );
    shows.screen = Some(own);
    let to = feed.clone();
    let plays = tokio::spawn(async move {
        for n in 0_u32.. {
            let mut picture = I420Buffer::new_black(size.0, size.1);
            let bright = u8::try_from(n * 5 % 200).unwrap();
            picture.data_mut().0.fill(bright);
            if !to.give(picture) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(33)).await;
        }
    });
    let show = Show::Screen;
    (Film { who, show }, shows, room, plays, feed)
}

#[test]
#[ignore = "needs the LiveKit of the trial"]
fn a_screen_is_watched_hidden_and_over() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let mut ada = Person::join("film").await;
        let (film, mut shows, room, plays, _feed) =
            film("film", (1920, 1080), &["screen_share"]).await;
        assert_ne!(film.who, ada.who);
        ada.until("the film", |state| state.shown.contains(&film))
            .await;
        ada.sees_nothing().await;

        ada.watch(film, Some(Size::Large));
        ada.sees(film, |wide| wide == 1920).await;
        ada.watch(film, Some(Size::Small));
        ada.sees(film, |wide| wide <= 1280).await;
        ada.watch(film, None);
        ada.sees_nothing().await;
        assert!(ada.state.borrow().shown.contains(&film), "only hidden");
        ada.watch(film, Some(Size::Large));
        ada.sees(film, |wide| wide == 1920).await;

        // Over at once, and not only for those who watch.
        shows.stop();
        timeout(WAIT, plays).await.unwrap().unwrap();
        ada.until("the end", |state| state.shown.is_empty()).await;
        ada.sees_nothing().await;
        drop(room);
        drop(ada.setup);
        assert_eq!(timeout(WAIT, ada.call).await.unwrap().unwrap(), None);
    });
}

#[test]
#[ignore = "needs the LiveKit of the trial"]
fn a_window_that_is_gone_is_told() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let mut ada = Person::join("gone").await;
        ada.setup
            .send_modify(|setup| setup.screen = Some(share(u64::MAX, Style::Text)));
        ada.until("the end", |state| {
            state.screen == Showing::Failed(NotShown::Gone)
        })
        .await;
        ada.setup.send_modify(|setup| setup.screen = None);
        ada.until("nothing", |state| state.screen == Showing::Off)
            .await;
    });
}

/// The server gives the place; an app that takes one itself gets nowhere.
#[test]
#[ignore = "needs the LiveKit of the trial"]
fn a_screen_without_a_place_reaches_nobody() {
    on_a_call_thread(async || {
        let _server = Server::start().await;
        let mut ada = Person::join("uninvited").await;
        let (_, _shows, _room, plays, _feed) =
            film("uninvited", (640, 360), &["microphone", "camera"]).await;
        let seen = ada.state.wait_for(|state| !state.shown.is_empty());
        assert!(timeout(Duration::from_secs(8), seen).await.is_err());
        plays.abort();
    });
}

/// Something to look at that shows nobody: a face of circles, or a page of lines.
fn drawn(show: Show, n: u32) -> I420Buffer {
    let (wide, high) = match show {
        Show::Screen => (1600_u32, 900_u32),
        Show::Camera => (1280, 720),
    };
    let mut picture = I420Buffer::new_black(wide, high);
    let sway = (f64::from(n) / 12.).sin() * 24.;
    let near = |x: u32, y: u32, (cx, cy): (f64, f64), (rx, ry): (f64, f64)| {
        let (dx, dy) = ((f64::from(x) - cx) / rx, (f64::from(y) - cy) / ry);
        dx * dx + dy * dy < 1.
    };
    let (_, of_u, of_v) = picture.strides();
    let (y, u, v) = picture.data_mut();
    for at_y in 0..high {
        for at_x in 0..wide {
            let light = match show {
                Show::Camera if near(at_x, at_y, (640. + sway, 330.), (120., 155.)) => 190,
                Show::Camera if near(at_x, at_y, (640. + sway, 760.), (290., 270.)) => 95,
                Show::Camera => 130 + at_x / 24,
                Show::Screen if at_y < 60 => 60,
                Show::Screen if at_y % 36 < 12 && at_x > 80 && at_x < 700 + at_y % 7 * 90 => 80,
                Show::Screen if at_y / 36 == n / 15 % 24 => 215,
                Show::Screen => 235,
            };
            y[(at_y * wide + at_x) as usize] = u8::try_from(light).unwrap();
        }
    }
    let blue = if show == Show::Camera { 118 } else { 132 };
    let red = if show == Show::Camera { 138 } else { 126 };
    assert_eq!((of_u, of_v), (wide / 2, wide / 2));
    u.fill(blue);
    v.fill(red);
    picture
}

/// For a try by hand, beside `a_robot_is_in_the_call` of the app: shows what `LOOMIS_TRY_SHOW`
/// names in the call whose pass is in `LOOMIS_TRY`.
#[test]
#[ignore = "part of a try by hand"]
fn a_robot_shows() {
    on_a_call_thread(async || {
        let var = |name: &str| std::env::var(name).unwrap();
        let text = std::fs::read_to_string(std::path::Path::new(&var("LOOMIS_TRY")).join("pass"));
        let text = text.unwrap();
        let (url, pass) = text.trim().split_once('\n').unwrap();
        let (room, _events) = Room::connect(url, pass, livekit::RoomOptions::default())
            .await
            .unwrap();
        // The server lets only those show who are in the call.
        tokio::time::sleep(Duration::from_secs(5)).await;
        let (mut shows, _news) = Shows::new(Pictures::default());
        for show in Show::ALL {
            let name = if show == Show::Screen {
                "screen"
            } else {
                "camera"
            };
            if !var("LOOMIS_TRY_SHOW").contains(name) {
                continue;
            }
            let (feed, ended) = Feed::new(None);
            let to = (feed.clone(), ended);
            match show {
                Show::Screen => {
                    shows.screen = Some(shows.send(&room, show, share(1, Style::Text), to));
                }
                Show::Camera => {
                    shows.camera = Some(shows.send(&room, show, Camera::default(), to));
                }
            }
            std::thread::spawn(move || {
                for n in 0.. {
                    if !feed.give(drawn(show, n)) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(60));
                }
            });
        }
        let seconds = var("LOOMIS_TRY_SECONDS").parse().unwrap();
        tokio::time::sleep(Duration::from_secs(seconds)).await;
    });
}

/// What this process holds for itself, in MiB.
fn memory() -> u64 {
    let ask = format!(
        "(Get-Process -Id {}).PrivateMemorySize64",
        std::process::id()
    );
    let told = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &ask])
        .output()
        .unwrap();
    let bytes: u64 = String::from_utf8(told.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    bytes >> 20
}

/// Calls begin, somebody speaks and shares, another hears and watches, and all of it ends, for
/// `LOOMIS_LONG_MIN` minutes.
#[test]
#[ignore = "needs the LiveKit of the trial, and runs for minutes"]
fn calls_that_are_over_hold_no_memory() {
    on_a_call_thread(async || {
        let minutes = std::env::var("LOOMIS_LONG_MIN").map_or(5, |text| text.parse().unwrap());
        let _server = Server::start().await;
        let (begun, mut held, mut round) = (Instant::now(), Vec::new(), 0);
        while begun.elapsed() < Duration::from_mins(minutes) {
            round += 1;
            let ada = Person::join("long").await;
            let who = somebody();
            let pass = pass_for(who, "long", &["screen_share"]);
            let options = livekit::RoomOptions::default();
            let (room, _events) = Room::connect(&pass.url, pass.pass.expose(), options)
                .await
                .unwrap();
            let film = Film {
                who,
                show: Show::Screen,
            };
            ada.watch(film, Some(Size::Large));
            let (mut shows, mut news) = Shows::new(Pictures::default());
            for style in [Style::Text, Style::Video] {
                let (feed, ended) = Feed::new(None);
                let shared =
                    shows.send(&room, Show::Screen, share(1, style), (feed.clone(), ended));
                for at in 0..100 {
                    feed.give(drawn(Show::Screen, at));
                    tokio::time::sleep(Duration::from_millis(33)).await;
                }
                assert_eq!(news.recv().await.unwrap().1, Showing::On);
                drop(shared);
            }
            room.close().await.unwrap();
            drop(ada.setup);
            assert_eq!(timeout(WAIT, ada.call).await.unwrap().unwrap(), None);
            if round % 4 == 0 {
                held.push(memory());
                let minute = begun.elapsed().as_secs() / 60;
                println!(
                    "SEEN {minute} min, {round} calls: {} MiB",
                    held[held.len() - 1]
                );
            }
        }
        // The first of three parts warms up.
        let part = held.len() / 3;
        let mean = |held: &[u64]| held.iter().sum::<u64>() / held.len() as u64;
        let (then, now) = (mean(&held[part..2 * part]), mean(&held[2 * part..]));
        assert!(now <= then + then / 10 + 8, "{then} MiB, then {now} MiB");
    });
}
