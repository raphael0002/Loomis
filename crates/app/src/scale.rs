//! The interface scale. Every size in the app is written in design pixels through `px`, which
//! multiplies by the scale; kit components follow through the window's rem size. The scale
//! grows with the monitor (a 27-inch screen at 100 % gets about 1.2) and Ctrl+= / Ctrl+- /
//! Ctrl+0 zoom on top of it. Pointer positions come in window pixels: `design` turns them back.
use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::{App, Global, Pixels, Window};

/// 1.0 as f32 bits: the scale before the first window opens.
static SCALE: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// The kit's rem at scale 1.
const REM: f32 = 16.;
/// Zoom steps, as Ctrl+= and Ctrl+- walk them.
pub(crate) const ZOOMS: [f32; 7] = [0.8, 0.9, 1.0, 1.1, 1.25, 1.4, 1.6];

/// The zoom the person chose on this device; 1.0 until they do.
pub(crate) struct Zoom(pub(crate) f32);

impl Global for Zoom {}

pub(crate) fn get() -> f32 {
    f32::from_bits(SCALE.load(Ordering::Relaxed))
}

/// `value` design pixels at the current scale.
pub(crate) fn px(value: f32) -> Pixels {
    gpui_kit::px(value * get())
}

/// Window pixels (a pointer position, a measured bound) in design pixels.
pub(crate) fn design(value: Pixels) -> f32 {
    f32::from(value) / get()
}

/// The scale a display of `width` by `height` logical pixels gets: 1 up to 1920 × 1080, then
/// a little over half of the extra room, at most 1.35.
pub(crate) fn auto(width: f32, height: f32) -> f32 {
    let room = (width / 1920.).min(height / 1080.);
    (1. + (room - 1.) * 0.55).clamp(1., 1.35)
}

/// The next zoom step from `now`, up (`step` > 0) or down; the same at either end.
pub(crate) fn zoomed(now: f32, step: isize) -> f32 {
    let at = ZOOMS
        .iter()
        .position(|zoom| (zoom - now).abs() < 0.01)
        .unwrap_or(2);
    ZOOMS[at.saturating_add_signed(step).min(ZOOMS.len() - 1)]
}

/// Gives the kit the scale. Its sizes are rems, and its root view sets the window's rem to the
/// theme's font size on every draw, so that is where the scale has to be.
pub(crate) fn tell_kit(scale: f32, cx: &mut App) {
    // `update` also hands the theme, colours included, to the kit's base layer.
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.font_size = gpui_kit::px(REM * scale);
        theme.mono_font_size = gpui_kit::px(13. * scale);
        // Fields and small buttons are 8 px round; menus and dialogs 12 px.
        theme.radius = gpui_kit::px(8. * scale);
        theme.radius_lg = gpui_kit::px(12. * scale);
    });
}

/// Applies the scale for `window`'s display and the chosen zoom; true when it changed, and the
/// window then lays out again.
pub(crate) fn apply(window: &mut Window, cx: &mut App) -> bool {
    let fit = window.display(cx).map_or(1., |display| {
        let size = display.bounds().size;
        auto(f32::from(size.width), f32::from(size.height))
    });
    let zoom = cx.try_global::<Zoom>().map_or(1., |zoom| zoom.0);
    let scale = (fit * zoom * 100.).round() / 100.;
    if (scale - get()).abs() < f32::EPSILON {
        return false;
    }
    SCALE.store(scale.to_bits(), Ordering::Relaxed);
    tell_kit(scale, cx);
    // This frame's root has already set its rem.
    window.set_rem_size(gpui_kit::px(REM * scale));
    #[cfg(target_os = "macos")]
    window.set_traffic_light_position(crate::chrome::lights());
    true
}

#[cfg(test)]
mod tests;
