//! The theme changing outward from its button. At the press the window is pictured as it looks,
//! the whole app takes the new theme under that picture, and the picture dissolves along a wide,
//! soft, round front. So everything the front touches changes there and then, and nothing before
//! or after it. A second press turns the front back. With Reduce motion on, or where the window
//! cannot be pictured, the theme just changes.
use std::{
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, Bounds, Corners, Global, Image, ImageFormat, Pixels, Point, RenderImage, Size, Window,
    canvas, deferred, div, point, prelude::*,
};

use super::{Forced, Mode, Palette, palette, sync, system};
use crate::{motion, scale::px, spots};

/// The spot of the title bar's theme button.
pub(crate) const BUTTON: &str = "theme";
/// From the first frame until the farthest corner is in the new theme.
const RUN: Duration = Duration::from_millis(700);
/// How wide the front is, from the old theme whole to the new one whole.
const FRONT: f32 = 320.;
/// The steps the picture fades in across the front: enough that none shows.
const STEPS: u8 = 64;
/// The front is drawn in rows. Their highest, and how far its edge may move sideways from one to
/// the next, in the monitor's pixels.
const ROW: f32 = 12.;
const SHIFT: f32 = 4.;

struct Wave {
    from: Point<Pixels>,
    /// The window in the theme it had.
    was: Arc<RenderImage>,
    area: Size<Pixels>,
    /// The theme inside the front, and whether the front is on its way out or back.
    to: Mode,
    out: bool,
    /// How far it had come, 0 to 1, at `since`: its first frame, as making the picture takes time
    /// that the front must not skip.
    start: f32,
    since: Option<Instant>,
    /// Whether the app follows the computer once the front is back at the button.
    follow: bool,
}

impl Global for Wave {}

impl Wave {
    /// How far the front has come, from 0 at the button to 1 past the farthest corner.
    fn progress(&self, now: Instant) -> f32 {
        let run = self.since.map_or(0., |since| {
            now.saturating_duration_since(since).as_secs_f32() / RUN.as_secs_f32()
        });
        let progress = if self.out {
            self.start + run
        } else {
            self.start - run
        };
        progress.clamp(0., 1.)
    }

    /// The theme the app has once the front is done.
    const fn bound(&self) -> Mode {
        if self.out { self.to } else { other(self.to) }
    }

    const fn over(&self, progress: f32) -> bool {
        if self.out {
            progress >= 1.
        } else {
            progress <= 0.
        }
    }
}

const fn other(mode: Mode) -> Mode {
    match mode {
        Mode::Dark => Mode::Light,
        Mode::Light => Mode::Dark,
    }
}

/// Changes to the other theme, or back while a change is on its way.
pub(crate) fn toggle(window: &mut Window, cx: &mut App) {
    // Once the menu it was picked from has closed.
    window.defer(cx, turn);
}

/// Changes to `forced`, or to the computer's theme from now on.
pub(super) fn lead(forced: Option<Mode>, window: &mut Window, cx: &mut App) {
    let to = forced.unwrap_or_else(|| system(window));
    let bound = cx.try_global::<Wave>().map(Wave::bound);
    if bound.unwrap_or_else(|| palette(cx).mode) != to {
        turn(window, cx);
    }
    let back = |wave: &Wave| !wave.out;
    if cx.try_global::<Wave>().is_some_and(back) {
        // Until it is over the app is in the theme the front turned back from.
        cx.global_mut::<Wave>().follow = forced.is_none();
    } else {
        force(forced, cx);
    }
    window.refresh();
}

fn force(mode: Option<Mode>, cx: &mut App) {
    if let Some(mode) = mode {
        cx.set_global(Forced(mode));
    } else if cx.has_global::<Forced>() {
        cx.remove_global::<Forced>();
    }
}

fn turn(window: &mut Window, cx: &mut App) {
    let now = now(cx);
    if cx.has_global::<Wave>() {
        let wave = cx.global_mut::<Wave>();
        wave.start = wave.progress(now);
        wave.out = !wave.out;
        wave.since = Some(now);
        wave.follow = false;
        return;
    }
    let to = other(palette(cx).mode);
    let picture = if cx.reduce_motion() {
        None
    } else {
        picture(window, cx)
    };
    set(to, window, cx);
    window.refresh();
    let Some(was) = picture else {
        return;
    };
    let from = spots::named(BUTTON).map_or_else(
        || point(window.viewport_size().width / 2., px(0.)),
        |button| button.center(),
    );
    cx.set_global(Wave {
        from,
        was,
        area: window.viewport_size(),
        to,
        out: true,
        start: 0.,
        since: None,
        follow: false,
    });
    window.on_next_frame(step);
}

/// The window as it is now: the frame on screen may still show the menu this was picked from.
fn picture(window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    window.refresh();
    window.draw(cx).clear(cx);
    let drawn = window.render_to_image().ok()?;
    // The plainest format GPUI reads: a few words, then the pixels as they are.
    let mut bytes = format!(
        "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
        drawn.width(),
        drawn.height()
    )
    .into_bytes();
    bytes.extend_from_slice(drawn.as_raw());
    let image = Image::from_bytes(ImageFormat::Pnm, bytes);
    image.to_image_data(cx.svg_renderer()).ok()
}

fn set(to: Mode, window: &mut Window, cx: &mut App) {
    cx.set_global(Forced(to));
    sync(window, cx);
}

/// Moves the change on, once a frame until it is over.
fn step(window: &mut Window, cx: &mut App) {
    let now = now(cx);
    if !cx.has_global::<Wave>() {
        return;
    }
    let wave = cx.global_mut::<Wave>();
    wave.since.get_or_insert(now);
    // A picture of another size than the window's would be stretched.
    if wave.area != window.viewport_size() || wave.over(wave.progress(now)) {
        let wave = cx.remove_global::<Wave>();
        if !wave.out {
            set(wave.bound(), window, cx);
            if wave.follow {
                force(None, cx);
            }
        }
        // Its memory only: the next frame no longer draws it.
        window.drop_image(wave.was).ok();
    } else {
        window.on_next_frame(step);
    }
    window.refresh();
}

/// What is left of the old theme, over everything else in the window: the last child of its root.
/// Nothing while no change is on.
pub(crate) fn front(window: &Window, cx: &App) -> Option<impl IntoElement> {
    let wave = cx.try_global::<Wave>()?;
    let area = window.viewport_size();
    let wide = f32::from(px(FRONT));
    let run = motion::cubic_bezier(0.35, 0., 0.35, 1., wave.progress(now(cx)));
    let edge = (f32::from(reach(wave.from, area)) + wide) * run;
    let device = window.scale_factor();
    let from = wave.from;
    let rows: Arc<[Range<f32>]> = rows(from, edge - wide / 2., area, device).into();
    let bands = (0..=STEPS).map(|band| {
        let (was, rows) = (wave.was.clone(), rows.clone());
        // The last band is everything the front has not reached.
        let along = |band: u8| f32::from(band) / f32::from(STEPS);
        let inner = edge - wide * (1. - along(band));
        let outer = if band == STEPS {
            f32::INFINITY
        } else {
            edge - wide * (1. - along(band + 1))
        };
        let whole = Bounds::new(point(gpui_kit::px(0.), gpui_kit::px(0.)), area);
        let paint = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                window.paint_layer(|window| {
                    for part in ring(from, inner..outer, area.width, device, &rows) {
                        window
                            .paint_image(part, whole, Corners::default(), was.clone(), 0, false)
                            .ok();
                    }
                });
            },
        );
        let left = if band == STEPS {
            1.
        } else {
            let along = along(band) + 0.5 / f32::from(STEPS);
            along * along * (3. - 2. * along)
        };
        div()
            .absolute()
            .inset_0()
            .opacity(left)
            .child(paint.absolute().inset_0())
    });
    let picture = div().absolute().inset_0().children(bands);
    Some(deferred(picture).with_priority(usize::MAX))
}

/// Rows down a window of `area`, in the monitor's pixels: low where a circle of `radius` round
/// `from` is flat and its edge moves far from one row to the next, high where it is steep.
fn rows(from: Point<Pixels>, radius: f32, area: Size<Pixels>, device: f32) -> Vec<Range<f32>> {
    let tall = (f32::from(area.height) * device).ceil();
    let (y, radius) = (f32::from(from.y) * device, radius * device);
    let mut rows = Vec::new();
    let mut top = 0.;
    while top < tall {
        let away = (top - y).abs();
        let half = (radius * radius - away * away).max(0.).sqrt();
        let bottom = f32::min(top + (SHIFT * half / away).clamp(1., ROW).floor(), tall);
        rows.push(top..bottom);
        top = bottom;
    }
    rows
}

/// The parts of a window `wide` across whose distance from `from` is in `radii`: rectangles on
/// whole pixels of the monitor, so that two rings with a radius in common meet without a gap or
/// an overlap.
fn ring(
    from: Point<Pixels>,
    radii: Range<f32>,
    wide: Pixels,
    device: f32,
    rows: &[Range<f32>],
) -> Vec<Bounds<Pixels>> {
    let (x, y) = (f32::from(from.x) * device, f32::from(from.y) * device);
    let wide = (f32::from(wide) * device).ceil();
    let mut parts: Vec<Bounds<Pixels>> = Vec::new();
    for row in rows {
        let away = f32::midpoint(row.start, row.end) - y;
        // How far to each side of `from` a radius reaches in this row; `None` if not at all.
        let half = |radius: f32| {
            let radius = radius * device;
            (radius > away.abs()).then(|| (radius * radius - away * away).sqrt())
        };
        let Some(outer) = half(radii.end) else {
            continue;
        };
        let at = |x: f32| x.clamp(0., wide).round();
        let (left, right) = (at(x - outer), at(x + outer));
        let sides = match half(radii.start) {
            Some(inner) => [(left, at(x - inner)), (at(x + inner), right)],
            None => [(left, right), (right, right)],
        };
        for (left, right) in sides.into_iter().filter(|(left, right)| right > left) {
            let part = Bounds::from_corners(
                point(left, row.start).map(|at| gpui_kit::px(at / device)),
                point(right, row.end).map(|at| gpui_kit::px(at / device)),
            );
            match parts.last_mut() {
                // Full rows under each other are one part.
                Some(above)
                    if above.left() == part.left()
                        && above.right() == part.right()
                        && above.bottom() == part.top() =>
                {
                    above.size.height += part.size.height;
                }
                _ => parts.push(part),
            }
        }
    }
    parts
}

fn now(cx: &App) -> Instant {
    cx.background_executor().now()
}

/// From `from` to the farthest corner of a window of `size`.
fn reach(from: Point<Pixels>, size: Size<Pixels>) -> Pixels {
    let across = from.x.max(size.width - from.x);
    let down = from.y.max(size.height - from.y);
    gpui_kit::px(f32::from(across).hypot(f32::from(down)))
}

/// A part of the page. The front is drawn over them all, so it only draws it.
pub(crate) fn zone<E>(
    _key: impl Into<gpui_kit::ElementId>,
    p: &Palette,
    draw: impl FnOnce(&Palette) -> E,
) -> E {
    draw(p)
}

#[cfg(test)]
mod tests;
