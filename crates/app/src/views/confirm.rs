//! The question before anything that takes work away, cuts someone off or cannot be undone. Cancel
//! has the keyboard first, so that Enter never does it by accident.
use gpui_kit::{
    AnyElement, FocusHandle, FontWeight, Role, SharedString, Subscription, Window, div, prelude::*,
    white,
};

use super::{Workspace, people::kit};
use crate::{
    icons::Icon,
    scale::px,
    theme,
    ui::{self, tokens},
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

pub(super) struct Confirm {
    question: Question,
    yes: Answer,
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
        ends.first.focus(window, cx);
        this.confirming = Some(Confirm {
            question,
            yes: Box::new(yes),
            ends,
            back,
            _keys: keys,
        });
        cx.notify();
    });
}

impl Workspace {
    fn take_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Answer> {
        let open = self.confirming.take()?;
        if let Some(back) = open.back {
            back.focus(window, cx);
        }
        cx.notify();
        Some(open.yes)
    }

    /// True if a question was open; it goes unanswered.
    pub(super) fn close_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.take_confirm(window, cx).is_some()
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
    let cancel = kit::button("confirm-no", "Cancel", &page, kit::close, cx)
        .track_focus(&open.ends.first)
        .child("Cancel");
    let yes = |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        if let Some(yes) = this.take_confirm(window, cx) {
            yes(this, window, cx);
        }
    };
    let yes = kit::primary("confirm-yes", *verb, &page, yes, cx)
        .track_focus(&open.ends.last)
        .border_color(tokens::DANGER_FILL)
        .bg(tokens::DANGER_FILL)
        .text_color(white())
        .child(*verb);
    let words = div()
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
                .aria_label(text.clone())
                .text_size(px(13.5))
                .line_height(px(21.))
                .text_color(page.tx3)
                .child(text.clone()),
        );
    let body = div()
        .child(
            div()
                .p(px(20.))
                .flex()
                .items_start()
                .gap(px(14.))
                .child(
                    div()
                        .size(px(38.))
                        .flex_none()
                        .rounded(px(10.))
                        .bg(page.bad_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ui::icon(*icon, 18., page.bad_fg)),
                )
                .child(words),
        )
        .child(
            div()
                .px(px(20.))
                .py(px(14.))
                .border_t_1()
                .border_color(page.b1)
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(cancel)
                .child(yes),
        );
    let dialog = kit::Dialog {
        id: "confirm",
        label: title,
        width: 440.,
        top: 0.24,
        stays: false,
    };
    Some(dialog.show(&open.ends, body, &page, window, cx))
}

#[cfg(test)]
mod tests;
