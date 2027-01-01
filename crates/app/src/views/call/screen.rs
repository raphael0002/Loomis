//! The page of the call this person is in: everybody in a grid, and the controls over it.
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::{Duration, Instant},
};

use domain::{ChannelId, Show, Shows, UserId};
use gpui_kit::{
    AnyElement, Context, Div, FontWeight, Role, Stateful, Window, black, canvas, div, prelude::*,
    transparent_black, white,
};
use protocol::RingState;
use voice::{Connection, Film, Stage};

use super::{
    super::{
        FullCall, Workspace,
        people::kit::{self, Press},
        sidebar::tip,
    },
    Line,
    bar::{self, Control},
    films::pixels,
    glide::Place,
    grid::{GAP, Grid, LEAST},
    menus::Which,
    peek,
    seat::{Alone, Quality, Seat, Spot},
    tile::{Full, bars, rung_tile, screen_tile, tile},
};
use crate::{
    icons::Icon,
    keys::hint,
    scale::{design, px},
    spots,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, FOCUS_RING, PageColors},
    },
};

/// Around the tiles, and under them for the controls.
const EDGE: f32 = 16.;
const DOCK: f32 = 84.;
const ONLY_ONE: &str = "You\u{2019}re the only one here";
/// Between the last move of the pointer and the controls leaving a full screen.
const RESTS: Duration = Duration::from_secs(3);
/// A tile below the large one.
const SMALL: (f32, f32) = (132., 100.);

/// How wide the channel's messages are beside the tiles.
pub(in crate::views) const CHAT: f32 = 380.;
/// The room that all the controls need beside them.
const CONTROLS: f32 = 420.;

/// Where the channel's messages go while its call is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::views) enum Aside {
    Closed,
    Beside,
    /// No room for both: over the call they would hide its controls.
    Instead,
}

impl Aside {
    fn of(open: bool, wide: f32) -> Self {
        match wide {
            _ if !open => Self::Closed,
            wide if wide >= CHAT + CONTROLS => Self::Beside,
            _ => Self::Instead,
        }
    }
}

impl Workspace {
    /// How the call of `channel` shares `wide` px with the messages; `None` when this person is
    /// not in it.
    pub(in crate::views) fn call_aside(&self, channel: ChannelId, wide: f32) -> Option<Aside> {
        let current = self.calls.current.as_ref()?;
        (current.channel == channel).then(|| Aside::of(current.screen.chat, wide))
    }

    /// The call's page stands where the messages of `channel` would be.
    pub(in crate::views) fn call_covers(&self, channel: ChannelId) -> bool {
        let current = self.calls.current.as_ref();
        current.is_some_and(|call| call.channel == channel && !call.screen.chat)
    }

    pub(in crate::views) fn toggle_call_chat(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = &mut self.calls.current else {
            return;
        };
        // The whole screen has no room for the messages: out of it, and there they are.
        let full = current.screen.full.take().is_some();
        current.screen.chat = full || !current.screen.chat;
        // Into the field, or out of the one that goes away.
        self.write_to_channel(window, cx);
    }

    /// The messages of a voice channel, beside its call when this person is in it.
    pub(in crate::views) fn open_voice_chat(
        &mut self,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(current) = &mut self.calls.current
            && current.channel == channel
        {
            current.screen.chat = true;
        }
        self.open_channel(channel, window, cx);
    }

    /// Fills the room with `spot`, or shows everybody again.
    pub(super) fn enlarge(&mut self, spot: Spot, cx: &mut Context<Self>) {
        if let Some(current) = &mut self.calls.current {
            let large = &mut current.screen.large;
            *large = (*large != Some(spot)).then_some(spot);
            cx.notify();
        }
    }

    /// Back to everybody; false when nobody fills the room.
    pub(in crate::views) fn shrink_call(&mut self) -> bool {
        let current = self.calls.current.as_mut();
        current.is_some_and(|call| call.screen.large.take().is_some())
    }

    pub(super) fn open_seat_menu(
        &mut self,
        user: UserId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(channel) = self.calls.current.as_ref().map(|call| call.channel) {
            self.open_talker_menu(user, channel, window, cx);
        }
    }

    /// Runs every second of a call: its clock, and leaving it when everybody else is long gone.
    pub(super) fn tick_call(&mut self, now: Instant, cx: &mut Context<Self>) {
        let Some(current) = &mut self.calls.current else {
            return;
        };
        if current.state.stage != Stage::In {
            return;
        }
        self.ready_to_hear();
        // A page that is not drawn any more needs no pictures.
        self.follow_films(cx);
        self.follow_shown(cx);
        let Some(current) = &mut self.calls.current else {
            return;
        };
        let model = self.engine.model();
        let me = model.me();
        let others = model.in_voice(current.channel).into_iter();
        let others = others.filter(|user| *user != me).count();
        let rung = model.rings_going(current.channel).into_iter();
        let rung =
            rung.filter(|ring| matches!(ring.state, RingState::Ringing | RingState::Accepted));
        let others = others + rung.count();
        drop(model);
        let alone = current.screen.count(others, now);
        if alone == Alone::Leave {
            self.leave_call(cx);
            self.show_toast("You left the call: nobody else was there", cx);
        }
        cx.notify();
    }

    fn stay_in_call(&mut self, cx: &mut Context<Self>) {
        if let Some(current) = &mut self.calls.current {
            current.screen.stay();
            cx.notify();
        }
    }

    /// Everybody in the call as they are now, this person too while they still join.
    pub(super) fn seats(&self) -> Vec<Seat> {
        let Some(call) = &self.calls.current else {
            return Vec::new();
        };
        let model = self.engine.model();
        let me = model.me();
        let mut people = model.in_voice(call.channel);
        if !people.contains(&me) {
            people.push(me);
        }
        let state = match call.state.stage {
            Stage::In => None,
            _ if call.tries.began => Some("Reconnecting"),
            _ => Some("Connecting"),
        };
        let prefs = self.prefs.calls();
        let listens = !self.may_speak(call.channel);
        let seat = |user: UserId| {
            let said = model.in_call(user);
            let said = said.filter(|said| said.channel == call.channel);
            // What this person just did shows before the server says it.
            let own = if user == me {
                (self.calls.muted || listens, self.calls.deaf)
            } else {
                said.map_or((false, false), |said| (said.muted, said.sound_off))
            };
            let shows = if user == me {
                self.own_shows()
            } else {
                said.map_or_else(Shows::default, |said| said.shows)
            };
            let muted_by = said.and_then(|said| said.muted_by);
            let deaf_by = said.and_then(|said| said.sound_off_by);
            let by = deaf_by.or(muted_by.filter(|_| !own.1));
            Seat {
                user,
                who: self.who_is(&model, user),
                me: user == me,
                speaks: call.state.speaking.get(&user).copied().unwrap_or(0),
                muted: own.0 || own.1 || muted_by.is_some() || deaf_by.is_some(),
                deaf: own.1 || deaf_by.is_some(),
                by: by.map(|by| self.who_is(&model, by).name),
                silenced: prefs.muted(user),
                weak: call.state.weak.contains(&user),
                shows,
                loud: call.state.loud_screens.contains(&user),
                state: state.filter(|_| user == me),
                rung: None,
            }
        };
        let rung = self.rung_seats(call.channel).into_iter();
        let rung = rung.map(|(user, rung)| Seat {
            user,
            who: self.who_is(&model, user),
            me: false,
            speaks: 0,
            muted: false,
            deaf: false,
            by: None,
            silenced: false,
            weak: false,
            shows: Shows::default(),
            loud: false,
            state: None,
            rung: Some(rung),
        });
        people.into_iter().map(seat).chain(rung).collect()
    }
}

/// "4:07", and "1:04:07" from an hour on.
pub(super) fn running(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours == 0 {
        format!("{minutes}:{seconds:02}")
    } else {
        format!("{hours}:{minutes:02}:{seconds:02}")
    }
}

impl Workspace {
    /// The call over the whole screen and nothing else, or back beside the rest of Loomis.
    fn toggle_full_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(call) = &mut self.calls.current else {
            return;
        };
        let full = call.screen.full.take().is_none();
        call.screen.full = full.then(Instant::now);
        self.follow_full_call(window, cx);
        cx.notify();
    }

    /// The shared screen of `user` over the whole monitor, or back beside the rest of Loomis.
    pub(super) fn toggle_full_screen(
        &mut self,
        user: UserId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(call) = &mut self.calls.current
            && !call.screen.edge()
        {
            call.screen.large = Some(Spot::Screen(user));
            if call.screen.full.is_some() {
                return cx.notify();
            }
        }
        self.toggle_full_call(window, cx);
    }

    /// The key for the whole screen: what someone shares goes before the people.
    pub(in crate::views) fn full_call_key(
        &mut self,
        _: &FullCall,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(call) = &self.calls.current else {
            return;
        };
        let (channel, shown) = (call.channel, call.screen.large);
        let mut shared = call.state.shown.iter();
        let shared = shared.find(|film| film.show == Show::Screen);
        let shared = shared.map(|film| film.who).filter(|_| shown.is_none());
        if !self.full_call() && !self.call_covers(channel) {
            self.open_channel(channel, window, cx);
        }
        match shared {
            Some(user) if !self.full_call() => self.toggle_full_screen(user, window, cx),
            _ => self.toggle_full_call(window, cx),
        }
    }

    /// Keeps the window as the call wants it, also once the call is over.
    pub(in crate::views) fn follow_full_call(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let full = self.full_call();
        if std::mem::replace(&mut self.calls.full, full) == full {
            return;
        }
        // Whatever had the keys is built anew at another place, and Esc must still be heard.
        self.focus.focus(window, cx);
        if window.is_fullscreen() != full {
            window.toggle_fullscreen();
        }
    }

    /// Out of the full screen; false when the call does not have it.
    pub(in crate::views) fn leave_full_call(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let full = self.full_call();
        if full {
            self.toggle_full_call(window, cx);
        }
        full
    }

    pub(in crate::views) fn full_call(&self) -> bool {
        let current = self.calls.current.as_ref();
        current.is_some_and(|call| call.screen.full.is_some())
    }

    /// The pointer moved: the controls of a full screen come back.
    fn stir_call(&mut self, cx: &mut Context<Self>) {
        let current = self.calls.current.as_mut();
        if let Some(stirred) = current.and_then(|call| call.screen.full.as_mut()) {
            let hidden = stirred.elapsed() >= RESTS;
            *stirred = Instant::now();
            if hidden {
                cx.notify();
            }
        }
    }
}

/// The whole page of the call.
pub(in crate::views) fn page(
    this: &mut Workspace,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let channel = this.calls.current.as_ref()?.channel;
    let page = tokens::page(p.mode);
    let room = room(this, p, window, cx)?;
    // Only now: a screen that is not shared any more has just given its place back.
    let edge = this.calls.current.as_ref()?.screen.edge();
    let head = (!edge).then(|| head(this, channel, p, cx));
    let peek = peek::peek(this, p, cx);
    let call = this.calls.current.as_ref()?;
    // What needs an answer stands over the controls, and keeps them.
    let asks = call.trouble().is_some() || call.screen.forgotten(Instant::now()) != Alone::Fine;
    let rests = !asks && (call.screen.full).is_some_and(|at| at.elapsed() >= RESTS);
    let dock = (!rests).then(|| dock(this, p, cx)).flatten();
    let name = bar::name(this, channel);
    Some(
        div()
            .id("call-screen")
            .debug_selector(|| "call-screen".to_owned())
            .role(Role::Group)
            .aria_label(format!("The call in {name}"))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(if edge { black().into() } else { page.bg })
            .on_mouse_move(cx.listener(|this, _, _, cx| this.stir_call(cx)))
            .children(head)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(room)
                    .children(peek)
                    .children(dock),
            )
            .into_any_element(),
    )
}

/// From this width on, the buttons of a call's head say what they do.
const WORDS: f32 = 640.;

/// The channel, how long this person is in, how good the connection is, and what can be opened.
fn head(
    this: &Workspace,
    channel: ChannelId,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let name = bar::name(this, channel);
    let current = this.calls.current.as_ref();
    let time = current.and_then(|call| call.since).map(|since| {
        div()
            .id("call-time")
            .flex_none()
            .font_features(theme::tabular())
            .text_size(px(13.))
            .text_color(page.mu)
            .child(running(since.elapsed()))
    });
    let way = current.and_then(|call| call.state.connection);
    let (unread, count) = {
        let model = this.engine.model();
        let waits = model.unread_channels().get(&channel).copied();
        (
            waits.map_or(0, |waits| waits.messages.max(waits.to_me)),
            limited(&model, channel),
        )
    };
    let count = count.map(|count| {
        div()
            .flex_none()
            .font_features(theme::tabular())
            .text_size(px(13.))
            .text_color(page.mu)
            .child(count)
    });
    let shown = current.is_some_and(|call| call.screen.chat);
    let label = match (shown, unread) {
        (true, _) => "Hide the messages".to_owned(),
        (false, 0) => "Show the messages".to_owned(),
        (false, count) => format!("Show the messages, {count} unread"),
    };
    let press = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.toggle_call_chat(window, cx);
    };
    // The call's name goes before the words of the buttons where there is no room for both.
    let words = current.is_none_or(|call| !(1. ..WORDS).contains(&call.screen.size.get().0));
    let messages = kit::button("call-chat", label, &page, press, cx)
        .h(px(32.))
        .when(shown, |button| button.bg(page.sel))
        .child(ui::icon(Icon::Chat, 14., page.tx3))
        .when(words, |button| button.child("Chat"))
        .when(unread > 0 && !shown, |button| {
            button.child(
                div()
                    .px(px(5.))
                    .rounded_full()
                    .bg(page.acc_fill)
                    .text_color(p.on_accent)
                    .text_size(px(11.))
                    .child(unread.to_string()),
            )
        });
    let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.invite_to_call(channel, window, cx);
    };
    let direct = this.is_direct(channel);
    let invite = (!direct).then(|| {
        kit::button("call-invite", "Ring people into the call", &page, press, cx)
            .h(px(32.))
            .child(ui::icon(Icon::Invite, 14., page.tx3))
            .when(words, |button| button.child("Invite"))
    });
    let icon = if direct { Icon::Phone } else { Icon::Voice };
    div()
        .id("call-head")
        .flex_none()
        .h(px(56.))
        .pl(px(20.))
        .pr(px(16.))
        .flex()
        .items_center()
        .gap(px(10.))
        .border_b_1()
        .border_color(page.b1)
        .child(ui::icon(icon, 17., page.mu))
        .child(
            div()
                .id("call-title")
                .role(Role::Heading)
                .aria_label(name.clone())
                .min_w_0()
                .truncate()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        )
        .children(time)
        .children(count)
        .children(way.map(|way| connection(way, &page)))
        .child(about(this, channel, &page, cx))
        .children(invite)
        .child(messages)
        .children(windows(this.full_call(), &page, cx))
}

/// "3/10" for a call that is limited.
pub(in crate::views) fn limited(model: &client::Model, channel: ChannelId) -> Option<String> {
    let most = model.channel(channel)?.call_places?;
    let count = model.in_voice(channel).len();
    Some(format!("{count}/{}", domain::call_places(Some(most))))
}

/// What the call is about, which whoever may speak in it can say. It drops to a second line, which
/// is not drawn, where there is no room for a few words.
fn about(
    this: &Workspace,
    channel: ChannelId,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let said = {
        let model = this.engine.model();
        model
            .call(channel)
            .map_or_else(String::new, |call| call.about.clone())
    };
    let ink = if said.is_empty() { page.mu } else { page.tx2 };
    let line = div().flex_1().flex_basis(px(120.)).h_full().min_w_0();
    let line = line.flex().items_center();
    let room = |line: Div| {
        let room = div().flex_1().min_w_0().h(px(32.)).overflow_hidden();
        let first = div().w(px(1.)).h_full();
        room.flex()
            .flex_wrap()
            .content_start()
            .child(first)
            .child(line)
    };
    if !this.may_speak(channel) {
        let said = div()
            .truncate()
            .text_size(px(13.))
            .text_color(ink)
            .child(said);
        return room(line.child(said));
    }
    let (label, text) = if said.is_empty() {
        let ask = "What\u{2019}s this call about?".to_owned();
        (ask.clone(), ask)
    } else {
        (format!("About: {said}. Change"), said)
    };
    let hov = page.hov;
    let press = cx.listener(move |this, _, window, cx| this.open_about(channel, window, cx));
    room(
        line.child(
            div()
                .id("call-about")
                .debug_selector(|| "call-about".to_owned())
                .role(Role::Button)
                .aria_label(label)
                .tab_index(0)
                .min_w_0()
                .px(px(7.))
                .py(px(4.))
                .rounded(px(8.))
                .border_1()
                .border_color(transparent_black())
                .cursor_pointer()
                .hover(move |it| it.bg(hov))
                .active(|it| it.opacity(tokens::PRESSED))
                .focus_visible(|it| it.border_color(tokens::FOCUS_RING))
                .on_click(press)
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(ink)
                        .child(text),
                ),
        ),
    )
}

/// The call in a small window, and over the whole screen.
fn windows(full: bool, page: &PageColors, cx: &mut Context<Workspace>) -> [Stateful<Div>; 2] {
    let small = square(
        "call-pop-out",
        "Open in a small window",
        Icon::Outward,
        page,
    );
    let (label, icon) = if full {
        ("Leave the full screen", Icon::Shrink)
    } else {
        ("Full screen", Icon::Enlarge)
    };
    let whole = square("call-full", label, icon, page);
    [
        small.on_click(cx.listener(|this, _, window, cx| this.pop_out(window, cx))),
        whole.on_click(cx.listener(|this, _, window, cx| this.toggle_full_call(window, cx))),
    ]
}

/// A square button of the page's head.
fn square(id: &'static str, label: &'static str, icon: Icon, page: &PageColors) -> Stateful<Div> {
    let hov = page.hov;
    let button = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .flex_none()
        .size(px(32.))
        .rounded(px(9.))
        .border_1()
        .border_color(page.b2)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |button| button.bg(hov))
        .active(|button| button.opacity(tokens::PRESSED))
        .focus_visible(|button| button.border_color(FOCUS_RING))
        .child(ui::icon(icon, 15., page.tx3));
    tip(button, label)
}

/// Three bars and the milliseconds; in words under the pointer.
fn connection(way: Connection, page: &PageColors) -> Stateful<Div> {
    let quality = Quality::of(way);
    let ink = match quality {
        Quality::Good => page.ok_fg,
        Quality::Weak => page.warn_fg,
        Quality::Bad => page.bad_fg,
    };
    let text = quality.text(way);
    let shown = div()
        .id("call-connection")
        .role(Role::Image)
        .aria_label(text.clone())
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.5))
        .font_features(theme::tabular())
        .text_color(page.mu)
        .child(bars(quality.bars(), ink, page.b4))
        .child(format!("{} ms", way.delay));
    tip(shown, text)
}

/// The shared screens; one's own is there before the server says so.
fn screens(seats: &[Seat], shown: &BTreeSet<Film>, own: bool) -> Vec<Spot> {
    let mine = seats.iter().filter(|seat| seat.me && own);
    let theirs = shown.iter().filter(|film| film.show == Show::Screen);
    mine.map(|seat| seat.user)
        .chain(theirs.map(|film| film.who))
        .filter(|user| seats.iter().any(|seat| seat.user == *user))
        .map(Spot::Screen)
        .collect()
}

/// The people, each in their place.
fn room(
    this: &mut Workspace,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let now = Instant::now();
    let seats = this.seats();
    let channel = this.calls.current.as_ref()?.channel;
    let here = seats.iter().filter(|seat| seat.rung.is_none());
    let carried: BTreeMap<UserId, _> = here
        .filter_map(|seat| Some((seat.user, this.carried(seat.user, channel, &seat.who)?)))
        .collect();
    let call = this.calls.current.as_mut()?;
    let screen = &mut call.screen;
    let direct = screen.direct;
    let films = &this.calls.films;
    let screens = screens(&seats, &call.state.shown, this.calls.share.is_some());
    let size = Rc::clone(&screen.size);
    let (width, height) = size.get();
    let me = seats.iter().find(|seat| seat.me).map(|seat| seat.user);
    screen.follow(&screens, me);
    let edge = screen.edge();
    let (wide, high) = if edge {
        (width, height)
    } else {
        (width - EDGE * 2., height - EDGE - DOCK)
    };
    // While the window changes its size the tiles stay with it instead of gliding behind.
    let still = cx.reduce_motion() || screen.drawn != (width, height);
    screen.drawn = (width, height);

    let people: Vec<UserId> = seats.iter().map(|seat| seat.user).collect();
    let count = people.len() + screens.len();
    let grid = Grid::new(count, wide, high);
    let scrolls = grid.height() > high + 0.5;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a handful of rows"
    )]
    let rows = ((high + GAP) / (grid.tile.1 + GAP)).max(1.) as usize;
    let seen = scrolls.then_some((rows * grid.columns).saturating_sub(screens.len()));
    screen.arrange(&people, &call.state.speaking, seen, now);
    let large = screen.large;
    let people = screen.order.iter().copied().map(Spot::Person);
    let spots: Vec<Spot> = screens.into_iter().chain(people).collect();
    let places: Vec<(Spot, Place)> = if let Some(large) = large.filter(|_| edge) {
        vec![(large, [0., 0., wide, high])]
    } else if let Some(large) = large {
        spotlight(&spots, large, (wide, high))
    } else {
        let place = |(at, spot): (usize, &Spot)| {
            let (left, top) = grid.place(at, count, wide, high);
            (*spot, [left, top, grid.tile.0, grid.tile.1])
        };
        spots.iter().enumerate().map(place).collect()
    };
    // Nothing has been measured before the first picture.
    let mut rooms = BTreeMap::new();
    if width > 0. {
        rooms.extend(
            places
                .iter()
                .map(|(spot, place)| (spot.film(), pixels((place[2], place[3]), window))),
        );
        let wanted = places.into_iter().filter_map(|(spot, place)| {
            let (Spot::Screen(user) | Spot::Person(user)) = spot;
            let seat = seats.iter().find(|seat| seat.user == user)?;
            Some((spot, (spot, seat.clone()), place))
        });
        screen.tiles.go(wanted, now, still);
    }
    if screen.tiles.moves(now) {
        window.request_animation_frame();
    }
    let below = if scrolls && large.is_none() {
        grid.height()
    } else {
        high.max(0.)
    };
    let full = match screen.full {
        Some(at) if edge => Full::Edge {
            tools: at.elapsed() < RESTS,
        },
        _ => Full::No,
    };
    let tiles: Vec<_> = (screen.tiles.shown(now).iter())
        .map(|shown| {
            let (spot, seat) = &shown.what;
            match (spot, &seat.rung) {
                (Spot::Screen(_), _) => screen_tile(shown, films, large, full, p, cx),
                (Spot::Person(_), Some(rung)) => rung_tile(shown, rung, direct, p, cx),
                (Spot::Person(user), None) => {
                    let carried = carried.get(user).cloned();
                    tile(shown, films, large, count == 1, carried, p, cx)
                }
            }
        })
        .collect();
    this.films_drawn(rooms, window, cx);

    Some(floor(tiles, below, edge, size, cx))
}

/// Where the `tiles` lie, as high as they need it; says how large it is.
fn floor(
    tiles: Vec<Stateful<Div>>,
    high: f32,
    edge: bool,
    size: Rc<Cell<(f32, f32)>>,
    cx: &mut Context<Workspace>,
) -> Div {
    let (around, below) = if edge { (0., 0.) } else { (EDGE, DOCK) };
    let this = cx.weak_entity();
    let measure = canvas(
        move |bounds, window, _| {
            let now = (design(bounds.size.width), design(bounds.size.height));
            if size.replace(now) != now {
                window.on_next_frame(move |_, cx| {
                    let _ = this.update(cx, |_, cx| cx.notify());
                });
            }
        },
        |_, (), _, _| {},
    );
    let list = div()
        .id("call-room")
        .debug_selector(|| "call-room".to_owned())
        .role(Role::List)
        .aria_label("People in the call")
        .size_full()
        .overflow_y_scroll()
        .child(
            div()
                .relative()
                .mx(px(around))
                .mt(px(around))
                .mb(px(below))
                .h(px(high))
                .children(tiles),
        );
    div()
        .relative()
        .size_full()
        .child(measure.absolute().size_full())
        .child(list)
}

/// `large` fills the room; the others stand in a row below as far as they fit.
fn spotlight<K: Copy + PartialEq>(
    order: &[K],
    large: K,
    (wide, high): (f32, f32),
) -> Vec<(K, Place)> {
    let others = order.iter().copied().filter(|other| *other != large);
    let mut row: Vec<(K, f32)> = Vec::new();
    let mut end = 0.;
    if high > SMALL.1 * 2.5 {
        for other in others {
            if end + SMALL.0 > wide {
                break;
            }
            row.push((other, end));
            end += SMALL.0 + GAP;
        }
    }
    if row.is_empty() {
        return vec![(large, [0., 0., wide, high.max(LEAST.1)])];
    }
    let top = high - SMALL.1;
    let shift = (wide - (end - GAP)) / 2.;
    let row = row.into_iter();
    let row = row.map(|(other, left)| (other, [shift + left, top, SMALL.0, SMALL.1]));
    std::iter::once((large, [0., 0., wide, top - GAP]))
        .chain(row)
        .collect()
}

/// What needs an answer, and the controls, floating over the tiles.
fn dock(this: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Option<Div> {
    let page = tokens::page(p.mode);
    let call = this.calls.current.as_ref()?;
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.toggle_microphone(cx);
    };
    let mute = round(
        &bar::microphone(this, call, "call-dock-mute"),
        &page,
        press,
        cx,
    );
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.toggle_sound(cx);
    };
    let deafen = round(&bar::sound(this, "call-dock-sound"), &page, press, cx);
    let mute = with_devices(this, mute, Line::Microphone, &page, cx);
    let deafen = with_devices(this, deafen, Line::Speaker, &page, cx);
    let shows = shows(this, call.channel, &page, cx);
    let bar = div()
        .id("call-dock")
        .debug_selector(|| "call-dock".to_owned())
        .role(Role::Toolbar)
        .aria_label("Call controls")
        .occlude()
        .p(px(6.))
        .rounded_full()
        .bg(page.card)
        .border_1()
        .border_color(page.b2)
        .shadow(ui::lifted(p))
        .flex()
        .items_center()
        .gap(px(6.))
        .child(mute)
        .child(deafen)
        .children(shows)
        .child(hang_up("call-dock-leave", leave, cx));
    let trouble = call.trouble().map(|text| {
        note(&page)
            .id("call-notice")
            .role(Role::Alert)
            .aria_label(text)
            .child(text)
    });
    let asks = call.screen.forgotten(Instant::now()) != Alone::Fine;
    let lonely =
        (!asks && call.screen.order.len() == 1 && call.state.stage == Stage::In).then(|| {
            note(&page)
                .id("call-lonely")
                .role(Role::Status)
                .aria_label(ONLY_ONE)
                .child(ONLY_ONE)
        });
    let asks = asks.then(|| {
        let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.stay_in_call(cx);
        };
        let text = if call.screen.direct {
            "Still there? Nobody else is in the call. You leave it in a few minutes."
        } else {
            "Still there? Nobody else is in the call. You leave it in a minute."
        };
        note(&page)
            .id("call-alone")
            .role(Role::Alert)
            .aria_label(text)
            .occlude()
            .child(div().min_w_0().child(text))
            .child(kit::button("call-stay", "Stay in the call", &page, press, cx).child("Stay"))
    });
    Some(
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(16.))
            .px(px(EDGE))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .children(trouble)
            .children(lonely)
            .children(asks)
            .child(bar),
    )
}

/// The buttons for the camera and the screen, for whoever may show them here.
fn shows(
    this: &Workspace,
    channel: ChannelId,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Vec<Div> {
    let shown = this.own_shows();
    if !this.may_show(channel) && shown.is_empty() {
        return Vec::new();
    }
    let on = |button: Stateful<Div>, show: Show| {
        button.when(shown.has(show), |button| {
            button.bg(page.sel).border_color(page.acc_fill)
        })
    };
    let press = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.press_camera(window, cx);
    };
    let camera = bar::camera(shown.has(Show::Camera), "call-dock-camera");
    let camera = round(&camera, page, press, cx);
    let press = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.press_share(window, cx);
    };
    let share = bar::share(shown.has(Show::Screen), "call-dock-share");
    let share = round(&share, page, press, cx);
    let camera = on(camera, Show::Camera);
    // The question where the camera is chosen is not asked any more.
    let camera = if this.prefs.calls().camera_at_once {
        let press = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            this.choose_camera(window, cx);
        };
        let name = ("call-dock-cameras", "Choose the camera", true);
        with_arrow(camera, name, press, page, cx)
    } else {
        div().child(camera)
    };
    let share = on(share, Show::Screen);
    let share = if shown.has(Show::Screen) {
        let press = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            this.change_share(window, cx);
        };
        let name = ("call-dock-sources", "Share something else", true);
        with_arrow(share, name, press, page, cx)
    } else {
        div().child(share)
    };
    vec![camera, share]
}

/// `button` with the arrow to the devices of `line` beside it.
fn with_devices(
    this: &Workspace,
    button: Stateful<Div>,
    line: Line,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let label = match line {
        Line::Microphone => "Choose the microphone",
        Line::Speaker => "Choose the loudspeaker, and how loud",
    };
    let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.open_device_menu(line, window, cx);
    };
    // Its name would lie over the menu.
    let named = !this.is_call_menu(Which::Device(line));
    with_arrow(button, (line.button(), label, named), press, page, cx)
}

/// `button` with an arrow beside it to what it can be set to. Both together are named `id` for
/// the menu that opens over them.
fn with_arrow(
    button: Stateful<Div>,
    (id, label, named): (&'static str, &'static str, bool),
    press: impl Press,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let hov = page.hov;
    let arrow = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .flex_none()
        .w(px(24.))
        .h(px(44.))
        .rounded(px(10.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |arrow| arrow.bg(hov))
        .active(|arrow| arrow.opacity(tokens::PRESSED))
        .focus_visible(|arrow| arrow.border_color(FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| press(this, window, cx)))
        // The menu opens over it.
        .child(ui::icon(Icon::ChevronUp, 12., page.mu));
    div()
        .relative()
        .child(spots::name(id))
        .flex()
        .items_center()
        .child(button)
        .child(if named { tip(arrow, label) } else { arrow })
}

/// A line over the controls.
fn note(page: &PageColors) -> Div {
    div()
        .max_w_full()
        .px(px(12.))
        .py(px(7.))
        .rounded(px(10.))
        .bg(page.card)
        .border_1()
        .border_color(page.b2)
        .flex()
        .items_center()
        .gap(px(12.))
        .text_size(px(13.))
        .text_color(page.tx2)
}

pub(super) fn hang_up<V: 'static>(
    id: &'static str,
    press: impl Press<V>,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let Control {
        id,
        label,
        tip: text,
        icon,
        ..
    } = bar::leave(id);
    let button = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .occlude()
        .flex_none()
        .h(px(44.))
        .px(px(18.))
        .rounded_full()
        .border_1()
        .border_color(transparent_black())
        .bg(tokens::DANGER_FILL)
        .text_color(white())
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .gap(px(8.))
        .cursor_pointer()
        .hover(|button| button.opacity(0.9))
        .active(|button| button.opacity(tokens::PRESSED))
        .focus_visible(|button| button.border_color(FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| press(this, window, cx)))
        .child(ui::icon(icon, 17., white().into()))
        .child("Leave");
    tip(button, hint(text))
}

pub(super) fn leave(this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>) {
    this.leave_call(cx);
}

/// A 44 px button of the controls; red while what it stands for is off.
pub(super) fn round<V: 'static>(
    control: &Control,
    page: &PageColors,
    press: impl Press<V>,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let (id, red, hov) = (control.id, control.red, page.hov);
    let (fill, ink) = if red {
        (page.bad_bg, page.bad_fg)
    } else {
        (page.seg, page.tx)
    };
    let button = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(control.label)
        .tab_index(0)
        .occlude()
        .flex_none()
        .size(px(44.))
        .rounded_full()
        .border_1()
        .border_color(transparent_black())
        .bg(fill)
        .when(!red, |button| button.hover(move |button| button.bg(hov)))
        .active(|button| button.opacity(tokens::PRESSED))
        .focus_visible(|button| button.border_color(FOCUS_RING))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, window, cx| press(this, window, cx)))
        .child(ui::icon(control.icon, 19., ink));
    tip(button, hint(control.tip))
}

#[cfg(test)]
mod tests;
