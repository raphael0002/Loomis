//! The call in a small window that stays over other programs: who speaks or what is shared, and the
//! controls. It comes by itself while Loomis is minimised, unless that is turned off.
use domain::{ChannelId, Show, UserId};
use gpui_kit::{
    AnyWindowHandle, App, Context, Div, Entity, Render, Role, SharedString, Stateful, Subscription,
    WeakEntity, Window, div, prelude::*, transparent_black,
};
use voice::Film;

use super::{
    super::{Workspace, people::kit},
    bar::{self, Control},
    beside::{self, Beside, Corner, TOP, little, tell},
    films::{Shot, pixels},
    screen::{hang_up, leave, round, running},
    seat::{Seat, Spot},
    tile,
};
use crate::{
    front,
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    unseen,
};

/// Design px of the window's card, of the picture in it, which is as wide as a screen, and of its
/// buttons.
const WIDTH: f32 = 340.;
const TILE: f32 = 178.;
const BUTTONS: f32 = 44.;
const EDGE: f32 = 10.;
const GAP: f32 = 10.;
const NEVER: &str = "Don\u{2019}t show when minimised";

/// The small window as the workspace knows it.
#[derive(Default)]
pub(super) struct Small {
    /// It may be closed by now.
    window: Option<AnyWindowHandle>,
    /// It is on the way.
    opens: bool,
    /// Loomis is minimised.
    hidden: bool,
    /// It came because Loomis was minimised, and goes when Loomis is back.
    by_itself: bool,
    /// Closed in the call of this channel: it does not come by itself again there.
    away: Option<ChannelId>,
}

struct PopOut {
    workspace: WeakEntity<Workspace>,
    shown: Option<Shown>,
    /// Asks whether the window shall never come by itself, in place of the controls.
    asks: bool,
    _follows: [Subscription; 3],
}

/// What the window shows of the call.
struct Shown {
    name: SharedString,
    time: Option<String>,
    count: usize,
    seat: Seat,
    screen: Option<Screen>,
    /// Of the screen when that is watched, else of whoever is shown.
    picture: Option<Shot>,
    mute: Control,
    sound: Control,
    /// The camera and the screen, for whoever may show them.
    filming: Option<[Control; 2]>,
}

/// A screen that someone else shares.
struct Screen {
    film: Film,
    name: String,
    /// Not put away.
    watched: bool,
}

impl Beside for PopOut {
    fn workspace(&self) -> &WeakEntity<Workspace> {
        &self.workspace
    }
}

impl PopOut {
    fn new(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let changed = cx.observe_in(workspace, window, |this, workspace, window, cx| {
            this.shown = workspace.update(cx, |this, cx| shown(this, window, cx));
            if this.shown.is_none() {
                window.remove_window();
            }
            unseen::hide(window, workspace.read(cx).screen_is_seen());
            cx.notify();
        });
        // Nothing of a call is left once Loomis itself is closed.
        let gone = cx.observe_release_in(workspace, window, |_, _, window, _| {
            window.remove_window();
        });
        // What only this window showed is not sent here any more.
        let back = workspace.downgrade();
        let closed = cx.on_release(move |_, cx| {
            let _ = back.update(cx, |this, cx| this.film_small(None, cx));
        });
        unseen::hide(window, workspace.read(cx).screen_is_seen());
        beside::keep_place(window, |calls, at| calls.small_at = Some(at), cx);
        Self {
            workspace: workspace.downgrade(),
            shown: workspace.update(cx, |this, cx| shown(this, window, cx)),
            asks: false,
            _follows: [changed, gone, closed],
        }
    }
}

impl Render for PopOut {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let shown = self.shown.as_ref();
        let shown = shown.map(|shown| small(shown, self.asks, &p, cx));
        div()
            .size_full()
            .text_color(p.text)
            .font_family(theme::FONT)
            .line_height(gpui_kit::relative(1.3))
            .children(shown)
    }
}

impl Workspace {
    /// Loomis was minimised, or is back.
    pub(in crate::views) fn minimised(
        &mut self,
        hidden: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.calls.small.hidden = hidden;
        self.follow_small(window, cx);
    }

    /// The small window comes when Loomis is minimised during a call, and goes when it is back.
    pub(super) fn follow_small(&mut self, window: &Window, cx: &mut Context<Self>) {
        let channel = self.calls.current.as_ref().map(|call| call.channel);
        let small = &mut self.calls.small;
        let hidden = small.hidden;
        if channel.is_none() {
            small.away = None;
        }
        if small.by_itself && !(hidden && channel.is_some()) {
            small.by_itself = false;
            close(small.window.take(), cx);
        }
        let wanted = hidden && !small.by_itself && channel.is_some_and(|it| small.away != Some(it));
        if wanted && self.prefs.calls().small_window && !self.is_small(cx) {
            self.calls.small.by_itself = true;
            self.open_small(window, cx);
        }
    }

    /// In a call that no small window shows, or on a Mac, where putting Loomis away takes that
    /// window along.
    pub(crate) fn call_is_unseen(&self) -> bool {
        self.calls.current.is_some() && (crate::keys::MAC || !self.calls.small.by_itself)
    }

    fn is_small(&self, cx: &App) -> bool {
        (self.calls.small.window).is_some_and(|window| cx.windows().contains(&window))
    }

    /// Opens the small window, or brings it to the front.
    pub(super) fn pop_out(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(open) = self.calls.small.window
            && open
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }
        self.open_small(window, cx);
    }

    fn open_small(&mut self, window: &Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.calls.small.opens, true) {
            return;
        }
        let high = EDGE * 2. + 2. + TOP + GAP + TILE + GAP + BUTTONS;
        let room = gpui_kit::size(px(WIDTH), px(high));
        let kept = self.prefs.calls().small_at;
        let none = gpui_kit::px(0.);
        let options = beside::options((room, none), kept, Corner::Bottom, window, cx);
        let by_itself = self.calls.small.by_itself;
        let workspace = cx.entity();
        let opens = beside::open(options, cx, move |window, cx| {
            cx.new(|cx| PopOut::new(&workspace, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opens.await;
            // Loomis may be gone, and the window goes with it.
            let _ = this.update(cx, |this, cx| {
                this.calls.small.opens = false;
                match opened {
                    // Loomis came back while it opened.
                    Ok(window) if by_itself && !this.calls.small.by_itself => {
                        close(Some(window), cx);
                    }
                    Ok(window) => this.calls.small.window = Some(window),
                    Err(error) => {
                        this.show_toast(format!("The window did not open: {error}"), cx);
                    }
                }
            });
        })
        .detach();
    }

    fn close_small(&mut self, cx: &mut Context<Self>) {
        let channel = self.calls.current.as_ref().map(|call| call.channel);
        let small = &mut self.calls.small;
        small.away = channel;
        small.by_itself = false;
        let hidden = small.hidden;
        close(small.window.take(), cx);
        // The call goes on: something has to show it, if only in the taskbar.
        if let Some(main) = self
            .calls
            .rings
            .main_window()
            .filter(|_| hidden && channel.is_some())
        {
            cx.defer(move |cx| {
                // Loomis may be closing.
                let _ = main.update(cx, |_, window, _| front::to_taskbar(window));
            });
        }
    }

    /// Presses a button of the call's page. Loomis comes to the front only when it asks something.
    fn press_in_loomis(
        &self,
        press: fn(&mut Self, &mut Window, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) {
        let Some(main) = self.calls.rings.main_window() else {
            return;
        };
        let pressed = cx.spawn(async move |this, cx| {
            // Loomis may be closing.
            let _ = main.update(cx, |_, window, cx| {
                let asks = this.update(cx, |this, cx| {
                    press(this, window, cx);
                    this.calls.choosing.is_some()
                });
                if matches!(asks, Ok(true)) {
                    front::bring(window, cx);
                }
            });
        });
        pressed.detach();
    }

    /// Whom the small window shows: the loudest of the others, then whoever that was last.
    fn speaker(&mut self, seats: &[Seat]) -> Option<UserId> {
        let others = seats.iter().filter(|seat| !seat.me);
        let loudest = others.clone().filter(|seat| seat.speaks > 0);
        let loudest = loudest.max_by_key(|seat| seat.speaks).map(|seat| seat.user);
        let screen = &mut self.calls.current.as_mut()?.screen;
        let last = screen.last;
        let last = last.filter(|last| seats.iter().any(|seat| seat.user == *last));
        let first = others.chain(seats).next().map(|seat| seat.user);
        screen.last = loudest.or(last).or(first);
        screen.last
    }
}

/// Not in this very moment: the press that closes a window is still under way in it.
fn close(window: Option<AnyWindowHandle>, cx: &mut Context<Workspace>) {
    if let Some(window) = window {
        cx.defer(move |cx| {
            // It may be closed already.
            let _ = window.update(cx, |_, window, _| window.remove_window());
        });
    }
}

fn shown(this: &mut Workspace, window: &Window, cx: &mut Context<Workspace>) -> Option<Shown> {
    let seats = this.seats();
    let speaker = this.speaker(&seats)?;
    let me = this.engine.model().me();
    let call = this.calls.current.as_ref()?;
    let screens = call.state.shown.iter().copied();
    let screens = screens.filter(|film| film.show == Show::Screen && film.who != me);
    let mut screens = screens.peekable();
    let first = screens.peek().copied();
    let large = screens.find(|film| call.screen.large == Some(Spot::Screen(film.who)));
    let screen = large.or(first).and_then(|film| {
        let whose = seats.iter().find(|seat| seat.user == film.who)?;
        Some(Screen {
            film,
            name: whose.who.first().to_owned(),
            watched: !this.calls.films.hidden.contains(&film),
        })
    });
    let seat = seats.iter().find(|seat| seat.user == speaker)?.clone();
    let own = this.own_shows();
    let filming = (this.may_show(call.channel) || !own.is_empty()).then(|| {
        [
            bar::camera(own.has(Show::Camera), "pop-out-camera"),
            bar::share(own.has(Show::Screen), "pop-out-share"),
        ]
    });
    let mut shown = Shown {
        name: bar::name(this, call.channel),
        time: call.since.map(|since| running(since.elapsed())),
        count: seats.iter().filter(|seat| seat.rung.is_none()).count(),
        mute: bar::microphone(this, call, "pop-out-mute"),
        sound: bar::sound(this, "pop-out-sound"),
        seat,
        screen,
        picture: None,
        filming,
    };
    let film = match &shown.screen {
        Some(screen) if screen.watched => screen.film,
        _ => Spot::Person(speaker).film(),
    };
    this.film_small(Some((film, pixels((WIDTH - EDGE * 2., TILE), window))), cx);
    shown.picture = this.calls.films.shots.get(&film).cloned();
    Some(shown)
}

fn small(
    shown: &Shown,
    asks: bool,
    p: &Palette,
    cx: &mut Context<PopOut>,
) -> impl IntoElement + use<> {
    let page = tokens::page(p.mode);
    let below = if asks {
        never(&page, cx)
    } else {
        controls(shown, &page, cx)
    };
    beside::floating(p)
        .id("pop-out")
        .role(Role::Group)
        .aria_label("The call")
        .p(px(EDGE))
        .gap(px(GAP))
        .child(head(shown, &page, cx))
        .child(stage(shown, p, cx))
        .child(below)
}

/// The shared screen, or whoever speaks. Watching it, and not, is a button on the picture: leaving
/// the call is another one, among the controls.
fn stage(shown: &Shown, p: &Palette, cx: &mut Context<PopOut>) -> Stateful<Div> {
    let picture = shown.picture.as_ref();
    let count = match shown.count {
        1 => "Only you".to_owned(),
        count => format!("{count} people"),
    };
    let Some(screen) = &shown.screen else {
        return tile::portrait(&shown.seat, count, TILE, picture, p);
    };
    let film = screen.film;
    let press = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.hide_film(film, cx);
    };
    let title = format!("{}\u{2019}s screen", screen.name);
    let (id, name) = if screen.watched {
        ("pop-out-unwatch", "Stop watching".to_owned())
    } else {
        ("pop-out-watch", format!("Watch {title}"))
    };
    let label = if screen.watched {
        format!("Stop watching {title}")
    } else {
        name.clone()
    };
    let button = tile::on_stage(id, label, tell(press), cx)
        .occlude()
        .absolute()
        .top(px(8.))
        .left(px(8.))
        .h(px(28.))
        .text_size(px(12.5))
        .child(name);
    if screen.watched {
        tile::projection(title, count, TILE, picture, p).child(button)
    } else {
        tile::portrait(&shown.seat, count, TILE, picture, p).child(button)
    }
}

/// What the call is and how long it goes on; the way back to Loomis, and out of here.
fn head(shown: &Shown, page: &PageColors, cx: &mut Context<PopOut>) -> Div {
    let time = shown.time.clone().map(|time| {
        div()
            .flex_none()
            .pr(px(4.))
            .font_features(theme::tabular())
            .child(time)
            .into_any_element()
    });
    let press = |this: &mut PopOut, _: &mut Window, cx: &mut Context<PopOut>| {
        this.asks = !this.asks;
        cx.notify();
    };
    let more = little("pop-out-more", "More", Icon::More, page, press, cx);
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.show_call(cx);
    };
    let (id, label) = ("pop-out-back", "Open Loomis");
    let back = little(id, label, Icon::Enlarge, page, tell(press), cx);
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.close_small(cx);
    };
    let close = little("pop-out-close", "Close", Icon::X, page, tell(press), cx);
    let buttons = [more, back, close].map(IntoElement::into_any_element);
    let sign = ui::icon(Icon::Voice, 14., page.ok_fg);
    let end = time.into_iter().chain(buttons);
    beside::top(sign, shown.name.clone(), page, end)
        .gap(px(4.))
        .text_color(page.tx2)
}

fn controls(shown: &Shown, page: &PageColors, cx: &mut Context<PopOut>) -> Div {
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.toggle_microphone(cx);
    };
    let mute = round(&shown.mute, page, tell(press), cx);
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.toggle_sound(cx);
    };
    let sound = round(&shown.sound, page, tell(press), cx);
    let filming = shown.filming.as_ref().map(|[camera, share]| {
        let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.press_in_loomis(Workspace::press_camera, cx);
        };
        let camera = round(camera, page, tell(press), cx);
        let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.press_in_loomis(Workspace::press_share, cx);
        };
        [camera, round(share, page, tell(press), cx)]
    });
    let leave = hang_up("pop-out-leave", tell(leave), cx);
    row()
        .child(mute)
        .child(sound)
        .children(filming.into_iter().flatten())
        .child(leave)
}

fn row() -> Div {
    div()
        .h(px(BUTTONS))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.))
}

/// Turns the window off for good; Settings turn it on again.
fn never(page: &PageColors, cx: &mut Context<PopOut>) -> Div {
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.change_calls(|calls| calls.small_window = false, cx);
        this.close_small(cx);
        let text = "Settings \u{203a} Voice and sounds brings the small window back";
        this.show_toast(text, cx);
    };
    let hov = page.hov;
    let button = kit::pressable("pop-out-never".into(), NEVER.into(), tell(press), cx)
        .occlude()
        .w_full()
        .h_full()
        .rounded_full()
        .border_1()
        .border_color(transparent_black())
        .bg(page.seg)
        .hover(move |button| button.bg(hov))
        .child(NEVER);
    row().child(button)
}
