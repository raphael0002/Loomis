//! Settings' dialog that adds an emoji of the workspace's own: how it looks on light and on dark,
//! and the name one types for it. Enter saves, Esc cancels.
use std::rc::Rc;

use domain::emoji_name;
use gpui_kit::{
    Entity, EventEmitter, FocusHandle, Focusable, ImageSource, ObjectFit, Rgba, SharedString,
    Subscription, Window, actions,
    component::input::{Input, InputEvent, InputState},
    div, img,
    prelude::*,
    rgb,
};

use super::{FocusNext, FocusPrevious, crop::Opened};
use crate::{
    scale::px,
    theme,
    ui::{self, tokens},
};

actions!(loomis, [SaveEmoji]);

/// The name that was given.
pub(super) struct Named(pub(super) String);

pub(super) struct NewEmoji {
    pub(super) picture: Rc<Opened>,
    name: Entity<InputState>,
    /// Those that are there: another picture under one of them would take its place.
    taken: Vec<String>,
    cancel: FocusHandle,
    save: FocusHandle,
    busy: bool,
    error: Option<SharedString>,
    /// The name as it was last sent.
    sent: SharedString,
    _typed: Subscription,
}

impl EventEmitter<Named> for NewEmoji {}

impl NewEmoji {
    pub(super) fn new(
        picture: Opened,
        taken: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("party_cat"));
        name.update(cx, |name, cx| name.focus(window, cx));
        let typed = cx.subscribe(&name, |this, _, event: &InputEvent, cx| match event {
            // Enter is also a change, of nothing.
            InputEvent::Change if this.name.read(cx).value() != this.sent => {
                this.error = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.submit(cx),
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => {}
        });
        Self {
            picture: Rc::new(picture),
            name,
            taken,
            cancel: cx.focus_handle().tab_stop(true),
            save: cx.focus_handle().tab_stop(true),
            busy: false,
            error: None,
            sent: SharedString::default(),
            _typed: typed,
        }
    }

    /// It could not be saved.
    pub(super) fn failed(&mut self, why: SharedString, cx: &mut Context<Self>) {
        (self.busy, self.error) = (false, Some(why));
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.sent = self.name.read(cx).value();
        let written = self.sent.to_lowercase();
        let written = written.trim().trim_matches(':').replace([' ', '-'], "_");
        match emoji_name(&written) {
            Ok(name) if self.taken.iter().any(|taken| taken == name) => {
                self.error = Some("There is an emoji with that name. Choose another one.".into());
            }
            Ok(name) => {
                (self.busy, self.error) = (true, None);
                cx.emit(Named(name.to_owned()));
            }
            Err(_) => {
                self.error = Some("Use 2 to 32 letters, digits or underscores.".into());
            }
        }
        cx.notify();
    }

    fn cycle(&self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        let stops = [
            self.name.focus_handle(cx),
            self.cancel.clone(),
            self.save.clone(),
        ];
        let at = stops.iter().position(|stop| stop.is_focused(window));
        stops[(at.unwrap_or_default() + step) % stops.len()].focus(window, cx);
    }
}

impl Render for NewEmoji {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let save = if self.busy {
            "Saving\u{2026}"
        } else {
            "Add emoji"
        };
        let footer = ui::dialog_footer(
            None,
            ui::cancel_button("cancel-emoji", &self.cancel),
            ui::main_button("save-emoji", save, &self.save)
                .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
        );
        let on = |ground: Rgba| {
            let picture = img(ImageSource::Render(self.picture.shown()));
            div()
                .size(px(72.))
                .rounded(px(14.))
                .border_1()
                .border_color(page.b1)
                .bg(ground)
                .flex()
                .items_center()
                .justify_center()
                .child(picture.size(px(44.)).object_fit(ObjectFit::Contain))
        };
        let shown = div()
            .flex()
            .justify_center()
            .gap(px(12.))
            .child(on(rgb(0x00ff_ffff)))
            .child(on(rgb(0x0017_171a)));
        ui::scrim(
            ui::dialog("new-emoji", "New emoji", 400., &p)
                .key_context("NewEmoji Input")
                .on_action(cx.listener(|this, _: &FocusNext, window, cx| this.cycle(1, window, cx)))
                .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                    this.cycle(2, window, cx);
                }))
                .on_action(cx.listener(|this, _: &SaveEmoji, _, cx| this.submit(cx)))
                .child(shown)
                .child(ui::field(
                    "Name",
                    Input::new(&self.name).aria_label("Name"),
                    &p,
                ))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child("In a message, type a colon and the name: :party_cat:"),
                )
                .when_some(self.error.clone(), |dialog, error| {
                    dialog.child(ui::field_error("emoji-error", error, &p))
                })
                .child(footer),
        )
    }
}
