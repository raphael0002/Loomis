//! Controls in the reference's style (docs/milestones/UX-01.md), shared by every screen so they
//! look and behave the same everywhere. Each returns an element the caller finishes: an id, a
//! handler, focus.
use gpui_kit::{
    BoxShadow, Div, ElementId, FocusHandle, FontWeight, Rgba, Role, SharedString, Stateful, Svg,
    div, hsla, prelude::*, px, relative, svg, transparent_black,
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

/// A 36 px outlined button.
pub(crate) fn outlined(
    id: &'static str,
    label: &'static str,
    focus: &FocusHandle,
    p: &Palette,
) -> Stateful<Div> {
    let (over, ring) = (p.hover, p.accent_text);
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label)
        .track_focus(focus)
        .flex_none()
        .h(px(36.))
        .rounded(px(9.))
        .border_1()
        .border_color(p.border_strong)
        .bg(p.control)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |style| style.bg(over))
        .focus_visible(move |style| style.border_color(ring))
}

/// A thin track with coloured parts and, optionally, a marker (today on the schedule).
pub(crate) fn meter(parts: &[(f32, Rgba)], marker: Option<(f32, Rgba)>, p: &Palette) -> Div {
    div()
        .relative()
        .h(px(4.))
        .rounded(px(2.))
        .bg(p.border_strong)
        .flex()
        .children(
            parts
                .iter()
                .filter(|(share, _)| *share > 0.)
                .map(|(share, color)| div().h_full().w(relative(share.min(1.))).bg(*color)),
        )
        .when_some(marker, |bar, (at, color)| {
            bar.child(
                div()
                    .absolute()
                    .top(px(-3.))
                    .left(relative(at.clamp(0., 1.)))
                    .w(px(2.))
                    .h(px(10.))
                    .rounded(px(1.))
                    .bg(color),
            )
        })
}

/// One figure: its name and detail, the value, and its bar.
pub(crate) fn figure(
    name: &'static str,
    value: String,
    detail: Option<String>,
    track: Div,
    p: &Palette,
) -> Stateful<Div> {
    let label = match &detail {
        Some(detail) => format!("{name}, {value}, {detail}"),
        None => format!("{name}, {value}"),
    };
    div()
        .id(name)
        .role(Role::Group)
        .aria_label(label)
        .flex_1()
        .min_w(px(190.))
        .ml(px(-1.))
        .mt(px(-1.))
        .border_l_1()
        .border_t_1()
        .border_color(p.card_border)
        .flex()
        .flex_col()
        .gap(px(10.))
        .px(px(16.))
        .py(px(14.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .text_size(px(12.5))
                .text_color(p.text_muted)
                .child(div().flex_none().child(name))
                .children(detail.map(|detail| {
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(theme::MONO)
                        .text_size(px(11.5))
                        .text_color(p.text_faint)
                        .child(detail)
                })),
        )
        .child(
            div()
                .truncate()
                .text_size(px(22.))
                .font_weight(FontWeight::SEMIBOLD)
                .font_features(theme::tabular())
                .child(value),
        )
        .child(track)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "issue counts and permille are far below f32's exact range"
)]
pub(crate) fn share(part: i64, whole: i64) -> f32 {
    if whole <= 0 {
        0.
    } else {
        part as f32 / whole as f32
    }
}

/// Figures side by side in one rounded frame, hairlines between them; they wrap when narrow.
pub(crate) fn strip(id: &'static str, p: &Palette) -> Stateful<Div> {
    div()
        .id(id)
        .rounded(px(12.))
        .border_1()
        .border_color(p.card_border)
        // Clipping hides the figures' outer hairlines under this border, also when they wrap.
        .overflow_hidden()
        .bg(p.card)
        .flex()
        .flex_wrap()
}

/// A 36 px filled button: the screen's one main action. The caller adds the icon and text.
pub(crate) fn primary(
    id: &'static str,
    label: &'static str,
    focus: &FocusHandle,
    p: &Palette,
) -> Stateful<Div> {
    let ring = p.accent_text;
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label)
        .track_focus(focus)
        .flex_none()
        .h(px(36.))
        .px(px(14.))
        .rounded(px(9.))
        .border_1()
        .border_color(transparent_black())
        .bg(p.primary)
        .text_color(p.on_primary)
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .gap(px(7.))
        .cursor_pointer()
        .hover(|style| style.opacity(0.88))
        .focus_visible(move |style| style.border_color(ring))
}

/// A segmented control's frame; hold `tab`s.
pub(crate) fn tab_list(id: &'static str, label: &'static str, p: &Palette) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::TabList)
        .aria_label(label)
        .p(px(3.))
        .rounded(px(10.))
        .bg(p.well)
        .border_1()
        .border_color(p.card_border)
        .flex()
        .gap(px(2.))
}

/// One segment: raised when `selected`. The caller adds the text and the click.
pub(crate) fn tab(
    id: SharedString,
    label: impl Into<SharedString>,
    selected: bool,
    focus: &FocusHandle,
    p: &Palette,
) -> Stateful<Div> {
    let (ring, over) = (p.accent_text, p.text);
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::Tab)
        .aria_label(label)
        .aria_selected(selected)
        .track_focus(focus)
        .h(px(30.))
        .px(px(14.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .map(|tab| {
            if selected {
                tab.bg(p.segment).text_color(p.text).shadow_xs()
            } else {
                tab.text_color(p.text_muted)
                    .hover(move |style| style.text_color(over))
            }
        })
        .focus_visible(move |style| style.border_color(ring))
}

/// The reference's floating-layer shadow: `0 16px 40px`, darker on the dark theme.
pub(crate) fn lifted(p: &Palette) -> Vec<BoxShadow> {
    let alpha = match p.mode {
        theme::Mode::Light => 0.14,
        theme::Mode::Dark => 0.55,
    };
    vec![BoxShadow::new(px(0.), px(16.), hsla(0., 0., 0., alpha)).blur_radius(px(40.))]
}

/// A floating box: palette, pickers, toasts and dialogs.
pub(crate) fn popover(p: &Palette) -> Div {
    div()
        .rounded(px(12.))
        .bg(p.popover)
        .border_1()
        .border_color(p.border_strong)
        .shadow(lifted(p))
}
