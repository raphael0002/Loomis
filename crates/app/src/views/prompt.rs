//! A dialog that asks for one line of text. Enter sends it, Esc cancels; whoever opened it hears
//! [`Typed`] and closes it, or says what was wrong.
use std::rc::Rc;

use gpui_kit::{
    AnyElement, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Window,
    actions,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
};

use super::{FocusNext, FocusPrevious};
use crate::{
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
};

actions!(loomis, [SubmitPrompt]);

/// The text that was given, trimmed.
pub(super) struct Typed(pub(super) String);

/// Draws what stands over the field.
type Above = Rc<dyn Fn(&Palette) -> AnyElement>;

/// What it says about itself.
pub(super) struct Asks {
    pub(super) title: &'static str,
    /// What the text is for, over the field.
    pub(super) lead: &'static str,
    pub(super) label: &'static str,
    pub(super) placeholder: &'static str,
    pub(super) save: &'static str,
    /// Whether nothing is an answer too.
    pub(super) empty: bool,
    /// What stands between the lead and the field.
    pub(super) above: Option<Above>,
}

pub(super) struct Prompt {
    asks: Asks,
    text: Entity<InputState>,
    cancel: FocusHandle,
    save: FocusHandle,
    busy: bool,
    error: Option<SharedString>,
    /// The text as it was last sent.
    sent: SharedString,
    _typed: Subscription,
}

impl EventEmitter<Typed> for Prompt {}

impl Prompt {
    pub(super) fn new(
        asks: Asks,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(asks.placeholder)
                .default_value(value.to_owned())
        });
        text.update(cx, |text, cx| text.focus(window, cx));
        let typed = cx.subscribe(&text, |this, _, event: &InputEvent, cx| match event {
            // Enter is also a change, of nothing.
            InputEvent::Change if this.text.read(cx).value() != this.sent => {
                this.error = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.submit(cx),
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => {}
        });
        Self {
            asks,
            text,
            cancel: cx.focus_handle().tab_stop(true),
            save: cx.focus_handle().tab_stop(true),
            busy: false,
            error: None,
            sent: SharedString::default(),
            _typed: typed,
        }
    }

    /// The text was no good, or did not get there.
    pub(super) fn failed(&mut self, why: impl Into<SharedString>, cx: &mut Context<Self>) {
        (self.busy, self.error) = (false, Some(why.into()));
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        self.sent = self.text.read(cx).value();
        let text = self.sent.trim().to_owned();
        if self.busy || (text.is_empty() && !self.asks.empty) {
            return;
        }
        (self.busy, self.error) = (true, None);
        cx.emit(Typed(text));
        cx.notify();
    }

    fn cycle(&self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        let stops = [
            self.text.focus_handle(cx),
            self.cancel.clone(),
            self.save.clone(),
        ];
        let at = stops.iter().position(|stop| stop.is_focused(window));
        stops[(at.unwrap_or_default() + step) % stops.len()].focus(window, cx);
    }
}

impl Render for Prompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let footer = ui::dialog_footer(
            None,
            ui::cancel_button("cancel-prompt", &self.cancel),
            ui::main_button("save-prompt", self.asks.save, &self.save)
                .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
        );
        let above = self.asks.above.as_ref().map(|above| above(&p));
        ui::scrim(
            ui::dialog("prompt", self.asks.title, 420., &p)
                .key_context("Prompt Input")
                .on_action(cx.listener(|this, _: &FocusNext, window, cx| this.cycle(1, window, cx)))
                .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                    this.cycle(2, window, cx);
                }))
                .on_action(cx.listener(|this, _: &SubmitPrompt, _, cx| this.submit(cx)))
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(19.))
                        .text_color(page.mu)
                        .child(self.asks.lead),
                )
                .children(above)
                .child(ui::field(
                    self.asks.label,
                    Input::new(&self.text).aria_label(self.asks.label),
                    &p,
                ))
                .when_some(self.error.clone(), |dialog, error| {
                    dialog.child(ui::field_error("prompt-error", error, &p))
                })
                .child(footer),
        )
    }
}
