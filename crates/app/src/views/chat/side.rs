//! What stands beside the conversation, a thread or the channel's details, and the thread
//! (`Inbox.dc.html:200-231`).
use domain::{ChannelId, MessageId};
use gpui_kit::{AnyElement, BoxShadow, Div, FontWeight, Rgba, Role, Window, div, prelude::*};

use super::{Room, Side, Workspace, channel_label, talk, tool};
use crate::{icons::Icon, motion, scale::px, theme::Palette, ui::tokens};

pub(super) const WIDTH: f32 = 340.;
/// The box beside the conversation: over it where there is no room, and the whole page in the
/// narrowest window.
pub(super) fn frame(
    (id, label): (&'static str, &'static str),
    room: Room,
    inside: impl IntoElement + Styled,
    colour: Rgba,
    p: &Palette,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let panel = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Complementary)
        .aria_label(label)
        .h_full()
        .flex()
        .flex_col()
        .child(inside.flex_1().min_h_0().flex().flex_col());
    if !room.floats {
        return panel
            .w(px(WIDTH))
            .flex_none()
            .border_l_1()
            .border_color(page.b1)
            .bg(colour)
            .into_any_element();
    }
    let ground = div().bg(colour);
    let ground = ground.absolute().inset_0();
    let panel = panel.relative().occlude();
    let place = div().absolute().top_0().bottom_0().right_0();
    if room.single {
        return place
            .left_0()
            .child(ground)
            .child(panel.w_full())
            .into_any_element();
    }
    let shadow = BoxShadow::new(px(-12.), px(0.), page.sheet_sh.into()).blur_radius(px(32.));
    let panel = div()
        .relative()
        .h_full()
        .w(px(WIDTH))
        .border_l_1()
        .border_color(page.b2)
        .shadow(vec![shadow])
        .child(ground)
        .child(panel.w_full());
    place.child(motion::sheet_in(id, panel)).into_any_element()
}

fn header(line: String, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    div()
        .flex_none()
        .h(px(68.))
        .pl(px(16.))
        .pr(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .border_b_1()
        .border_color(page.b1)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .id("chat-side-title")
                        .role(Role::Heading)
                        .aria_label("Thread")
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child("Thread"),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child(line),
                ),
        )
        .child(
            tool(
                "chat-side-close",
                "Close thread",
                (Icon::Remove, 16.),
                p,
                Workspace::close_answers,
                cx,
            )
            .size(px(32.)),
        )
}

/// The thread under `first`, with its own composer.
pub(super) fn thread(
    this: &mut Workspace,
    channel: ChannelId,
    first: MessageId,
    room: Room,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let line = {
        let model = this.engine.model();
        model.message(first)?;
        channel_label(&model, model.channel(channel)?)
    };
    let head = header(line, p, cx);
    let log = talk::log(this, Side::Thread, p, cx)?;
    let typing = talk::typing(this, Side::Thread, p);
    let composer = this.writing(Side::Thread, true, p, window, cx);
    let inside = div()
        .child(head)
        .child(log)
        .child(typing)
        .children(composer);
    let ground = tokens::page(p.mode).bg;
    let names = ("chat-thread", "Thread");
    Some(frame(names, room, inside, ground, p))
}
