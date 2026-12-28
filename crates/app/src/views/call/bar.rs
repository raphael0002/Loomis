//! The call's controls: a card at the sidebar's foot, a column in the rail, and Join on top of a
//! voice channel.
use domain::ChannelId;
use gpui_kit::{
    Context, Div, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*,
    transparent_black,
};
use voice::Stage;

use super::{
    super::{
        Workspace,
        chat::channel_title,
        people::kit::{self, Press},
        sidebar::tip,
    },
    Current, Why,
};
use crate::{
    icons::Icon,
    keys::hint,
    motion,
    scale::px,
    theme::Palette,
    ui::{
        self,
        tokens::{self, FOCUS_RING, PageColors},
    },
};

/// A control of the call, as the card and the rail show it.
pub(super) struct Control {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    /// The label with its shortcut.
    pub(super) tip: &'static str,
    pub(super) icon: Icon,
    /// Drawn in red: something is off, or ends.
    pub(super) red: bool,
}

pub(super) fn microphone(this: &Workspace, call: &Current, id: &'static str) -> Control {
    let held = this.held().0.is_some();
    let silent = this.calls.silent() || held;
    let speaks = this.may_speak(call.channel);
    let waits = {
        let model = this.engine.model();
        model.time_out(model.me()).is_some()
    };
    let (label, tip) = match (speaks, silent) {
        (false, _) if waits => ("You are timed out", "You are timed out"),
        (false, _) => ("You can only listen", "You can only listen here"),
        _ if held => ("Muted by a moderator", "Muted by a moderator"),
        (true, true) => ("Unmute", "Unmute  Ctrl+Shift+U"),
        (true, false) => ("Mute", "Mute  Ctrl+Shift+U"),
    };
    Control {
        id,
        label,
        tip,
        icon: if speaks && !silent {
            Icon::Microphone
        } else {
            Icon::MicrophoneOff
        },
        red: speaks && silent,
    }
}

pub(super) fn sound(this: &Workspace, id: &'static str) -> Control {
    let held = this.held().1.is_some();
    let off = this.calls.deaf || held;
    let (label, tip, icon) = if held {
        let label = "Sound turned off by a moderator";
        (label, label, Icon::HeadphonesOff)
    } else if off {
        (
            "Turn sound on",
            "Turn sound on  Ctrl+Shift+D",
            Icon::HeadphonesOff,
        )
    } else {
        (
            "Turn sound off",
            "Turn sound off  Ctrl+Shift+D",
            Icon::Headphones,
        )
    };
    Control {
        id,
        label,
        tip,
        icon,
        red: off,
    }
}

pub(super) const fn camera(on: bool, id: &'static str) -> Control {
    let (label, icon) = if on {
        ("Turn the camera off", Icon::Camera)
    } else {
        ("Turn the camera on", Icon::CameraOff)
    };
    Control {
        id,
        label,
        tip: label,
        icon,
        red: false,
    }
}

pub(super) const fn share(on: bool, id: &'static str) -> Control {
    let label = if on {
        "Stop sharing your screen"
    } else {
        "Share your screen"
    };
    Control {
        id,
        label,
        tip: label,
        icon: Icon::ScreenShare,
        red: false,
    }
}

pub(super) const fn leave(id: &'static str) -> Control {
    Control {
        id,
        label: "Leave the call",
        tip: "Leave the call  Ctrl+Shift+J",
        icon: Icon::HangUp,
        red: true,
    }
}

/// A 28 px button of the card or the rail.
fn button(
    this: &mut Workspace,
    control: &Control,
    p: &Palette,
    press: impl Press,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let t = tokens::sidebar(p.mode);
    let id = control.id;
    let focus = this.sidebar.keyed(&SharedString::from(id), cx);
    let (fill, hov, ink) = if control.red {
        (t.stop_bg, t.stop_bg, t.stop_fg)
    } else {
        (transparent_black().into(), t.ctl_hov, t.tx2)
    };
    let button = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(control.label)
        .track_focus(&focus)
        .flex_none()
        .size(px(28.))
        .rounded(px(7.))
        .border_1()
        .border_color(transparent_black())
        .bg(fill)
        .hover(move |button| button.bg(hov))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .active(|button| button.opacity(tokens::PRESSED))
        .focus_visible(|button| button.border_color(FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| press(this, window, cx)))
        .child(ui::icon(control.icon, 15., ink));
    tip(button, hint(control.tip))
}

fn buttons(
    this: &mut Workspace,
    [mute, deafen, hang_up]: &[Control; 3],
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> [Stateful<Div>; 3] {
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.toggle_microphone(cx);
    };
    let mute = button(this, mute, p, press, cx);
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.toggle_sound(cx);
    };
    let deafen = button(this, deafen, p, press, cx);
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.leave_call(cx);
    };
    let hang_up = button(this, hang_up, p, press, cx);
    [mute, deafen, hang_up]
}

pub(super) fn name(this: &Workspace, channel: ChannelId) -> SharedString {
    let model = this.engine.model();
    let row = model.channel(channel);
    row.map_or_else(
        || "a channel".into(),
        |row| channel_title(&model, row).into(),
    )
}

/// Green once they are in; breathing on the way there.
fn dot(stage: Stage, t: &tokens::Sidebar) -> Div {
    if stage == Stage::In {
        div().flex_none().size(px(8.)).rounded_full().bg(t.live)
    } else {
        motion::pulse(8., t.paused, t.paused_halo)
    }
}

/// The box of a card at the sidebar's foot.
pub(in crate::views) fn card(t: &tokens::Sidebar) -> Div {
    div()
        .mx(px(12.))
        .mb(px(8.))
        .rounded(px(12.))
        .bg(t.card)
        .border_1()
        .border_color(t.card_bd)
        .flex()
        .flex_col()
}

/// The call this person is in, or why the last one ended, over the timer.
pub(in crate::views) fn bar(
    this: &mut Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    if let Some((channel, why)) = this.calls.ended {
        return Some(over(this, channel, why, p, cx));
    }
    let t = tokens::sidebar(p.mode);
    let current = this.calls.current.as_ref()?;
    let (channel, stage) = (current.channel, current.state.stage);
    let (line, trouble) = (current.stage(), current.trouble());
    let controls = [
        microphone(this, current, "call-mute"),
        sound(this, "call-sound"),
        leave("call-leave"),
    ];
    let name = name(this, channel);
    let buttons = buttons(this, &controls, p, cx);
    let focus = this.sidebar.keyed(&"call-channel".into(), cx);
    let title = div()
        .id("call-channel")
        .debug_selector(|| "call-channel".to_owned())
        .role(Role::Link)
        .aria_label(format!("Open {name}"))
        .track_focus(&focus)
        .max_w_full()
        .truncate()
        .rounded(px(4.))
        .border_1()
        .border_color(transparent_black())
        .active(|title| title.opacity(tokens::PRESSED))
        .focus_visible(|title| title.border_color(FOCUS_RING))
        .cursor_pointer()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .on_click(cx.listener(move |this, _, window, cx| this.open_channel(channel, window, cx)))
        .child(name.clone());
    let line = div()
        .id("call-state")
        .role(Role::Status)
        .aria_label(line)
        .px(px(1.))
        .truncate()
        .text_size(px(11.5))
        .text_color(t.mu)
        .child(line);
    let row = div()
        .flex_none()
        .min_h(px(48.))
        .pl(px(12.))
        .pr(px(6.))
        .flex()
        .items_center()
        .gap(px(9.))
        .child(dot(stage, &t))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .items_start()
                .child(title)
                .child(line),
        )
        .child(div().flex_none().flex().gap(px(2.)).children(buttons));
    let trouble = trouble.map(|text| {
        div()
            .id("call-trouble")
            .role(Role::Alert)
            .aria_label(text)
            .px(px(12.))
            .py(px(8.))
            .border_t_1()
            .border_color(t.bd)
            .text_size(px(12.))
            .line_height(gpui_kit::relative(1.4))
            .text_color(t.tx2)
            .child(text)
    });
    let shares = this.calls.share.is_some().then(|| sharing(&t, cx));
    Some(
        card(&t)
            .id("call-bar")
            .role(Role::Group)
            .aria_label(format!("Call in {name}"))
            .child(row)
            .children(shares)
            .children(trouble),
    )
}

/// That others see the screen, and the way to end it.
fn sharing(t: &tokens::Sidebar, cx: &mut Context<Workspace>) -> Div {
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.stop_sharing(cx);
    };
    let label = "Stop sharing your screen".into();
    let stop = kit::pressable("call-share-stop".into(), label, press, cx)
        .h(px(24.))
        .px(px(9.))
        .rounded(px(7.))
        .border_1()
        .border_color(transparent_black())
        .bg(t.stop_bg)
        .text_color(t.stop_fg)
        .text_size(px(12.))
        .child("Stop");
    div()
        .pl(px(12.))
        .pr(px(6.))
        .py(px(6.))
        .border_t_1()
        .border_color(t.bd)
        .flex()
        .items_center()
        .gap(px(8.))
        .child(ui::icon(Icon::ScreenShare, 14., t.stop_fg))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.))
                .text_color(t.tx2)
                .child("You\u{2019}re sharing"),
        )
        .child(stop)
}

/// Why the call ended, with the way back.
fn over(
    this: &mut Workspace,
    channel: ChannelId,
    why: Why,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let t = tokens::sidebar(p.mode);
    let name = name(this, channel);
    let text = why.text();
    let button = |id: &'static str, label: &'static str| {
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::Button)
            .aria_label(label)
            .flex_1()
            .h(px(30.))
            .rounded(px(8.))
            .border_1()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .active(|button| button.opacity(tokens::PRESSED))
            .focus_visible(|button| button.border_color(FOCUS_RING))
            .child(label)
    };
    let focus = this.sidebar.keyed(&"call-again".into(), cx);
    let again = button("call-again", "Join again")
        .track_focus(&focus)
        .border_color(transparent_black())
        .bg(t.pri)
        .text_color(t.on_pri)
        .on_click(cx.listener(move |this, _, _, cx| this.join_call(channel, cx)));
    let focus = this.sidebar.keyed(&"call-dismiss".into(), cx);
    let dismiss = button("call-dismiss", "Dismiss")
        .track_focus(&focus)
        .border_color(t.ctl_bd)
        .bg(t.ctl)
        .text_color(t.tx)
        .on_click(cx.listener(|this, _, _, cx| {
            this.calls.ended = None;
            cx.notify();
        }));
    let title = div()
        .truncate()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .child(name.clone());
    let line = div()
        .text_size(px(12.))
        .line_height(gpui_kit::relative(1.4))
        .text_color(t.tx2)
        .child(text);
    card(&t)
        .id("call-over")
        .role(Role::Group)
        .aria_label(format!("The call in {name} ended"))
        .p(px(12.))
        .gap(px(10.))
        .child(
            div()
                .id("call-why")
                .role(Role::Alert)
                .aria_label(text)
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(title)
                .child(line),
        )
        .child(
            div()
                .flex()
                .gap(px(6.))
                // Nothing leads back to a channel that was closed to them.
                .when(why != Why::NoAccess, |row| row.child(again))
                .child(dismiss),
        )
}

/// The call in the collapsed sidebar.
pub(in crate::views) fn rail(
    this: &mut Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let t = tokens::sidebar(p.mode);
    let current = this.calls.current.as_ref()?;
    let name = name(this, current.channel);
    let label = format!("Call in {name}, {}", current.stage());
    let dot = dot(current.state.stage, &t);
    let controls = [
        microphone(this, current, "rail-call-mute"),
        sound(this, "rail-call-sound"),
        leave("rail-call-leave"),
    ];
    let buttons = buttons(this, &controls, p, cx);
    Some(
        div()
            .id("rail-call")
            .role(Role::Group)
            .aria_label(label)
            .flex_none()
            .w(px(48.))
            .mb(px(4.))
            .pt(px(9.))
            .pb(px(5.))
            .rounded(px(10.))
            .border_1()
            .border_color(t.ctl_bd)
            .bg(t.card)
            .flex()
            .flex_col()
            .items_center()
            .gap(px(3.))
            .child(tip(div().id("rail-call-state").pb(px(4.)).child(dot), name))
            .children(buttons),
    )
}

impl Workspace {
    /// Join on top of a voice channel; Leave for those who are in.
    pub(in crate::views) fn join_button(
        &self,
        channel: ChannelId,
        page: &PageColors,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if self.is_calling(channel) {
            let press = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.leave_call(cx);
            };
            return kit::button("chat-call-leave", "Leave the call", page, press, cx)
                .child(ui::icon(Icon::HangUp, 15., page.bad_fg))
                .child("Leave");
        }
        let press = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.go_in(channel, cx);
            this.open_channel(channel, window, cx);
        };
        if self.filled(channel).is_some() {
            return kit::button("chat-call-join", "The call is full", page, press, cx)
                .child("Full");
        }
        kit::primary("chat-call-join", "Join the call", page, press, cx)
            .child(ui::icon(Icon::Voice, 15., page.onpri))
            .child("Join")
    }
}
