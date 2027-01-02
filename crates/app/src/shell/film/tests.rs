use std::time::{Duration, Instant};

use gpui_kit::{Bounds, point, px, size};

use super::{Play, Reel, score, stage::Lens};

#[test]
fn runs_rests_and_goes_on() {
    let start = Instant::now();
    let mut reel = Reel::default();
    let mut clock = start;
    let mut run = |reel: &mut Reel, play, frames: u32| {
        let mut last = (0., false);
        for _ in 0..frames {
            clock += Duration::from_millis(16);
            last = reel.turn(clock, play);
        }
        last
    };
    assert!(
        run(&mut reel, Play::Run, 1).1,
        "the first frame asks for more"
    );
    let (at, _) = run(&mut reel, Play::Run, 125);
    assert!(
        (1.6..1.8).contains(&at),
        "a soft start, then real time: {at}"
    );
    // Someone types: it slows to a stop within .6 s and asks for no more frames.
    let (slowed, more) = run(&mut reel, Play::Rest, 40);
    assert!(!more);
    assert!((0.2..0.4).contains(&(slowed - at)), "{at} {slowed}");
    let (held, more) = run(&mut reel, Play::Held, 3);
    assert!((held - slowed).abs() < f32::EPSILON && !more);
    // Away for a minute: it goes on from where it was.
    let (on, more) = run(&mut reel, Play::Run, 1);
    assert!(more && on - held < 0.06);
    assert_eq!(run(&mut reel, Play::Still, 1), (score::POSTER, false));
}

#[test]
fn a_late_frame_does_not_jump() {
    let start = Instant::now();
    let mut reel = Reel::default();
    reel.turn(start, Play::Run);
    let (at, _) = reel.turn(start + Duration::from_secs(30), Play::Run);
    assert!(at <= super::LATE, "{at}");
}

/// The film follows its blue shape: it stays in the picture, clear of the words below.
#[test]
fn the_story_stays_in_the_picture() {
    for (wide, tall) in [(660., 868.), (464., 868.), (660., 640.), (900., 1300.)] {
        let panel = Bounds::new(point(px(700.), px(56.)), size(px(wide), px(tall)));
        let scale = if wide > 660. { wide / 660. } else { 1. };
        for frame in 114..618_u16 {
            let t = f32::from(frame) / 60.;
            let lens = Lens::new(score::camera(t), panel, scale);
            let (x, y) = lens.place(score::hero(t).area.center());
            let (x, y) = ((x - 700.) / wide, (y - 56.) / tall);
            assert!((0.08..0.92).contains(&x), "{wide}x{tall} at {t}: {x}");
            assert!((0.05..0.62).contains(&y), "{wide}x{tall} at {t}: {y}");
        }
    }
}

/// Draws the installer's pictures into `installer/art`, from the sign-in screen's own wall, the
/// theme wave's soft round front and the mark. Run after any of the three changed:
///   `cargo test -p app installer_pictures -- --ignored`
#[test]
#[ignore = "opens windows and writes the installer's pictures"]
#[allow(clippy::too_many_lines, reason = "one script")]
fn installer_pictures() {
    use gpui_kit::{
        App, AppContext as _, Bounds, Context, IntoElement, Render, Window, WindowBounds,
        WindowOptions, application, div, point, prelude::*, size,
    };

    use crate::{theme, ui::tokens};

    struct Picture {
        mode: theme::Mode,
        kind: Kind,
        by: f32,
    }
    #[derive(Clone, Copy)]
    enum Kind {
        /// The installer's window, 596 by 432 at 100 %.
        Start,
        /// The disk image's window, 640 by 400.
        Disk,
    }
    impl Render for Picture {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let p = theme::Palette::new(self.mode);
            let page = tokens::page(self.mode);
            let by = self.by / window.scale_factor();
            let (front, mark) = match self.kind {
                Kind::Start => (FRONT_START, Some((0.5, 0.262))),
                Kind::Disk => (FRONT_DISK, None),
            };
            let ground = p.surface;
            let wall = gpui_kit::canvas(
                |_, _, _| (),
                move |panel, (), window, cx| {
                    let shot = super::score::Shot {
                        middle: 0.5,
                        ..score::camera(score::POSTER)
                    };
                    let lens = Lens::new(shot, panel, by);
                    let mut stage = super::stage::Stage::new(lens, panel, window, cx);
                    super::wall::draw(&mut stage, &page, score::POSTER);
                    stage.cover(&"installer/front".into(), front, 100., ground);
                },
            );
            div()
                .size_full()
                .relative()
                .bg(ground)
                .overflow_hidden()
                .child(wall.absolute().inset_0())
                .when(matches!(self.kind, Kind::Disk), |picture| {
                    picture.children(way(&page, by))
                })
                .when_some(mark, |picture, (x, y)| {
                    let side = 60. * by;
                    picture.child(
                        div()
                            .absolute()
                            .left(px(596. * by * x - side / 2.))
                            .top(px(432. * by * y - side / 2.))
                            .child(theme::logo(px(side))),
                    )
                })
        }
    }

    /// The arrow from the app to Applications, and how the first start goes while Apple does not
    /// know Loomis. Above them stand the icons, as `installer/macos/disk.py` places them.
    fn way(page: &tokens::PageColors, by: f32) -> [gpui_kit::Div; 3] {
        let line = |top: f32, size: f32, text: &'static str| {
            div()
                .absolute()
                .left_0()
                .top(px(top * by))
                .w_full()
                .text_center()
                .font_family(theme::FONT)
                .text_size(px(size * by))
                .text_color(page.tx2)
                .child(text)
        };
        let arrow = div()
            .absolute()
            .left(px(298. * by))
            .top(px(156. * by))
            .child(crate::ui::icon(
                crate::icons::Icon::ArrowRight,
                44. * by,
                page.mu2,
            ));
        let first = "The first time, macOS says it cannot check Loomis. Open it once, then go to";
        let then = "System Settings \u{2192} Privacy & Security \u{2192} Open Anyway";
        [arrow, line(292., 13., first), line(312., 13., then)]
    }

    const FRONT_START: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100"><radialGradient id="g" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1" gradientTransform="translate(50 46) scale(66 92)"><stop offset=".4"/><stop offset=".55" stop-opacity=".94"/><stop offset=".72" stop-opacity=".66"/><stop offset="1" stop-opacity=".2"/></radialGradient><rect width="100" height="100" fill="url(#g)"/></svg>"#;
    const FRONT_DISK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100"><radialGradient id="g" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1" gradientTransform="translate(50 50) scale(70 96)"><stop offset=".5"/><stop offset=".62" stop-opacity=".95"/><stop offset=".78" stop-opacity=".7"/><stop offset="1" stop-opacity=".25"/></radialGradient><rect width="100" height="100" fill="url(#g)"/></svg>"#;

    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../installer/art");
    std::fs::create_dir_all(&folder).unwrap();
    application()
        .with_assets(theme::Assets)
        .run(move |cx: &mut App| {
            theme::init(cx);
            theme::load_fonts(cx).unwrap();
            cx.spawn(async move |cx| {
                let modes = [("light", theme::Mode::Light), ("dark", theme::Mode::Dark)];
                for (name, mode) in modes {
                    // What Inno Setup says its window is at 100, 150, 200 and 300 % (WizardBackImageFile).
                    let start =
                        [(100, 596.), (150, 994.), (200, 1272.), (300, 1987.)].map(|(at, wide)| {
                            (Kind::Start, wide / 596., format!("start-{name}-{at}.png"))
                        });
                    let disk = [(1., "disk.png"), (2., "disk@2x.png")]
                        .map(|(by, file)| (Kind::Disk, by, file.to_owned()));
                    let disk = disk.into_iter().filter(|_| mode == theme::Mode::Light);
                    for (kind, by, file) in start.into_iter().chain(disk) {
                        let (wide, tall) = match kind {
                            Kind::Start => (596., 432.),
                            Kind::Disk => (640., 400.),
                        };
                        let bounds =
                            Bounds::new(point(px(0.), px(0.)), size(px(wide * by), px(tall * by)));
                        let options = WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(bounds)),
                            titlebar: None,
                            show: false,
                            focus: false,
                            ..WindowOptions::default()
                        };
                        let window = cx
                            .open_window(options, move |_, cx| {
                                cx.new(|_| Picture { mode, kind, by })
                            })
                            .await
                            .unwrap();
                        // The picture is measured in the monitor's pixels, whatever its scale.
                        let (wide, tall) = ((wide * by).round(), (tall * by).round());
                        for _ in 0..100 {
                            let there = cx
                                .update_window(window.into(), |_, window, _| {
                                    let device = window.scale_factor();
                                    let now = window.viewport_size();
                                    let now = (f32::from(now.width), f32::from(now.height));
                                    let there = (now.0 * device - wide).abs() < 0.5
                                        && (now.1 * device - tall).abs() < 0.5;
                                    if !there {
                                        window.resize(size(px(wide / device), px(tall / device)));
                                    }
                                    there
                                })
                                .unwrap();
                            if there {
                                break;
                            }
                            let pause = std::time::Duration::from_millis(20);
                            cx.background_executor().timer(pause).await;
                        }
                        cx.update_window(window.into(), |_, window, cx| {
                            window.refresh();
                            window.draw(cx).clear(cx);
                            let picture = window.render_to_image().unwrap();
                            println!(
                                "{file}: {:?} at {}",
                                picture.dimensions(),
                                window.scale_factor()
                            );
                            picture.save(folder.join(&file)).unwrap();
                        })
                        .unwrap();
                    }
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
