//! The project toolbar's tail: how many issues X has picked, Search tasks and Filter (F). Group,
//! order, archived issues and saved views are Ctrl+K commands (UX-06 D7). A saved view is a named filter,
//! grouping, order and layout that syncs to the owner's other devices.
use crate::scale::px;
use domain::{
    DomainError, Facets, Filter, Grouping, MembershipStatus, Order, UserId, VIEW_NAME_MAX,
    VIEWS_MAX, ViewId, priority_rank, view_name,
};
use gpui_kit::{
    Anchor, BoxShadow, ClickEvent, Div, Entity, FocusHandle, FontWeight, MouseDownEvent, Pixels,
    Point, Role, SharedString, Stateful, Subscription, Toggled, Window, anchored,
    assets::IconName,
    component::{
        button::Button,
        input::{Input, InputEvent, InputState},
    },
    deferred, div,
    prelude::*,
    svg,
};
use protocol::{IssueRow, Op};
use uuid::Uuid;

use super::{
    NextIssue, PreviousIssue, Workspace, list,
    panel::{Aim, PRIORITIES, TYPES, priority_label, type_label},
    picker::{Choice, Picker, Value},
    project_header,
};
use crate::{
    spots, theme,
    ui::{self, tokens},
};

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
    /// The toolbar's "Search tasks" text. Not part of saved views.
    pub(super) query: String,
    /// Archived issues show too. Not part of saved views.
    pub(super) archived: bool,
    /// Bumped on every change, so the list and board know to rebuild.
    pub(super) rev: u64,
}

/// Whether `issue` (in the project keyed `key`) matches `query`, already trimmed and lower
/// case: its title or its key, such as "web-12", contains it. An empty query matches all.
pub(super) fn matches_query(query: &str, key: &str, issue: &IssueRow) -> bool {
    query.is_empty()
        || issue.title.to_lowercase().contains(query)
        || format!("{key}-{}", issue.number)
            .to_lowercase()
            .contains(query)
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
    /// The Filter button's assignee menu while open: its people in join order.
    menu: Option<Vec<MenuRow>>,
    /// Where the press that closed the menu from outside went down: a press on the Filter
    /// button itself then must not open it again.
    closed_at: Option<Point<Pixels>>,
    /// The toolbar's Search tasks field, from its first show.
    search: Option<(Entity<InputState>, Subscription)>,
    /// The name field while a new view is being saved.
    naming: Option<(Entity<InputState>, Subscription)>,
}

impl Bar {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        Self {
            filter: cx.focus_handle().tab_stop(true),
            menu: None,
            closed_at: None,
            search: None,
            naming: None,
        }
    }

    /// Whether the toolbar's search field has focus.
    pub(super) fn search_focused(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.search.as_ref().is_some_and(|(search, _)| {
            gpui_kit::Focusable::focus_handle(search.read(cx), cx).is_focused(window)
        })
    }

    /// True if the name field was open.
    pub(super) fn close_naming(&mut self) -> bool {
        self.naming.take().is_some()
    }

    pub(super) fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    /// Drops the assignee menu without moving focus: another overlay or screen takes over.
    pub(super) fn drop_menu(&mut self) {
        self.menu = None;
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
        self.bar.search = None;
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
                icon: Some(theme::StatusLook::of(state)),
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
        // A saved view opens as saved: no search left over from before.
        self.bar.search = None;
        self.change_view(cx, |view| {
            view.filter = saved.filter;
            view.grouping = saved.grouping;
            view.by_milestone = false;
            view.query.clear();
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
        if self.list_keys() {
            self.list.toggle_chosen();
            cx.notify();
        }
    }

    /// Ctrl+A: picks every task the view shows, or clears the pick when all are picked, as the
    /// head's check box does.
    pub(super) fn choose_all(&mut self, cx: &mut Context<Self>) {
        if self.list_keys() {
            self.list.choose_all();
            cx.notify();
        }
    }

    /// Z: folds every group, or opens them all when none is open, as the chevrons do. A
    /// folded row's focus goes to the page, so keys keep working.
    pub(super) fn fold_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.list_keys() {
            return;
        }
        match self.list.fold_all() {
            Some(true) => self.focus.focus(window, cx),
            Some(false) => {}
            None => return,
        }
        cx.notify();
    }

    /// The list's keys act only while the list itself shows, not under another page.
    fn list_keys(&self) -> bool {
        self.layout == domain::Layout::List && !self.screen_open()
    }
}

/// How many filter options are on: the "Filter · N" count.
fn filter_count(filter: &Filter) -> usize {
    filter.states.len() + filter.priorities.len() + filter.assignees.len() + filter.types.len()
}

impl Workspace {
    /// The toolbar's search field, made on first show and again after a project switch so it
    /// starts empty; typing narrows the list and board at once.
    pub(super) fn ensure_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bar.search.is_some() {
            return;
        }
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search tasks"));
        let events = cx.subscribe_in(&search, window, |this, search, event, _, cx| {
            if let InputEvent::Change = event {
                let query = search.read(cx).value().to_string();
                this.change_view(cx, |view| view.query = query);
            }
        });
        self.bar.search = Some((search, events));
    }
}

/// The toolbar after the tabs (`Main.dc.html:89-104`): how many issues X has picked, Search
/// tasks and Filter. Group, order, archived issues and saved views live in Ctrl+K (UX-06 D7).
pub(super) fn render(
    this: &mut Workspace,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let on = filter_count(&this.view.filter);
    let saved = this.open_view().map(|(_, name)| name);
    let search = this.bar.search.as_ref().map(|(search, _)| search.clone());
    let label = if on == 0 {
        "Filter".to_owned()
    } else {
        format!("Filter · {on}")
    };
    let menu = this.bar.menu.clone().map(|rows| {
        rows.into_iter()
            .map(|row| {
                let on = this.view.filter.assignees.contains(&Some(row.user));
                (row, on)
            })
            .collect::<Vec<_>>()
    });
    let filter = Button::new("filter")
        .debug_selector(|| "filter".to_owned())
        .outline()
        .accessibility_label(label.clone())
        .track_focus(&this.bar.filter)
        .flex_none()
        .h(px(36.))
        .px(px(12.))
        .gap(px(7.))
        .rounded(px(10.))
        .border_color(page.b2)
        .bg(if on == 0 { page.card } else { page.seg })
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.tx)
        .aria_expanded(this.bar.menu.is_some())
        .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
            let closed = this.bar.closed_at.take();
            if let ClickEvent::Mouse(click) = event
                && closed == Some(click.down.position)
            {
                return;
            }
            this.toggle_filter_menu(window, cx);
        }))
        .child(
            svg()
                .path(IconName::ListFilter.path())
                .size(px(15.))
                .text_color(page.tx),
        )
        .child(ui::words(label))
        .child(
            svg()
                .path(IconName::ChevronDown.path())
                .size(px(12.))
                .text_color(page.tx)
                .opacity(0.6),
        );
    div()
        .id("view-bar")
        .role(Role::Toolbar)
        .aria_label(saved.map_or_else(|| "View".to_owned(), |name| format!("View {name}")))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(10.))
        .children(search.map(|search| {
            div().debug_selector(|| "search-tasks".to_owned()).child(
                // Kit's own `h` sizes multi-line inputs only; the box takes its height from `Styled`.
                Styled::h(Input::new(&search), px(36.))
                    .aria_label("Search tasks")
                    .prefix(
                        svg()
                            .path(IconName::Search.path())
                            .size(px(15.))
                            .text_color(page.mu),
                    )
                    .w(px(240.))
                    .px(px(12.))
                    .gap(px(8.))
                    .rounded(px(10.))
                    .border_color(page.b2)
                    .bg(page.card)
                    .text_color(page.tx)
                    .text_size(px(13.)),
            )
        }))
        .child(
            div()
                .relative()
                .flex_none()
                .child(spots::name("filter"))
                .child(filter)
                .children(menu.map(|rows| filter_menu(rows, &p, cx))),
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

/// Why one more saved view is refused, and the way out.
pub(super) fn views_full_text() -> String {
    format!("You keep {VIEWS_MAX} saved views in this project, the most allowed. Delete one first.")
}

impl Workspace {
    /// The Filter button: the design's assignee menu opens, or closes when open
    /// (`Main.dc.html:96-102`). Focus goes to its first row. F still opens the full filter picker.
    pub(super) fn toggle_filter_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bar.menu.is_some() {
            return self.close_filter_menu(window, cx);
        }
        let rows: Vec<MenuRow> = {
            let model = self.engine.model();
            let slots = project_header::avatar_slots(&model);
            // Former members stay while the filter still names them, so they can be unticked.
            let mut people: Vec<_> = model
                .members()
                .filter(|m| {
                    m.status == MembershipStatus::Active
                        || self.view.filter.assignees.contains(&Some(m.user))
                })
                .map(|m| {
                    let slot = slots.get(&m.user).copied().unwrap_or(0);
                    (slot, m.user, SharedString::from(m.name.clone()))
                })
                .collect();
            people.sort_unstable_by_key(|(slot, user, _)| (*slot, *user));
            people
                .into_iter()
                .map(|(slot, user, name)| MenuRow {
                    user,
                    name,
                    slot,
                    focus: cx.focus_handle().tab_stop(true),
                })
                .collect()
        };
        let Some(first) = rows.first() else {
            // Nobody to list: the full filter still has status, priority and type.
            return self.open_filter(window, cx);
        };
        first.focus.focus(window, cx);
        self.bar.closed_at = None;
        self.bar.menu = Some(rows);
        cx.notify();
    }

    /// Closes the assignee menu, focus back on the Filter button (Esc, a press outside it).
    pub(super) fn close_filter_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bar.menu.take().is_some() {
            self.bar.filter.focus(window, cx);
            cx.notify();
        }
    }

    /// Down and Up (or J and K) walk the menu's rows, round the ends.
    fn step_filter_menu(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rows) = &self.bar.menu else {
            return;
        };
        let count = rows.len();
        if count == 0 {
            return;
        }
        let next = match rows.iter().position(|row| row.focus.is_focused(window)) {
            None => 0,
            Some(at) if forward => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
        };
        rows[next].focus.focus(window, cx);
    }
}

/// One person in the Filter menu.
#[derive(Clone)]
pub(super) struct MenuRow {
    user: UserId,
    name: SharedString,
    slot: usize,
    focus: FocusHandle,
}

/// One check row of the Filter menu: avatar, name, tick (`Main.dc.html:100`).
fn menu_row(
    at: usize,
    (row, on): (MenuRow, bool),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let user = row.user;
    let first = row
        .name
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let (fill, ink) = tokens::avatar(row.slot, p.mode);
    let ticked = if on { Toggled::True } else { Toggled::False };
    div()
        .id(("filter-person", at))
        .debug_selector(move || format!("filter-{first}"))
        .role(Role::MenuItemCheckBox)
        .aria_label(row.name.clone())
        .aria_toggled(ticked)
        .track_focus(&row.focus)
        .w_full()
        .h(px(34.))
        .flex()
        .items_center()
        .gap(px(9.))
        .px(px(8.))
        .rounded(px(8.))
        .text_size(px(13.))
        .text_color(page.tx)
        .cursor_pointer()
        .hover(|row| row.bg(page.hov))
        .focus(|row| row.bg(page.hov))
        .child(
            ui::avatar(&row.name, 22., false, p)
                .bg(fill)
                .text_color(ink)
                .text_size(px(9.5))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(div().flex_1().child(row.name))
        .child(list::tick_box(ticked, &page))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_filter(Value::Assignee(Some(user)), cx);
        }))
}

/// The Filter button's menu: who the list may narrow to, each a check row (`Main.dc.html:98-101`).
/// A press outside closes it; Esc does too, through the workspace's Dismiss.
fn filter_menu(
    rows: Vec<(MenuRow, bool)>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let page = tokens::page(p.mode);
    let rows = rows
        .into_iter()
        .enumerate()
        .map(|(at, row)| menu_row(at, row, p, cx))
        .collect::<Vec<_>>();
    let menu = div()
        .id("filter-menu")
        .role(Role::Menu)
        .aria_label("Filter by assignee")
        .occlude()
        .w(px(220.))
        .p(px(6.))
        .rounded(px(12.))
        .bg(page.card)
        .border_1()
        .border_color(page.b2)
        .shadow(vec![
            BoxShadow::new(px(0.), px(16.), page.pop_sh.into()).blur_radius(px(40.)),
        ])
        .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, window, cx| {
            this.bar.closed_at = Some(event.position);
            this.close_filter_menu(window, cx);
        }))
        .on_action(cx.listener(|this, _: &NextIssue, window, cx| {
            this.step_filter_menu(true, window, cx);
        }))
        .on_action(cx.listener(|this, _: &PreviousIssue, window, cx| {
            this.step_filter_menu(false, window, cx);
        }))
        .child(
            div()
                .px(px(8.))
                .py(px(6.))
                .text_size(px(12.))
                .text_color(page.mu)
                .child("Assignee"),
        )
        .children(rows);
    // The button is 36 px; the menu sits 6 px under it (`top: calc(100% + 6px)`).
    div().absolute().right_0().top(px(42.)).child(deferred(
        anchored()
            .anchor(Anchor::TopRight)
            .snap_to_window_with_margin(px(8.))
            .child(menu),
    ))
}
