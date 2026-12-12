//! Controls in the reference's style (docs/milestones/UX-01.md), shared by every screen so they
//! look and behave the same everywhere. Each returns an element the caller finishes: an id, a
//! handler, focus.
use gpui_kit::{
    Div, ElementId, Rgba, Role, SharedString, Stateful, Svg, div, prelude::*, px, svg,
    transparent_black,
};

use crate::{
    icons::Icon,
    theme::{self, Palette},
};

/// An icon, tinted.
pub(crate) fn icon(icon: Icon, size: f32, color: Rgba) -> Svg {
    svg()
        .path(icon.path())
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// A 30 px square button holding one 16 px icon, labelled for screen readers.
pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    glyph: Icon,
    hover: Rgba,
    p: &Palette,
) -> Stateful<Div> {
    let ring = p.accent_text;
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .flex_none()
        .size(px(30.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .focus_visible(move |style| style.border_color(ring))
        .child(icon(glyph, 16., p.text_2))
}

/// A key cap, as in "Ctrl K".
pub(crate) fn kbd(key: impl Into<SharedString>, p: &Palette) -> Div {
    div()
        .flex_none()
        .min_w(px(18.))
        .h(px(18.))
        .px(px(4.))
        .rounded(px(5.))
        .bg(p.key)
        .border_1()
        .border_color(p.border_strong)
        .text_color(p.text_muted)
        .font_family(theme::MONO)
        .text_size(px(10.5))
        .flex()
        .items_center()
        .justify_center()
        .child(key.into())
}

/// A round dot with a soft ring, as on "Synced".
pub(crate) fn halo_dot(size: f32, color: Rgba, halo: Rgba) -> Div {
    div()
        .flex_none()
        .size(px(size + 6.))
        .rounded_full()
        .bg(halo)
        .flex()
        .items_center()
        .justify_center()
        .child(div().size(px(size)).rounded_full().bg(color))
}
