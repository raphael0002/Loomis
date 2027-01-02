use std::time::Instant;

use super::*;

/// How strong `hertz` is in the channel `at` of `heard`.
fn tone(heard: &[i16], at: usize, hertz: f64) -> f64 {
    let samples = heard.iter().skip(at).step_by(2);
    let (mut across, mut up, mut count) = (0., 0., 0.);
    for (n, sample) in samples.enumerate() {
        let turn = f64::from(u32::try_from(n).unwrap()) * hertz / f64::from(RATE);
        let (sin, cos) = (turn * std::f64::consts::TAU).sin_cos();
        across += f64::from(*sample) * cos;
        up += f64::from(*sample) * sin;
        count += 1.;
    }
    2. * f64::hypot(across, up) / f64::max(count, 1.)
}

fn hears(source: Source) -> Vec<i16> {
    let ends = Arc::new(AtomicBool::new(false));
    let end = ends.clone();
    let timer = thread::spawn(move || {
        thread::sleep(Duration::from_secs(2));
        end.store(true, Ordering::Release);
    });
    let (begun, mut first, mut heard) = (Instant::now(), None, Vec::new());
    listen(source, &ends, |part| {
        first.get_or_insert_with(|| begun.elapsed());
        heard.extend_from_slice(part);
    });
    timer.join().unwrap();
    println!(
        "SOUND first after {first:.0?}, {} ms in 2 s",
        heard.len() / 96
    );
    heard
}

/// The window plays 440 Hz on the left and 660 Hz on the right, so faintly that nobody hears it.
#[test]
#[ignore = "needs a window that plays the tone: its number in LOOMIS_FILM_WINDOW"]
fn a_window_is_heard_and_loomis_is_not() {
    let id = std::env::var("LOOMIS_FILM_WINDOW")
        .unwrap()
        .parse()
        .unwrap();
    let window = Source {
        kind: Kind::Window,
        id,
    };
    let whole = Source {
        kind: Kind::Screen,
        id: 0,
    };
    for source in [window, whole] {
        let heard = hears(source);
        let (left, right) = (tone(&heard, 0, 440.), tone(&heard, 1, 660.));
        println!("SOUND {:?}: left {left:.0}, right {right:.0}", source.kind);
        assert!(left > 20. && right > 20.);
        assert!(tone(&heard, 0, 660.) < left / 10., "the sides stay apart");
    }
    // What this program starts belongs to it. 523 Hz is played by nobody else.
    let own = std::env::var("LOOMIS_OWN_TONE").unwrap();
    let play =
        format!("$p = New-Object Media.SoundPlayer '{own}'; $p.PlayLooping(); Start-Sleep 6");
    let mut plays = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &play])
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_secs(3));
    let heard = hears(whole);
    plays.kill().unwrap();
    plays.wait().unwrap();
    assert!(tone(&heard, 0, 440.) > 20., "the others go on");
    assert!(tone(&heard, 0, 523.) < 2., "{}", tone(&heard, 0, 523.));
}

#[test]
fn a_window_that_is_gone_is_silent() {
    let source = Source {
        kind: Kind::Window,
        id: u64::MAX,
    };
    listen(source, &AtomicBool::new(false), |_| panic!("a sound"));
}
