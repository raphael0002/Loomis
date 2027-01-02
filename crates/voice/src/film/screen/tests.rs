use livekit::webrtc::prelude::VideoBuffer;

use super::*;

#[test]
fn a_captured_screen_fits_into_the_call() {
    // A row is longer than its pixels: some capturers leave room at the end.
    let stride = 2560 * 4 + 64;
    let white = vec![255; stride as usize * 1600];
    let packed = pack_pixels(&white, stride, (2560, 1600), Style::Text.size()).unwrap();
    assert_eq!((packed.width(), packed.height()), (2560, 1600), "as it is");
    assert!(packed.data().0[..2560].iter().all(|bright| *bright > 230));

    let window = pack_pixels(&white, stride, (801, 601), Style::Text.size()).unwrap();
    assert_eq!((window.width(), window.height()), (800, 600));
    let video = pack_pixels(&white, stride, (2560, 1600), Style::Video.size()).unwrap();
    assert_eq!((video.width(), video.height()), (1920, 1200));
    let large = vec![255; 3840 * 4 * 2160];
    let large = pack_pixels(&large, 3840 * 4, (3840, 2160), Style::Text.size()).unwrap();
    assert_eq!((large.width(), large.height()), (2560, 1440));
}

#[test]
fn what_is_no_picture_is_left_out() {
    let room = Style::Text.size();
    assert!(pack_pixels(&[], 0, (0, 0), room).is_none());
    assert!(pack_pixels(&[0; 10], 40, (10, 10), room).is_none());
    assert!(pack_pixels(&[0; 400], 20, (10, 10), room).is_none());
}

#[test]
fn a_window_that_is_not_there_is_gone() {
    let (feed, mut ended) = Feed::new(None);
    let source = Source {
        kind: Kind::Window,
        id: u64::MAX,
    };
    start(source, Style::Text, &feed);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        let limit = std::time::Duration::from_secs(20);
        let told = tokio::time::timeout(limit, ended.wait_for(Option::is_some)).await;
        assert_eq!(*told.unwrap().unwrap(), Some(NotShown::Gone));
    });
}

#[test]
fn windows_that_nobody_sees_are_not_offered() {
    let (clear, full) = (vec![0; 400], vec![255; 400]);
    assert!(is_seen(800, 600, &full));
    assert!(!is_seen(1, 1, &full));
    assert!(!is_seen(2560, 45, &full), "a bar");
    assert!(!is_seen(2560, 1600, &clear), "a clear sheet");
}

/// Pictures a second that are taken from a screen that has `there`.
#[cfg(windows)]
fn taken(there: u64, step: Duration) -> usize {
    let begun = Instant::now();
    let every = Duration::from_nanos(1_000_000_000 / there);
    let mut pace = Pace::new(step, begun);
    let (mut now, mut count) = (Duration::ZERO, 0);
    while now < Duration::from_secs(10) {
        // The next one that the screen has.
        let next = now.as_nanos().div_ceil(every.as_nanos());
        now = every * u32::try_from(next).unwrap();
        count += 1;
        let rest = pace.rest(begun + now);
        now += rest.max(Duration::from_micros(1));
    }
    count / 10
}

#[cfg(windows)]
#[test]
fn what_breaks_down_begins_again_but_not_for_ever() {
    let (mut tries, begun) = (Tries::default(), Instant::now());
    let after = |seconds| begun + Duration::from_secs(seconds);
    assert!((0..5).all(|n| tries.again(after(n))));
    assert!(!tries.again(after(6)), "it never holds");
    assert!(tries.again(after(60)), "that was long ago");
}

#[cfg(windows)]
#[test]
fn pictures_are_spread_evenly() {
    let step = Duration::from_secs(1) / 60;
    assert_eq!(taken(60, step), 60, "every one of a film");
    assert_eq!(taken(240, step), 60, "one of four");
    assert!((59..=60).contains(&taken(165, step)));
    assert_eq!(taken(24, step), 24, "a slow film loses none");

    let begun = Instant::now();
    let mut pace = Pace::new(step, begun);
    let late = begun + Duration::from_secs(5);
    assert!(pace.rest(late) <= step, "nothing is made up for");
    assert!(pace.rest(late + step) > step / 2);
}

/// How long it takes until what can be shared is there, before, during and after a share. Only
/// times are printed.
#[test]
#[ignore = "measures by hand, needs a window: its number in LOOMIS_FILM_WINDOW"]
fn what_is_offered_comes_at_once() {
    let id = std::env::var("LOOMIS_FILM_WINDOW")
        .unwrap()
        .parse()
        .unwrap();
    let kind = Kind::Window;
    let look = |when: &str| {
        let begun = Instant::now();
        let mut offers = offers();
        while let Some(offer) = offers.blocking_recv() {
            let (kind, seen) = (offer.source.kind, offer.picture.is_some());
            println!(
                "OFFER {when} {kind:?} picture {seen} after {:.0?}",
                begun.elapsed()
            );
        }
        println!("OFFER {when} all after {:.0?}", begun.elapsed());
    };
    look("before");
    let screen = list(Kind::Screen)[0].id();
    let window = Source { kind, id };
    let whole = Source {
        kind: Kind::Screen,
        id: screen,
    };
    for (source, card) in [
        (window, true),
        (whole, true),
        (window, false),
        (whole, false),
    ] {
        let (feed, _ended) = Feed::new(None);
        if card {
            start(source, Style::Video, &feed);
        } else {
            let take = Take::new(feed.clone(), feed.begin());
            for eye in 0..3 {
                let take = take.clone();
                thread::spawn(move || run(source, Style::Video, &take, eye, true));
            }
        }
        thread::sleep(Duration::from_secs(2));
        let what = format!("{:?} card {card}", source.kind);
        look(&format!("during {what}"));
        feed.stop();
        look(&format!("after {what}"));
    }
}

#[test]
fn one_that_never_answers_holds_nobody_up() {
    let slow = Duration::from_millis(150);
    let look = |at: &usize| {
        if *at == 1 {
            thread::sleep(Duration::from_secs(5));
        }
        (*at != 3).then_some(*at)
    };
    let begun = Instant::now();
    let mut told = Vec::new();
    look_at((0..12).collect(), look, slow, |at, seen| {
        told.push(match seen {
            Seen::Picture(_) => (at, "picture"),
            Seen::Nothing => (at, "nothing"),
            Seen::Slow => (at, "slow"),
        });
        true
    });
    assert!(begun.elapsed() < Duration::from_secs(2));
    assert_eq!(told.pop(), Some((1, "slow")), "by its name");
    told.sort_unstable();
    let others = (0..12).filter(|at| *at != 1);
    let others = others.map(|at| (at, if at == 3 { "nothing" } else { "picture" }));
    assert_eq!(told, others.collect::<Vec<_>>());
}

#[test]
fn nobody_looks_on_once_the_dialog_is_closed() {
    let mut told = 0;
    let slow = Duration::from_secs(1);
    look_at(
        vec![(); 50],
        |()| Some(()),
        slow,
        |_, _| {
            told += 1;
            told < 3
        },
    );
    assert_eq!(told, 3);
}

/// A driver that is stuck can hold up everybody who opens the card: neither the list nor the next
/// share may wait for that.
#[test]
#[ignore = "needs a screen"]
fn the_list_comes_however_often_a_screen_is_shared() {
    let list = |n: usize| {
        let (begun, mut offers) = (Instant::now(), offers());
        loop {
            match offers.try_recv() {
                Ok(offer) if offer.source.kind == Kind::Screen => {
                    return (offer.source, begun.elapsed());
                }
                Ok(_) => {}
                Err(_) => {
                    assert!(
                        begun.elapsed() < Duration::from_secs(3),
                        "{n}: no screen is listed"
                    );
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }
    };
    let mut longest = (Duration::ZERO, Duration::ZERO);
    for n in 0..40 {
        let (screen, listed) = list(n);
        thread::sleep(Duration::from_millis(350));
        let (feed, _ended) = Feed::new(None);
        let begun = Instant::now();
        start(screen, [Style::Text, Style::Video][n % 2], &feed);
        while feed.size.borrow().is_none() {
            assert!(
                begun.elapsed() < Duration::from_secs(6),
                "{n}: no picture comes"
            );
            thread::sleep(Duration::from_millis(5));
        }
        longest = (longest.0.max(listed), longest.1.max(begun.elapsed()));
        thread::sleep(Duration::from_millis(1200));
        feed.stop();
        thread::sleep(Duration::from_millis(400));
    }
    println!(
        "TRY longest wait: list {:?}, picture {:?}",
        longest.0, longest.1
    );
}

#[cfg(windows)]
#[test]
fn what_is_stuck_hands_over_and_never_comes_between_again() {
    let limit = Duration::from_millis(60);
    let picture = |wide| Shared::from(I420Buffer::new(wide, 100));
    let (feed, ended) = Feed::new(None);
    let stuck = Take::new(feed.clone(), feed.begin());
    assert!(stuck.is_stuck(limit));
    let other = stuck.hand_over(true).unwrap();
    assert!(!stuck.goes_on() && other.goes_on());

    // It comes to itself after all: nobody sees that picture, and nobody hears that it failed.
    stuck.give_next(picture(200), 1);
    stuck.fail(NotShown::Gone);
    assert!(stuck.hand_over(false).is_none());
    assert!(feed.size.borrow().is_none() && ended.borrow().is_none() && other.goes_on());

    // A picture that comes at the last moment counts, and it is not stuck.
    other.give_next(picture(300), 1);
    assert_eq!(*feed.size.borrow(), Some((300, 100)));
    assert!(!other.is_stuck(limit) && other.hand_over(true).is_none());

    // One that had pictures and broke down hands over as well, unless something else is shared.
    let third = other.hand_over(false).unwrap();
    let newer = Take::new(feed.clone(), feed.begin());
    assert!(!third.is_stuck(limit) && third.hand_over(false).is_none());
    third.fail(NotShown::Gone);
    assert!(newer.goes_on() && ended.borrow().is_none());

    newer.fail(NotShown::Refused);
    assert_eq!(*ended.borrow(), Some(NotShown::Refused));
    assert!(!newer.is_stuck(limit) && newer.hand_over(true).is_none());
}

#[test]
#[ignore = "needs a screen"]
fn a_screen_is_seen_without_the_card_too() {
    let screen = list(Kind::Screen)[0].id();
    let source = Source {
        kind: Kind::Screen,
        id: screen,
    };
    for style in [Style::Text, Style::Video] {
        let (feed, ended) = Feed::new(None);
        let begun = Instant::now();
        open_eyes(source, style, &Take::new(feed.clone(), feed.begin()), false);
        while feed.size.borrow().is_none() {
            assert!(begun.elapsed() < Duration::from_secs(3), "{ended:?}");
            thread::sleep(Duration::from_millis(5));
        }
        println!(
            "TRY {style:?} without: {:?} after {:?}",
            *feed.size.borrow(),
            begun.elapsed()
        );
        thread::sleep(Duration::from_secs(1));
        assert!(ended.borrow().is_none());
        feed.stop();
    }
}
