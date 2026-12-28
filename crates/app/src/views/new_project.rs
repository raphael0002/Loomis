//! New project dialog: name, then a key suggested from it (editable), and who can see it. Enter
//! in a field or Ctrl+Enter anywhere creates, as the Create project button does; Esc cancels.
use domain::{DEFAULT_STATES, ProjectId, Visibility, WorkflowStateId, suggest_key, valid_key};
use gpui_kit::{
    App, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Window, actions,
    component::{
        input::{Input, InputEvent, InputState},
        switch::Switch,
    },
    prelude::*,
};
use protocol::Op;
use uuid::Uuid;

use super::{Dismiss, FocusNext, FocusPrevious};
use crate::{theme, ui};

actions!(loomis, [SubmitProject]);

/// The dialog's key context. `Input` keeps the workspace's single-key shortcuts quiet while it
/// is open, whichever control has the focus.
pub(super) const CONTEXT: &str = "NewProject Input";

pub(super) struct Submitted(pub(super) Op);

pub(super) struct NewProject {
    name: Entity<InputState>,
    key: Entity<InputState>,
    /// Once the user types a key, the name stops overwriting it.
    key_edited: bool,
    color: &'static str,
    private: bool,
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
                    InputEvent::Change => {
                        // Enter in the empty field changes nothing: what is wrong stays.
                        if !name.read(cx).value().is_empty() {
                            this.error = None;
                        }
                        if !this.key_edited {
                            let suggested = suggest_key(&name.read(cx).value()).unwrap_or_default();
                            this.key
                                .update(cx, |key, cx| key.set_value(suggested, window, cx));
                        }
                        cx.notify();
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
            create_focus: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            error: None,
            _events: events,
        }
    }

    /// Whether closing it would lose a name or a key.
    pub(super) fn typed(&self, cx: &App) -> bool {
        !(self.name.read(cx).value().is_empty() && self.key.read(cx).value().is_empty())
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
            states: DEFAULT_STATES
                .iter()
                .map(|_| WorkflowStateId::from_uuid(Uuid::now_v7()))
                .collect(),
        }));
    }

    /// Tab stays inside the dialog: name, key, visibility, Cancel, Create, then round again.
    fn cycle(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        // The switch keeps its own focus handle, so it is the stop that matches none of these.
        const SWITCH: usize = 2;
        let stops = [
            Some(self.name.focus_handle(cx)),
            Some(self.key.focus_handle(cx)),
            None,
            Some(self.cancel_focus.clone()),
            Some(self.create_focus.clone()),
        ];
        let at = stops
            .iter()
            .position(|stop| {
                stop.as_ref()
                    .is_some_and(|stop| stop.contains_focused(window, cx))
            })
            .unwrap_or(SWITCH);
        let count = stops.len().cast_signed();
        let next = (at.cast_signed() + step).rem_euclid(count).cast_unsigned();
        match &stops[next] {
            Some(handle) => handle.focus(window, cx),
            None if step > 0 => window.focus_next(cx),
            None => window.focus_prev(cx),
        }
    }
}

impl Render for NewProject {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let private = Switch::new("private")
            .label("Private project (only members you add can see it)")
            .checked(self.private)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                this.private = *on;
                cx.notify();
            }));
        let footer = ui::dialog_footer(
            None,
            ui::cancel_button("cancel-project", &self.cancel_focus),
            ui::main_button("create-project", "Create project", &self.create_focus)
                .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
        );
        ui::scrim(
            ui::dialog("new-project", "New project", 420., &p)
                .key_context(CONTEXT)
                .on_action(cx.listener(|this, _: &FocusNext, window, cx| this.cycle(1, window, cx)))
                .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                    this.cycle(-1, window, cx);
                }))
                .on_action(cx.listener(|this, _: &SubmitProject, _, cx| this.submit(cx)))
                // What is already typed is not thrown away by a stray press.
                .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                    if !this.typed(cx) {
                        window.dispatch_action(Box::new(Dismiss), cx);
                    }
                }))
                .child(ui::field(
                    "Project name",
                    Input::new(&self.name).aria_label("Project name"),
                    &p,
                ))
                .child(ui::field(
                    "Project key",
                    Input::new(&self.key).aria_label("Project key"),
                    &p,
                ))
                .when_some(self.error, |dialog, error| {
                    dialog.child(ui::field_error("project-error", error, &p))
                })
                .child(private)
                .child(footer),
        )
    }
}
