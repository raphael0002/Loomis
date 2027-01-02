//! A person of a call carried to another voice channel: from the list of channels or from their
//! tile, dropped on the channel or on someone who is in it.
use domain::{ChannelId, UserId};
use gpui_kit::{Context, Div, FontWeight, IntoElement, Render, Stateful, Window, div, prelude::*};
use protocol::CallAction;

use super::super::{Workspace, chat::Who};
use crate::{
    scale::px,
    theme,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// Someone of the call in `from` under the pointer, and the channels that take them.
#[derive(Clone)]
pub(in crate::views) struct Carried {
    user: UserId,
    from: ChannelId,
    who: Who,
    to: Vec<ChannelId>,
}

impl Render for Carried {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        div()
            .h(px(34.))
            .pl(px(7.))
            .pr(px(12.))
            .rounded(px(17.))
            .border_1()
            .border_color(page.b2)
            .bg(page.card)
            .shadow(ui::hovered(&p))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(page.tx)
            .child(self.who.face(20., &p))
            .child(self.who.name.clone())
    }
}

impl Workspace {
    /// Whether someone is under the pointer now: what is drawn there goes with the drag.
    pub(in crate::views) fn carries_someone(&self) -> bool {
        let carried = self.calls.carried.as_ref();
        carried.is_some_and(|view| view.upgrade().is_some())
    }

    /// What is carried when `user` is dragged out of the call in `from`; nobody else's place is
    /// changed without the right to. Oneself goes anywhere one may join.
    pub(in crate::views) fn carried(
        &self,
        user: UserId,
        from: ChannelId,
        who: &Who,
    ) -> Option<Carried> {
        let model = self.engine.model();
        let may = model.in_voice(from).contains(&user)
            && (user == model.me() || model.powers(Some(from), user).call);
        drop(model);
        let to = if may {
            self.moves(user, from)
        } else {
            Vec::new()
        };
        (!to.is_empty()).then(|| Carried {
            user,
            from,
            who: who.clone(),
            to,
        })
    }

    fn set_down(
        &mut self,
        carried: &Carried,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !carried.to.contains(&channel) {
            return;
        }
        if carried.user == self.engine.model().me() {
            return self.go_to_voice(channel, window, cx);
        }
        if let Some(places) = self.filled(channel) {
            return self.show_toast(format!("That call is full: {places} of {places}"), cx);
        }
        let to = CallAction::Move { to: channel };
        self.moderate(carried.user, carried.from, to, cx);
    }
}

/// `row` can be picked up as `carried`.
pub(in crate::views) fn carries(
    row: Stateful<Div>,
    carried: Option<Carried>,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    let Some(carried) = carried else {
        return row;
    };
    let this = cx.weak_entity();
    row.on_drag(carried, move |carried, _, _, cx| {
        let view = cx.new(|_| carried.clone());
        // Without a workspace there is no list that has to know.
        let _ = this.update(cx, |this, _| this.calls.carried = Some(view.downgrade()));
        view
    })
}

/// The voice channel `channel` with its people, which takes who is carried there.
pub(in crate::views) fn lands(
    part: Div,
    channel: ChannelId,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let (lit, edge) = (page.hov, page.acc);
    part.rounded(px(9.))
        .drag_over::<Carried>(move |part, carried, _, _| {
            if carried.to.contains(&channel) {
                part.bg(lit).border_color(edge)
            } else {
                part
            }
        })
        .on_drop(cx.listener(move |this, carried: &Carried, window, cx| {
            this.set_down(carried, channel, window, cx);
        }))
}
