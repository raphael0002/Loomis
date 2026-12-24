//! The theme spreading from its button: the new theme's colour sweeps out from there with a soft
//! front, the theme changes while the page is covered, and the page opens again from the same
//! point. With Reduce motion on, the theme just changes.
use std::time::{Duration, Instant};

use gpui_kit::{
    App, BorderStyle, Bounds, BoxShadow, Corners, Edges, Global, Pixels, Point, Rgba, Size, Window,
    canvas, deferred, point, prelude::*, quad, size, transparent_black,
};

use super::{Forced, Mode, Palette, palette, sync};
use crate::{motion, scale::px, spots};

/// The spot of the title bar's theme button.
pub(crate) const BUTTON: &str = "theme";

const SWEEP: Duration = Duration::from_millis(280);
const OPEN: Duration = Duration::from_millis(460);
/// The colour's soft front reaches this far to each side of its edge: twice its blur.
const FRONT: f32 = 56.;
/// The soft edge the page opens with: this many bands, each this wide.
const BANDS: u8 = 12;
const BAND: f32 = 3.;

#[derive(Clone, Copy)]
enum Stage {
    Sweep(Instant),
    /// The new theme is set and drawing its first frame under the colour; however long that
    /// takes, the page opens from the start.
    Landing,
    Open(Instant),
}

struct Wave {
    from: Point<Pixels>,
    to: Mode,
    stage: Stage,
}

impl Global for Wave {}

/// Changes to the other theme. A second press before the first has landed takes it back.
pub(crate) fn toggle(window: &mut Window, cx: &mut App) {
    if let Some(Stage::Sweep(_)) = cx.try_global::<Wave>().map(|wave| wave.stage) {
        cx.remove_global::<Wave>();
        window.refresh();
        return;
    }
    let to = match palette(cx).mode {
        Mode::Dark => Mode::Light,
        Mode::Light => Mode::Dark,
    };
    if cx.reduce_motion() {
        return set(to, window, cx);
    }
    let from = spots::named(BUTTON).map_or_else(
        || point(window.viewport_size().width / 2., px(0.)),
        |button| button.center(),
    );
    cx.set_global(Wave {
        from,
        to,
        stage: Stage::Sweep(now(cx)),
    });
    window.refresh();
    window.on_next_frame(step);
}

fn set(to: Mode, window: &mut Window, cx: &mut App) {
    cx.set_global(Forced(to));
    sync(window, cx);
}

/// Moves the wave on, once a frame until it is over.
fn step(window: &mut Window, cx: &mut App) {
    let Some(wave) = cx.try_global::<Wave>() else {
        return;
    };
    let to = wave.to;
    let now = now(cx);
    let next = match wave.stage {
        Stage::Sweep(since) if now - since >= SWEEP => {
            set(to, window, cx);
            Some(Stage::Landing)
        }
        Stage::Landing => Some(Stage::Open(now)),
        Stage::Open(since) if now - since >= OPEN => None,
        going => Some(going),
    };
    if let Some(stage) = next {
        cx.global_mut::<Wave>().stage = stage;
        window.on_next_frame(step);
    } else {
        cx.remove_global::<Wave>();
    }
    window.refresh();
}

/// The wave over everything in the window; it takes no clicks.
pub(crate) fn layer(cx: &App) -> Option<impl IntoElement + use<>> {
    let wave = cx.try_global::<Wave>()?;
    let (from, stage) = (wave.from, wave.stage);
    let colour = Palette::new(wave.to).surface;
    let now = now(cx);
    let paint = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let far = reach(from, bounds.size);
        match stage {
            Stage::Sweep(since) => {
                let t = motion::cubic_bezier(0.45, 0., 0.85, 0.7, share(now - since, SWEEP));
                sweep(from, (far + px(FRONT)) * t, colour, window);
            }
            Stage::Landing => open(from, px(0.), far, colour, window),
            Stage::Open(since) => {
                let t = motion::cubic_bezier(0.35, 0.1, 0.25, 1., share(now - since, OPEN));
                let soft = px(BAND * f32::from(BANDS));
                open(from, (far + soft) * t, far, colour, window);
            }
        }
    };
    // Popups are drawn late, too: the wave goes over them.
    Some(deferred(canvas(|_, _, _| (), paint).absolute().inset_0()).with_priority(9))
}

fn now(cx: &App) -> Instant {
    cx.background_executor().now()
}

fn share(spent: Duration, of: Duration) -> f32 {
    (spent.as_secs_f32() / of.as_secs_f32()).min(1.)
}

/// From `from` to the farthest corner of a window of `size`.
fn reach(from: Point<Pixels>, size: Size<Pixels>) -> Pixels {
    let across = from.x.max(size.width - from.x);
    let down = from.y.max(size.height - from.y);
    px(f32::from(across).hypot(f32::from(down)))
}

fn disc(centre: Point<Pixels>, radius: Pixels) -> Bounds<Pixels> {
    Bounds::centered_at(centre, size(radius * 2., radius * 2.))
}

/// The colour out to `radius`, fading across its edge: solid up to where the blur begins.
fn sweep(from: Point<Pixels>, radius: Pixels, colour: Rgba, window: &mut Window) {
    let round = disc(from, radius);
    let front = BoxShadow::new(px(0.), px(0.), colour.into()).blur_radius(px(FRONT / 2.));
    window.paint_drop_shadows(round, Corners::all(radius), &[front]);
    let solid = (radius - px(FRONT)).max(px(0.));
    window.paint_quad(quad(
        disc(from, solid),
        solid,
        colour,
        px(0.),
        transparent_black(),
        BorderStyle::Solid,
    ));
}

/// The colour everywhere but within `radius`, fading over a few bands inside it.
fn open(from: Point<Pixels>, radius: Pixels, far: Pixels, colour: Rgba, window: &mut Window) {
    let mut ring = |inner: Pixels, outer: Pixels, colour: Rgba| {
        let wide = Edges::all(outer - inner);
        window.paint_quad(quad(
            disc(from, outer),
            outer,
            transparent_black(),
            wide,
            colour,
            BorderStyle::Solid,
        ));
    };
    ring(radius, far + radius + px(1.), colour);
    let faint = Rgba { a: 0.16, ..colour };
    for band in 1..=BANDS {
        let inner = (radius - px(BAND * f32::from(band))).max(px(0.));
        if inner < radius {
            ring(inner, radius, faint);
        }
    }
}

#[cfg(test)]
pub(crate) fn origin(cx: &App) -> Option<Point<Pixels>> {
    cx.try_global::<Wave>().map(|wave| wave.from)
}

#[cfg(test)]
mod tests;
