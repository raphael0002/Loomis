//! The call in a small window that stays over other programs: who speaks, and the controls.
use domain::UserId;
use gpui_kit::{
    AnyElement, Context, Entity, FontWeight, MouseButton, Render, Role, Subscription, WeakEntity,
    Window, WindowBounds, WindowKind, WindowOptions, div, prelude::*, size,
};

use super::{
    super::Workspace,
    bar,
    screen::{hang_up, round},
    seat::Seat,
    tile,
};
use crate::{
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
};

const WIDTH: f32 = 320.;
const HEIGHT: f32 = 200.;

struct PopOut {
    workspace: WeakEntity<Workspace>,
    _follows: [Subscription; 2],
}

impl PopOut {
    fn new(workspace: &Entity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let changed = cx.observe_in(workspace, window, |_, workspace, window, cx| {
            if workspace.read(cx).calls.current.is_none() {
                window.remove_window();
            }
            cx.notify();
        });
        // Nothing of a call is left once Loomis itself is closed.
        let gone = cx.observe_release_in(workspace, window, |_, _, window, _| {
            window.remove_window();
        });
        Self {
            workspace: workspace.downgrade(),
            _follows: [changed, gone],
        }
    }
}

impl Render for PopOut {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let shown = self.workspace.update(cx, |this, cx| small(this, &p, cx));
        div()
            .size_full()
            .bg(p.canvas)
            .text_color(p.text)
            .font_family(theme::FONT)
            .line_height(gpui_kit::relative(1.3))
            .children(shown.ok().flatten())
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

fn small(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Option<AnyElement> {
    let seats = this.seats();
    let shown = this.speaker(&seats)?;
    let seat = seats.iter().find(|seat| seat.user == shown)?;
    let call = this.calls.current.as_ref()?;
    let page = tokens::page(p.mode);
    let mute = bar::microphone(this, call, "pop-out-mute");
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.toggle_microphone(cx);
    };
    let mute = round(&mute, &page, press, cx);
    let sound = bar::sound(this, "pop-out-sound");
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.toggle_sound(cx);
    };
    let sound = round(&sound, &page, press, cx);
    let count = match seats.len() {
        1 => "Only you".to_owned(),
        count => format!("{count} people"),
    };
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
                .child(bar::name(this, call.channel)),
        )
        .child(div().flex_none().text_color(page.mu).child(count));
    let state = match (seat.state, seat.speaks) {
        (Some(state), _) => state,
        (None, 0) => "In the call",
        (None, _) => "Speaking",
    };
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
        .child(hang_up("pop-out-leave", p, cx));
    Some(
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
            .into_any_element(),
    )
}
