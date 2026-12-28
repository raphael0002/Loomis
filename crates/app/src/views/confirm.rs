//! The question before anything that takes work away, cuts someone off or cannot be undone. Cancel
//! has the keyboard first, so that Enter never does it by accident.
use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, Role, SharedString, Subscription, Window, div,
    prelude::*, white,
};

use super::{Workspace, people::kit};
use crate::{
    icons::Icon,
    scale::px,
    theme,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

pub(super) struct Question {
    pub(super) title: String,
    /// What happens, and whether there is a way back.
    pub(super) text: String,
    /// What the button that does it says.
    pub(super) verb: &'static str,
    pub(super) icon: Icon,
}

type Answer = Box<dyn FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

/// What makes a question an offer: nothing is lost either way.
struct Offer {
    /// Later, or closed.
    later: Answer,
    /// Where one can read about it.
    page: String,
    /// The Later button.
    focus: FocusHandle,
}

pub(super) struct Confirm {
    question: Question,
    yes: Answer,
    offer: Option<Offer>,
    ends: kit::Ends,
    /// What had the keyboard before.
    back: Option<FocusHandle>,
    _keys: Subscription,
}

/// The keys that answer a question; no shortcut works behind it.
const KEYS: [&str; 4] = ["tab", "enter", "space", "escape"];

/// Asks `question`, and does `yes` once its button is pressed.
pub(super) fn ask(
    question: Question,
    yes: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    open(question, Box::new(yes), None, window, cx);
}

/// Offers what `question` says, now or `later`; `page` tells more about it.
pub(super) fn offer(
    question: Question,
    page: String,
    yes: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    later: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let offer = Offer {
        later: Box::new(later),
        page,
        focus: cx.focus_handle(),
    };
    open(question, Box::new(yes), Some(offer), window, cx);
}

fn open(
    question: Question,
    yes: Answer,
    offer: Option<Offer>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    // Once the menu it was picked from has closed and given the keyboard back.
    cx.defer_in(window, |this, window, cx| {
        let here = window.window_handle();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let pressed = &event.keystroke;
            let answers = KEYS.contains(&pressed.key.as_str())
                && !(pressed.modifiers.secondary(cx) || pressed.modifiers.alt);
            if window.window_handle() == here && !answers {
                cx.stop_propagation();
            }
        });
        let ends = kit::Ends::new(cx);
        let back = window.focused(cx);
        let first = offer.as_ref().map_or(&ends.first, |offer| &offer.focus);
        first.focus(window, cx);
        this.confirming = Some(Confirm {
            question,
            yes,
            offer,
            ends,
            back,
            _keys: keys,
        });
        cx.notify();
    });
}

impl Workspace {
    fn take_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Confirm> {
        let open = self.confirming.take()?;
        if let Some(back) = &open.back {
            back.focus(window, cx);
        }
        cx.notify();
        Some(open)
    }

    /// True if a question was open; it goes unanswered, which puts an offer off.
    pub(super) fn close_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.take_confirm(window, cx) else {
            return false;
        };
        if let Some(offer) = open.offer {
            (offer.later)(self, window, cx);
        }
        true
    }
}

/// The open question over the whole window.
pub(super) fn layer(
    this: &Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let open = this.confirming.as_ref()?;
    let page = tokens::page(theme::palette(cx).mode);
    let Question {
        title,
        text,
        verb,
        icon,
    } = &open.question;
    let title: SharedString = title.clone().into();
    let (no, first) = match &open.offer {
        Some(offer) => ("Later", &offer.focus),
        None => ("Cancel", &open.ends.first),
    };
    let cancel = kit::button("confirm-no", no, &page, kit::close, cx)
        .track_focus(first)
        .child(no);
    let more = open.offer.as_ref().map(|offer| {
        let address = offer.page.clone();
        let read = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
            this.see_release(&address, cx);
        };
        let label = "What\u{2019}s new";
        kit::button("confirm-more", label, &page, read, cx)
            .track_focus(&open.ends.first)
            .mr_auto()
            .child(label)
    });
    let yes = |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        if let Some(open) = this.take_confirm(window, cx) {
            (open.yes)(this, window, cx);
        }
    };
    let yes = kit::primary("confirm-yes", *verb, &page, yes, cx)
        .track_focus(&open.ends.last)
        .when(open.offer.is_none(), |yes| {
            yes.border_color(tokens::DANGER_FILL)
                .bg(tokens::DANGER_FILL)
                .text_color(white())
        })
        .child(*verb);
    let (behind, ink) = match &open.offer {
        Some(_) => (page.hov, page.tx),
        None => (page.bad_bg, page.bad_fg),
    };
    let sign = div()
        .size(px(38.))
        .flex_none()
        .rounded(px(10.))
        .bg(behind)
        .flex()
        .items_center()
        .justify_center()
        .child(ui::icon(*icon, 18., ink));
    let about = div()
        .p(px(20.))
        .flex()
        .items_start()
        .gap(px(14.))
        .child(sign)
        .child(words(&title, text, &page));
    let answers = div()
        .px(px(20.))
        .py(px(14.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .justify_end()
        .gap(px(8.))
        .children(more)
        .child(cancel)
        .child(yes);
    let dialog = kit::Dialog {
        id: "confirm",
        label: title,
        width: 440.,
        top: 0.24,
        stays: false,
    };
    let body = div().child(about).child(answers);
    Some(dialog.show(&open.ends, body, &page, window, cx))
}

fn words(title: &SharedString, text: &str, page: &PageColors) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(16.))
                .line_height(px(22.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.clone()),
        )
        .child(
            div()
                .id("confirm-text")
                .role(Role::Label)
                .aria_label(text.to_owned())
                .text_size(px(13.5))
                .line_height(px(21.))
                .text_color(page.tx3)
                .child(text.to_owned()),
        )
}

#[cfg(test)]
mod tests;
