//! My tasks' state and what changes it: tabs, search, grouping, selection, the compose bar and
//! drops (`design/v3/source/MyTasks.dc.html:215-319`). `page.rs` draws it.
use std::collections::{HashMap, HashSet};

use domain::{
    BulkMove, Day, DueGroup, IssueId, Priority, ProjectId, StatusCategory, WEEK_TARGET_MINUTES,
    WorkflowStateId, Workload,
};
use gpui_kit::{
    Entity, FocusHandle, Focusable, ScrollHandle, Subscription, Window,
    component::input::{InputEvent, InputState},
    prelude::*,
};
use protocol::{IssuePatch, Op, Set};

use super::{
    super::{
        Workspace,
        list::move_target,
        menu::Menu,
        panel::{Property, priority_label},
        picker::Value,
        planning::{date_text, issue_key, today},
        refused,
    },
    Target,
    menu::Kind,
    task::{Mine, mine, statuses},
};
use crate::theme::StatusLook;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Assigned,
    Done,
}

/// What the groups go by.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    Due,
    Status,
    Project,
    Priority,
}

impl By {
    pub(super) const ALL: [Self; 4] = [Self::Due, Self::Status, Self::Project, Self::Priority];

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Due => "Due date",
            Self::Status => "Status",
            Self::Project => "Project",
            Self::Priority => "Priority",
        }
    }
}

/// The four looks a status takes, by [`StatusLook::slot`].
pub(super) const STAGES: [&str; 4] = ["To do", "In progress", "In review", "Done"];
const DONE: usize = 3;

/// A day's share of the week Home measures against.
pub(super) const DAY_TARGET: u32 = WEEK_TARGET_MINUTES / 5;

/// Which group: its place in a drop, a fold and the + button.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Due(DueGroup),
    Stage(usize),
    Project(ProjectId),
    Priority(Priority),
    Finished,
}

impl Key {
    /// Whether tasks can be dropped here. A task's project never changes, and nothing is made
    /// overdue or finished by a drop.
    pub(super) fn takes(self) -> bool {
        !matches!(
            self,
            Self::Due(DueGroup::Overdue) | Self::Project(_) | Self::Finished
        )
    }

    /// Whether the board keeps the column with nothing in it (`MyTasks.dc.html:304`).
    fn stays(self) -> bool {
        !matches!(
            self,
            Self::Due(DueGroup::Overdue | DueGroup::Undated)
                | Self::Priority(Priority::Urgent | Priority::None)
                | Self::Finished
        )
    }
}

/// What a group's heading draws before its name.
pub(super) enum Mark {
    None,
    Stage(usize),
    /// A project's colour, as stored.
    Dot(String),
}

pub(super) struct Group {
    pub(super) key: Key,
    pub(super) name: String,
    pub(super) mark: Mark,
    pub(super) ids: Vec<IssueId>,
}

/// The bar New task opens: the task being typed, and where and when it goes.
pub(super) struct Compose {
    pub(super) field: Entity<InputState>,
    pub(super) project: ProjectId,
    pub(super) due: Option<Day>,
    _events: Subscription,
}

/// What My tasks keeps while it is open.
pub(in crate::views) struct Work {
    pub(super) tab: Tab,
    pub(super) tabs: [FocusHandle; 2],
    pub(super) search: Entity<InputState>,
    pub(super) by: By,
    pub(super) board: bool,
    /// List and Board.
    pub(super) views: [FocusHandle; 2],
    pub(super) chosen: HashSet<IssueId>,
    /// The board's own scroll, sideways.
    pub(super) across: ScrollHandle,
    pub(super) folded: HashSet<Key>,
    /// How many cards a board column shows, once it was asked for more than the first ones.
    pub(super) longer: HashMap<Key, usize>,
    /// The task being dragged, drawn faint where it was.
    pub(super) dragged: Option<IssueId>,
    pub(super) compose: Option<Compose>,
    pub(super) menu: Menu<Kind>,
    /// The buttons that open the menus, by [`Kind::at`].
    pub(super) buttons: [FocusHandle; 4],
    _events: Subscription,
}

/// What the page shows, read from the model in one go.
pub(super) struct Shown {
    pub(super) groups: Vec<Group>,
    /// Under Assigned and Done, whatever the search.
    pub(super) counts: [usize; 2],
    pub(super) load: Workload,
    /// Projects my open tasks sit in.
    pub(super) projects: usize,
    /// Minutes logged today.
    pub(super) logged: u32,
}

impl Work {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search my tasks"));
        let events = cx.subscribe(&search, |_, _, event, cx| match event {
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            InputEvent::PressEnter { .. } => {}
        });
        Self {
            tab: Tab::Assigned,
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            search,
            by: By::Due,
            board: false,
            views: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            chosen: HashSet::new(),
            across: ScrollHandle::new(),
            folded: HashSet::new(),
            longer: HashMap::new(),
            dragged: None,
            compose: None,
            menu: Menu::new(),
            buttons: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            _events: events,
        }
    }

    /// The rows J and K walk: all of the board's, the unfolded ones of the list's.
    pub(super) fn order(&self, groups: &[Group]) -> Vec<Target> {
        groups
            .iter()
            .filter(|group| self.board || !self.folded.contains(&group.key))
            .flat_map(|group| group.ids.iter().copied().map(Target::Issue))
            .collect()
    }
}

/// The key a task falls under.
fn key_of(task: &Mine, by: By, today: Day) -> Key {
    match by {
        By::Due => Key::Due(DueGroup::of(task.issue.due, today)),
        By::Status => Key::Stage(StatusLook::of(task.state).slot()),
        By::Project => Key::Project(task.project.id),
        By::Priority => Key::Priority(task.issue.priority),
    }
}

/// Every group there can be, in order, before any task is in it.
fn headings(by: By, tasks: &[&Mine]) -> Vec<(Key, String, Mark)> {
    match by {
        By::Due => DueGroup::ALL
            .map(|group| {
                let name = match group {
                    DueGroup::Overdue => "Overdue",
                    DueGroup::Today => "Today",
                    DueGroup::Week => "Next 7 days",
                    DueGroup::Later => "Later",
                    DueGroup::Undated => "No date",
                };
                (Key::Due(group), name.to_owned(), Mark::None)
            })
            .into(),
        By::Status => (0..DONE)
            .map(|at| (Key::Stage(at), STAGES[at].to_owned(), Mark::Stage(at)))
            .collect(),
        By::Project => {
            let mut projects: Vec<_> = tasks.iter().map(|task| task.project).collect();
            projects.sort_by(|a, b| a.name.cmp(&b.name).then(a.key.cmp(&b.key)));
            projects.dedup_by_key(|project| project.id);
            projects
                .into_iter()
                .map(|project| {
                    let mark = Mark::Dot(project.color.clone());
                    (Key::Project(project.id), project.name.clone(), mark)
                })
                .collect()
        }
        By::Priority => [
            Priority::Urgent,
            Priority::High,
            Priority::Medium,
            Priority::Low,
            Priority::None,
        ]
        .map(|level| {
            let name = priority_label(level).to_owned();
            (Key::Priority(level), name, Mark::None)
        })
        .into(),
    }
}

/// `tasks` in their groups, earliest due first in each; groups with none go, but for the board's
/// standing columns.
fn grouped(mut tasks: Vec<&Mine>, by: By, board: bool, today: Day) -> Vec<Group> {
    tasks.sort_by_key(|task| {
        let due = task.issue.due;
        (due.is_none(), due, &task.project.key, task.issue.number)
    });
    let mut under: HashMap<Key, Vec<IssueId>> = HashMap::new();
    for task in &tasks {
        let ids = under.entry(key_of(task, by, today)).or_default();
        ids.push(task.issue.id);
    }
    headings(by, &tasks)
        .into_iter()
        .filter_map(|(key, name, mark)| {
            let ids = under.remove(&key).unwrap_or_default();
            (!ids.is_empty() || (board && key.stays())).then_some(Group {
                key,
                name,
                mark,
                ids,
            })
        })
        .collect()
}

/// The status in `project` that stands for a stage; `None` when it has none.
fn stage_state(model: &client::Model, project: ProjectId, stage: usize) -> Option<WorkflowStateId> {
    match stage {
        0 => domain::start_state(&statuses(model, project)),
        2 => move_target(model, project, BulkMove::Review),
        DONE => move_target(model, project, BulkMove::Done),
        _ => model
            .states()
            .filter(|state| state.project == project && StatusLook::of(state).slot() == 1)
            .min_by(|a, b| a.sort_key.cmp(&b.sort_key))
            .map(|state| state.id),
    }
}

/// What putting `keys` in the group `key` says: "WEB-1 moved to In review".
fn moved_text(keys: &[String], key: Key, today: Day) -> String {
    let who = match keys {
        [key] => key.clone(),
        keys => format!("{} tasks", keys.len()),
    };
    match key {
        Key::Due(group) => match group.date(today) {
            Some(day) => format!("{who} due {}", date_text(day, today)),
            None => format!("Due date removed from {who}"),
        },
        Key::Stage(stage) => format!("{who} moved to {}", STAGES[stage]),
        Key::Priority(level) => format!("{who} set to {}", priority_label(level).to_lowercase()),
        Key::Project(_) | Key::Finished => who,
    }
}

impl Workspace {
    pub(super) fn work(&self) -> Option<&Work> {
        self.mine.as_ref()?.work.as_ref()
    }

    pub(super) fn work_mut(&mut self) -> Option<&mut Work> {
        self.mine.as_mut()?.work.as_mut()
    }

    pub(super) fn work_shown(&self, cx: &Context<Self>) -> Option<Shown> {
        let work = self.work()?;
        let today = today();
        let model = self.engine.model();
        let all = mine(&model);
        let (mut load, mut projects) = (Workload::default(), HashSet::new());
        for task in all.iter().filter(|task| task.is_open()) {
            let review = StatusLook::of(task.state).slot() == 2;
            let (due, points) = (task.issue.due, task.issue.estimate);
            load.add(task.state.category, review, due, points, today);
            projects.insert(task.project.id);
        }
        let under = |tab: Tab, task: &Mine| match tab {
            Tab::Assigned => task.is_open(),
            Tab::Done => task.state.category == StatusCategory::Done,
        };
        let counts = [Tab::Assigned, Tab::Done]
            .map(|tab| all.iter().filter(|task| under(tab, task)).count());
        let query = work.search.read(cx).value().trim().to_lowercase();
        let mut found: Vec<&Mine> = all
            .iter()
            .filter(|task| under(work.tab, task))
            .filter(|task| {
                query.is_empty() || {
                    let key = issue_key(&model, task.issue);
                    let text = format!("{key} {} {}", task.issue.title, task.project.name);
                    text.to_lowercase().contains(&query)
                }
            })
            .collect();
        let groups = match work.tab {
            Tab::Assigned => grouped(found, work.by, work.board, today),
            Tab::Done if found.is_empty() => Vec::new(),
            Tab::Done => {
                // The newest first.
                found.sort_by_key(|task| std::cmp::Reverse(task.issue.id));
                vec![Group {
                    key: Key::Finished,
                    name: "Finished".to_owned(),
                    mark: Mark::None,
                    ids: found.iter().map(|task| task.issue.id).collect(),
                }]
            }
        };
        Some(Shown {
            groups,
            counts,
            load,
            projects: projects.len(),
            logged: model
                .my_entries()
                .filter(|entry| entry.day == today)
                .map(|entry| u32::from(entry.minutes))
                .sum(),
        })
    }

    /// The order J and K walk My tasks in.
    pub(super) fn work_order(&self, cx: &Context<Self>) -> Vec<Target> {
        self.work()
            .zip(self.work_shown(cx))
            .map_or_else(Vec::new, |(work, shown)| work.order(&shown.groups))
    }

    /// Esc on My tasks closes one thing: an open menu, the search's focus, the compose bar, the
    /// selection. False when there was none, so the page may close.
    pub(super) fn leave_work(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.close_work_menu(window, cx) {
            return true;
        }
        let Some(work) = self.work_mut() else {
            return false;
        };
        let left = work.search.read(cx).focus_handle(cx).is_focused(window)
            || work.compose.take().is_some()
            || !std::mem::take(&mut work.chosen).is_empty();
        if left {
            self.focus_mine(window, cx);
            cx.notify();
        }
        left
    }

    pub(super) fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Some(work) = self.work_mut() {
            work.tab = tab;
            work.chosen.clear();
        }
        cx.notify();
    }

    pub(super) fn show_board(&mut self, board: bool, cx: &mut Context<Self>) {
        if let Some(work) = self.work_mut() {
            work.board = board;
        }
        cx.notify();
    }

    /// Folds or unfolds one group of the list.
    pub(super) fn fold(&mut self, key: Key, cx: &mut Context<Self>) {
        if let Some(work) = self.work_mut()
            && !work.folded.remove(&key)
        {
            work.folded.insert(key);
        }
        cx.notify();
    }

    /// Folds every group, or unfolds them when all are folded.
    pub(super) fn fold_work(&mut self, cx: &mut Context<Self>) {
        let keys: Option<Vec<Key>> = self
            .work_shown(cx)
            .map(|shown| shown.groups.iter().map(|group| group.key).collect());
        if let (Some(keys), Some(work)) = (keys, self.work_mut()) {
            if keys.iter().all(|key| work.folded.contains(key)) {
                work.folded.clear();
            } else {
                work.folded.extend(keys);
            }
        }
        cx.notify();
    }

    /// Ticks or unticks a row.
    pub(super) fn choose(&mut self, id: IssueId, cx: &mut Context<Self>) {
        if let Some(work) = self.work_mut()
            && !work.chosen.remove(&id)
        {
            work.chosen.insert(id);
        }
        cx.notify();
    }

    /// Ticks every task on the page: not those in a folded group, nor those a board column still
    /// has behind "Show more". The columns keep that length, so no ticked card is hidden later.
    pub(super) fn choose_all_work(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = self.work_shown(cx) else {
            return;
        };
        let Some(work) = self.work() else {
            return;
        };
        let mut chosen = HashSet::new();
        let mut longer = work.longer.clone();
        for group in &shown.groups {
            let drawn = if work.board {
                let drawn = self.cards_of(group);
                longer.insert(group.key, drawn);
                drawn
            } else if work.folded.contains(&group.key) {
                0
            } else {
                group.ids.len()
            };
            chosen.extend(group.ids.iter().copied().take(drawn));
        }
        if let Some(work) = self.work_mut() {
            work.chosen = chosen;
            work.longer = longer;
        }
        cx.notify();
    }

    pub(super) fn clear_work(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(work) = self.work_mut() {
            work.chosen.clear();
        }
        self.focus_mine(window, cx);
        cx.notify();
    }

    /// The tasks a key or the bulk bar changes: those ticked, in the page's order, else the
    /// focused row's.
    pub(super) fn aimed(&self, window: &Window, cx: &Context<Self>) -> Vec<IssueId> {
        match self.work().filter(|work| !work.chosen.is_empty()) {
            Some(work) => self
                .work_order(cx)
                .into_iter()
                .filter_map(Target::issue)
                .filter(|id| work.chosen.contains(id))
                .collect(),
            None => self.focused_task(window).into_iter().collect(),
        }
    }

    /// Opens the picker for `property` on `ids`. Tasks of several projects share dates,
    /// priorities, estimates and the four stages, but not people, labels or sprints.
    pub(super) fn change(
        &mut self,
        ids: Vec<IssueId>,
        property: Property,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spread = {
            let model = self.engine.model();
            let mut projects = ids.iter().filter_map(|id| Some(model.issue(*id)?.project));
            let first = projects.next();
            projects.any(|project| Some(project) != first)
        };
        match property {
            Property::Status if spread => self.toggle_work_menu(Kind::Stage, window, cx),
            Property::Priority | Property::Due | Property::Estimate => {
                self.open_picker_on(ids, property, window, cx);
            }
            _ if spread => {
                self.show_toast("Select tasks of one project to change this together.", cx);
            }
            _ => self.open_picker_on(ids, property, window, cx),
        }
    }

    /// What puts `id` in the group `key`: `Ok(None)` when it is there already, an error when its
    /// project has no such status.
    fn put_op(&self, id: IssueId, key: Key, today: Day) -> Result<Option<Op>, &'static str> {
        let value = {
            let model = self.engine.model();
            let Some(issue) = model.issue(id) else {
                return Ok(None);
            };
            match key {
                Key::Due(group) => {
                    let patch = IssuePatch {
                        due: Some(group.date(today).map_or(Set::Clear, Set::To)),
                        ..IssuePatch::default()
                    };
                    let moves = DueGroup::of(issue.due, today) != group;
                    return Ok(moves.then_some(Op::UpdateIssue { id, patch }));
                }
                Key::Stage(stage) => {
                    let there = model.states().any(|state| {
                        state.id == issue.state && StatusLook::of(state).slot() == stage
                    });
                    if there {
                        return Ok(None);
                    }
                    let to = stage_state(&model, issue.project, stage);
                    Value::State(to.ok_or("This project has no such status.")?)
                }
                Key::Priority(level) => Value::Priority(level),
                Key::Project(_) | Key::Finished => return Ok(None),
            }
        };
        Ok(self.pick_op(id, value))
    }

    /// Puts `ids` in the group `key`: a drop, or the bulk bar's status. Undo takes it back.
    pub(super) fn put_in(&mut self, ids: &[IssueId], key: Key, cx: &mut Context<Self>) {
        let today = today();
        let (mut ops, mut keys, mut lacking) = (Vec::new(), Vec::new(), None);
        let mut without = 0;
        for &id in ids {
            match self.put_op(id, key, today) {
                Ok(None) => {}
                Ok(Some(op)) => {
                    let model = self.engine.model();
                    if refused(&model, &op).is_none() {
                        keys.extend(model.issue(id).map(|issue| issue_key(&model, issue)));
                    }
                    ops.push(op);
                }
                Err(why) => {
                    lacking = Some(why);
                    without += 1;
                }
            }
        }
        if ops.is_empty() {
            if let Some(why) = lacking {
                self.show_toast(why, cx);
            }
            return;
        }
        if let Some(step) = self.edit(ops, cx) {
            let mut text = moved_text(&keys, key, today);
            if without > 0 {
                text = format!("{text}, {without} without that status left");
            }
            self.show_undo(text, step, cx);
        }
    }

    /// New task or a group's +: the bar opens on Assigned with the project and date given, else
    /// the project last open.
    pub(super) fn open_compose(
        &mut self,
        project: Option<ProjectId>,
        due: Option<Day>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offered = self.task_projects();
        let project = project
            .filter(|project| offered.iter().any(|(id, ..)| id == project))
            .or_else(|| self.task_project());
        let Some(project) = project else {
            return self.no_task_project(cx);
        };
        let Some(work) = self.work_mut() else {
            return;
        };
        if work.tab != Tab::Assigned {
            work.tab = Tab::Assigned;
            work.chosen.clear();
        }
        // What was typed stays when only the place changes.
        if let Some(compose) = &mut work.compose {
            compose.project = project;
            compose.due = due;
        } else {
            let field = cx.new(|cx| InputState::new(window, cx).placeholder("What needs doing?"));
            let events =
                cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.send_compose(window, cx),
                    InputEvent::Focus | InputEvent::Blur => cx.notify(),
                    InputEvent::Change => {}
                });
            work.compose = Some(Compose {
                field,
                project,
                due,
                _events: events,
            });
        }
        self.focus_compose(window, cx);
        cx.notify();
    }

    pub(super) fn focus_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self
            .work()
            .and_then(|work| Some(work.compose.as_ref()?.field.clone()));
        if let Some(field) = field {
            field.update(cx, |state, cx| state.focus(window, cx));
        }
    }

    /// Enter or Add task: the task is made, and the bar waits for the next one.
    pub(super) fn send_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((field, project, due)) = self.work().and_then(|work| {
            let compose = work.compose.as_ref()?;
            Some((compose.field.clone(), compose.project, compose.due))
        }) else {
            return;
        };
        let typed = field.read(cx).value();
        if let Some(title) = self.add_task(&typed, project, due, cx) {
            field.update(cx, |state, cx| state.set_value("", window, cx));
            self.show_toast(format!("“{title}” added"), cx);
        }
        self.focus_compose(window, cx);
    }

    pub(super) fn close_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(work) = self.work_mut() {
            work.compose = None;
        }
        self.focus_mine(window, cx);
        cx.notify();
    }
}
