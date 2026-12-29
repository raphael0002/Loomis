//! Where a popup opens: at the control that was pressed, or at the control or row the keyboard
//! is on. Controls say where they are as they are drawn; `Workspace::show_picker` asks.
use std::cell::RefCell;

use gpui_kit::{
    Anchor, Bounds, ClickEvent, DispatchPhase, FocusHandle, HitboxBehavior, MouseDownEvent, Pixels,
    Point, SharedString, Window, anchored, canvas, div, point, prelude::*, size,
};

use crate::{motion, scale::px};

/// A popup's edge stays this far from the control it belongs to, and from the window's edge.
const GAP: f32 = 6.;
const MARGIN: f32 = 8.;

#[derive(Default)]
struct Spots {
    /// The control under the last press; its point when no control there says where it is.
    pressed: Option<Bounds<Pixels>>,
    /// The control Enter or Space has just pressed.
    keyed: Option<Bounds<Pixels>>,
    named: Vec<(SharedString, Bounds<Pixels>)>,
    held: Vec<(FocusHandle, Bounds<Pixels>)>,
}

thread_local! {
    // The app draws and takes input on one thread.
    static SPOTS: RefCell<Spots> = RefCell::default();
}

/// Before each draw: controls that are gone must not hold a popup.
pub(crate) fn redraw() {
    SPOTS.with_borrow_mut(|spots| {
        spots.keyed = None;
        spots.named.clear();
        spots.held.clear();
    });
}

/// The window's first child: hears every press before the control under it does, one in a sheet
/// that covers the page too.
pub(crate) fn presses() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, (), window, _| {
            window.on_mouse_event(|event: &MouseDownEvent, phase, _, _| {
                if phase == DispatchPhase::Capture {
                    let here = Bounds::new(event.position, size(px(0.), px(0.)));
                    SPOTS.with_borrow_mut(|spots| spots.pressed = Some(here));
                }
            });
        },
    )
    .absolute()
}

/// Enter or Space on a control that has no handle of its own to be found by.
pub(crate) fn click(event: &ClickEvent) {
    if let ClickEvent::Keyboard(key) = event {
        SPOTS.with_borrow_mut(|spots| spots.keyed = Some(key.bounds));
    }
}

/// The control that was just pressed: by a key, or by the pointer with no key after it.
pub(crate) fn pressed(window: &Window) -> Option<Bounds<Pixels>> {
    SPOTS.with_borrow(|spots| {
        let pointer = spots.pressed.filter(|_| !window.last_input_was_keyboard());
        spots.keyed.or(pointer)
    })
}

/// A command from the palette belongs to what it changes, not to the palette's row.
pub(crate) fn forget_press() {
    SPOTS.with_borrow_mut(|spots| spots.pressed = None);
}

/// Where the control or row that holds `focus` was drawn.
pub(crate) fn held(focus: &FocusHandle) -> Option<Bounds<Pixels>> {
    SPOTS.with_borrow(|spots| {
        let spot = spots.held.iter().find(|(handle, _)| handle == focus);
        spot.map(|(_, bounds)| *bounds)
    })
}

pub(crate) fn named(name: &str) -> Option<Bounds<Pixels>> {
    SPOTS.with_borrow(|spots| {
        let spot = spots.named.iter().find(|(known, _)| known == name);
        spot.map(|(_, bounds)| *bounds)
    })
}

/// A child that marks its parent under `name`.
pub(crate) fn name(name: impl Into<SharedString>) -> impl IntoElement {
    let name = name.into();
    canvas(
        move |bounds, _, _| SPOTS.with_borrow_mut(|spots| spots.named.push((name, bounds))),
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

/// A child that marks its parent as a control popups open at: when it is pressed and, given
/// `focus`, when a key is pressed on it.
pub(crate) fn spot(focus: Option<&FocusHandle>) -> impl IntoElement + use<> {
    let focus = focus.cloned();
    canvas(
        move |bounds, window, _| {
            if let Some(focus) = focus {
                SPOTS.with_borrow_mut(|spots| spots.held.push((focus, bounds)));
            }
            window.insert_hitbox(bounds, HitboxBehavior::Normal)
        },
        |bounds, hitbox, window, _| {
            window.on_mouse_event(move |_: &MouseDownEvent, phase, window, _| {
                // Parents hear a press first, so the innermost control has the last word.
                if phase == DispatchPhase::Capture && hitbox.is_hovered(window) {
                    SPOTS.with_borrow_mut(|spots| spots.pressed = Some(bounds));
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// `popup`, `width` wide, under `at`, or above it without room below; lined up with its right
/// edge near the window's right side. The clear backdrop takes the press that closes the popup,
/// so that press reaches nothing else.
pub(crate) fn popup(
    at: Bounds<Pixels>,
    width: f32,
    popup: impl IntoElement + 'static,
    window: &Window,
) -> impl IntoElement {
    let spills = at.left() + px(width + MARGIN) > window.viewport_size().width;
    let (corner, anchor) = if spills {
        (Anchor::BottomRight, Anchor::TopRight)
    } else {
        (Anchor::BottomLeft, Anchor::TopLeft)
    };
    div().absolute().inset_0().occlude().child(
        anchored()
            .attach(at, corner)
            .anchor(anchor)
            .offset(point(px(0.), px(GAP)))
            .snap_to_window_with_margin(px(MARGIN))
            .child(motion::pop_in("picker-in", popup)),
    )
}

#[cfg(test)]
mod tests;
