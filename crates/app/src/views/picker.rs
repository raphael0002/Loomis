//! Popover pickers: type to filter, ↑/↓ to move, Enter to pick, Esc or a click outside to close.
//! Some also take what was typed, such as a new label's name or a date.
use std::collections::HashMap;
use uuid::Uuid;

use crate::scale::px;
use domain::{
    ChannelId, CycleId, Day, FolderId, Grouping, Health, IssueId, IssueType, LabelId, MilestoneId,
    MilestoneKind, Order, Priority, ProjectId, ProjectRole, Reaction, RepoId, TemplateId, UserId,
    WorkflowStateId,
};
use gpui_kit::{
    ElementId, Entity, EventEmitter, Role, ScrollHandle, SharedString, Subscription, Toggled,
    Window, actions,
    assets::IconName,
    component::{
        Disableable, Sizable,
        button::ButtonVariants,
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::*,
    svg,
};

use crate::{
    components::scroller::{self, Scroller},
    icons::Icon,
    theme, ui,
};

mod dates;
pub(super) mod field;
pub(super) mod month;
pub(super) mod span;

actions!(picker, [Up, Down]);

/// Bound as "Picker > Input" so ↑/↓ reach the list while the filter field has focus.
pub(super) const CONTEXT: &str = "Picker";

pub(super) const WIDTH: f32 = 320.;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Value {
    State(WorkflowStateId),
    Priority(Priority),
    Assignee(Option<UserId>),
    Type(IssueType),
    Grouping(Grouping),
    Order(Order),
    ProjectRole(Option<ProjectRole>),
    Reaction(Reaction),
    Label(LabelId),
    Parent(Option<IssueId>),
    Milestone(Option<MilestoneId>),
    Release(Option<MilestoneId>),
    Cycle(Option<CycleId>),
    Start(Option<Day>),
    Due(Option<Day>),
    /// The time it is due on its day, in minutes after midnight.
    DueTime(Option<u16>),
    Estimate(Option<u16>),
    /// A time to log, in minutes.
    Minutes(u16),
    /// When a day usually starts and ends, in minutes after midnight.
    UsualDay(Option<(u16, u16)>),
    /// How long do not disturb stands.
    Quiet(super::status::Quiet),
    /// Marks a time entry billable or not.
    EntryBillable(bool),
    /// Takes a time entry away.
    RemoveEntry,
    /// A time zone, by its place in the sorted list of names.
    Zone(u16),
    /// A template to make an issue from, or repeat.
    Template(TemplateId),
    /// Start a new issue with no template.
    NewIssue,
    /// A project's colour, `#RRGGBB`, drawn beside its name.
    Color(&'static str),
    /// A project's health, or `None` for the one its dates give.
    Health(Option<Health>),
    Project(ProjectId),
    Channel(ChannelId),
    /// One's own group of channels.
    Shelf(Option<Uuid>),
    /// A folder of documents, or the top.
    Folder(Option<FolderId>),
    /// Ask someone new in.
    Invite,
    /// Go to the page of milestones or releases.
    OpenPlan(MilestoneKind),
    /// A connected repo.
    Repo(RepoId),
    /// Something on GitHub, by its place in the list that was loaded.
    Git(u16),
}

pub(super) struct Choice {
    pub(super) label: SharedString,
    pub(super) value: Value,
    /// Status pickers show each state's icon.
    pub(super) icon: Option<theme::StatusLook>,
    /// What kind of option this is, where one picker mixes kinds (the filter).
    pub(super) detail: Option<&'static str>,
}

/// Names the option a query offers; `None` when it offers nothing.
pub(super) type Offer = std::rc::Rc<dyn Fn(&str) -> Option<String>>;

/// A picker option made from the query: `offer` names it for a query, `None` when the
/// query offers nothing; `hint` says what may be typed.
#[derive(Clone)]
pub(super) struct Typed {
    pub(super) offer: Offer,
    pub(super) hint: &'static str,
}

pub(super) enum PickerEvent {
    Picked(Value),
    /// As `Picked`, with the picker staying open for more.
    Kept(Value),
    /// The typed-text option: the query as typed.
    Typed(String),
    /// A click outside: the picker closes and focus goes back where it was.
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
    /// Names the option a query adds, such as "Create label “bug”"; `None` offers nothing.
    typed: Option<Typed>,
    /// Each person's avatar colours, for a picker that shows people's faces.
    faces: HashMap<UserId, ui::Face>,
    /// The date at the right of a milestone or release, and whether it is late.
    plan: HashMap<Value, (SharedString, bool)>,
    /// The choice that holds now, ticked where one picker says so.
    ticked: Option<Value>,
    /// That option for the current query.
    offer: Option<SharedString>,
    dates: Option<dates::Dates>,
    query: Entity<InputState>,
    /// Keeps the highlighted option in view.
    scroll: ScrollHandle,
    _events: Subscription,
}

impl Picker {
    /// Opens with the filter focused and `current` highlighted.
    pub(super) fn new(
        title: impl Into<SharedString>,
        choices: Vec<Choice>,
        current: impl Into<Option<Value>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let title = title.into();
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(format!("{title}…")));
        query.update(cx, |query, cx| query.focus(window, cx));
        let events = cx.subscribe_in(&query, window, Self::query_event);
        let current = current.into();
        let active = choices
            .iter()
            .position(|choice| Some(choice.value) == current)
            .unwrap_or(0);
        let scroll = ScrollHandle::new();
        scroller::reveal(&scroll, None, active, choices.len());
        Self {
            title,
            shown: (0..choices.len()).collect(),
            choices,
            active,
            checked: None,
            typed: None,
            faces: HashMap::new(),
            plan: HashMap::new(),
            ticked: None,
            offer: None,
            dates: None,
            query,
            scroll,
            _events: events,
        }
    }

    /// Options toggle on Enter or a click, and the picker stays open.
    pub(super) fn multi(mut self, checked: Vec<Value>) -> Self {
        self.checked = Some(checked);
        self
    }

    /// Draws each person's face before their name, in the colours of their slot.
    pub(super) fn faces(mut self, slots: HashMap<UserId, ui::Face>) -> Self {
        self.faces = slots;
        self
    }

    /// Ticks `current` and shows the date of each milestone or release.
    pub(super) fn planned(
        mut self,
        current: Option<Value>,
        plan: HashMap<Value, (SharedString, bool)>,
    ) -> Self {
        self.ticked = current;
        self.plan = plan;
        self
    }

    /// Offers what `offer` names for the typed query, below the matches.
    pub(super) fn typed(mut self, typed: Typed) -> Self {
        self.typed = Some(typed);
        self
    }

    /// Puts in choices that came after it opened, under `hint` for what may be typed.
    pub(super) fn fill(
        &mut self,
        choices: Vec<Choice>,
        hint: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.choices = choices;
        if let Some(typed) = &mut self.typed {
            typed.hint = hint;
        }
        self.search(cx);
    }

    /// Starts with `text` in its field, to change rather than type again.
    pub(super) fn holding(self, text: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        self.query
            .update(cx, |query, cx| query.set_value(text, window, cx));
        self
    }

    pub(super) fn width(&self) -> f32 {
        if self.dates.is_some() {
            self.dated_width()
        } else {
            WIDTH
        }
    }

    /// Whether days and a time are saved as they are picked, so leaving is all that is left.
    fn saves(&self) -> bool {
        self.dates
            .as_ref()
            .is_some_and(|dates| dates.time.is_some())
    }

    /// Rows a keyboard can reach: the matches, then the typed option.
    fn rows(&self) -> usize {
        self.shown.len() + usize::from(self.offer.is_some())
    }

    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        let Choice { label, value, .. } = &self.choices[index];
        let value = *value;
        if let Some(text) = self.picked_with_day(label) {
            return cx.emit(PickerEvent::Typed(text));
        }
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

    /// Shows the choices that match what is typed.
    fn search(&mut self, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value();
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
        self.follow_typed(&text, cx);
        self.ask_again(cx);
        self.active = 0;
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn query_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                self.search(cx);
            }
            InputEvent::PressEnter { .. } => {
                if let Some(&index) = self.shown.get(self.active) {
                    self.choose(index, cx);
                } else if self.offer.is_some() {
                    self.answer(cx);
                }
            }
            InputEvent::Focus | InputEvent::Blur => {}
        }
    }

    /// Offers what is typed, and picked on the month, asks for now.
    fn ask_again(&mut self, cx: &mut Context<Self>) {
        let typed = self.query.read(cx).value();
        let query = self.asked(&typed);
        self.offer = self
            .typed
            .as_ref()
            .and_then(|typed| (typed.offer)(&query))
            // An exact match already is what typing it would add.
            .filter(|offered| {
                !self.choices.iter().any(|c| {
                    c.label.eq_ignore_ascii_case(typed.trim()) || c.label == offered.as_str()
                })
            })
            .map(SharedString::from);
        cx.notify();
    }

    /// Takes the typed-text option.
    fn answer(&self, cx: &mut Context<Self>) {
        let text = self.asked(&self.query.read(cx).value());
        cx.emit(PickerEvent::Typed(text));
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(last) = self.rows().checked_sub(1) else {
            return;
        };
        let was = self.active;
        self.active = was.saturating_add_signed(delta).min(last);
        scroller::reveal(&self.scroll, Some(was), self.active, last + 1);
        cx.notify();
    }
}

fn no_match(p: &theme::Palette) -> gpui_kit::Div {
    div()
        .px_3()
        .py_2()
        .text_color(p.text_muted)
        .child("No match")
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

/// The colour a colour option stands for.
fn swatch(value: Value, p: &theme::Palette) -> Option<gpui_kit::Div> {
    let Value::Color(color) = value else {
        return None;
    };
    let dot = div().flex_none().size(px(12.)).rounded(px(4.));
    Some(dot.bg(theme::hex(color, p.accent)))
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let list = self.list(&p, cx);
        let month = self.month(cx);
        let body = if self.alone() {
            div().flex().flex_col().children(month).child(list)
        } else {
            div().flex().child(list).children(month)
        };
        let panel = ui::popover(&p)
            .id("picker")
            .debug_selector(|| "picker".to_owned())
            .key_context(if self.dates.is_some() {
                dates::KEYS
            } else {
                CONTEXT
            })
            .on_action(cx.listener(|this, _: &Up, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.step(1, cx)))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                this.take_typed_time(window, cx);
                cx.emit(PickerEvent::ClickedAway);
            }))
            .w(px(self.width()))
            .flex()
            .flex_col()
            .child(
                div()
                    .p_2()
                    .border_b_1()
                    .border_color(p.border)
                    .child(Input::new(&self.query).aria_label("Filter")),
            )
            .child(body)
            .children(self.time_row(cx))
            .children(self.footer(&p, cx));
        self.go_round(panel, cx)
    }
}

impl Picker {
    /// What can be picked, or typed.
    fn list(&self, p: &theme::Palette, cx: &mut Context<Self>) -> gpui_kit::Div {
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
                    .filter(|_| choice.value != Value::Invite)
                    .map(|checked| checked.contains(&choice.value));
                let label = self.read_out(choice);
                div()
                    .id(("option", index))
                    .debug_selector(move || format!("option-{index}"))
                    .role(Role::ListBoxOption)
                    .aria_label(label)
                    .aria_selected(selected)
                    .when(
                        selected,
                        gpui_kit::StatefulInteractiveElement::aria_active_descendant,
                    )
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
                    .rounded(px(7.))
                    .relative()
                    .when(selected, |option| option.bg(p.active))
                    .when(!selected, |option| {
                        option.child(ui::hover_fill(
                            (ElementId::from(("option", index)), "fill"),
                            7.,
                            p.hover.opacity(0.),
                            p.hover,
                        ))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(index, cx)))
                    .when_some(checked, |option, checked| option.child(tick(checked, p)))
                    .when_some(choice.icon, |option, look| {
                        option.child(theme::status_icon(("icon", index), look, cx))
                    })
                    .children(swatch(choice.value, p))
                    .children(self.lead(choice, p))
                    .child(div().flex_1().truncate().child(choice.label.clone()))
                    .when_some(choice.detail, |option, detail| {
                        option.child(div().text_color(p.text_muted).child(detail))
                    })
                    .children(self.end(choice.value, p))
            })
            .collect();
        let offer = self.offer_row(p, cx);
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                Scroller::new("options", Role::ListBox, self.title.clone(), p.popover)
                    .track(&self.scroll)
                    .most(px(320.))
                    .when(!self.only_hint(), gpui_kit::Styled::py_1)
                    .children(options)
                    .children(offer)
                    .when(self.rows() == 0 && !self.only_hint(), |list| {
                        list.child(no_match(p))
                    }),
            )
            .children(self.hint_row(p))
    }

    /// A choice's name with all that stands beside it, for the screen reader.
    fn read_out(&self, choice: &Choice) -> SharedString {
        let mut label = choice.label.to_string();
        if let Some(detail) = choice.detail {
            label = format!("{label}, {detail}");
        }
        if let Some((date, late)) = self.plan.get(&choice.value) {
            let late = if *late { ", late" } else { "" };
            label = format!("{label}, {date}{late}");
        }
        if self.ticked == Some(choice.value) {
            label.push_str(", current");
        }
        label.into()
    }

    /// The date of a milestone or release, red when it is late, and the tick of the current one.
    fn end(&self, value: Value, p: &theme::Palette) -> Option<gpui_kit::Div> {
        let date = self.plan.get(&value).cloned();
        let ticked = self.ticked == Some(value);
        if date.is_none() && !ticked {
            return None;
        }
        let page = ui::tokens::page(p.mode);
        Some(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.))
                .children(date.map(|(date, late)| {
                    let ink = if late { page.bad_fg } else { page.mu };
                    div().text_color(ink).child(date)
                }))
                .when(ticked, |end| {
                    end.child(ui::icon(Icon::Check, 14., p.accent))
                }),
        )
    }

    /// The face before a person's name, or the glyph before Invite.
    fn lead(&self, choice: &Choice, p: &theme::Palette) -> Option<gpui_kit::Div> {
        match choice.value {
            Value::Assignee(Some(user)) => {
                let slot = self.faces.get(&user).copied()?;
                Some(ui::avatar(&choice.label, Some(slot), 22., p))
            }
            Value::Invite => {
                let icon = ui::icon(Icon::UserPlus, 14., p.text_muted);
                Some(div().w(px(22.)).flex().justify_center().child(icon))
            }
            Value::OpenPlan(kind) => {
                let icon = match kind {
                    MilestoneKind::Goal => Icon::Flag,
                    MilestoneKind::Release => Icon::Release,
                };
                Some(div().child(ui::icon(icon, 14., p.text_muted)))
            }
            _ => None,
        }
    }

    /// Whether typing is the only way to answer and nothing usable is typed yet: the hint says
    /// what to do, and there is nothing to match.
    fn only_hint(&self) -> bool {
        self.typed.is_some() && self.choices.is_empty() && self.offer.is_none()
    }

    /// What may be typed, while the query offers nothing.
    fn hint_row(&self, p: &theme::Palette) -> Option<gpui_kit::Div> {
        let typed = self.typed.as_ref().filter(|_| self.offer.is_none())?;
        Some(
            div()
                .px_3()
                .py_2()
                .when(!self.only_hint(), |hint| {
                    hint.border_t_1().border_color(p.border)
                })
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child(typed.hint),
        )
    }

    /// Buttons for the pickers that take typed text or stay open: Cancel, and the one thing
    /// Enter would do. Mouse users need no key; the keyboard order is unchanged.
    fn footer(&self, p: &theme::Palette, cx: &mut Context<Self>) -> Option<gpui_kit::Div> {
        let confirm = if self.checked.is_some() {
            ui::text_button("picker-confirm", "Done")
                .on_click(|_, window, cx| window.dispatch_action(Box::new(super::Dismiss), cx))
        } else if self.saves() && self.offer.is_none() {
            ui::text_button("picker-confirm", "Done").on_click(cx.listener(
                |this, _, window, cx| {
                    if this.take_typed_time(window, cx) {
                        window.dispatch_action(Box::new(super::Dismiss), cx);
                    }
                },
            ))
        } else {
            self.typed.as_ref()?;
            let label = self.offer.clone().unwrap_or_else(|| "Confirm".into());
            ui::text_button("picker-confirm", label)
                .disabled(self.offer.is_none())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.answer(cx);
                }))
        };
        Some(
            div()
                .p_2()
                .border_t_1()
                .border_color(p.border)
                .flex()
                .justify_end()
                .gap_2()
                .children((!self.saves()).then(|| {
                    ui::text_button("picker-cancel", "Cancel")
                        .debug_selector(|| "picker-cancel".to_owned())
                        .outline()
                        .small()
                        .tab_stop(self.alone())
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(super::Dismiss), cx);
                        })
                }))
                .child(
                    confirm
                        .debug_selector(|| "picker-confirm".to_owned())
                        .primary()
                        .small()
                        .tab_stop(self.alone())
                        .max_w(px(220.)),
                ),
        )
    }

    /// The typed-text option below the matches, when the query offers one.
    fn offer_row(
        &self,
        p: &theme::Palette,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Stateful<gpui_kit::Div>> {
        let p = *p;
        self.offer.clone().map(|label| {
            let selected = self.active == self.shown.len();
            div()
                .id("typed")
                .role(Role::ListBoxOption)
                .aria_label(label.clone())
                .aria_selected(selected)
                .h(px(32.))
                .mx_1()
                .px_2()
                .flex()
                .items_center()
                .rounded(px(7.))
                .text_color(p.accent_text)
                .when(selected, |option| option.bg(p.active))
                .relative()
                .when(!selected, |option| {
                    option.child(ui::hover_fill(
                        "typed-fill",
                        7.,
                        p.hover.opacity(0.),
                        p.hover,
                    ))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.answer(cx);
                }))
                .child(label)
        })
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
