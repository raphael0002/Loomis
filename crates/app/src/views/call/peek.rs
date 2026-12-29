//! Messages that come while the call's page covers them: each shows for a moment over the people.
use crate::ui::Clickable as _;
use std::time::{Duration, Instant};

use domain::MessageId;
use gpui_kit::{
    Context, Div, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, div,
};

use super::super::{
    Workspace,
    chat::{Who, summary},
};
use crate::{
    motion,
    scale::px,
    theme::{Palette, initials},
    ui::{pictures, tokens},
};

const SHOWN: Duration = Duration::from_secs(5);
/// An older message has not just come.
const RECENT_MS: i64 = 60_000;
/// More at once would hide the people.
const MOST: usize = 3;

/// The newest messages, and how far they were seen.
#[derive(Default)]
pub(super) struct Peek {
    /// There was a look before this one.
    looked: bool,
    /// The newest message there was then.
    seen: Option<MessageId>,
    shown: Vec<(MessageId, Instant)>,
}

impl Peek {
    /// `messages` of others, oldest first, and whether each is recent: older ones may only have
    /// been loaded now. While they can be read elsewhere, none shows here.
    fn look(&mut self, messages: &[(MessageId, bool)], covered: bool, now: Instant) {
        let newest = messages.last().map(|(id, _)| *id);
        let before = std::mem::replace(&mut self.seen, newest);
        let first = !std::mem::replace(&mut self.looked, true);
        self.shown.retain(|(id, came)| {
            covered
                && messages.iter().any(|(here, _)| here == id)
                && now.saturating_duration_since(*came) < SHOWN
        });
        if first || !covered || before == newest {
            return;
        }
        let from = match before {
            None => 0,
            // Deleted since: what stands before it was seen.
            Some(before) => match messages.iter().position(|(id, _)| *id == before) {
                Some(at) => at + 1,
                None => return,
            },
        };
        let fresh = messages.iter().skip(from).filter(|(_, recent)| *recent);
        self.shown.extend(fresh.map(|(id, _)| (*id, now)));
        let over = self.shown.len().saturating_sub(MOST);
        self.shown.drain(..over);
    }
}

/// The messages that have just come, in the corner of the room.
pub(super) fn peek(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Option<Div> {
    let call = this.calls.current.as_ref()?;
    let (channel, covered) = (call.channel, !call.screen.chat);
    let since = client::now_ms() - RECENT_MS;
    let messages: Vec<(MessageId, bool)> = {
        let model = this.engine.model();
        let me = model.me();
        let messages = model.messages(channel).into_iter();
        let others = messages.filter(|message| message.author != me && !message.deleted);
        others
            .map(|message| (message.id, message.created_ms > since))
            .collect()
    };
    let peek = &mut this.calls.current.as_mut()?.screen.peek;
    peek.look(&messages, covered, Instant::now());
    let shown: Vec<MessageId> = peek.shown.iter().map(|(id, _)| *id).collect();
    if shown.is_empty() {
        return None;
    }
    let model = this.engine.model();
    let told: Vec<(MessageId, Who, String)> = (shown.into_iter())
        .filter_map(|id| {
            let message = model.message(id)?;
            let who = this.who_is(&model, message.author);
            Some((id, who, summary(&model, message)))
        })
        .collect();
    drop(model);
    let cards = told.into_iter().map(|told| card(told, p, cx));
    Some(
        div()
            .absolute()
            .top(px(12.))
            .right(px(16.))
            .w(px(300.))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(cards),
    )
}

fn card(
    (id, who, text): (MessageId, Who, String),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> impl gpui_kit::IntoElement + use<> {
    let page = tokens::page(p.mode);
    let (fill, ink) = who.colours(p);
    let hov = page.hov;
    let card = div()
        .id(format!("call-peek-{id}"))
        .debug_selector(move || format!("call-peek-{id}"))
        .role(Role::Status)
        .aria_label(format!("{}: {text}", who.name))
        .p(px(10.))
        .flex()
        .gap(px(9.))
        .rounded(px(12.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .shadow_md()
        .clickable()
        .occlude()
        .hover(move |card| card.bg(hov))
        .on_click(cx.listener(|this, _, window, cx| this.toggle_call_chat(window, cx)))
        .child(
            div()
                .flex_none()
                .size(px(26.))
                .rounded_full()
                .bg(fill)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.))
                .text_color(ink)
                .relative()
                .child(initials(&who.name))
                .children(pictures::picture(
                    who.slot.and_then(|f| f.picture),
                    26.,
                    13.,
                )),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(who.name),
                )
                .child(div().line_clamp(2).text_size(px(13.)).child(text)),
        );
    motion::pop_in(format!("call-peek-in-{id}"), card.into_any_element())
}

#[cfg(test)]
mod tests;
