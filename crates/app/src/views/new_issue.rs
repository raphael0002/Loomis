//! New issue dialog: a title, a description and where the issue starts. Enter in the title or
//! Ctrl+Enter anywhere creates, as the Create issue button does; Esc cancels.
use crate::scale::px;
use domain::{Priority, UserId, WorkflowStateId};
use gpui_kit::{
    Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription, Window, actions,
    component::{
        IndexPath,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        searchable_list::SearchableListItem,
        select::{Select, SelectState},
        switch::Switch,
    },
    div,
    prelude::*,
};

use super::{FocusNext, FocusPrevious, panel::priority_label};
use crate::{theme, ui};

actions!(loomis, [SubmitIssue]);

/// The dialog's key context. `Input` keeps the workspace's single-key shortcuts quiet while it
/// is open, whichever control has the focus.
pub(super) const CONTEXT: &str = "NewIssue Input";

/// What the dialog was filled with when Create issue was pressed.
pub(super) struct Submitted {
    pub(super) title: String,
    pub(super) description: String,
    pub(super) state: WorkflowStateId,
    pub(super) priority: Priority,
    pub(super) assignee: Option<UserId>,
    /// Keep the dialog open for the next issue.
    pub(super) more: bool,
}

/// One row of a select: what it shows and what it stands for.
#[derive(Clone)]
pub(super) struct Choice<V> {
    pub(super) name: SharedString,
    pub(super) value: V,
}

impl<V: Clone + PartialEq + 'static> SearchableListItem for Choice<V> {
    type Value = V;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &V {
        &self.value
    }
}

type Choices<V> = Entity<SelectState<Vec<Choice<V>>>>;

pub(super) struct NewIssue {
    title: Entity<InputState>,
    description: Entity<TextareaState>,
    status: Choices<WorkflowStateId>,
    priority: Choices<Priority>,
    assignee: Choices<Option<UserId>>,
    more: bool,
    create_focus: FocusHandle,
    cancel_focus: FocusHandle,
    error: Option<&'static str>,
    _events: Subscription,
}

impl EventEmitter<Submitted> for NewIssue {}

const PRIORITIES: [Priority; 5] = [
    Priority::None,
    Priority::Urgent,
    Priority::High,
    Priority::Medium,
    Priority::Low,
];

impl NewIssue {
    /// `columns` are the states in board order, new issues starting in the one at `start`;
    /// `people` are the members an issue can go to.
    pub(super) fn new(
        title: &str,
        columns: Vec<Choice<WorkflowStateId>>,
        start: usize,
        people: Vec<Choice<Option<UserId>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Issue title")
                .default_value(title.to_owned())
        });
        let description =
            cx.new(|cx| TextareaState::new(window, cx).placeholder("Add a description (Markdown)"));
        let first = Some(IndexPath::default());
        let status = cx
            .new(|cx| SelectState::new(columns, Some(IndexPath::default().row(start)), window, cx));
        let priorities = PRIORITIES
            .into_iter()
            .map(|priority| Choice {
                name: priority_label(priority).into(),
                value: priority,
            })
            .collect();
        let priority = cx.new(|cx| SelectState::new(priorities, first, window, cx));
        let assignee = cx.new(|cx| SelectState::new(people, first, window, cx));
        let events =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.submit(window, cx),
                    InputEvent::Change if this.error.is_some() => {
                        this.error = None;
                        cx.notify();
                    }
                    _ => {}
                },
            );
        input.update(cx, |input, cx| input.focus(window, cx));
        Self {
            title: input,
            description,
            status,
            priority,
            assignee,
            more: false,
            create_focus: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            error: None,
            _events: events,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title.read(cx).value().trim().to_owned();
        let state = self.status.read(cx).selected_value().copied();
        let (Some(state), false) = (state, title.is_empty()) else {
            self.error = Some("Give the issue a title.");
            self.title.update(cx, |title, cx| title.focus(window, cx));
            cx.notify();
            return;
        };
        let submitted = Submitted {
            title,
            description: self.description.read(cx).value().trim().to_owned(),
            state,
            priority: self
                .priority
                .read(cx)
                .selected_value()
                .copied()
                .unwrap_or(Priority::None),
            assignee: self.assignee.read(cx).selected_value().copied().flatten(),
            more: self.more,
        };
        if self.more {
            // Ready for the next one: where it starts and who gets it stay as chosen.
            self.title.update(cx, |title, cx| {
                title.set_value("", window, cx);
                title.focus(window, cx);
            });
            self.description
                .update(cx, |text, cx| text.set_value("", window, cx));
        }
        cx.emit(submitted);
    }

    /// Tab stays inside the dialog, in the order the controls are drawn.
    fn cycle(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        // The switch keeps its own focus handle, so it is the stop that matches none of these:
        // it sits between the assignee and Cancel, and the window's own order reaches it.
        const SWITCH: usize = 5;
        let stops = [
            Some(self.title.focus_handle(cx)),
            Some(self.description.focus_handle(cx)),
            Some(self.status.focus_handle(cx)),
            Some(self.priority.focus_handle(cx)),
            Some(self.assignee.focus_handle(cx)),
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

impl Render for NewIssue {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let select = |label: &'static str, state| ui::field(label, state, &p);
        let properties = div()
            .flex()
            .gap(px(12.))
            .child(select(
                "Status",
                Select::new(&self.status)
                    .accessibility_label("Status")
                    .into_any_element(),
            ))
            .child(select(
                "Priority",
                Select::new(&self.priority)
                    .accessibility_label("Priority")
                    .into_any_element(),
            ))
            .child(select(
                "Assignee",
                Select::new(&self.assignee)
                    .accessibility_label("Assignee")
                    .into_any_element(),
            ));
        let more = Switch::new("create-more")
            .label("Create more")
            .checked(self.more)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                this.more = *on;
                cx.notify();
            }));
        let footer = ui::dialog_footer(
            Some(more.into_any_element()),
            ui::cancel_button("cancel-issue", &self.cancel_focus),
            ui::main_button("submit-issue", "Create issue", &self.create_focus)
                .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
        );
        ui::scrim(
            ui::dialog("new-issue", "New issue", 560., &p)
                .key_context(CONTEXT)
                .on_action(cx.listener(|this, _: &FocusNext, window, cx| this.cycle(1, window, cx)))
                .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                    this.cycle(-1, window, cx);
                }))
                .on_action(cx.listener(|this, _: &SubmitIssue, window, cx| this.submit(window, cx)))
                .child(ui::field(
                    "Title",
                    Input::new(&self.title).aria_label("Issue title"),
                    &p,
                ))
                .when_some(self.error, |dialog, error| {
                    dialog.child(ui::field_error("issue-error", error, &p))
                })
                .child(ui::field(
                    "Description",
                    Textarea::new(&self.description)
                        .h(px(96.))
                        .aria_label("Description"),
                    &p,
                ))
                .child(properties)
                .child(footer),
        )
    }
}
