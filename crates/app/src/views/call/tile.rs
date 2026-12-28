//! One person of a call: their face, their name, and what is always seen of how they are.
use domain::UserId;
use gpui_kit::{
    BoxShadow, Context, Div, FontWeight, KeyDownEvent, MouseButton, Role, SharedString, Stateful,
    div, prelude::*, transparent_black,
};

use super::{
    super::{
        Workspace,
        people::kit::{self, Press},
    },
    glide::Shown,
    seat::{Rung, Seat},
};
use crate::{
    icons::Icon,
    motion,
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
    let (fill, ink) = seat.who.colours(p);
    let small = height < LOW;
    let face = initials(seat, (width.min(height) * 0.42).clamp(36., 132.), ink, fill);
    let foot = foot(seat, name(seat), small, ink, &page);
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

/// The name of someone on their tile, and what is always seen of how they are.
fn foot(seat: &Seat, name: String, small: bool, ink: gpui_kit::Rgba, page: &PageColors) -> Div {
    let edge = if small { 8. } else { 12. };
    div()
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
                .child(name),
        )
        .children(signs(seat, small, page))
}

/// One person of the call alone, with `count` of how many there are. Nothing on it is pressed.
pub(super) fn portrait(seat: &Seat, count: String, height: f32, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (fill, ink) = seat.who.colours(p);
    let name = match &seat.rung {
        Some(rung) => format!("{}: {}", seat.who.first(), rung.text),
        None => name(seat),
    };
    let count = div()
        .absolute()
        .top(px(8.))
        .right(px(8.))
        .px(px(8.))
        .py(px(2.))
        .rounded_full()
        .bg(page.card)
        .text_size(px(11.5))
        .text_color(page.tx2)
        .child(count);
    div()
        .id("call-portrait")
        .role(Role::Image)
        .aria_label(seat.label())
        .relative()
        .flex_none()
        .h(px(height))
        .rounded(px(12.))
        .bg(fill)
        .border_2()
        .border_color(if seat.speaks > 0 {
            page.acc_fill
        } else {
            transparent_black().into()
        })
        .flex()
        .items_center()
        .justify_center()
        .child(initials(seat, height * 0.46, ink, fill))
        .child(foot(seat, name, false, ink, &page))
        .child(count)
}

/// Someone who is rung into the call, or did not come: the place they would take, and what can be
/// done about it. A small one has only the way to end it.
pub(super) fn rung_tile(
    shown: &Shown<Seat>,
    rung: &Rung,
    direct: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let seat = &shown.what;
    let user = seat.user;
    let [left, top, width, height] = shown.place;
    let small = height < 220. || width < 240.;
    let (fill, ink) = seat.who.colours(p);
    let size = (width.min(height) * if small { 0.34 } else { 0.28 }).clamp(28., 104.);
    let face = initials(seat, size, fill, ink);
    let face = if rung.live {
        let still = cx.reduce_motion();
        motion::ripples(face, size, page.acc_fill, still).into_any_element()
    } else {
        face.opacity(0.6).into_any_element()
    };
    let line = |text: String, size: f32| {
        div()
            .max_w_full()
            .px(px(8.))
            .truncate()
            .text_size(px(size))
            .child(text)
    };
    let id = SharedString::from(format!("call-rung-{user}"));
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector)
        .role(Role::ListItem)
        .aria_label(seat.label())
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(width))
        .h(px(height))
        .rounded(px(if small { 10. } else { 14. }))
        .bg(page.soft)
        .border_2()
        .border_dashed()
        .border_color(page.b3)
        .overflow_hidden()
        .when(shown.seen < 1., |tile| tile.opacity(shown.seen))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(if small { 4. } else { 10. }))
        .child(face)
        .child(
            div()
                .max_w_full()
                .flex()
                .flex_col()
                .items_center()
                .child(
                    line(seat.who.first().to_owned(), if small { 12. } else { 14.5 })
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(page.tx),
                )
                .child(line(rung.text.clone(), if small { 11.5 } else { 13. }).text_color(page.mu)),
        )
        .when(!shown.left, |tile| {
            if small {
                tile.child(end_ring(user, rung, &page, cx))
            } else {
                tile.child(about_ring(seat, rung, direct, &page, cx))
            }
        })
}

fn stop_ringing(user: UserId) -> impl Press {
    move |this: &mut Workspace, _: &mut gpui_kit::Window, cx: &mut Context<Workspace>| {
        this.stop_ring(user, cx);
    }
}

fn put_away(user: UserId) -> impl Press {
    move |this: &mut Workspace, _: &mut gpui_kit::Window, cx: &mut Context<Workspace>| {
        this.put_ring_away(user, cx);
    }
}

/// The corner of a small tile.
fn end_ring(
    user: UserId,
    rung: &Rung,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let button = if rung.live {
        let label = "Stop ringing";
        kit::button("call-ring-stop", label, page, stop_ringing(user), cx)
    } else {
        kit::button("call-ring-close", "Close", page, put_away(user), cx)
    };
    button
        .absolute()
        .top(px(5.))
        .right(px(5.))
        .size(px(24.))
        .px(px(0.))
        .justify_center()
        .rounded_full()
        .child(ui::icon(Icon::X, 11., page.mu))
}

fn about_ring(
    seat: &Seat,
    rung: &Rung,
    direct: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let user = seat.user;
    let row = div().flex().flex_wrap().justify_center().gap(px(8.));
    let name = seat.who.first();
    if rung.live {
        let label = format!("Stop ringing {name}");
        let stop = kit::button("call-ring-stop", label, page, stop_ringing(user), cx);
        return row.child(stop.h(px(32.)).child("Stop"));
    }
    let again = move |this: &mut Workspace, _: &mut gpui_kit::Window, cx: &mut Context<_>| {
        this.ring_again(user, cx);
    };
    let again = kit::button(
        "call-ring-again",
        format!("Ring {name} again"),
        page,
        again,
        cx,
    )
    .h(px(32.))
    .child(ui::icon(Icon::Phone, 14., page.tx3))
    .child("Ring again");
    let last = if direct {
        let write = |this: &mut Workspace, window: &mut gpui_kit::Window, cx: &mut Context<_>| {
            this.write_instead(window, cx);
        };
        let label = "Leave the call and write a message";
        kit::button("call-ring-write", label, page, write, cx).child("Write a message")
    } else {
        kit::button("call-ring-close", "Close", page, put_away(user), cx).child("Close")
    };
    row.child(again).child(last.h(px(32.)))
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
            let ink = ui::icon(icon, size * 0.54, page.card);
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
