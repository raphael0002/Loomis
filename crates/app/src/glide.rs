//! A mouse wheel turns in steps; pages, lists and boards glide to where a step takes them. Touchpads
//! already move in small amounts, which go through as they come.
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, IntoElement, PlatformInput, Point, ScrollDelta, ScrollEvent, Window, canvas, point,
    prelude::*,
};

use crate::scale::px;

/// What one line of the wheel's setting moves; Windows' usual step is three.
const LINE: f32 = 30.;
/// Two thirds of the way are done after this long.
const EASE: f32 = 0.05;
/// Less than this is done at once.
const LEFT_OVER: f32 = 0.6;
/// A frame that took longer moves no further than this one would.
const LONGEST_FRAME: Duration = Duration::from_millis(50);
/// How far the first frame counts: nothing was drawn before it.
const FIRST_FRAME: Duration = Duration::from_millis(12);

struct Glide {
    /// Design pixels still to go.
    left: Point<f32>,
    event: ScrollEvent,
    last: Option<Instant>,
}

thread_local! {
    /// There is one wheel.
    static GLIDE: RefCell<Option<Glide>> = const { RefCell::new(None) };
}

/// Takes the wheel's steps before anything in the window does. The first child of a window's root.
pub(crate) fn wheel() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, (), window, _| {
            window.on_mouse_event(|event: &ScrollEvent, phase, window, cx| {
                if phase.capture() && !cx.reduce_motion() && takes(event) {
                    cx.stop_propagation();
                    turn(event, window);
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// Whole steps of a wheel; with Ctrl they zoom.
fn takes(event: &ScrollEvent) -> bool {
    let ScrollDelta::Lines(by) = event.delta else {
        return false;
    };
    let zooms = event.modifiers.control || event.modifiers.platform || event.modifiers.alt;
    !zooms && by.x.abs().max(by.y.abs()) >= 1.
}

fn turn(event: &ScrollEvent, window: &Window) {
    let ScrollDelta::Lines(by) = event.delta else {
        return;
    };
    let by = point(by.x * LINE, by.y * LINE);
    let idle = GLIDE.with_borrow_mut(|glide| {
        let glides = glide.is_some();
        let (left, last) =
            (glide.as_ref()).map_or((point(0., 0.), None), |glide| (glide.left, glide.last));
        *glide = Some(Glide {
            left: point(joined(left.x, by.x), joined(left.y, by.y)),
            event: event.clone(),
            last,
        });
        !glides
    });
    if idle {
        window.on_next_frame(step);
    }
}

/// A step the other way does not wait for what is left of the last one.
fn joined(left: f32, by: f32) -> f32 {
    if left * by < 0. { by } else { left + by }
}

/// How much of `left` goes in a frame of `took`.
fn part(left: f32, took: Duration) -> f32 {
    if left.abs() <= LEFT_OVER {
        left
    } else {
        left * (1. - (-took.as_secs_f32() / EASE).exp())
    }
}

fn step(window: &mut Window, cx: &mut App) {
    let now = Instant::now();
    let next = GLIDE.with_borrow_mut(|glide| {
        let glides = glide.as_mut()?;
        let took = (glides.last).map_or(FIRST_FRAME, |last| (now - last).min(LONGEST_FRAME));
        let by = point(part(glides.left.x, took), part(glides.left.y, took));
        glides.left -= by;
        glides.last = Some(now);
        let mut event = glides.event.clone();
        if glides.left == point(0., 0.) {
            *glide = None;
        }
        event.delta = ScrollDelta::Pixels(point(px(by.x), px(by.y)));
        Some(event)
    });
    let Some(mut event) = next else { return };
    event.position = window.mouse_position();
    window.dispatch_event(PlatformInput::Scroll(event), cx);
    if GLIDE.with_borrow(Option::is_some) {
        window.on_next_frame(step);
    }
}

#[cfg(test)]
mod tests;
