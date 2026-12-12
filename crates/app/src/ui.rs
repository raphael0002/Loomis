//! Controls in the reference's style (docs/milestones/UX-01.md), shared by every screen so they
//! look and behave the same everywhere. Each returns an element the caller finishes: an id, a
//! handler, focus.
use gpui_kit::{
    Div, ElementId, FontWeight, Rgba, Role, SharedString, Stateful, Svg, div, prelude::*, px, svg,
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

/// A count pill, as on Inbox (red) and My tasks (grey).
pub(crate) fn badge(text: impl Into<SharedString>, bg: Rgba, fg: Rgba) -> Div {
    div()
        .flex_none()
        .min_w(px(18.))
        .h(px(18.))
        .px(px(5.))
        .rounded(px(9.))
        .bg(bg)
        .text_color(fg)
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(text.into())
}

/// A number in the mono face, as beside a project in the sidebar.
pub(crate) fn count(n: usize, p: &Palette) -> Div {
    div()
        .flex_none()
        .font_family(theme::MONO)
        .text_size(px(11.))
        .text_color(p.text_faint)
        .child(n.to_string())
}

/// A round avatar with `name`'s initials; `online` adds the green presence dot.
pub(crate) fn avatar(name: &str, size: f32, online: bool, p: &Palette) -> Div {
    div()
        .relative()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .bg(p.avatar)
        .text_color(p.avatar_text)
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(theme::initials(name))
        .when(online, |avatar| {
            avatar.child(
                div()
                    .absolute()
                    .right(px(-1.))
                    .bottom(px(-1.))
                    .size(px(9.))
                    .rounded_full()
                    .bg(theme::LIVE)
                    .border_2()
                    .border_color(p.canvas),
            )
        })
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
