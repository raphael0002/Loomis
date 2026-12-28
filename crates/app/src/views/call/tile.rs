//! One person of a call: their face, their name, and what is always seen of how they are.
use domain::UserId;
use gpui_kit::{
    BoxShadow, Context, Div, FontWeight, KeyDownEvent, MouseButton, Role, SharedString, Stateful,
    div, prelude::*, transparent_black,
};

use super::{super::Workspace, glide::Shown, seat::Seat};
use crate::{
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, FOCUS_RING, PageColors},
    },
};

/// Below this height a tile draws everything smaller.
const LOW: f32 = 120.;

/// Three bars of which `on` count.
pub(super) fn bars(on: usize, ink: gpui_kit::Rgba, off: gpui_kit::Rgba) -> Div {
    let bars = [5., 8., 11.].into_iter().enumerate();
    let bars = bars.map(|(at, height)| {
        div()
            .w(px(3.))
            .h(px(height))
            .rounded(px(1.))
            .bg(if at < on { ink } else { off })
    });
    div().flex().items_end().gap(px(2.)).children(bars)
}

/// The tile of one person; `alone` when there is nobody to enlarge them among.
pub(super) fn tile(
    shown: &Shown<Seat>,
    large: Option<UserId>,
    alone: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let seat = &shown.what;
    let user = seat.user;
    let [left, top, width, height] = shown.place;
    let (fill, ink) = seat.who.slot.map_or((p.avatar, p.avatar_text), |slot| {
        tokens::avatar(slot, p.mode)
    });
    let small = height < LOW;
    let edge = if small { 8. } else { 12. };
    let face = initials(seat, (width.min(height) * 0.42).clamp(36., 132.), ink, fill);
    let foot = div()
        .absolute()
        .left(px(edge))
        .right(px(edge))
        .bottom(px(if small { 6. } else { 10. }))
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(if small { 12. } else { 13.5 }))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .child(name(seat)),
        )
        .children(signs(seat, small, &page));
    let label = match (alone, large == Some(user)) {
        (true, _) => seat.label(),
        (false, true) => format!("{}. Show everybody", seat.label()),
        (false, false) => format!("{}. Enlarge", seat.label()),
    };
    let id = SharedString::from(format!("call-tile-{user}"));
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector)
        .role(Role::ListItem)
        .aria_label(label)
        .tab_index(0)
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(width))
        .h(px(height))
        .rounded(px(if small { 10. } else { 14. }))
        .bg(fill)
        .border_2()
        .border_color(if seat.speaks > 0 {
            page.acc_fill
        } else {
            transparent_black().into()
        })
        .shadow(glow(seat.speaks, page.acc_fill))
        .overflow_hidden()
        .when(shown.seen < 1., |tile| tile.opacity(shown.seen))
        .flex()
        .items_center()
        .justify_center()
        .focus_visible(|tile| tile.border_color(FOCUS_RING))
        .child(face)
        .child(foot)
        .when(!alone && !shown.left, |tile| {
            tile.cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.enlarge(user, cx)))
        })
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, _, window, cx| this.open_seat_menu(user, window, cx)),
        )
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
            let key = &event.keystroke;
            if key.key == "menu" || (key.key == "f10" && key.modifiers.shift) {
                cx.stop_propagation();
                this.open_seat_menu(user, window, cx);
            }
        }))
}

fn initials(seat: &Seat, size: f32, fill: gpui_kit::Rgba, ink: gpui_kit::Rgba) -> Div {
    div()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .bg(fill)
        .text_color(ink)
        .text_size(px(size * 0.36))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .when(seat.state.is_some(), |face| face.opacity(0.5))
        .child(theme::initials(&seat.who.name))
}

/// The round face alone, with a ring while they speak.
pub(super) fn face(seat: &Seat, size: f32, p: &Palette) -> Div {
    let page = tokens::page(p.mode);
    let (fill, ink) = seat.who.slot.map_or((p.avatar, p.avatar_text), |slot| {
        tokens::avatar(slot, p.mode)
    });
    initials(seat, size, fill, ink)
        .border_2()
        .border_color(if seat.speaks > 0 {
            page.acc_fill
        } else {
            transparent_black().into()
        })
}

/// Around the ring of someone who speaks: louder is wider, the ring itself stands still.
fn glow(speaks: u8, ink: gpui_kit::Rgba) -> Vec<BoxShadow> {
    if speaks == 0 {
        return Vec::new();
    }
    let ink = gpui_kit::Rgba { a: 0.45, ..ink };
    let spread = f32::from(speaks - 1) * 1.5;
    vec![BoxShadow::new(px(0.), px(0.), ink.into()).spread_radius(px(spread))]
}

fn name(seat: &Seat) -> String {
    let first = seat.who.first();
    match (seat.state, seat.me) {
        (Some(state), _) => format!("{state}\u{2026}"),
        (None, true) => format!("{first} (you)"),
        (None, false) => first.to_owned(),
    }
}

/// Someone who cannot be heard, does not hear, or has a bad connection.
fn signs(seat: &Seat, small: bool, page: &PageColors) -> Vec<Div> {
    let size = if small { 20. } else { 26. };
    let round = || {
        div()
            .flex_none()
            .size(px(size))
            .rounded_full()
            .bg(page.card)
            .flex()
            .items_center()
            .justify_center()
    };
    let sign = |icon: Icon, ink| round().child(ui::icon(icon, size * 0.54, ink));
    // A moderator did it: the person cannot undo it.
    let held = |icon| {
        if seat.by.is_some() {
            let ink = ui::icon(icon, size * 0.54, page.bad_bg);
            round().bg(page.bad_fg).child(ink)
        } else {
            sign(icon, page.bad_fg)
        }
    };
    let mut signs = Vec::new();
    if seat.weak {
        signs.push(round().child(bars(1, page.bad_fg, page.b4)));
    }
    if seat.deaf {
        signs.push(held(Icon::HeadphonesOff));
    } else if seat.muted {
        signs.push(held(Icon::MicrophoneOff));
    }
    if seat.silenced {
        signs.push(sign(Icon::SpeakerOff, page.mu));
    }
    signs
}
