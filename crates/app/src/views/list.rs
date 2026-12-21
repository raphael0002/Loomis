//! Issue list: the selected project's issues in 32 px rows, filtered, grouped and ordered by
//! the current view, plus an inline input for new issues.
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use crate::scale::px;
use client::Engine;
use domain::{
    Grouping, IssueId, MembershipStatus, MilestoneId, Priority, ProjectId, Ranked, StatusCategory,
    UserId, WorkflowStateId, priority_rank,
};
use gpui_kit::{
    AnyElement, Div, ElementId, FocusHandle, MouseButton, Role, ScrollStrategy, SharedString,
    Stateful, Toggled, UniformListScrollHandle, Window,
    component::menu::{ContextMenu, ContextMenuExt, PopupMenu},
    div,
    prelude::*,
    uniform_list,
};
use protocol::{IssueRow, StateRow};

use super::{
    ArchiveIssue, CopyBranch, Layout, PickAssignee, PickDue, PickLabels, PickPriority, PickStatus,
    TogglePin, ToggleTimer, Workspace, board,
    panel::{PRIORITIES, Property, priority_label},
    planning, project_header,
    sidebar::control,
    view_bar::{self, ViewState, facets},
};
use crate::{theme, ui};

const ROW: f32 = 32.;

#[derive(Clone)]
enum Entry {
    /// A group's heading; status groups show the status icon.
    Group {
        name: SharedString,
        icon: Option<theme::StatusLook>,
        count: usize,
    },
    Issue {
        id: IssueId,
        label: SharedString,
        number: SharedString,
        title: SharedString,
        category: Option<theme::StatusLook>,
        priority: Priority,
        /// (initials, name)
        assignee: Option<(SharedString, SharedString)>,
        /// "Jan 15", and whether it is overdue.
        due: Option<(SharedString, bool)>,
        archived: bool,
    },
}

/// Which group an issue falls in.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum GroupKey {
    State(WorkflowStateId),
    Priority(Priority),
    Assignee(Option<UserId>),
    Milestone(Option<MilestoneId>),
    All,
}

/// A group's name and, for status groups, its icon; `None` when the list is not grouped.
type Header = Option<(SharedString, Option<theme::StatusLook>)>;

/// Groups in display order, each with its heading.
struct Groups {
    headers: Vec<Header>,
    index: HashMap<GroupKey, usize>,
}

fn group_key(view: &ViewState, issue: &IssueRow) -> GroupKey {
    if view.by_milestone {
        return GroupKey::Milestone(issue.milestone);
    }
    match view.grouping {
        Grouping::Status => GroupKey::State(issue.state),
        Grouping::Priority => GroupKey::Priority(issue.priority),
        Grouping::Assignee => GroupKey::Assignee(issue.assignee),
        Grouping::None => GroupKey::All,
    }
}

/// Status groups follow the workflow; priority groups go Urgent to Low, then no priority;
/// assignee groups start with "No assignee", then members by name, then former members.
/// Milestone groups follow the milestones' order, then "No milestone".
fn groups(
    view: &ViewState,
    project: ProjectId,
    states: &[&StateRow],
    model: &client::Model,
) -> Groups {
    let keyed: Vec<(GroupKey, Header)> = if view.by_milestone {
        let mut keyed: Vec<_> = model
            .milestones(project)
            .into_iter()
            .map(|m| {
                (
                    GroupKey::Milestone(Some(m.id)),
                    Some((m.name.clone().into(), None)),
                )
            })
            .collect();
        keyed.push((
            GroupKey::Milestone(None),
            Some(("No milestone".into(), None)),
        ));
        keyed
    } else {
        match view.grouping {
            Grouping::Status => states
                .iter()
                .map(|s| {
                    let header = (s.name.clone().into(), Some(theme::StatusLook::of(s)));
                    (GroupKey::State(s.id), Some(header))
                })
                .collect(),
            Grouping::Priority => {
                let mut order = PRIORITIES;
                order.sort_by_key(|p| priority_rank(*p));
                order
                    .iter()
                    .map(|&p| {
                        (
                            GroupKey::Priority(p),
                            Some((priority_label(p).into(), None)),
                        )
                    })
                    .collect()
            }
            Grouping::Assignee => {
                let mut members: Vec<_> = model.members().collect();
                members.sort_by(|a, b| {
                    (a.status != MembershipStatus::Active, &a.name)
                        .cmp(&(b.status != MembershipStatus::Active, &b.name))
                });
                let mut keyed =
                    vec![(GroupKey::Assignee(None), Some(("No assignee".into(), None)))];
                keyed.extend(members.iter().map(|m| {
                    let name = match m.status {
                        MembershipStatus::Active => m.name.clone(),
                        MembershipStatus::Archived => format!("{} (former member)", m.name),
                    };
                    (GroupKey::Assignee(Some(m.user)), Some((name.into(), None)))
                }));
                keyed
            }
            Grouping::None => vec![(GroupKey::All, None)],
        }
    };
    let index = keyed
        .iter()
        .enumerate()
        .map(|(at, (key, _))| (*key, at))
        .collect();
    Groups {
        headers: keyed.into_iter().map(|(_, header)| header).collect(),
        index,
    }
}

fn ranked(issue: &IssueRow) -> Ranked<'_> {
    Ranked {
        id: issue.id,
        sort_key: &issue.sort_key,
        priority: issue.priority,
        number: issue.number,
    }
}

pub(super) struct IssueList {
    /// (model version, project, view revision) the entries were built for.
    built: Option<(u64, ProjectId, u64)>,
    /// Issues picked with X, in the order they were picked; S, P and A change them all.
    pub(super) chosen: Vec<IssueId>,
    entries: Vec<Entry>,
    target: Option<WorkflowStateId>,
    rows: HashMap<IssueId, FocusHandle>,
    active: Option<IssueId>,
    /// First issue in the list: the Tab stop while none is active.
    first: Option<IssueId>,
    scroll: UniformListScrollHandle,
    pub(super) new_issue: FocusHandle,
}

impl IssueList {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        Self {
            built: None,
            chosen: Vec::new(),
            entries: Vec::new(),
            target: None,
            rows: HashMap::new(),
            active: None,
            first: None,
            scroll: UniformListScrollHandle::new(),
            new_issue: cx.focus_handle().tab_stop(true),
        }
    }

    /// Rebuilds the rows when the model, the project or the view changed since the last frame.
    pub(super) fn refresh(
        &mut self,
        engine: &Engine,
        project: ProjectId,
        key: &str,
        view: &ViewState,
    ) {
        let version = engine.watch().borrow().version;
        if self.built == Some((version, project, view.rev)) {
            return;
        }
        self.built = Some((version, project, view.rev));
        let before = self.active_index();
        let model = engine.model();
        let mut states: Vec<_> = model.states().filter(|s| s.project == project).collect();
        states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        let query = view.query.trim().to_lowercase();
        let all: Vec<_> = model
            .issues()
            // Sub-issues show inside their parent (UX-06 D12).
            .filter(|i| {
                i.project == project
                    && i.parent.is_none()
                    && (view.archived || !i.archived)
                    && !i.triage
            })
            .collect();
        // Filter first: only the shown issues are sorted.
        let mut issues: Vec<_> = all
            .iter()
            .copied()
            .filter(|i| view.filter.matches(&facets(i)) && view_bar::matches_query(&query, key, i))
            .collect();
        issues.sort_by(|a, b| view.order.compare(&ranked(a), &ranked(b)));
        let groups = groups(view, project, &states, &model);
        let mut grouped: Vec<Vec<&IssueRow>> = vec![Vec::new(); groups.headers.len()];
        for issue in &issues {
            // An archived milestone's issues fall to "No milestone".
            let at = groups
                .index
                .get(&group_key(view, issue))
                .or_else(|| groups.index.get(&GroupKey::Milestone(None)));
            if let Some(&at) = at {
                grouped[at].push(issue);
            }
        }
        self.rows.retain(|id, _| {
            model
                .issue(*id)
                .is_some_and(|i| i.project == project && (view.archived || !i.archived))
        });
        let names: HashMap<_, _> = model.members().map(|m| (m.user, m.name.as_str())).collect();
        let category: HashMap<_, _> = states
            .iter()
            .map(|s| (s.id, theme::StatusLook::of(s)))
            .collect();
        let today = planning::today();
        self.entries.clear();
        for (header, mine) in groups.headers.iter().zip(&grouped) {
            if mine.is_empty() {
                continue;
            }
            if let Some((name, icon)) = header {
                self.entries.push(Entry::Group {
                    name: name.clone(),
                    icon: *icon,
                    count: mine.len(),
                });
            }
            self.entries.extend(
                mine.iter()
                    .map(|issue| issue_entry(issue, key, &names, &category, today)),
            );
        }
        let shown: HashSet<IssueId> = self.issue_ids().collect();
        self.chosen.retain(|id| shown.contains(id));
        match self.active_index() {
            // Gone (archived, another project): the list's Tab stop goes back to its first row.
            None => self.active = None,
            // The selected issue moved (a new status, say): keep its row on screen and focusable.
            Some(after) if Some(after) != before => {
                self.scroll.scroll_to_item(after, ScrollStrategy::Nearest);
            }
            Some(_) => {}
        }
        let first = self.issue_ids().next();
        self.first = first;
        let todo = states
            .iter()
            .find(|s| s.category == StatusCategory::Todo)
            .or(states.first());
        self.target = todo.map(|state| state.id);
    }

    /// The state new issues start in; none while the project's states are syncing.
    pub(super) const fn start_state(&self) -> Option<WorkflowStateId> {
        self.target
    }

    /// Whether New issue has a project to add to.
    pub(super) fn can_create(&self) -> bool {
        self.target.is_some()
    }

    /// The selected issue; `refresh` clears it when its row leaves the list.
    pub(super) const fn active(&self) -> Option<IssueId> {
        self.active
    }

    fn issue_ids(&self) -> impl Iterator<Item = IssueId> + use<'_> {
        self.entries.iter().filter_map(|entry| match entry {
            Entry::Issue { id, .. } => Some(*id),
            Entry::Group { .. } => None,
        })
    }

    /// X: adds the selected row to the multi-selection, or takes it out.
    pub(super) fn toggle_chosen(&mut self) {
        let Some(active) = self.active else {
            return;
        };
        match self.chosen.iter().position(|id| *id == active) {
            Some(at) => {
                self.chosen.remove(at);
            }
            None => self.chosen.push(active),
        }
    }

    fn active_index(&self) -> Option<usize> {
        let active = self.active?;
        self.entries
            .iter()
            .position(|entry| matches!(entry, Entry::Issue { id, .. } if *id == active))
    }

    /// Selects and focuses `id`'s row.
    pub(super) fn focus_row(
        &mut self,
        id: IssueId,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        self.active = Some(id);
        self.rows
            .entry(id)
            .or_insert_with(|| cx.focus_handle())
            .focus(window, cx);
        cx.notify();
    }

    /// Moves the keyboard selection by `delta` issues and focuses that row.
    pub(super) fn step(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Workspace>) {
        let issues: Vec<(usize, IssueId)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| match entry {
                Entry::Issue { id, .. } => Some((index, *id)),
                Entry::Group { .. } => None,
            })
            .collect();
        if issues.is_empty() {
            return;
        }
        let current = self
            .active
            .and_then(|active| issues.iter().position(|(_, id)| *id == active));
        let next = match current {
            None => 0,
            Some(at) => at.saturating_add_signed(delta).min(issues.len() - 1),
        };
        let (index, id) = issues[next];
        self.scroll.scroll_to_item(index, ScrollStrategy::Center);
        self.focus_row(id, window, cx);
    }

    fn row(&mut self, index: usize, cx: &mut Context<Workspace>) -> AnyElement {
        let p = theme::palette(cx);
        match &self.entries[index] {
            Entry::Group { name, icon, count } => div()
                .id(("group", index))
                .role(Role::Heading)
                .aria_label(format!("{name}, {count}"))
                .h(px(ROW))
                .w_full()
                .px(px(28.))
                .flex()
                .items_center()
                .gap_2()
                .bg(p.raised)
                .when_some(*icon, |heading, category| {
                    heading.child(theme::status_icon(("status", index), category, cx))
                })
                .child(name.clone())
                .child(div().text_color(p.text_muted).child(count.to_string()))
                .into_any_element(),
            Entry::Issue {
                id,
                label,
                number,
                title,
                category,
                priority,
                assignee,
                due,
                archived,
            } => {
                let id = *id;
                let due = due
                    .clone()
                    .map(|(text, overdue)| due_chip(index, text, overdue, &p));
                let chosen = self.chosen.contains(&id);
                let focus = self
                    .rows
                    .entry(id)
                    .or_insert_with(|| cx.focus_handle())
                    .clone()
                    // One Tab stop for the whole list; J/K and the arrows move within it.
                    .tab_stop(self.active.map_or(self.first == Some(id), |active| active == id));
                let status = category.map(|category| {
                    cell(id, number, "status", Property::Status, "Change status", cx)
                        .child(theme::status_icon(("row-status", index), category, cx))
                });
                let priority_icon = priority_badge(index, *priority, cx);
                let assignee_icon = assignee_badge(index, assignee.as_ref(), &p);
                control(id.as_uuid(), Role::ListItem, label.clone(), &focus, &p)
                    .debug_selector({
                        let number = number.clone();
                        move || format!("row-{number}")
                    })
                    .aria_selected(self.active == Some(id))
                    .when(!self.chosen.is_empty(), |row| {
                        row.aria_toggled(if chosen {
                            Toggled::True
                        } else {
                            Toggled::False
                        })
                    })
                    .h(px(ROW))
                    .w_full()
                    .px(px(28.))
                    .flex()
                    .items_center()
                    .gap_3()
                    .when(chosen, |row| row.bg(p.raised).border_color(p.accent))
                    // Enter on a focused row arrives here too, as a keyboard click.
                    .on_click(cx.listener({
                        let focus = focus.clone();
                        move |this, _, window, cx| {
                            this.list.active = Some(id);
                            focus.focus(window, cx);
                            this.open_panel(id, window, cx);
                        }
                    }))
                    .map(|row| with_issue_menu(row, id, &focus, |this, id| this.list.active = Some(id), cx))
                    .child(
                        cell(id, number, "priority", Property::Priority, "Change priority", cx)
                            .child(priority_icon),
                    )
                    .child(
                        div()
                            .w(px(72.))
                            .flex_none()
                            .font_features(theme::tabular())
                            .text_color(p.text_muted)
                            .child(number.clone()),
                    )
                    .children(status)
                    .child(title_cell(title.clone(), *archived, &p))
                    .children(due)
                    .child(
                        cell(id, number, "assignee", Property::Assignee, "Change assignee", cx)
                            .child(assignee_icon),
                    )
                    .into_any_element()
            }
        }
    }
}

/// One issue's row.
fn issue_entry(
    issue: &IssueRow,
    key: &str,
    names: &HashMap<UserId, &str>,
    category: &HashMap<WorkflowStateId, theme::StatusLook>,
    today: domain::Day,
) -> Entry {
    // Number 0 means the server has not confirmed the issue yet.
    let (number, label) = if issue.number == 0 {
        (format!("{key}-…"), format!("{} (saving)", issue.title))
    } else {
        let number = format!("{key}-{}", issue.number);
        let label = format!("{number} {}", issue.title);
        (number, label)
    };
    let label = if issue.archived {
        format!("{label}, archived")
    } else {
        label
    };
    let state = category.get(&issue.state).copied();
    let closed = matches!(
        state.map(|look| look.category),
        Some(StatusCategory::Done | StatusCategory::Canceled)
    );
    let due = issue.due.map(|day| {
        let text = planning::date_text(day, today);
        (text.into(), day < today && !closed)
    });
    let assignee = issue.assignee.map(|user| {
        let name = names.get(&user).copied().unwrap_or("Former member");
        (theme::initials(name).into(), name.to_owned().into())
    });
    Entry::Issue {
        id: issue.id,
        label: label.into(),
        number: number.into(),
        title: issue.title.clone().into(),
        category: state,
        priority: issue.priority,
        assignee,
        due,
        archived: issue.archived,
    }
}

/// The title; an archived issue says so in words and shows muted.
fn title_cell(title: SharedString, archived: bool, p: &theme::Palette) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .truncate()
                .when(archived, |text| text.text_color(p.text_muted))
                .child(title),
        )
        .when(archived, |cell| cell.child(planning::archived_tag(p)))
}

/// "Jan 15" beside the title; overdue says so in words as well as in colour.
fn due_chip(index: usize, text: SharedString, overdue: bool, p: &theme::Palette) -> AnyElement {
    let label = if overdue {
        format!("Overdue, due {text}")
    } else {
        format!("Due {text}")
    };
    div()
        .id(("row-due", index))
        .role(Role::Label)
        .aria_label(label)
        .flex_none()
        .px_1p5()
        .rounded(px(4.))
        .border_1()
        .border_color(if overdue { p.danger } else { p.border })
        .text_size(px(12.))
        .text_color(if overdue { p.danger } else { p.text_muted })
        .child(text)
        .into_any_element()
}

/// The priority icon, or a dash for none.
fn priority_badge(index: usize, priority: Priority, cx: &mut Context<Workspace>) -> AnyElement {
    let mode = theme::palette(cx).mode;
    match crate::components::priority::flag(("row-priority", index), priority, 14., mode) {
        Some(icon) => icon.into_any_element(),
        None => div()
            .id(("row-no-priority", index))
            .role(Role::Image)
            .aria_label("No priority")
            .text_color(theme::palette(cx).text_muted)
            .child("–")
            .into_any_element(),
    }
}

/// The assignee's initials, or a dashed circle for nobody.
fn assignee_badge(
    index: usize,
    assignee: Option<&(SharedString, SharedString)>,
    p: &theme::Palette,
) -> AnyElement {
    match assignee {
        Some((initials, name)) => div()
            .id(("row-assignee", index))
            .role(Role::Image)
            .aria_label(format!("Assigned to {name}"))
            .size(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(p.raised)
            .text_size(px(10.))
            .child(initials.clone())
            .into_any_element(),
        None => div()
            .id(("row-unassigned", index))
            .role(Role::Image)
            .aria_label("No assignee")
            .size(px(20.))
            .rounded_full()
            .border_1()
            .border_dashed()
            .border_color(p.text_muted)
            .into_any_element(),
    }
}

/// A row's status, priority or assignee: a click opens that picker for the row's issue. Not a
/// Tab stop: from the keyboard, S, P and A do the same for the selected row.
fn cell(
    id: IssueId,
    number: &SharedString,
    name: &'static str,
    property: Property,
    label: &'static str,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let p = theme::palette(cx);
    let fill = (ElementId::from(name), number.clone());
    let number = number.clone();
    div()
        .id(name)
        .debug_selector(move || format!("{name}-{number}"))
        .role(Role::Button)
        .aria_label(label)
        .size(px(24.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .relative()
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, window, cx| {
            // The row underneath would open the panel too.
            cx.stop_propagation();
            this.list.active = Some(id);
            this.open_picker_on(vec![id], property, window, cx);
        }))
        .child(ui::hover_fill(fill, 4., p.border.opacity(0.), p.border))
}

/// The least height the board or the list keeps; a shorter window scrolls the page instead.
pub(super) const BODY_MIN: f32 = 340.;

pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = theme::palette(cx);
    let card = div()
        .id("main")
        .flex_1()
        // Lets the board scroll sideways inside the card instead of widening it.
        .min_w_0()
        .flex()
        .flex_col()
        .min_h_0()
        // Short windows: the header scrolls away and the board or list keeps its height.
        .overflow_y_scroll()
        .rounded(px(8.))
        .bg(p.surface)
        .border_1()
        .border_color(p.border);
    let project = this.selected.and_then(|id| {
        this.engine
            .model()
            .project(id)
            .map(|p| (p.id, SharedString::from(p.name.clone()), p.key.clone()))
    });
    let Some((project, name, key)) = project else {
        // The sidebar carries the shortcut hint; this only keeps the pane from looking broken.
        return card
            .items_center()
            .justify_center()
            .text_color(p.text_muted)
            .child("Your projects and their issues show here.");
    };
    this.list.refresh(&this.engine, project, &key, &this.view);
    if this.layout == Layout::Board {
        this.board.refresh(&this.engine, project, &key, &this.view);
    }
    this.ensure_search(window, cx);
    let bar = view_bar::render(this, cx);
    // One toolbar row needs about 940 px of page; narrower, the view bar goes under the tabs.
    let page = f32::from(window.viewport_size().width)
        - if this.prefs.hidden() { 68. } else { this.width }
        - if this.panel_shown() { 420. } else { 0. };
    let header = project_header::render(this, project, name, bar, page >= 940., &p, cx);
    let filtered = !this.view.filter.is_empty();
    let searched = !this.view.query.trim().is_empty();
    let list = &this.list;
    let count = list.entries.len();
    let has_target = list.target.is_some();
    let card = card.child(header).children(view_bar::naming(this));
    if this.layout == Layout::Board {
        return card.child(board::body(this, cx));
    }
    card.when(count == 0 && has_target, |card| {
        let text = match (searched, filtered) {
            (true, true) => "No issues match this search and these filters. Clear the search, or press Shift+F to clear the filters.",
            (true, false) => "No issues match this search.",
            (false, true) => "No issues match these filters. Press Shift+F to clear them.",
            (false, false) => "No issues yet.",
        };
        card.child(
            div()
                .id("no-issues")
                .role(Role::Label)
                .aria_label(text)
                .p_6()
                .text_color(p.text_muted)
                .child(text),
        )
    })
    .child(
        div()
            .id("issue-list")
            .role(Role::List)
            .aria_label("Issues")
            .flex_1()
            .min_h(px(BODY_MIN))
            .child(
                uniform_list(
                    "issues",
                    count,
                    cx.processor(|this, range: Range<usize>, _, cx| {
                        range.map(|index| this.list.row(index, cx)).collect()
                    }),
                )
                .track_scroll(&list.scroll)
                .size_full(),
            ),
    )
}

/// The issue menu, from a right-click or Shift+F10 on a row or card. Each item is the action
/// its key runs on the selected issue, so the menu shows that key too.
pub(super) fn issue_menu(menu: PopupMenu, focus: FocusHandle) -> PopupMenu {
    menu.action_context(focus)
        .menu("Status…", Box::new(PickStatus))
        .menu("Priority…", Box::new(PickPriority))
        .menu("Assignee…", Box::new(PickAssignee))
        .menu("Labels…", Box::new(PickLabels))
        .menu("Due date…", Box::new(PickDue))
        .separator()
        .menu("Start or stop timer", Box::new(ToggleTimer))
        .menu("Copy branch name", Box::new(CopyBranch))
        .menu("Pin or unpin", Box::new(TogglePin))
        .separator()
        .menu("Archive or restore", Box::new(ArchiveIssue))
}

/// The issue menu on a row or card. A right-press first selects the issue with `select` and
/// focuses `focus`, so the menu acts on it.
pub(super) fn with_issue_menu(
    element: Stateful<Div>,
    id: IssueId,
    focus: &FocusHandle,
    select: fn(&mut Workspace, IssueId),
    cx: &mut Context<Workspace>,
) -> ContextMenu<Stateful<Div>> {
    let target = focus.clone();
    element
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, _, window, cx| {
                select(this, id);
                target.focus(window, cx);
                cx.notify();
            }),
        )
        .context_menu({
            let focus = focus.clone();
            move |menu, _, _| issue_menu(menu, focus.clone())
        })
}
