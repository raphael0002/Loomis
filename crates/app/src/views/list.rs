//! Issue list v0: the selected project's issues grouped by state in 32 px rows, plus an inline
//! input for new issues.
use std::{collections::HashMap, ops::Range};

use client::Engine;
use domain::{IssueId, IssueType, Priority, ProjectId, SortKey, StatusCategory, WorkflowStateId};
use gpui_kit::{
    AnyElement, Entity, FocusHandle, FontWeight, Role, ScrollStrategy, SharedString, Subscription,
    UniformListScrollHandle, Window,
    assets::IconName,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    px, svg, uniform_list,
};
use protocol::Op;
use uuid::Uuid;

use super::{CreateIssue, Layout, Workspace, board, sidebar::control};
use crate::theme;

const ROW: f32 = 32.;

#[derive(Clone)]
enum Entry {
    State {
        name: SharedString,
        category: StatusCategory,
        count: usize,
    },
    Issue {
        id: IssueId,
        label: SharedString,
        number: SharedString,
        title: SharedString,
    },
}

/// Where a new issue goes: the project's first "to do" state, after its last issue.
struct Target {
    state: WorkflowStateId,
    sort_key: Option<SortKey>,
}

pub(super) struct IssueList {
    /// (model version, project) the entries were built for.
    built: Option<(u64, ProjectId)>,
    entries: Vec<Entry>,
    target: Option<Target>,
    rows: HashMap<IssueId, FocusHandle>,
    active: Option<IssueId>,
    /// First issue in the list: the Tab stop while none is active.
    first: Option<IssueId>,
    scroll: UniformListScrollHandle,
    input: Option<(Entity<InputState>, Subscription)>,
    new_issue: FocusHandle,
}

impl IssueList {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        Self {
            built: None,
            entries: Vec::new(),
            target: None,
            rows: HashMap::new(),
            active: None,
            first: None,
            scroll: UniformListScrollHandle::new(),
            input: None,
            new_issue: cx.focus_handle().tab_stop(true),
        }
    }

    /// Rebuilds the rows when the model or the project changed since the last frame.
    pub(super) fn refresh(&mut self, engine: &Engine, project: ProjectId, key: &str) {
        let version = engine.watch().borrow().version;
        if self.built == Some((version, project)) {
            return;
        }
        self.built = Some((version, project));
        let before = self.active_index();
        let model = engine.model();
        let mut states: Vec<_> = model.states().filter(|s| s.project == project).collect();
        states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        let mut issues: Vec<_> = model
            .issues()
            .filter(|i| i.project == project && !i.archived)
            .collect();
        // Equal keys (two clients appending at once) fall back to the id, so every window agrees.
        issues.sort_by(|a, b| (&a.sort_key, a.id).cmp(&(&b.sort_key, b.id)));
        let mut by_state: HashMap<WorkflowStateId, Vec<_>> = HashMap::new();
        for issue in &issues {
            by_state.entry(issue.state).or_default().push(*issue);
        }
        self.rows.retain(|id, _| {
            model
                .issue(*id)
                .is_some_and(|i| i.project == project && !i.archived)
        });
        self.entries.clear();
        for state in &states {
            let Some(mine) = by_state.get(&state.id) else {
                continue;
            };
            self.entries.push(Entry::State {
                name: state.name.clone().into(),
                category: state.category,
                count: mine.len(),
            });
            self.entries.extend(mine.iter().map(|issue| {
                // Number 0 means the server has not confirmed the issue yet.
                let (number, label) = if issue.number == 0 {
                    (format!("{key}-…"), format!("{} (saving)", issue.title))
                } else {
                    let number = format!("{key}-{}", issue.number);
                    let label = format!("{number} {}", issue.title);
                    (number, label)
                };
                Entry::Issue {
                    id: issue.id,
                    label: label.into(),
                    number: number.into(),
                    title: issue.title.clone().into(),
                }
            }));
        }
        match self.active_index() {
            // Gone (archived, another project): the list's Tab stop goes back to its first row.
            None => self.active = None,
            // The selected issue moved (a new status, say): keep its row on screen and focusable.
            Some(after) if Some(after) != before => {
                self.scroll.scroll_to_item(after, ScrollStrategy::Nearest);
            }
            Some(_) => {}
        }
        self.first = self.entries.iter().find_map(|entry| match entry {
            Entry::Issue { id, .. } => Some(*id),
            Entry::State { .. } => None,
        });
        let todo = states
            .iter()
            .find(|s| s.category == StatusCategory::Todo)
            .or(states.first());
        self.target = todo.map(|state| Target {
            state: state.id,
            sort_key: by_state
                .get(&state.id)
                .and_then(|mine| mine.last())
                .map(|i| i.sort_key.clone()),
        });
    }

    /// False while the project has no state to put issues in yet (its states are syncing).
    pub(super) fn open_input(&mut self, window: &mut Window, cx: &mut Context<Workspace>) -> bool {
        if self.target.is_none() {
            return false;
        }
        if self.input.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Issue title"));
            let events = cx.subscribe_in(&input, window, Workspace::issue_input);
            self.input = Some((input, events));
        }
        let Some((input, _)) = &self.input else {
            return false;
        };
        let input = input.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
        true
    }

    /// True if the input was open.
    pub(super) fn close_input(&mut self) -> bool {
        self.input.take().is_some()
    }

    /// The selected issue; `refresh` clears it when its row leaves the list.
    pub(super) const fn active(&self) -> Option<IssueId> {
        self.active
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
                Entry::State { .. } => None,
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
            Entry::State {
                name,
                category,
                count,
            } => div()
                .id(("state", index))
                .role(Role::Heading)
                .aria_label(format!("{name}, {count}"))
                .h(px(ROW))
                .w_full()
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .bg(p.raised)
                .child(theme::status_icon(("status", index), *category, cx))
                .child(name.clone())
                .child(div().text_color(p.text_muted).child(count.to_string()))
                .into_any_element(),
            Entry::Issue {
                id,
                label,
                number,
                title,
            } => {
                let id = *id;
                let focus = self
                    .rows
                    .entry(id)
                    .or_insert_with(|| cx.focus_handle())
                    .clone()
                    // One Tab stop for the whole list; J/K and the arrows move within it.
                    .tab_stop(self.active.map_or(self.first == Some(id), |active| active == id));
                control(
                    SharedString::from(format!("issue-{id}")),
                    Role::ListItem,
                    label.clone(),
                    &focus,
                    &p,
                )
                .aria_selected(self.active == Some(id))
                .h(px(ROW))
                .w_full()
                .px_3()
                .flex()
                .items_center()
                .gap_3()
                // Enter on a focused row arrives here too, as a keyboard click.
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.list.active = Some(id);
                    focus.focus(window, cx);
                    this.open_panel(id, window, cx);
                }))
                .child(
                    div()
                        .w(px(72.))
                        .flex_none()
                        .font_features(theme::tabular())
                        .text_color(p.text_muted)
                        .child(number.clone()),
                )
                .child(div().truncate().child(title.clone()))
                .into_any_element()
            }
        }
    }
}

impl Workspace {
    fn issue_input(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let InputEvent::PressEnter { .. } = event else {
            return;
        };
        let title = input.read(cx).value().trim().to_owned();
        let (Some(project), Some(target)) = (self.selected, self.list.target.as_ref()) else {
            return;
        };
        if title.is_empty() {
            return;
        }
        let Ok(sort_key) = SortKey::between(target.sort_key.as_ref(), None) else {
            return;
        };
        let op = Op::CreateIssue {
            id: IssueId::from_uuid(Uuid::now_v7()),
            project,
            title,
            description_md: String::new(),
            state: target.state,
            issue_type: IssueType::Task,
            priority: Priority::None,
            assignee: None,
            sort_key,
        };
        if self.mutate(op, cx) {
            // Ready for the next one, like Linear's inline create.
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }
}

pub(super) fn render(
    this: &mut Workspace,
    _window: &mut Window,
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
    this.list.refresh(&this.engine, project, &key);
    if this.layout == Layout::Board {
        this.board.refresh(&this.engine, project, &key);
    }
    let header = header(this, name, &p, cx);
    let list = &this.list;
    let count = list.entries.len();
    let input = list.input.as_ref().map(|(input, _)| input.clone());
    let has_target = list.target.is_some();
    let card = card.child(header).when_some(input, |card, input| {
        card.child(
            div()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(p.border)
                .child(Input::new(&input).aria_label("Issue title")),
        )
    });
    if this.layout == Layout::Board {
        return card.child(board::body(this, cx));
    }
    card.when(count == 0 && has_target, |card| {
        let text = "No issues yet. Press C to create one.";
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
            .min_h_0()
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

/// List · Board: two tabs; Ctrl+B switches.
fn layout_switch(
    this: &Workspace,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let tab = |layout: Layout, name: &'static str, icon: IconName, focus: &FocusHandle| {
        let selected = this.layout == layout;
        control(
            SharedString::from(format!("layout-{name}")),
            Role::Tab,
            name,
            focus,
            p,
        )
        .aria_selected(selected)
        .aria_keyshortcuts("Control+B")
        .px_2()
        .py_1()
        .flex()
        .items_center()
        .gap_1()
        .text_color(if selected { p.text } else { p.text_muted })
        .when(selected, |tab| tab.bg(p.raised))
        .on_click(cx.listener(move |this, _, window, cx| this.set_layout(layout, window, cx)))
        .child(
            svg()
                .path(icon.path())
                .size(px(14.))
                .text_color(p.text_muted),
        )
        .child(name)
    };
    div()
        .id("layout")
        .role(Role::TabList)
        .aria_label("Layout")
        .flex()
        .gap_1()
        .child(tab(
            Layout::List,
            "List",
            IconName::List,
            &this.layout_tabs[0],
        ))
        .child(tab(
            Layout::Board,
            "Board",
            IconName::SquareKanban,
            &this.layout_tabs[1],
        ))
}

/// Project name on the left; the layout switch and New issue on the right.
fn header(
    this: &Workspace,
    name: SharedString,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let list = &this.list;
    div()
        .h(px(44.))
        .px_3()
        .flex()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(p.border)
        .child(
            div()
                .id("project-title")
                .role(Role::Heading)
                .aria_label(name.clone())
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(layout_switch(this, p, cx))
                .when(list.target.is_some(), |actions| {
                    actions.child(
                        control("new-issue", Role::Button, "New issue", &list.new_issue, p)
                            .debug_selector(|| "new-issue".to_owned())
                            .aria_keyshortcuts("C")
                            .px_2()
                            .py_1()
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(CreateIssue), cx);
                            })
                            .child("New issue"),
                    )
                }),
        )
}
