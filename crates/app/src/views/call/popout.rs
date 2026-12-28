//! The call in a small window that stays over other programs: who speaks, and the controls.
use domain::UserId;
use gpui_kit::{
    AnyElement, Context, Entity, FontWeight, MouseButton, Render, Role, SharedString, Subscription,
    WeakEntity, Window, WindowBounds, WindowKind, WindowOptions, div, prelude::*, size,
};

use super::{
    super::Workspace,
    bar::{self, Control},
    beside::{Beside, tell},
    screen::{hang_up, leave, round},
    seat::Seat,
    tile,
};
use crate::{
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
    unseen,
};

const WIDTH: f32 = 320.;
const HEIGHT: f32 = 200.;

struct PopOut {
    workspace: WeakEntity<Workspace>,
    shown: Option<Shown>,
    _follows: [Subscription; 2],
}

/// What the window shows of the call.
struct Shown {
    name: SharedString,
    count: String,
    seat: Seat,
    mute: Control,
    sound: Control,
}

impl Beside for PopOut {
    fn workspace(&self) -> &WeakEntity<Workspace> {
        &self.workspace
    }
}

impl PopOut {
    fn new(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let changed = cx.observe_in(workspace, window, |this, workspace, window, cx| {
            this.shown = workspace.update(cx, |this, _| shown(this));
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
        unseen::hide(window, workspace.read(cx).screen_is_seen());
        Self {
            workspace: workspace.downgrade(),
            shown: workspace.update(cx, |this, _| shown(this)),
            _follows: [changed, gone],
        }
    }
}

impl Render for PopOut {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let shown = self.shown.as_ref().map(|shown| small(shown, &p, cx));
        div()
            .size_full()
            .bg(p.canvas)
            .text_color(p.text)
            .font_family(theme::FONT)
            .line_height(gpui_kit::relative(1.3))
            .children(shown)
    }
}

impl Workspace {
    /// Opens the small window, or brings it to the front.
    pub(super) fn pop_out(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.calls.out
            && open
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }
        let room = size(gpui_kit::px(WIDTH), gpui_kit::px(HEIGHT));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, room, cx)),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: false,
            window_min_size: Some(room),
            ..WindowOptions::default()
        };
        let workspace = cx.entity();
        let opens = gpui_kit::open_window(options, cx, move |window, cx| {
            theme::follow(window, cx);
            cx.new(|cx| PopOut::new(&workspace, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opens.await;
            // Loomis may be gone, and the window goes with it.
            let _ = this.update(cx, |this, cx| match opened {
                Ok((window, _)) => this.calls.out = Some(window),
                Err(error) => {
                    this.show_toast(format!("The window did not open: {error}"), cx);
                }
            });
        })
        .detach();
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

fn shown(this: &mut Workspace) -> Option<Shown> {
    let seats = this.seats();
    let speaker = this.speaker(&seats)?;
    let count = match seats.iter().filter(|seat| seat.rung.is_none()).count() {
        1 => "Only you".to_owned(),
        count => format!("{count} people"),
    };
    let call = this.calls.current.as_ref()?;
    Some(Shown {
        name: bar::name(this, call.channel),
        count,
        seat: seats.into_iter().find(|seat| seat.user == speaker)?,
        mute: bar::microphone(this, call, "pop-out-mute"),
        sound: bar::sound(this, "pop-out-sound"),
    })
}

fn small(shown: &Shown, p: &Palette, cx: &mut Context<PopOut>) -> AnyElement {
    let seat = &shown.seat;
    let page = tokens::page(p.mode);
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.toggle_microphone(cx);
    };
    let mute = round(&shown.mute, &page, tell(press), cx);
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.toggle_sound(cx);
    };
    let sound = round(&shown.sound, &page, tell(press), cx);
    let head = div()
        .flex()
        .items_center()
        .gap(px(7.))
        .text_size(px(12.5))
        .child(ui::icon(Icon::Voice, 14., page.mu))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(shown.name.clone()),
        )
        .child(
            div()
                .flex_none()
                .text_color(page.mu)
                .child(shown.count.clone()),
        );
    let state = match (&seat.rung, seat.state, seat.speaks) {
        (Some(rung), ..) => &rung.text,
        (None, Some(state), _) => state,
        (None, None, 0) => "In the call",
        (None, None, _) => "Speaking",
    };
    let state = state.to_owned();
    let name = div()
        .truncate()
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(seat.who.name.clone());
    let state = div().text_size(px(12.5)).text_color(page.mu).child(state);
    let words = div().flex_1().min_w_0().flex().flex_col();
    let who = div()
        .flex_1()
        .min_h_0()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(tile::face(seat, 56., p))
        .child(words.child(name).child(state));
    let controls = div()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .child(mute)
        .child(sound)
        .child(hang_up("pop-out-leave", p, tell(leave), cx));
    div()
            .id("pop-out")
            .role(Role::Group)
            .aria_label("The call")
            .size_full()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            // It has no title bar: it is moved by all of it that is not a button.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .child(head)
            .child(who)
            .child(controls)
            .into_any_element()
}
