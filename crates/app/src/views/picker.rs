//! Popover pickers for an issue's status, priority, assignee and type: type to filter, ↑/↓ to
//! move, Enter to pick, Esc or a click outside to close.
use domain::{
    Grouping, IssueType, Order, Priority, ProjectRole, Reaction, StatusCategory, UserId,
    WorkflowStateId, WorkspaceRole,
};
use gpui_kit::{
    Entity, EventEmitter, Role, SharedString, Subscription, Toggled, Window, actions,
    assets::IconName,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    px, svg,
};

use crate::theme;

actions!(picker, [Up, Down]);

/// Bound as "Picker > Input" so ↑/↓ reach the list while the filter field has focus.
pub(super) const CONTEXT: &str = "Picker";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Value {
    State(WorkflowStateId),
    Priority(Priority),
    Assignee(Option<UserId>),
    Type(IssueType),
    Grouping(Grouping),
    Order(Order),
    Role(WorkspaceRole),
    ProjectRole(Option<ProjectRole>),
    Reaction(Reaction),
}

pub(super) struct Choice {
    pub(super) label: SharedString,
    pub(super) value: Value,
    /// Status pickers show each state's icon.
    pub(super) icon: Option<StatusCategory>,
    /// What kind of option this is, where one picker mixes kinds (the filter).
    pub(super) detail: Option<&'static str>,
}

pub(super) enum PickerEvent {
    Picked(Value),
    /// A click outside: the picker closes and focus stays where the click put it.
    ClickedAway,
}

impl EventEmitter<PickerEvent> for Picker {}

pub(super) struct Picker {
    title: SharedString,
    choices: Vec<Choice>,
    /// Indexes into `choices` that match the filter, best first.
    shown: Vec<usize>,
    /// Position in `shown`.
    active: usize,
    /// Set for a picker that toggles options and stays open (the filter).
    checked: Option<Vec<Value>>,
    query: Entity<InputState>,
    _events: Subscription,
}

impl Picker {
    /// Opens with the filter focused and `current` highlighted.
    pub(super) fn new(
        title: impl Into<SharedString>,
        choices: Vec<Choice>,
        current: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = title.into();
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(format!("{title}…")));
        query.update(cx, |query, cx| query.focus(window, cx));
        let events = cx.subscribe_in(&query, window, Self::query_event);
        let active = choices
            .iter()
            .position(|choice| choice.value == current)
            .unwrap_or(0);
        Self {
            title,
            shown: (0..choices.len()).collect(),
            choices,
            active,
            checked: None,
            query,
            _events: events,
        }
    }

    /// Options toggle on Enter or a click, and the picker stays open.
    pub(super) fn multi(mut self, checked: Vec<Value>) -> Self {
        self.checked = Some(checked);
        self
    }

    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        let value = self.choices[index].value;
        if let Some(checked) = &mut self.checked {
            match checked.iter().position(|v| *v == value) {
                Some(at) => {
                    checked.remove(at);
                }
                None => checked.push(value),
            }
            cx.notify();
        }
        cx.emit(PickerEvent::Picked(value));
    }

    fn query_event(
        &mut self,
        query: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let text = query.read(cx).value();
                let labels: Vec<String> = self
                    .choices
                    .iter()
                    .map(|c| match c.detail {
                        Some(detail) => format!("{} {detail}", c.label),
                        None => c.label.to_string(),
                    })
                    .collect();
                let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
                self.shown = matches(&labels, &text);
                self.active = 0;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                if let Some(&index) = self.shown.get(self.active) {
                    self.choose(index, cx);
                }
            }
            InputEvent::Focus | InputEvent::Blur => {}
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(last) = self.shown.len().checked_sub(1) else {
            return;
        };
        self.active = self.active.saturating_add_signed(delta).min(last);
        cx.notify();
    }
}

/// Indexes of `options` that contain `query`, ignoring case and surrounding space: those that
/// start with it first, then the rest, each in their original order.
pub(crate) fn matches(options: &[&str], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let (mut prefix, mut inner) = (Vec::new(), Vec::new());
    for (index, option) in options.iter().enumerate() {
        let option = option.to_lowercase();
        if option.starts_with(&query) {
            prefix.push(index);
        } else if option.contains(&query) {
            inner.push(index);
        }
    }
    prefix.extend(inner);
    prefix
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let options: Vec<_> = self
            .shown
            .iter()
            .enumerate()
            .map(|(row, &index)| {
                let choice = &self.choices[index];
                let selected = row == self.active;
                let checked = self
                    .checked
                    .as_ref()
                    .map(|checked| checked.contains(&choice.value));
                let label = match choice.detail {
                    Some(detail) => SharedString::from(format!("{}, {detail}", choice.label)),
                    None => choice.label.clone(),
                };
                div()
                    .id(("option", index))
                    .role(Role::ListBoxOption)
                    .aria_label(label)
                    .aria_selected(selected)
                    .when_some(checked, |option, checked| {
                        option.aria_toggled(if checked {
                            Toggled::True
                        } else {
                            Toggled::False
                        })
                    })
                    .h(px(32.))
                    .mx_1()
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(6.))
                    .when(selected, |option| option.bg(p.border))
                    .hover(move |option| option.bg(p.border))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(index, cx)))
                    .when_some(checked, |option, checked| option.child(tick(checked, &p)))
                    .when_some(choice.icon, |option, category| {
                        option.child(theme::status_icon(("icon", index), category, cx))
                    })
                    .child(div().flex_1().truncate().child(choice.label.clone()))
                    .when_some(choice.detail, |option, detail| {
                        option.child(div().text_color(p.text_muted).child(detail))
                    })
            })
            .collect();
        div()
            .id("picker")
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &Up, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.step(1, cx)))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(PickerEvent::ClickedAway)))
            .w(px(320.))
            .flex()
            .flex_col()
            .rounded(px(8.))
            .bg(p.raised)
            .border_1()
            .border_color(p.border)
            .shadow_lg()
            .child(
                div()
                    .p_2()
                    .border_b_1()
                    .border_color(p.border)
                    .child(Input::new(&self.query).aria_label("Filter")),
            )
            .child(
                div()
                    .id("options")
                    .role(Role::ListBox)
                    .aria_label(self.title.clone())
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .py_1()
                    .children(options)
                    .when(self.shown.is_empty(), |list| {
                        list.child(
                            div()
                                .px_3()
                                .py_2()
                                .text_color(p.text_muted)
                                .child("No match"),
                        )
                    }),
            )
    }
}

/// A box that fills with a tick: the checked state is not colour alone.
fn tick(checked: bool, p: &theme::Palette) -> gpui_kit::Div {
    div()
        .size(px(14.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .border_color(if checked { p.accent } else { p.text_muted })
        .when(checked, |tick| {
            tick.bg(p.accent).child(
                svg()
                    .path(IconName::Check.path())
                    .size(px(10.))
                    .text_color(p.on_accent),
            )
        })
}

#[cfg(test)]
mod tests;
