//! The theme changing outward from its button. Nothing covers the page: each part mixes the old
//! colours into the new ones as a wide, soft front passes it, nearest the button first, so the
//! page stays there and readable all the while. A second press turns the front back. With Reduce
//! motion on, the theme just changes.
//!
//! While the front is out, `ui::tokens` answers with the mix for the place being drawn, its
//! *shade*: that of the page's middle, or inside [`zone`] that of the zone's own place.
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, BorderStyle, Bounds, ContentMask, ElementId, Global, Pixels, Point, Rgba, Size, Window,
    canvas, point, prelude::*, quad, size, transparent_black,
};

use super::{Forced, Mode, Palette, palette, sync};
use crate::{motion, scale::px, spots, ui::tokens};

/// The spot of the title bar's theme button.
pub(crate) const BUTTON: &str = "theme";

/// From the press until the farthest corner is in the new theme.
const RUN: Duration = Duration::from_millis(560);
/// How far the front reaches back from its edge to where the new colours are whole.
const FRONT: f32 = 900.;
/// The rings that draw the front on a plain background: enough that no step shows.
const RINGS: u16 = 128;
/// A part's place is this far in from its left edge at most: where its text is, however wide it
/// is, so that text and the ground behind it change together.
const INTO: f32 = 100.;

struct Wave {
    from: Point<Pixels>,
    /// The theme inside the front, and whether the front is on its way out or back.
    to: Mode,
    out: bool,
    /// How far it had come, 0 to 1, at `since`.
    start: f32,
    since: Instant,
}

impl Global for Wave {}

impl Wave {
    /// How far the front has come, 0 to 1.
    fn progress(&self, now: Instant) -> f32 {
        let run = (now - self.since).as_secs_f32() / RUN.as_secs_f32();
        let progress = if self.out {
            self.start + run
        } else {
            self.start - run
        };
        progress.clamp(0., 1.)
    }

    /// The theme it leaves when it is over.
    const fn end(&self) -> Mode {
        if self.out { self.to } else { other(self.to) }
    }
}

/// The front as one frame draws it.
#[derive(Clone, Copy)]
struct Front {
    from: Point<Pixels>,
    radius: f32,
    to: Mode,
}

impl Front {
    /// How light it is at `place`, from 0, all dark, to 1.
    fn light(self, place: Point<Pixels>) -> f32 {
        let away = place - self.from;
        let away = f32::from(away.x).hypot(f32::from(away.y));
        let passed = (self.radius - away) / f32::from(px(FRONT));
        lightness(self.to, passed.clamp(0., 1.))
    }
}

thread_local! {
    // The app draws on one thread.
    static DRAWN: Cell<Option<Front>> = const { Cell::new(None) };
    static SHADE: Cell<Option<f32>> = const { Cell::new(None) };
    /// Where each zone was in the last frame.
    static PLACES: RefCell<HashMap<ElementId, Bounds<Pixels>>> = RefCell::default();
}

const fn other(mode: Mode) -> Mode {
    match mode {
        Mode::Dark => Mode::Light,
        Mode::Light => Mode::Dark,
    }
}

const fn lightness(to: Mode, passed: f32) -> f32 {
    match to {
        Mode::Light => passed,
        Mode::Dark => 1. - passed,
    }
}

/// Changes to the other theme, or back while a change is on its way.
pub(crate) fn toggle(window: &mut Window, cx: &mut App) {
    let now = now(cx);
    if cx.has_global::<Wave>() {
        let wave = cx.global_mut::<Wave>();
        wave.start = wave.progress(now);
        wave.out = !wave.out;
        wave.since = now;
        return;
    }
    let to = other(palette(cx).mode);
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
        out: true,
        start: 0.,
        since: now,
    });
    window.refresh();
    window.on_next_frame(step);
}

fn set(to: Mode, window: &mut Window, cx: &mut App) {
    cx.set_global(Forced(to));
    sync(window, cx);
}

/// Moves the change on, once a frame until it is over. The kit's own parts have one theme for
/// the whole window: it changes as the front passes the page's middle.
fn step(window: &mut Window, cx: &mut App) {
    let Some(wave) = cx.try_global::<Wave>() else {
        return;
    };
    let (progress, end) = (wave.progress(now(cx)), wave.end());
    let kit = SHADE.get().map(tokens::nearest);
    DRAWN.set(None);
    SHADE.set(None);
    if (progress <= 0. && !wave.out) || (progress >= 1. && wave.out) {
        cx.remove_global::<Wave>();
        PLACES.with_borrow_mut(HashMap::clear);
        set(end, window, cx);
    } else {
        if let Some(kit) = kit {
            set(kit, window, cx);
        }
        window.on_next_frame(step);
    }
    window.refresh();
}

/// Before a window draws: where the front is now.
pub(crate) fn begin(window: &Window, cx: &App) {
    let front = cx.try_global::<Wave>().map(|wave| {
        let far = reach(wave.from, window.viewport_size()) + px(FRONT);
        let run = motion::cubic_bezier(0.3, 0.2, 0.5, 1., wave.progress(now(cx)));
        Front {
            from: wave.from,
            radius: f32::from(far) * run,
            to: wave.to,
        }
    });
    let window = window.viewport_size();
    let middle = point(window.width / 2., window.height / 2.);
    DRAWN.set(front);
    SHADE.set(front.map(|front| front.light(middle)));
}

/// How light the place being drawn is, from 0, all dark, to 1; `None` while no change is on.
pub(crate) fn shade() -> Option<f32> {
    SHADE.get()
}

/// `draw`, with the place `light` light.
pub(crate) fn shaded<R>(light: Option<f32>, draw: impl FnOnce() -> R) -> R {
    let around = SHADE.replace(light);
    let drawn = draw();
    SHADE.set(around);
    drawn
}

/// The point of a part that says how far the front has passed it.
fn place_of(bounds: &Bounds<Pixels>) -> Point<Pixels> {
    let middle = bounds.center();
    point(middle.x.min(bounds.left() + px(INTO)), middle.y)
}

/// A part of the page that changes by itself, as the front passes its middle. `key` tells it from
/// every other zone in the window. Colours must be read inside `draw`; text without one takes the
/// zone's own.
pub(crate) fn zone<E: ParentElement + Styled>(
    key: impl Into<ElementId>,
    p: &Palette,
    draw: impl FnOnce(&Palette) -> E,
) -> E {
    let Some(front) = DRAWN.get() else {
        return draw(p);
    };
    let key = key.into();
    let place = PLACES.with_borrow(|places| places.get(&key).map(place_of));
    let light = place.map_or_else(shade, |place| Some(front.light(place)));
    let drawn = shaded(light, || {
        let p = Palette::new(p.mode);
        let mut drawn = draw(&p);
        drawn.text_style().color.get_or_insert(p.text.into());
        drawn
    });
    let mark = canvas(
        move |bounds, _, _| {
            PLACES.with_borrow_mut(|places| places.insert(key, bounds));
        },
        |_, (), _, _| {},
    );
    drawn.child(mark.absolute().inset_0())
}

/// A plain background with the round front drawn on it, for a large part whose content is in
/// zones: its first child, over its own background. Nothing while no change is on.
pub(crate) fn ground(colour: impl Fn(Mode) -> Rgba) -> Option<impl IntoElement> {
    let front = DRAWN.get()?;
    let [old, new] = [other(front.to), front.to].map(|mode| shaded(None, || colour(mode)));
    Some(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    window.paint_quad(gpui_kit::fill(bounds, old));
                    rings(front, bounds, (old, new), window);
                });
            },
        )
        .absolute()
        .inset_0(),
    )
}

/// Discs from the widest, nearly `old`, to the smallest, all `new`; those the next one hides
/// all over `bounds` are left out.
fn rings(front: Front, bounds: Bounds<Pixels>, (old, new): (Rgba, Rgba), window: &mut Window) {
    let far = f32::from(reach(front.from - bounds.origin, bounds.size));
    let along = |ring: u16| f32::from(ring) / f32::from(RINGS);
    let radius = |ring| front.radius - f32::from(px(FRONT)) * along(ring);
    let shown = (1..=RINGS).filter(|ring| *ring == RINGS || radius(ring + 1) < far);
    for ring in shown.take_while(|ring| radius(*ring) > 0.) {
        let radius = gpui_kit::px(radius(ring));
        window.paint_quad(quad(
            Bounds::centered_at(front.from, size(radius * 2., radius * 2.)),
            radius,
            motion::lerp_color(old, new, along(ring)),
            px(0.),
            transparent_black(),
            BorderStyle::Solid,
        ));
    }
}

fn now(cx: &App) -> Instant {
    cx.background_executor().now()
}

/// From `from` to the farthest corner of a window of `size`, or of a part of one that `from` may
/// lie outside of.
fn reach(from: Point<Pixels>, size: Size<Pixels>) -> Pixels {
    let across = from.x.max(size.width - from.x);
    let down = from.y.max(size.height - from.y);
    gpui_kit::px(f32::from(across).hypot(f32::from(down)))
}

#[cfg(test)]
pub(crate) fn origin(cx: &App) -> Option<Point<Pixels>> {
    cx.try_global::<Wave>().map(|wave| wave.from)
}

#[cfg(test)]
mod tests;
