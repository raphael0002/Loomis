//! The view bar under a project's header: active filters as chips, Filter (F), Group, Order,
//! Save view and Delete view, and how many issues X has picked. A saved view is a named filter,
//! grouping, order and layout that syncs to the owner's other devices.
use std::collections::HashMap;

use crate::scale::px;
use domain::{
    DomainError, Facets, Filter, Grouping, MembershipStatus, Order, VIEW_NAME_MAX, VIEWS_MAX,
    ViewId, priority_rank, view_name,
};
use gpui_kit::{
    Div, Entity, FocusHandle, Role, SharedString, Stateful, Subscription, Toggled, Window,
    assets::IconName,
    component::{
        input::{Input, InputEvent, InputState},
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    svg,
};
use protocol::{IssueRow, Op};
use uuid::Uuid;

use super::{
    Workspace,
    panel::{Aim, PRIORITIES, TYPES, priority_label, type_label},
    picker::{Choice, Picker, Value},
    sidebar::control,
};
use crate::theme;

/// What the list and board show of the selected project.
#[derive(Default)]
pub(super) struct ViewState {
    pub(super) filter: Filter,
    pub(super) grouping: Grouping,
    /// Group by milestone instead of `grouping` (UX-06 D13). Not part of saved views.
    pub(super) by_milestone: bool,
    pub(super) order: Order,
    /// The saved view these settings came from.
    pub(super) saved: Option<ViewId>,
    /// Archived issues show too. Not part of saved views.
    pub(super) archived: bool,
    /// Bumped on every change, so the list and board know to rebuild.
    pub(super) rev: u64,
}

pub(super) fn facets(issue: &IssueRow) -> Facets {
    Facets {
        state: issue.state,
        priority: issue.priority,
        assignee: issue.assignee,
        issue_type: issue.issue_type,
    }
}

pub(super) struct Bar {
    filter: FocusHandle,
    clear: FocusHandle,
    group: FocusHandle,
    order: FocusHandle,
    save: FocusHandle,
    delete: FocusHandle,
    archived: FocusHandle,
    chips: HashMap<Value, FocusHandle>,
    /// The name field while a new view is being saved.
    naming: Option<(Entity<InputState>, Subscription)>,
}

impl Bar {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        Self {
            filter: cx.focus_handle().tab_stop(true),
            clear: cx.focus_handle().tab_stop(true),
            group: cx.focus_handle().tab_stop(true),
            order: cx.focus_handle().tab_stop(true),
            save: cx.focus_handle().tab_stop(true),
            delete: cx.focus_handle().tab_stop(true),
            archived: cx.focus_handle().tab_stop(true),
            chips: HashMap::new(),
            naming: None,
        }
    }

    /// True if the name field was open.
    pub(super) fn close_naming(&mut self) -> bool {
        self.naming.take().is_some()
    }
}

fn toggle<T: PartialEq>(options: &mut Vec<T>, value: T) {
    match options.iter().position(|option| *option == value) {
        Some(at) => {
            options.remove(at);
        }
        None => options.push(value),
    }
}

const fn grouping_label(grouping: Grouping) -> &'static str {
    match grouping {
        Grouping::Status => "Status",
        Grouping::Assignee => "Assignee",
        Grouping::Priority => "Priority",
        Grouping::None => "No grouping",
    }
}

const fn order_label(order: Order) -> &'static str {
    match order {
        Order::Manual => "Manual",
        Order::Priority => "Priority",
        Order::Newest => "Newest",
    }
}

fn choice(label: impl Into<SharedString>, value: Value, detail: Option<&'static str>) -> Choice {
    Choice {
        label: label.into(),
        value,
        icon: None,
        detail,
    }
}

impl Workspace {
    fn change_view(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut ViewState)) {
        change(&mut self.view);
        self.view.rev += 1;
        cx.notify();
    }

    /// Back to every issue, grouped by status, in manual order (another project was opened).
    pub(super) fn reset_view(&mut self) {
        let rev = self.view.rev + 1;
        self.view = ViewState {
            rev,
            ..ViewState::default()
        };
        self.list.chosen.clear();
        self.bar.naming = None;
    }

    pub(super) fn toggle_filter(&mut self, value: Value, cx: &mut Context<Self>) {
        self.change_view(cx, |view| match value {
            Value::State(state) => toggle(&mut view.filter.states, state),
            Value::Priority(priority) => toggle(&mut view.filter.priorities, priority),
            Value::Assignee(user) => toggle(&mut view.filter.assignees, user),
            Value::Type(kind) => toggle(&mut view.filter.types, kind),
            Value::Grouping(_)
            | Value::Order(_)
            | Value::Role(_)
            | Value::ProjectRole(_)
            | Value::Reaction(_)
            | Value::Label(_)
            | Value::Parent(_)
            | Value::Milestone(_)
            | Value::Cycle(_)
            | Value::Due(_)
            | Value::Estimate(_)
            | Value::Minutes(_)
            | Value::RemoveEntry
            | Value::ClearBudget
            | Value::Zone(_)
            | Value::Billing(_)
            | Value::Template(_)
            | Value::NewIssue => {}
        });
    }

    pub(super) fn set_arrangement(&mut self, value: Value, cx: &mut Context<Self>) {
        self.change_view(cx, |view| match value {
            Value::Grouping(grouping) => {
                view.grouping = grouping;
                view.by_milestone = false;
            }
            // The grouping picker offers milestones as "no milestone".
            Value::Milestone(_) => view.by_milestone = true,
            Value::Order(order) => view.order = order,
            Value::State(_)
            | Value::Priority(_)
            | Value::Assignee(_)
            | Value::Type(_)
            | Value::Role(_)
            | Value::ProjectRole(_)
            | Value::Reaction(_)
            | Value::Label(_)
            | Value::Parent(_)
            | Value::Cycle(_)
            | Value::Due(_)
            | Value::Estimate(_)
            | Value::Minutes(_)
            | Value::RemoveEntry
            | Value::ClearBudget
            | Value::Zone(_)
            | Value::Billing(_)
            | Value::Template(_)
            | Value::NewIssue => {}
        });
    }

    /// Shift+F.
    pub(super) fn clear_filters(&mut self, cx: &mut Context<Self>) {
        if !self.view.filter.is_empty() {
            self.change_view(cx, |view| view.filter = Filter::default());
        }
    }

    /// F: every status, priority, assignee and type of the project; Enter toggles one.
    pub(super) fn open_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        let model = self.engine.model();
        let mut states: Vec<_> = model.states().filter(|s| s.project == project).collect();
        states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        let mut choices: Vec<Choice> = states
            .iter()
            .map(|state| Choice {
                icon: Some(state.category),
                ..choice(state.name.clone(), Value::State(state.id), Some("Status"))
            })
            .collect();
        let mut priorities = PRIORITIES;
        priorities.sort_by_key(|p| priority_rank(*p));
        choices.extend(priorities.map(|priority| {
            choice(
                priority_label(priority),
                Value::Priority(priority),
                Some("Priority"),
            )
        }));
        choices.push(choice(
            "No assignee",
            Value::Assignee(None),
            Some("Assignee"),
        ));
        // Former members stay offered while the filter still names them.
        let mut members: Vec<_> = model
            .members()
            .filter(|m| {
                m.status == MembershipStatus::Active
                    || self.view.filter.assignees.contains(&Some(m.user))
            })
            .collect();
        members.sort_by(|a, b| a.name.cmp(&b.name));
        choices.extend(members.iter().map(|member| {
            choice(
                member.name.clone(),
                Value::Assignee(Some(member.user)),
                Some("Assignee"),
            )
        }));
        choices.extend(TYPES.map(|kind| choice(type_label(kind), Value::Type(kind), Some("Type"))));
        drop(model);
        let filter = &self.view.filter;
        let checked: Vec<Value> = filter
            .states
            .iter()
            .map(|s| Value::State(*s))
            .chain(filter.priorities.iter().map(|p| Value::Priority(*p)))
            .chain(filter.assignees.iter().map(|a| Value::Assignee(*a)))
            .chain(filter.types.iter().map(|t| Value::Type(*t)))
            .collect();
        let current = choices[0].value;
        self.show_picker(Aim::Filter, window, cx, |window, cx| {
            Picker::new("Filter", choices, current, window, cx).multi(checked)
        });
    }

    pub(super) fn open_grouping(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut choices: Vec<Choice> = [
            Grouping::Status,
            Grouping::Assignee,
            Grouping::Priority,
            Grouping::None,
        ]
        .map(|g| choice(grouping_label(g), Value::Grouping(g), None))
        .into();
        choices.insert(1, choice("Milestone", Value::Milestone(None), None));
        let current = if self.view.by_milestone {
            Value::Milestone(None)
        } else {
            Value::Grouping(self.view.grouping)
        };
        self.show_picker(Aim::Grouping, window, cx, |window, cx| {
            Picker::new("Group by", choices, current, window, cx)
        });
    }

    pub(super) fn open_order(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choices = [Order::Manual, Order::Priority, Order::Newest]
            .map(|o| choice(order_label(o), Value::Order(o), None))
            .into();
        let current = Value::Order(self.view.order);
        self.show_picker(Aim::Order, window, cx, |window, cx| {
            Picker::new("Order by", choices, current, window, cx)
        });
    }

    /// The open saved view while it still exists: a refused save or a delete elsewhere ends it.
    pub(super) fn open_view(&self) -> Option<(ViewId, String)> {
        let id = self.view.saved?;
        let model = self.engine.model();
        model
            .view(id)
            .filter(|view| !view.archived)
            .map(|view| (id, view.name.clone()))
    }

    /// Updates the open saved view, or asks for a name for a new one.
    pub(super) fn save_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        if !self.can_write(cx) {
            return;
        }
        if let Some((id, name)) = self.open_view() {
            let op = self.save_op(id, project, name.clone());
            if self.edit(vec![op], cx).is_some() {
                self.show_toast(self.saved_text("Updated", &name), cx);
            }
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("View name"));
        input.update(cx, |input, cx| input.focus(window, cx));
        let events = cx.subscribe_in(&input, window, Self::name_entered);
        self.bar.naming = Some((input, events));
        cx.notify();
    }

    /// "Saved view “name”.", and that milestone grouping stays behind (UX-06 D13).
    fn saved_text(&self, verb: &str, name: &str) -> String {
        let text = format!("{verb} view “{name}”.");
        if !self.view.by_milestone {
            return text;
        }
        let kept = grouping_label(self.view.grouping);
        format!("{text} Milestone grouping is not saved; it opens as Group: {kept}.")
    }

    fn save_op(&self, id: ViewId, project: domain::ProjectId, name: String) -> Op {
        Op::SaveView {
            id,
            project,
            name,
            filter: self.view.filter.clone(),
            grouping: self.view.grouping,
            order: self.view.order,
            layout: self.layout,
        }
    }

    fn name_entered(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let InputEvent::PressEnter { .. } = event else {
            return;
        };
        let Some(project) = self.selected else {
            return;
        };
        let typed = input.read(cx).value().to_string();
        let name = match view_name(&typed) {
            Ok(name) => name.to_owned(),
            Err(DomainError::ViewNameTooLong) => {
                return self.show_toast(
                    format!("View names can be up to {VIEW_NAME_MAX} characters."),
                    cx,
                );
            }
            Err(_) => return self.show_toast("Give the view a name first.", cx),
        };
        if self.engine.model().views_full(project) {
            return self.show_toast(views_full_text(), cx);
        }
        let id = ViewId::from_uuid(Uuid::now_v7());
        let op = self.save_op(id, project, name.clone());
        if self.can_write(cx) && self.mutate(op, cx) {
            self.bar.naming = None;
            self.change_view(cx, |view| view.saved = Some(id));
            self.focus.focus(window, cx);
            self.show_toast(self.saved_text("Saved", &name), cx);
        }
    }

    /// Shows a saved view: its filter, grouping, order and layout.
    pub(super) fn open_saved_view(
        &mut self,
        id: ViewId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(saved) = self.engine.model().view(id).cloned() else {
            return;
        };
        self.select_project(saved.project, window, cx);
        self.list.chosen.clear();
        self.change_view(cx, |view| {
            view.filter = saved.filter;
            view.grouping = saved.grouping;
            view.by_milestone = false;
            view.order = saved.order;
            view.saved = Some(id);
        });
        self.set_layout(saved.layout, window, cx);
    }

    /// Deletes the open saved view; Ctrl+Z brings it back.
    pub(super) fn delete_view(&mut self, cx: &mut Context<Self>) {
        let Some((id, name)) = self.open_view() else {
            return;
        };
        let op = Op::ArchiveView { id, archived: true };
        if let Some(step) = self.edit(vec![op], cx) {
            self.change_view(cx, |view| view.saved = None);
            self.show_undo(format!("Deleted view “{name}”."), step, cx);
        }
    }

    /// X: picks the selected row, or puts it back.
    pub(super) fn toggle_chosen(&mut self, cx: &mut Context<Self>) {
        if self.layout == domain::Layout::List {
            self.list.toggle_chosen();
            cx.notify();
        }
    }
}

/// A rarely used bar action as its icon alone; its name is its tooltip and accessible label.
fn quiet(
    id: &'static str,
    label: impl Into<SharedString>,
    icon: IconName,
    focus: &FocusHandle,
    p: &theme::Palette,
) -> Stateful<Div> {
    let label = label.into();
    control(id, Role::Button, label.clone(), focus, p)
        .debug_selector(move || id.to_owned())
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
        .child(
            svg()
                .path(icon.path())
                .size(px(15.))
                .text_color(p.text_muted),
        )
}

/// A labelled bar button with an icon.
fn button(
    id: &'static str,
    label: impl Into<SharedString>,
    icon: IconName,
    focus: &FocusHandle,
    p: &theme::Palette,
) -> Stateful<Div> {
    let label = label.into();
    control(id, Role::Button, label.clone(), focus, p)
        .debug_selector(move || id.to_owned())
        .px_2()
        .py_1()
        .flex()
        .items_center()
        .gap_1()
        .text_color(p.text_muted)
        .child(
            svg()
                .path(icon.path())
                .size(px(14.))
                .text_color(p.text_muted),
        )
        .child(label)
}

/// Shows or hides archived issues; pressed while they show.
fn archived_toggle(
    shown: bool,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let label = if shown {
        "Hide archived"
    } else {
        "Show archived"
    };
    quiet("archived", label, IconName::Archive, focus, p)
        .aria_keyshortcuts("Alt+A")
        .aria_toggled(if shown { Toggled::True } else { Toggled::False })
        .when(shown, |toggle| toggle.bg(p.raised).text_color(p.text))
        .on_click(cx.listener(|this, _, _, cx| this.toggle_show_archived(cx)))
}

/// The filter's options as chip labels, in facet order.
fn chips(this: &Workspace) -> Vec<(Value, SharedString)> {
    let model = this.engine.model();
    let filter = &this.view.filter;
    let state = |id| {
        model
            .states()
            .find(|s| s.id == id)
            .map_or_else(|| "Removed status".into(), |s| s.name.clone())
    };
    let member = |user| {
        model
            .members()
            .find(|m| m.user == user)
            .map_or_else(|| "Former member".into(), |m| m.name.clone())
    };
    filter
        .states
        .iter()
        .map(|s| (Value::State(*s), state(*s)))
        .chain(
            filter
                .priorities
                .iter()
                .map(|p| (Value::Priority(*p), priority_label(*p).to_owned())),
        )
        .chain(filter.assignees.iter().map(|a| {
            let name = a.map_or_else(|| "No assignee".to_owned(), member);
            (Value::Assignee(*a), name)
        }))
        .chain(
            filter
                .types
                .iter()
                .map(|t| (Value::Type(*t), type_label(*t).to_owned())),
        )
        .map(|(value, label)| (value, label.into()))
        .collect()
}

pub(super) fn render(
    this: &mut Workspace,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let p = theme::palette(cx);
    let chip_buttons = chip_buttons(this, &p, cx);
    let filtered = !this.view.filter.is_empty();
    let chosen = this.list.chosen.len();
    let saved = this.open_view().map(|(_, name)| name);
    let bar = &this.bar;
    div().flex().flex_col().child(
        div()
            .id("view-bar")
            .role(Role::Toolbar)
            .aria_label(saved.map_or_else(|| "View".to_owned(), |name| format!("View {name}")))
            .min_h(px(36.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(chip_buttons)
            .child(
                button("filter", "Filter", IconName::ListFilter, &bar.filter, &p)
                    .aria_keyshortcuts("F")
                    .on_click(cx.listener(|this, _, window, cx| this.open_filter(window, cx))),
            )
            .when(filtered, |row| {
                row.child(
                    button(
                        "clear-filters",
                        "Clear filters",
                        IconName::X,
                        &bar.clear,
                        &p,
                    )
                    .aria_keyshortcuts("Shift+F")
                    .on_click(cx.listener(|this, _, _, cx| this.clear_filters(cx))),
                )
            })
            .child(div().flex_1())
            .when(chosen > 0, |row| {
                let text = format!("{chosen} selected · S, P or A changes them · Esc clears");
                row.child(
                    div()
                        .id("chosen")
                        .role(Role::Status)
                        .aria_label(text.clone())
                        .text_color(p.text)
                        .child(text),
                )
            })
            .child(arrangement(this, &p, cx)),
    )
}

/// While a view is being named: its input, full width under the header.
pub(super) fn naming(this: &Workspace) -> Option<Div> {
    let input = this.bar.naming.as_ref().map(|(input, _)| input.clone())?;
    Some(
        div()
            .px(px(28.))
            .pb(px(12.))
            .child(Input::new(&input).aria_label("View name")),
    )
}

/// One button per active filter option; a click removes it.
fn chip_buttons(
    this: &mut Workspace,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Vec<Stateful<Div>> {
    let p = *p;
    let chips = chips(this);
    this.bar
        .chips
        .retain(|value, _| chips.iter().any(|(chip, _)| chip == value));
    chips
        .into_iter()
        .enumerate()
        .map(|(at, (value, label))| {
            let focus = this
                .bar
                .chips
                .entry(value)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            control(
                ("chip", at),
                Role::Button,
                format!("Remove filter {label}"),
                &focus,
                &p,
            )
            .px_2()
            .py_0p5()
            .flex()
            .items_center()
            .gap_1()
            .bg(p.raised)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_filter(value, cx)))
            .child(label)
            .child(
                svg()
                    .path(IconName::X.path())
                    .size(px(12.))
                    .text_color(p.text_muted),
            )
        })
        .collect()
}

/// Group, Order, Save or Update view, and Delete view.
fn arrangement(
    this: &Workspace,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let p = *p;
    let bar = &this.bar;
    let open = this.open_view().is_some();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            button(
                "group",
                format!(
                    "Group: {}",
                    if this.view.by_milestone {
                        "Milestone"
                    } else {
                        grouping_label(this.view.grouping)
                    }
                ),
                IconName::Layers,
                &bar.group,
                &p,
            )
            .on_click(cx.listener(|this, _, window, cx| this.open_grouping(window, cx))),
        )
        .child(
            button(
                "order",
                format!("Order: {}", order_label(this.view.order)),
                IconName::ArrowUpDown,
                &bar.order,
                &p,
            )
            .on_click(cx.listener(|this, _, window, cx| this.open_order(window, cx))),
        )
        .child(archived_toggle(this.view.archived, &bar.archived, &p, cx))
        .child(
            quiet(
                "save-view",
                if open { "Update view" } else { "Save view" },
                IconName::Bookmark,
                &bar.save,
                &p,
            )
            .on_click(cx.listener(|this, _, window, cx| this.save_view(window, cx))),
        )
        .when(open, |row| {
            row.child(
                quiet(
                    "delete-view",
                    "Delete view",
                    IconName::Trash,
                    &bar.delete,
                    &p,
                )
                .on_click(cx.listener(|this, _, _, cx| this.delete_view(cx))),
            )
        })
}

/// Why one more saved view is refused, and the way out.
pub(super) fn views_full_text() -> String {
    format!("You keep {VIEWS_MAX} saved views in this project, the most allowed. Delete one first.")
}
