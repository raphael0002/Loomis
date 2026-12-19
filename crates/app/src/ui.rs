//! Controls in the reference's style (docs/milestones/UX-01.md), shared by every screen so they
//! look and behave the same everywhere. Each returns an element the caller finishes: an id, a
//! handler, focus.
use crate::scale::px;
use gpui_kit::{
    AnimationExt, AnyElement, BoxShadow, Div, ElementId, FocusHandle, FontWeight, Rgba, Role,
    SharedString, Stateful, Svg, div, hsla, prelude::*, relative, svg, transparent_black,
};

pub(crate) use gpui_kit::component::button::Button;
use gpui_kit::component::{Disableable, Sizable, button::ButtonVariants};

use crate::{
    icons::Icon,
    motion,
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

/// A 30 px square button holding one 16 px icon; its label is its accessible name and tooltip.
pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    glyph: Icon,
    p: &Palette,
) -> Button {
    icon_button_in(Button::new(id), label, glyph, p.text_2)
}

/// The same button, disabled: greyed with the palette's disabled ink, announced as unavailable
/// and skipped by Tab.
pub(crate) fn icon_button_off(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    glyph: Icon,
    p: &Palette,
) -> Button {
    icon_button_in(Button::new(id), label, glyph, p.disabled)
        .disabled(true)
        .tab_stop(false)
}

fn icon_button_in(
    button: Button,
    label: impl Into<SharedString>,
    glyph: Icon,
    ink: Rgba,
) -> Button {
    let label = label.into();
    button
        .ghost()
        .accessibility_label(label.clone())
        .tooltip(label)
        .flex_none()
        .size(px(30.))
        // The kit pads a button with children as if it held a label; an icon alone fills it.
        .px_0()
        .rounded(px(8.))
        .child(icon(glyph, 16., ink))
}

/// A full-size fill that eases in under the pointer: put it first in a `relative()` control,
/// which keeps its own id, handlers and content. `id` must be unique among its siblings.
pub(crate) fn hover_fill(
    id: impl Into<ElementId>,
    radius: f32,
    from: Rgba,
    to: Rgba,
) -> motion::Hover<Div> {
    motion::hover_bg(
        id,
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .rounded(px(radius)),
        from,
        to,
    )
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

/// A 36 px outlined button. The caller adds the text and the click.
pub(crate) fn outlined(
    id: &'static str,
    label: &'static str,
    focus: &FocusHandle,
    p: &Palette,
) -> Button {
    Button::new(id)
        .debug_selector(move || id.to_owned())
        .outline()
        .accessibility_label(label)
        .track_focus(focus)
        .flex_none()
        .h(px(36.))
        .rounded(px(9.))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.text)
}

/// A thin track with coloured parts and, optionally, a marker (today on the schedule). Each
/// part eases to its new share; the caller's ids (a figure's name, a row's) keep the springs
/// apart.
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
                .enumerate()
                .map(|(at, (share, color))| {
                    let share = share.min(1.);
                    let color = *color;
                    div().h_full().bg(color).with_spring(
                        ("meter-part", at),
                        gpui_kit::SpringAnimation::new(motion::METER_SPRING)
                            .to(share)
                            .from(share)
                            .with_epsilon(0.001),
                        move |el, value| el.w(relative(value)),
                    )
                }),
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
) -> Button {
    Button::new(id)
        .debug_selector(move || id.to_owned())
        .primary()
        .accessibility_label(label)
        .track_focus(focus)
        .flex_none()
        .h(px(36.))
        .px(px(14.))
        .rounded(px(9.))
        .gap(px(7.))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.on_primary)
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
    let ring = p.accent_text;
    let selector = id.to_string();
    div()
        .id(id.clone())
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
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .when(selected, |tab| {
            tab.bg(p.segment).text_color(p.text).shadow_xs()
        })
        .when(!selected, move |tab| {
            tab.text_color(p.text_muted).child(hover_fill(
                (ElementId::from(id), "fill"),
                8.,
                p.hover.opacity(0.),
                p.hover,
            ))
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

/// A form's buttons, right-aligned under it, after its key hint. Kit buttons do not take focus
/// when pressed, so an editor that saves on blur is not saved by a click on Cancel.
pub(crate) fn form_actions(hint: &'static str, p: &Palette) -> Div {
    div().flex().items_center().gap(px(8.)).child(
        div()
            .flex_1()
            .text_size(px(12.))
            .text_color(p.text_faint)
            .child(hint),
    )
}

/// A small form button, kept out of Tab order: its key already works from the field.
pub(crate) fn form_button(id: &'static str, label: &'static str, main: bool) -> Button {
    let button = Button::new(id)
        .debug_selector(move || id.to_owned())
        .label(label)
        .small()
        .tab_stop(false);
    if main {
        button.primary()
    } else {
        button.outline()
    }
}

/// A modal dialog over the dimmed window, near the top so it does not jump as it grows. The
/// panel is `dialog`'s; the scrim takes every click outside it.
pub(crate) fn scrim(panel: impl IntoElement) -> Div {
    div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .pt(px(96.))
        .bg(hsla(0., 0., 0., 0.5))
        .occlude()
        .child(panel)
}

/// A dialog's panel with its title; the caller adds the key context, fields and footer.
pub(crate) fn dialog(
    id: &'static str,
    title: &'static str,
    width: f32,
    p: &Palette,
) -> Stateful<Div> {
    popover(p)
        .id(id)
        .role(Role::Dialog)
        .aria_label(title)
        .w(px(width))
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
}

/// A labelled form control: the label above, as in the reference.
pub(crate) fn field(label: &'static str, control: impl IntoElement, p: &Palette) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_muted)
                .child(label),
        )
        .child(control)
}

/// What is wrong with the field above, read out as an alert.
pub(crate) fn field_error(id: &'static str, text: &'static str, p: &Palette) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Alert)
        .aria_label(text)
        .mt(px(-8.))
        .text_size(px(12.))
        .text_color(p.danger)
        .child(text)
}

/// A dialog's last row: `extra` on the left (a switch, a hint), then Cancel and the main action.
pub(crate) fn dialog_footer(extra: Option<AnyElement>, cancel: Button, main: Button) -> Div {
    div()
        .pt(px(4.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex_1().children(extra))
        .child(cancel)
        .child(main)
}

/// A dialog's Cancel: Esc does the same.
pub(crate) fn cancel_button(id: &'static str, focus: &FocusHandle) -> Button {
    Button::new(id)
        .debug_selector(move || id.to_owned())
        .label("Cancel")
        .outline()
        .track_focus(focus)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::views::Dismiss), cx))
}

/// A dialog's main action: Ctrl+Enter, and Enter in a one-line field, do the same.
pub(crate) fn main_button(id: &'static str, label: &'static str, focus: &FocusHandle) -> Button {
    Button::new(id)
        .debug_selector(move || id.to_owned())
        .label(label)
        .primary()
        .track_focus(focus)
}

/// A button that runs a workspace action, as its key does; the tooltip names the key.
pub(crate) fn action_button(
    id: &'static str,
    label: &'static str,
    key: &'static str,
    action: impl gpui_kit::Action,
) -> Button {
    Button::new(id)
        .debug_selector(move || id.to_owned())
        .label(label)
        .outline()
        .small()
        .tooltip(format!("{label}, {key}"))
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

/// A row's button: focuses the row first, so an action that works on "the focused row" works on
/// this one, then runs it.
pub(crate) fn row_action_button(
    id: impl Into<ElementId>,
    selector: &'static str,
    label: &'static str,
    row: &FocusHandle,
    action: impl gpui_kit::Action,
) -> Button {
    let row = row.clone();
    Button::new(id)
        .debug_selector(move || selector.to_owned())
        .label(label)
        .ghost()
        .small()
        .tab_stop(false)
        .on_click(move |_, window, cx| {
            row.focus(window, cx);
            window.dispatch_action(action.boxed_clone(), cx);
        })
}
