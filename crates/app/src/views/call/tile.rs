//! One person of a call: their face, their name, and what is always seen of how they are.
use crate::ui::Clickable;
use domain::{Show, UserId};
use gpui_kit::{
    BoxShadow, ClickEvent, Context, Div, FontWeight, Img, KeyDownEvent, MouseButton, ObjectFit,
    Rgba, Role, SharedString, Stateful, black, div, img, prelude::*, transparent_black, white,
};

use super::{
    super::{
        Workspace,
        people::kit::{self, Press},
    },
    carry::{Carried, carries},
    films::{Films, Shot},
    glide::Shown,
    seat::{Rung, Seat, Spot},
};
use voice::Film;

use crate::{
    icons::Icon,
    motion,
    scale::px,
    spots,
    theme::{self, Palette},
    ui::{
        self, pictures,
        tokens::{self, FOCUS_RING, PageColors},
    },
};

/// Below this height a tile draws everything smaller.
const LOW: f32 = 120.;
/// Under what is written on a picture, which can be bright or dark.
const SCRIM: Rgba = Rgba {
    r: 0.,
    g: 0.,
    b: 0.,
    a: 0.6,
};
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

/// Says that a screen is shown right now.
pub(in crate::views) fn live() -> Div {
    div()
        .flex_none()
        .px(px(5.))
        .py(px(1.))
        .rounded(px(5.))
        .bg(tokens::DANGER_FILL)
        .text_color(white())
        .text_size(px(10.))
        .font_weight(FontWeight::BOLD)
        .child("LIVE")
}

/// What the tile of `user` is called.
pub(super) fn id(user: UserId) -> SharedString {
    format!("call-tile-{user}").into()
}

/// The tile of one person, with what their camera sees; `alone` when there is nobody to enlarge
/// them among, `carried` what dragging them moves.
pub(super) fn tile(
    shown: &Shown<(Spot, Seat)>,
    films: &Films,
    large: Option<Spot>,
    alone: bool,
    carried: Option<Carried>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (spot, seat) = (shown.what.0, &shown.what.1);
    let user = seat.user;
    let [left, top, width, height] = shown.place;
    let (fill, ink) = seat.who.colours(p);
    let picture = films.shots.get(&spot.film());
    let small = height < LOW;
    let round = if small { 10. } else { 14. };
    // The face stays until the picture is there, which fades in over it.
    let face = initials(seat, (width.min(height) * 0.42).clamp(36., 132.), ink, fill);
    let filmed = picture.map(|of| {
        let picture = img(of.image.clone())
            .absolute()
            .inset_0()
            .size_full()
            // Inside the edge of the tile.
            .rounded(px(round - 2.))
            .object_fit(ObjectFit::Cover);
        motion::enter("call-camera-picture", picture, Styled::opacity)
    });
    let starts = seat.me && seat.shows.has(Show::Camera) && picture.is_none() && !small;
    let foot = foot(seat, name(seat), small, ink, picture.is_some(), &page);
    let label = match (alone, large == Some(spot)) {
        (true, _) => seat.label(),
        (false, true) => format!("{}. Show everybody", seat.label()),
        (false, false) => format!("{}. Enlarge", seat.label()),
    };
    let id = id(user);
    let (selector, place) = (id.to_string(), id.clone());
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
        .rounded(px(round))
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
        .child(spots::name(place))
        .child(face)
        .children(filmed)
        .child(foot)
        .children(starts.then(|| starting(&page)))
        .when(!alone && !shown.left, |tile| {
            tile.clickable()
                .on_click(cx.listener(move |this, _, _, cx| this.enlarge(spot, cx)))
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
        .map(|tile| carries(tile, carried, cx))
}

/// The camera is on, and its first picture on the way.
fn starting(page: &PageColors) -> Stateful<Div> {
    let text = "Your camera is starting\u{2026}";
    div()
        .id("call-camera-starts")
        .role(Role::Status)
        .aria_label(text)
        .absolute()
        .top(px(12.))
        .left(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(10.))
        .py(px(4.))
        .rounded_full()
        .bg(page.card)
        .text_size(px(12.5))
        .text_color(page.tx2)
        .child(motion::pulse(7., page.acc_fill, page.b2))
        .child(text)
}

/// A short name on a tile.
fn caption(name: String, small: bool) -> Div {
    div()
        .min_w_0()
        .truncate()
        .text_size(px(if small { 12. } else { 13.5 }))
        .font_weight(FontWeight::MEDIUM)
        .child(name)
}

fn on_picture(text: Div) -> Div {
    text.px(px(7.))
        .py(px(2.))
        .rounded(px(6.))
        .bg(SCRIM)
        .text_color(white())
}

/// Whether a shared screen has the whole monitor, and its `tools` are there while the pointer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Full {
    No,
    Edge { tools: bool },
}

/// The screen that someone shares.
pub(super) fn screen_tile(
    shown: &Shown<(Spot, Seat)>,
    films: &Films,
    large: Option<Spot>,
    full: Full,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (spot, seat) = (shown.what.0, &shown.what.1);
    let user = seat.user;
    let [left, top, width, height] = shown.place;
    let small = height < LOW;
    let edge = full != Full::No;
    let rests = full == Full::Edge { tools: false };
    let film = spot.film();
    let page = tokens::page(p.mode);
    let hidden = films.hidden.contains(&film);
    let title = if seat.me {
        "Your screen".to_owned()
    } else {
        format!("{}\u{2019}s screen", seat.who.first())
    };
    let picture = films.shots.get(&film).filter(|_| !hidden);
    let inside = match picture {
        Some(of) => {
            let picture = whole(of).debug_selector(|| "call-shared-picture".to_owned());
            let picture = div().relative().size_full().child(picture);
            motion::enter("call-shared-picture", picture, Styled::opacity).into_any_element()
        }
        None => blank(seat, film, hidden, small, &page, cx).into_any_element(),
    };
    let foot = div()
        .absolute()
        .left(px(8.))
        .right(px(8.))
        .bottom(px(8.))
        .flex()
        .items_center()
        .gap(px(6.))
        .child(live())
        .child(on_picture(caption(title.clone(), small)));
    let watched = picture.is_some() && !small && width >= 200. && !shown.left && !rests;
    let tools = watched.then(|| {
        if seat.me {
            over_own_screen(cx).child(whole_screen(user, &title, edge, cx))
        } else {
            let quiet = seat.loud.then(|| films.quiet.contains(&user));
            over_screen(film, &title, quiet, edge, cx)
        }
    });
    let label = if edge {
        format!("{title}, live, over the whole screen")
    } else if large == Some(spot) {
        format!("{title}, live. Show everybody")
    } else {
        format!("{title}, live. Enlarge")
    };
    let id = SharedString::from(format!("call-shared-{user}"));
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
        .map(|tile| {
            if edge {
                return tile.bg(black()).text_color(white());
            }
            tile.rounded(px(if small { 10. } else { 14. }))
                .bg(page.soft)
                .text_color(page.tx2)
                .border_2()
                .border_color(page.b2)
        })
        .overflow_hidden()
        .when(shown.seen < 1., |tile| tile.opacity(shown.seen))
        .flex()
        .items_center()
        .justify_center()
        .focus_visible(|tile| tile.border_color(FOCUS_RING))
        .child(inside)
        .children((!rests).then_some(foot))
        .children(tools)
        .when(!shown.left, |tile| {
            let press = cx.listener(move |this, event: &ClickEvent, window, cx| {
                // The first press of a double click did what one press does.
                if event.click_count() == 2 {
                    this.toggle_full_screen(user, window, cx);
                } else if !edge {
                    this.enlarge(spot, cx);
                }
            });
            tile.when(!edge, Clickable::clickable).on_click(press)
        })
}

/// What stands in for a screen without a picture: one that was put away, and one that is on its
/// way.
fn blank(
    seat: &Seat,
    film: Film,
    hidden: bool,
    small: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let line = |text: String| {
        div()
            .max_w_full()
            .truncate()
            .text_size(px(13.5))
            .child(text)
    };
    let column = div()
        .max_w_full()
        .px(px(12.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(10.))
        .child(ui::icon(Icon::ScreenShare, 24., page.tx3));
    if small {
        return column.mb(px(14.));
    }
    if seat.me {
        return column
            .child(line("Everyone in the call sees what you share".to_owned()))
            .child(stop_sharing(cx));
    }
    if hidden {
        let watch = move |this: &mut Workspace, _: &mut gpui_kit::Window, cx: &mut Context<_>| {
            this.hide_film(film, cx);
        };
        let watch = on_stage("call-tile-watch", "Watch this screen", watch, cx);
        return column.child(watch.child("Watch"));
    }
    column.child(line("The picture is on its way\u{2026}".to_owned()))
}

/// A button on a dark ground, whatever the theme.
pub(super) fn on_stage<V: 'static>(
    id: &'static str,
    label: impl Into<SharedString>,
    press: impl Press<V>,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    kit::pressable(id.into(), label.into(), press, cx)
        .h(px(32.))
        .px(px(12.))
        .rounded(px(9.))
        .border_1()
        .border_color(transparent_black())
        .bg(SCRIM)
        .text_color(white())
        .hover(|button| button.opacity(0.85))
}

fn stop_sharing(cx: &mut Context<Workspace>) -> Stateful<Div> {
    let stop = |this: &mut Workspace, _: &mut gpui_kit::Window, cx: &mut Context<Workspace>| {
        this.stop_sharing(cx);
    };
    on_stage("call-tile-stop", "Stop sharing your screen", stop, cx)
        .bg(tokens::DANGER_FILL)
        .child("Stop sharing")
}

/// The corner of the screen that this person shares.
fn over_own_screen(cx: &mut Context<Workspace>) -> Div {
    let change = |this: &mut Workspace, window: &mut gpui_kit::Window, cx: &mut Context<_>| {
        this.change_share(window, cx);
    };
    let change = on_stage("call-tile-change", "Share something else", change, cx).child("Change");
    div()
        .absolute()
        .top(px(8.))
        .right(px(8.))
        .flex()
        .gap(px(6.))
        .child(change)
        .child(stop_sharing(cx))
}

/// The corner of a screen: a window of its own for it, and putting it away.
/// `quiet` is whether its sound is off here; `None` when it has none.
/// `edge` is whether it has the whole monitor now.
fn over_screen(
    film: Film,
    title: &str,
    quiet: Option<bool>,
    edge: bool,
    cx: &mut Context<Workspace>,
) -> Div {
    let hush = move |this: &mut Workspace, _: &mut gpui_kit::Window, cx: &mut Context<_>| {
        this.quiet_screen(film.who, cx);
    };
    let hush = quiet.map(|quiet| {
        let (label, mark) = if quiet {
            (format!("Turn on the sound of {title}"), Icon::SpeakerOff)
        } else {
            (format!("Turn off the sound of {title}"), Icon::Voice)
        };
        on_stage("call-tile-sound", label, hush, cx)
            .px(px(8.))
            .child(ui::icon(mark, 16., white().into()))
    });
    let open = move |this: &mut Workspace, _: &mut gpui_kit::Window, cx: &mut Context<_>| {
        this.open_theater(film, cx);
    };
    let label = format!("Open {title} in its own window");
    let open = on_stage("call-tile-window", label, open, cx)
        .child(ui::icon(Icon::Outward, 14., white().into()))
        .child("Own window");
    let hide = move |this: &mut Workspace, _: &mut gpui_kit::Window, cx: &mut Context<_>| {
        this.hide_film(film, cx);
    };
    let label = format!("Stop watching {title}");
    let hide = on_stage("call-tile-hide", label, hide, cx).child("Stop watching");
    div()
        .absolute()
        .top(px(8.))
        .right(px(8.))
        .flex()
        .gap(px(6.))
        .children(hush)
        .child(whole_screen(film.who, title, edge, cx))
        .children((!edge).then_some(open))
        .children((!edge).then_some(hide))
}

/// The shared screen of `user` over the whole monitor, and back.
fn whole_screen(
    user: UserId,
    title: &str,
    edge: bool,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let press = move |this: &mut Workspace, window: &mut gpui_kit::Window, cx: &mut Context<_>| {
        this.toggle_full_screen(user, window, cx);
    };
    let (label, icon, word) = if edge {
        let label = format!("Leave the full screen of {title}");
        (label, Icon::Shrink, "Leave full screen")
    } else {
        let label = format!("Show {title} over the whole screen");
        (label, Icon::Enlarge, "Full screen")
    };
    on_stage("call-tile-full", label, press, cx)
        .child(ui::icon(icon, 14., white().into()))
        .child(word)
}

/// The name of someone on their tile, and what is always seen of how they are; `filmed` is
/// over what their camera sees.
fn foot(
    seat: &Seat,
    name: String,
    small: bool,
    ink: gpui_kit::Rgba,
    filmed: bool,
    page: &PageColors,
) -> Div {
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
            div().flex_1().min_w_0().flex().child(
                caption(name, small)
                    .text_color(ink)
                    .when(filmed, on_picture),
            ),
        )
        .children(signs(seat, small, page))
}

/// All of a picture in the middle of its place, which has to be `relative`. In the flow a high one
/// would take the room its own shape asks for, and be cut off.
pub(super) fn whole(shot: &Shot) -> Img {
    img(shot.image.clone())
        .absolute()
        .inset_0()
        .size_full()
        .object_fit(ObjectFit::Contain)
}

/// How many are in the call, in the corner of the small window's picture.
fn counted(count: String, page: &PageColors) -> Div {
    div()
        .absolute()
        .top(px(8.))
        .right(px(8.))
        .px(px(8.))
        .py(px(2.))
        .rounded_full()
        .bg(page.card)
        .text_size(px(11.5))
        .text_color(page.tx2)
        .child(count)
}

/// A shared screen alone, with `count` of how many are in the call.
pub(super) fn projection(
    title: String,
    count: String,
    height: f32,
    picture: Option<&Shot>,
    p: &Palette,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let waits = picture.is_none().then(|| {
        let line = div().text_size(px(13.)).text_color(page.tx2);
        line.child("The picture is on its way\u{2026}")
    });
    let picture = picture.map(|of| {
        whole(of)
            .debug_selector(|| "pop-out-picture".to_owned())
            .rounded(px(10.))
    });
    div()
        .id("call-projection")
        .debug_selector(|| "pop-out-stage".to_owned())
        .role(Role::Image)
        .aria_label(format!("{title}, live"))
        .relative()
        .flex_none()
        .h(px(height))
        .rounded(px(12.))
        .overflow_hidden()
        .bg(page.soft)
        .border_2()
        .border_color(page.b2)
        .flex()
        .items_center()
        .justify_center()
        .children(picture)
        .children(waits)
        .child(
            div()
                .absolute()
                .left(px(8.))
                .right(px(8.))
                .bottom(px(8.))
                .flex()
                .items_center()
                .gap(px(6.))
                .child(live())
                .child(on_picture(caption(title, true))),
        )
        .child(counted(count, &page))
}

/// One person of the call alone, with what their camera sees and `count` of how many there are.
pub(super) fn portrait(
    seat: &Seat,
    count: String,
    height: f32,
    picture: Option<&Shot>,
    p: &Palette,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (fill, ink) = seat.who.colours(p);
    let name = match &seat.rung {
        Some(rung) => format!("{}: {}", seat.who.first(), rung.text),
        None => name(seat),
    };
    let filmed = picture.map(|of| {
        let picture = img(of.image.clone());
        let picture = picture.absolute().inset_0().size_full();
        picture.rounded(px(10.)).object_fit(ObjectFit::Cover)
    });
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
        .children(filmed)
        .child(foot(seat, name, false, ink, picture.is_some(), &page))
        .child(counted(count, &page))
}

/// Someone who is rung into the call, or did not come: the place they would take, and what can be
/// done about it. A small one has only the way to end it.
pub(super) fn rung_tile(
    shown: &Shown<(Spot, Seat)>,
    rung: &Rung,
    direct: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let seat = &shown.what.1;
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
    let again = match &rung.again {
        Some(when) => {
            let text = format!("You can ring again at {when}");
            let line = div().h(px(32.)).flex().items_center().text_size(px(12.5));
            line.text_color(page.tx3).child(text).into_any_element()
        }
        None => again.into_any_element(),
    };
    row.child(again).child(last.h(px(32.)))
}

fn initials(seat: &Seat, size: f32, fill: gpui_kit::Rgba, ink: gpui_kit::Rgba) -> Div {
    let picture = pictures::picture(seat.who.slot.and_then(|f| f.picture), size, size / 2.);
    let initials = picture.is_none().then(|| theme::initials(&seat.who.name));
    div()
        .relative()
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
        .children(initials)
        .children(picture)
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
    // Nobody forgets that others see them.
    if seat.me && seat.shows.has(Show::Camera) {
        signs.push(sign(Icon::Camera, page.bad_fg));
    }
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
