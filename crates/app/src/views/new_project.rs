//! New project dialog: name, then a key suggested from it (editable). Enter creates, Esc cancels.
use domain::{ProjectId, Visibility, suggest_key, valid_key};
use gpui_kit::{
    ClickEvent, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, KeyboardButton,
    KeyboardClickEvent, Role, Subscription, Toggled, Window,
    component::input::{Input, InputEvent, InputState},
    div, hsla,
    prelude::*,
    px,
};
use protocol::Op;
use uuid::Uuid;

use super::{Dismiss, FocusNext, FocusPrevious};
use crate::{theme, ui};

pub(super) struct Submitted(pub(super) Op);

pub(super) struct NewProject {
    name: Entity<InputState>,
    key: Entity<InputState>,
    /// Once the user types a key, the name stops overwriting it.
    key_edited: bool,
    color: &'static str,
    private: bool,
    private_focus: FocusHandle,
    create_focus: FocusHandle,
    cancel_focus: FocusHandle,
    error: Option<&'static str>,
    _events: [Subscription; 2],
}

impl EventEmitter<Submitted> for NewProject {}

impl NewProject {
    /// `taken` is how many projects exist; it picks the next color.
    pub(super) fn new(taken: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Website"));
        let key = cx.new(|cx| InputState::new(window, cx).placeholder("WEB"));
        let events = [
            cx.subscribe_in(
                &name,
                window,
                |this, name, event: &InputEvent, window, cx| match event {
                    InputEvent::Change if !this.key_edited => {
                        let suggested = suggest_key(&name.read(cx).value()).unwrap_or_default();
                        this.key
                            .update(cx, |key, cx| key.set_value(suggested, window, cx));
                    }
                    InputEvent::PressEnter { .. } => this.submit(cx),
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &key,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => this.key_edited = true,
                    InputEvent::PressEnter { .. } => this.submit(cx),
                    _ => {}
                },
            ),
        ];
        name.update(cx, |name, cx| name.focus(window, cx));
        Self {
            name,
            key,
            key_edited: false,
            color: theme::PROJECT_COLORS[taken % theme::PROJECT_COLORS.len()],
            private: false,
            private_focus: cx.focus_handle().tab_stop(true),
            create_focus: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            error: None,
            _events: events,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_owned();
        let key = self.key.read(cx).value().trim().to_ascii_uppercase();
        self.error = if name.is_empty() {
            Some("Give the project a name.")
        } else if !valid_key(&key) {
            Some("The key is 2 to 10 capital letters or digits and starts with a letter.")
        } else {
            None
        };
        if self.error.is_some() {
            cx.notify();
            return;
        }
        cx.emit(Submitted(Op::CreateProject {
            id: ProjectId::from_uuid(Uuid::now_v7()),
            key,
            name,
            color: self.color.into(),
            visibility: if self.private {
                Visibility::Private
            } else {
                Visibility::Public
            },
        }));
    }

    /// Tab stays inside the dialog: name, key, visibility, Create, Cancel, then round again.
    fn cycle(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let stops = [
            self.name.focus_handle(cx),
            self.key.focus_handle(cx),
            self.private_focus.clone(),
            self.create_focus.clone(),
            self.cancel_focus.clone(),
        ];
        let at = stops
            .iter()
            .position(|stop| stop.is_focused(window))
            .unwrap_or(0);
        let next = (at.cast_signed() + step).rem_euclid(5).cast_unsigned();
        stops[next].focus(window, cx);
    }
}

fn field(label: &'static str, input: &Entity<InputState>, p: &theme::Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_color(p.text_muted).child(label))
        .child(Input::new(input).aria_label(label))
}

impl Render for NewProject {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(hsla(0., 0., 0., 0.5))
            .child(
                ui::popover(&p)
                    .id("new-project")
                    .role(Role::Dialog)
                    .aria_label("New project")
                    .on_action(
                        cx.listener(|this, _: &FocusNext, window, cx| this.cycle(1, window, cx)),
                    )
                    .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                        this.cycle(-1, window, cx);
                    }))
                    .w(px(400.))
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("New project"),
                    )
                    .child(field("Project name", &self.name, &p))
                    .child(field("Project key", &self.key, &p))
                    .child(private_toggle(self.private, &self.private_focus, &p, cx))
                    .when_some(self.error, |dialog, error| {
                        dialog.child(
                            div()
                                .id("project-error")
                                .role(Role::Alert)
                                .aria_label(error)
                                .text_color(p.danger)
                                .child(error),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .text_color(p.text_faint)
                                    .child("Enter to create · Esc to cancel"),
                            )
                            .child(
                                ui::outlined("cancel-project", "Cancel", &self.cancel_focus, &p)
                                    .px(px(14.))
                                    .on_click(cx.listener(|_, _, window, cx| {
                                        window.dispatch_action(Box::new(Dismiss), cx);
                                    }))
                                    .child("Cancel"),
                            )
                            .child(
                                ui::primary(
                                    "create-project",
                                    "Create project",
                                    &self.create_focus,
                                    &p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.submit(cx)))
                                .child("Create project"),
                            ),
                    ),
            )
    }
}

fn private_toggle(
    on: bool,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<NewProject>,
) -> impl IntoElement {
    let label = "Private project (only members you add can see it)";
    div()
        .id("private")
        .role(Role::CheckBox)
        .aria_label(label)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .track_focus(focus)
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .p_1()
        .rounded(px(6.))
        .border_1()
        .border_color(p.surface)
        .focus_visible(move |style| style.border_color(p.accent_text))
        .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
            // Enter creates from anywhere in the dialog; Space and the mouse tick the box.
            if let ClickEvent::Keyboard(KeyboardClickEvent {
                button: KeyboardButton::Enter,
                ..
            }) = event
            {
                this.submit(cx);
            } else {
                this.private = !this.private;
                cx.notify();
            }
        }))
        .child(
            div()
                .size(px(14.))
                .rounded(px(3.))
                .border_1()
                .border_color(p.text_muted)
                .when(on, |box_| box_.bg(p.accent).border_color(p.accent)),
        )
        .child(label)
}
