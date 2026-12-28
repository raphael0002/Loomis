//! My tasks' state and what changes it: tabs, search, grouping, sorting, the compose bar and
//! drops. `page.rs` draws it with the project page's own board and table, which work on
//! [`Workspace`]'s `board` and `list`: while My tasks is open those two are its own, and the
//! project's wait in [`Work`].
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    mem,
};

use domain::{
    Day, DueGroup, IssueId, Layout, Priority, ProjectId, StatusCategory, WEEK_TARGET_MINUTES,
    WorkflowStateId, Workload, planned_on, priority_rank,
};
use gpui_kit::{
    App, Entity, FocusHandle, Focusable, SharedString, Subscription, Window,
    component::input::{InputEvent, InputState},
    prelude::*,
};
use protocol::{IssuePatch, IssueRow, Op, Set};

use super::{
    super::{
        Workspace,
        board::Board,
        list::{Group, GroupKey, Heading, IssueList},
        menu::Menu,
        panel::{Property, priority_label},
        picker::Value,
        planning::{date_text, day_and_minute, due_now, issue_key, today},
        refused,
    },
    Kind as Screen,
    charts::Plan,
    menu::Kind,
    task::{Mine, mine},
};
use crate::theme::StatusLook;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Assigned,
    Done,
}

/// What the list's groups go by. The board's columns are always the statuses.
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

/// The order inside a group or column. Nobody drags it: sort keys belong to one project.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Sort {
    Due,
    Priority,
    Newest,
}

impl Sort {
    pub(super) const ALL: [Self; 3] = [Self::Due, Self::Priority, Self::Newest];

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Due => "Due date",
            Self::Priority => "Priority",
            Self::Newest => "Newest",
        }
    }
}

const fn look(category: StatusCategory, review: bool) -> StatusLook {
    StatusLook { category, review }
}

/// What a status is in any project, in workflow order: the board's columns.
pub(super) const STAGES: [(StatusLook, &str); 6] = [
    (look(StatusCategory::Backlog, false), "Backlog"),
    (look(StatusCategory::Todo, false), "To do"),
    (look(StatusCategory::InProgress, false), "In progress"),
    (look(StatusCategory::InProgress, true), "In review"),
    (look(StatusCategory::Done, false), "Done"),
    (look(StatusCategory::Canceled, false), "Canceled"),
];

pub(super) fn stage_name(stage: StatusLook) -> &'static str {
    let named = STAGES.iter().find(|(look, _)| *look == stage);
    named.map_or("", |(_, name)| name)
}

/// A day's share of the week Home measures against.
pub(super) const DAY_TARGET: u32 = WEEK_TARGET_MINUTES / 5;

/// The bar New task opens: the task being typed, and where and when it goes.
pub(super) struct Compose {
    pub(super) field: Entity<InputState>,
    pub(super) project: ProjectId,
    pub(super) due: Option<Day>,
    /// The board column whose + opened it; without one a task starts where its project's do.
    pub(super) stage: Option<StatusLook>,
    _events: Subscription,
}

/// What My tasks keeps while it is open.
pub(in crate::views) struct Work {
    pub(super) tab: Tab,
    pub(super) tabs: [FocusHandle; 2],
    pub(super) search: Entity<InputState>,
    pub(super) by: By,
    pub(super) sort: Sort,
    pub(super) layout: Layout,
    /// List and Board.
    pub(super) layouts: [FocusHandle; 2],
    /// Whether the charts show, and the button that hides them.
    pub(super) charts: (bool, FocusHandle),
    /// The day of the plan the open tasks are narrowed to.
    pub(super) day: Option<Day>,
    /// The project's board and list while this page is open.
    aside: (Board, IssueList),
    shown: Shown,
    /// What `shown` was read for: the model's version, the layout and the view.
    /// With the time, as a task gets late at its minute.
    read: Option<(u64, Layout, View, (Day, u16))>,
    /// Bumped when the view changes, so the board and list start at the top again.
    rev: u64,
    pub(super) compose: Option<Compose>,
    pub(super) menu: Menu<Kind>,
    /// The buttons that open the menus, by [`Kind::at`].
    pub(super) buttons: [FocusHandle; 4],
    _events: Subscription,
}

/// What the page is narrowed, grouped and sorted by, on which day.
#[derive(Clone, PartialEq, Eq)]
struct View {
    tab: Tab,
    by: By,
    sort: Sort,
    query: String,
    day: Option<Day>,
    today: Day,
}

/// What the page shows, read from the model in one go.
#[derive(Default)]
pub(super) struct Shown {
    groups: Vec<Group>,
    /// Under Assigned and Done, whatever the search.
    pub(super) counts: [usize; 2],
    pub(super) load: Workload,
    /// Projects my open tasks sit in.
    pub(super) projects: usize,
    /// Minutes logged today.
    pub(super) logged: u32,
    pub(super) plan: Plan,
}

impl Work {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search tasks"));
        let events = cx.subscribe(&search, |_, _, event, cx| match event {
            InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            InputEvent::PressEnter { .. } => {}
        });
        Self {
            tab: Tab::Assigned,
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            search,
            by: By::Due,
            sort: Sort::Due,
            layout: Layout::List,
            layouts: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            charts: (true, cx.focus_handle().tab_stop(true)),
            day: None,
            aside: (Board::new(), IssueList::new(cx)),
            shown: Shown::default(),
            read: None,
            rev: 0,
            compose: None,
            menu: Menu::new(),
            buttons: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            _events: events,
        }
    }

    pub(super) const fn shown(&self) -> &Shown {
        &self.shown
    }

    /// Whether the list has nothing under this tab and search.
    pub(super) const fn is_empty(&self) -> bool {
        self.shown.groups.is_empty()
    }
}

/// A task's place in its group or column: what [`Sort`] goes by, then the earliest due, then its
/// key. Finished work goes newest first instead of by a date that no longer matters.
type Rank<'a> = (
    u8,
    bool,
    Option<Day>,
    Reverse<Option<IssueId>>,
    &'a str,
    u32,
);

fn rank<'a>(sort: Sort, open: bool, issue: &IssueRow, project: &'a str) -> Rank<'a> {
    if sort == Sort::Newest || (sort == Sort::Due && !open) {
        return (0, false, None, Reverse(Some(issue.id)), "", 0);
    }
    let first = if sort == Sort::Priority {
        priority_rank(issue.priority)
    } else {
        0
    };
    let due = issue.due;
    (
        first,
        due.is_none(),
        due,
        Reverse(None),
        project,
        issue.number,
    )
}

/// The key a task falls under.
fn key_of(task: &Mine, by: By, today: Day) -> GroupKey {
    match by {
        By::Due => GroupKey::Due(DueGroup::of(due_now(task.issue), today)),
        By::Status => GroupKey::Stage(StatusLook::of(task.state)),
        By::Project => GroupKey::Project(task.project.id),
        By::Priority => GroupKey::Priority(task.issue.priority),
    }
}

fn heading(name: impl Into<SharedString>) -> Heading {
    Heading {
        name: name.into(),
        icon: None,
        colour: None,
        description: None,
    }
}

/// Every group there can be, in order, before any task is in it.
fn headings(by: By, tasks: &[&Mine]) -> Vec<(GroupKey, Heading)> {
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
                (GroupKey::Due(group), heading(name))
            })
            .into(),
        By::Status => STAGES
            .map(|(stage, name)| {
                let heading = Heading {
                    icon: Some(stage),
                    ..heading(name)
                };
                (GroupKey::Stage(stage), heading)
            })
            .into(),
        By::Project => {
            let mut projects: Vec<_> = tasks.iter().map(|task| task.project).collect();
            projects.sort_by(|a, b| a.name.cmp(&b.name).then(a.key.cmp(&b.key)));
            projects.dedup_by_key(|project| project.id);
            projects
                .into_iter()
                .map(|project| {
                    let heading = Heading {
                        colour: Some(project.color.clone().into()),
                        ..heading(project.name.clone())
                    };
                    (GroupKey::Project(project.id), heading)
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
        .map(|level| (GroupKey::Priority(level), heading(priority_label(level))))
        .into(),
    }
}

/// `tasks` in their groups, sorted in each. The board keeps its empty columns; the list has no
/// empty groups.
fn grouped(mut tasks: Vec<&Mine>, view: &View, layout: Layout) -> Vec<Group> {
    tasks.sort_by_cached_key(|task| rank(view.sort, task.is_open(), task.issue, &task.project.key));
    let ids = |tasks: &[&Mine]| tasks.iter().map(|task| task.issue.id).collect();
    if layout == Layout::List && view.tab == Tab::Done {
        if tasks.is_empty() {
            return Vec::new();
        }
        return vec![Group {
            key: GroupKey::Finished,
            heading: heading("Finished"),
            ids: ids(&tasks),
        }];
    }
    let by = match layout {
        Layout::Board => By::Status,
        Layout::List => view.by,
    };
    let mut under: HashMap<GroupKey, Vec<&Mine>> = HashMap::new();
    for task in &tasks {
        let key = key_of(task, by, view.today);
        under.entry(key).or_default().push(task);
    }
    headings(by, &tasks)
        .into_iter()
        .map(|(key, heading)| Group {
            key,
            heading,
            ids: ids(&under.remove(&key).unwrap_or_default()),
        })
        .filter(|group| layout == Layout::Board || !group.ids.is_empty())
        .collect()
}

/// The status in `project` that stands for `stage`; `None` when it has none.
fn stage_state(
    model: &client::Model,
    project: ProjectId,
    stage: StatusLook,
) -> Option<WorkflowStateId> {
    model
        .states()
        .filter(|state| state.project == project && StatusLook::of(state) == stage)
        .min_by(|a, b| a.sort_key.cmp(&b.sort_key))
        .map(|state| state.id)
}

/// Why a task did not move to a status its project does not have.
const NO_STATUS: &str = "This project has no such status.";

/// What putting `keys` in the group `key` says: "WEB-1 moved to In review".
fn moved_text(keys: &[String], key: GroupKey, today: Day) -> String {
    let who = match keys {
        [key] => key.clone(),
        keys => format!("{} tasks", keys.len()),
    };
    match key {
        GroupKey::Due(group) => match group.date(today) {
            Some(day) => format!("{who} due {}", date_text(day, today)),
            None => format!("Due date removed from {who}"),
        },
        GroupKey::Stage(stage) => format!("{who} moved to {}", stage_name(stage)),
        GroupKey::Priority(level) => {
            format!("{who} set to {}", priority_label(level).to_lowercase())
        }
        _ => who,
    }
}

impl Workspace {
    pub(super) fn work(&self) -> Option<&Work> {
        self.mine.as_ref()?.work.as_ref()
    }

    pub(super) fn work_mut(&mut self) -> Option<&mut Work> {
        self.mine.as_mut()?.work.as_mut()
    }

    /// How My tasks is laid out, while it is open.
    pub(in crate::views) fn work_layout(&self) -> Option<Layout> {
        self.work().map(|work| work.layout)
    }

    /// Trades the board and list on screen with the ones My tasks keeps aside; run once as it
    /// opens and once as it closes. Nothing on any other page.
    pub(super) fn trade_views(&mut self) {
        if let Some(work) = self.mine.as_mut().and_then(|mine| mine.work.as_mut()) {
            mem::swap(&mut self.board, &mut work.aside.0);
            mem::swap(&mut self.list, &mut work.aside.1);
        }
    }

    /// Reads the page again when the model, the view or the day changed, and hands its groups to
    /// the board or list on screen.
    pub(super) fn refresh_work(&mut self, cx: &App) {
        // Before the model, so a write in between is read next time.
        let version = self.engine.watch().borrow().version;
        let clock = day_and_minute();
        let today = clock.0;
        let Some(work) = self.work_mut() else {
            return;
        };
        // A day chosen before midnight is no longer in the plan.
        work.day = work.day.filter(|day| *day >= today);
        let layout = work.layout;
        let view = View {
            tab: work.tab,
            by: work.by,
            sort: work.sort,
            query: work.search.read(cx).value().trim().to_lowercase(),
            day: work.day,
            today,
        };
        let now = (version, layout, view, clock);
        let read = (work.read.as_ref() != Some(&now)).then(|| self.read_work(&now.2, layout));
        let Some(work) = self.mine.as_mut().and_then(|mine| mine.work.as_mut()) else {
            return;
        };
        let built = |rev| (version, None, rev, clock);
        let built = if let Some(shown) = read {
            work.shown = shown;
            if work.read.as_ref().is_none_or(|was| was.2 != now.2) {
                work.rev += 1;
            }
            let built = built(work.rev);
            work.read = Some(now);
            built
        } else {
            built(work.rev)
        };
        match layout {
            Layout::List => self.list.show(&self.engine, built, &work.shown.groups),
            Layout::Board => self.board.show(&self.engine, built, &work.shown.groups),
        }
    }

    fn read_work(&self, view: &View, layout: Layout) -> Shown {
        let model = self.engine.model();
        let all = mine(&model);
        let (mut load, mut projects) = (Workload::default(), HashSet::new());
        let mut open: Vec<&Mine> = all.iter().filter(|task| task.is_open()).collect();
        // The model keeps no order, and the plan's pieces must not trade places.
        open.sort_unstable_by_key(|task| (task.issue.due, task.issue.number, task.issue.id));
        for task in &open {
            let review = StatusLook::of(task.state).review;
            let (due, points) = (due_now(task.issue), task.issue.estimate);
            load.add(task.state.category, review, due, points, view.today);
            projects.insert(task.project.id);
        }
        let under = |tab: Tab, task: &Mine| match tab {
            Tab::Assigned => task.is_open(),
            Tab::Done => task.state.category == StatusCategory::Done,
        };
        let counts = [Tab::Assigned, Tab::Done]
            .map(|tab| all.iter().filter(|task| under(tab, task)).count());
        let found: Vec<&Mine> = all
            .iter()
            // The board has a column for finished work, so it needs no tabs.
            .filter(|task| layout == Layout::Board || under(view.tab, task))
            .filter(|task| {
                let day = view.day.filter(|_| layout == Layout::Board || view.tab == Tab::Assigned);
                day.is_none_or(|day| {
                    task.is_open() && planned_on(task.issue.due, day, view.today)
                })
            })
            .filter(|task| {
                view.query.is_empty() || {
                    let key = issue_key(&model, task.issue);
                    let text = format!("{key} {} {}", task.issue.title, task.project.name);
                    text.to_lowercase().contains(&view.query)
                }
            })
            .collect();
        Shown {
            groups: grouped(found, view, layout),
            counts,
            load,
            projects: projects.len(),
            logged: model
                .my_entries()
                .filter(|entry| entry.day == view.today)
                .map(|entry| u32::from(entry.minutes))
                .sum(),
            plan: Plan::of(&model, &open, view.today),
        }
    }

    /// Esc on My tasks closes one thing: an open menu, the search's focus, the compose bar, the
    /// selection, the chosen day. False when there was none, so the page may close.
    pub(super) fn leave_work(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.close_work_menu(window, cx) {
            return true;
        }
        let Some(work) = self.mine.as_mut().and_then(|mine| mine.work.as_mut()) else {
            return false;
        };
        let left = work.search.read(cx).focus_handle(cx).is_focused(window)
            || work.compose.take().is_some()
            || !mem::take(&mut self.list.chosen).is_empty()
            || work.day.take().is_some();
        if left {
            self.focus_mine(window, cx);
            cx.notify();
        }
        left
    }

    pub(super) fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Some(work) = self.work_mut() {
            work.tab = tab;
            self.list.chosen.clear();
        }
        cx.notify();
    }

    /// Narrows the open tasks to those due on `day`; the day already chosen, or none, shows all.
    pub(super) fn plan_day(&mut self, day: Option<Day>, cx: &mut Context<Self>) {
        if let Some(work) = self.work_mut() {
            work.day = day.filter(|day| work.day != Some(*day));
            work.tab = Tab::Assigned;
            self.list.chosen.clear();
        }
        cx.notify();
    }

    /// List or Board, with the selected task carried over where the other one shows it.
    pub(super) fn show_layout(
        &mut self,
        layout: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = self.selection();
        match self.work_mut() {
            Some(work) if work.layout != layout => work.layout = layout,
            _ => return,
        }
        // Built now, so the selected task can be scrolled to and focused.
        self.refresh_work(cx);
        self.focus_mine(window, cx);
        if let Some(id) = selected {
            match layout {
                Layout::List => {
                    self.list.go_to(id, window, cx);
                }
                Layout::Board => self.board.focus_card(id, window, cx),
            }
        }
        cx.notify();
    }

    /// The tasks a key or the bulk bar changes: on My tasks those ticked, else the selected one;
    /// on Home the focused row's.
    pub(super) fn aimed(&self, window: &Window) -> Vec<IssueId> {
        if self.showing(Screen::MyIssues) {
            self.targets()
        } else {
            self.focused_task(window).into_iter().collect()
        }
    }

    /// Opens the picker for `property` on `ids`. Tasks of several projects share dates,
    /// priorities, estimates and what a status is in any project, but not people, labels or sprints.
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
            Property::Priority | Property::Start | Property::Due | Property::Estimate => {
                self.open_picker_on(ids, property, window, cx);
            }
            _ if spread => {
                self.show_toast("Select tasks of one project to change this together.", cx);
            }
            _ => self.open_picker_on(ids, property, window, cx),
        }
    }

    /// What puts `id` in the group `key`: `Ok(None)` when it is there already or the group takes
    /// none, an error when its project has no such status.
    fn put_op(&self, id: IssueId, key: GroupKey, today: Day) -> Result<Option<Op>, &'static str> {
        if !key.takes() {
            return Ok(None);
        }
        let value = {
            let model = self.engine.model();
            let Some(issue) = model.issue(id) else {
                return Ok(None);
            };
            match key {
                GroupKey::Due(group) => {
                    let date = group.date(today);
                    let patch = IssuePatch {
                        due: Some(date.map_or(Set::Clear, Set::To)),
                        // Late today, it is on time again only without that time.
                        due_minute: (date.is_some() && date == issue.due).then_some(Set::Clear),
                        ..IssuePatch::default()
                    };
                    let moves = DueGroup::of(due_now(issue), today) != group;
                    return Ok(moves.then_some(Op::UpdateIssue { id, patch }));
                }
                GroupKey::Stage(stage) => {
                    let there = model
                        .states()
                        .any(|state| state.id == issue.state && StatusLook::of(state) == stage);
                    if there {
                        return Ok(None);
                    }
                    let to = stage_state(&model, issue.project, stage);
                    Value::State(to.ok_or(NO_STATUS)?)
                }
                GroupKey::Priority(level) => Value::Priority(level),
                _ => return Ok(None),
            }
        };
        Ok(self.pick_op(id, value))
    }

    /// Puts `ids` in the group `key`: a drop, a key, or the bulk bar's status. Undo takes it back.
    pub(in crate::views) fn put_in(
        &mut self,
        ids: &[IssueId],
        key: GroupKey,
        cx: &mut Context<Self>,
    ) {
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

    /// Where in `column` of the board `id` would land: the page keeps its own order.
    pub(in crate::views) fn landing(&self, id: IssueId, column: usize) -> Option<usize> {
        let sort = self.work()?.sort;
        let (GroupKey::Stage(stage), cards) = self.board.cards_in(column)? else {
            return None;
        };
        if let Some(at) = cards.iter().position(|card| *card == id) {
            return Some(at);
        }
        let open = !matches!(
            stage.category,
            StatusCategory::Done | StatusCategory::Canceled
        );
        let model = self.engine.model();
        let place = |id: &IssueId| {
            let issue = model.issue(*id)?;
            let project = model.project(issue.project)?;
            Some(rank(sort, open, issue, &project.key))
        };
        let moving = place(&id)?;
        Some(cards.partition_point(|card| place(card).is_some_and(|there| there < moving)))
    }

    /// Ctrl+arrows on the board: the selected card goes to the next column its project has a
    /// status for. Up and down say why the card stays.
    pub(in crate::views) fn move_mine(
        &mut self,
        columns: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(work) = self.work().filter(|work| work.layout == Layout::Board) else {
            return;
        };
        let Some(id) = self.board.active() else {
            return;
        };
        if columns == 0 {
            let by = work.sort.name().to_lowercase();
            return self.show_toast(format!("My tasks sorts its cards by {by}."), cx);
        }
        let next = {
            let model = self.engine.model();
            let project = model.issue(id).map(|issue| issue.project);
            self.board.beside(columns, |key| {
                matches!((key, project), (GroupKey::Stage(stage), Some(project))
                    if stage_state(&model, project, stage).is_some())
            })
        };
        if let Some((id, key)) = next {
            self.put_in(&[id], key, cx);
            self.board.focus_card(id, window, cx);
        }
    }

    /// A board column's +: the bar opens for a task in that status.
    pub(in crate::views) fn compose_in(
        &mut self,
        stage: StatusLook,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_compose(Some(stage), window, cx);
    }

    /// New task or a column's +: the bar opens on Assigned, for the project last open and due
    /// today.
    pub(super) fn open_compose(
        &mut self,
        stage: Option<StatusLook>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = self.task_project();
        let Some(project) = project else {
            return self.no_task_project(cx);
        };
        let Some(work) = self.mine.as_mut().and_then(|mine| mine.work.as_mut()) else {
            return;
        };
        // The new task shows up among the open ones.
        if mem::replace(&mut work.tab, Tab::Assigned) != Tab::Assigned {
            self.list.chosen.clear();
        }
        // What was typed stays when only the place changes.
        if let Some(compose) = &mut work.compose {
            compose.stage = stage;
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
                due: Some(today()),
                stage,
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
        let Some((field, project, due, stage)) = self.work().and_then(|work| {
            let compose = work.compose.as_ref()?;
            let field = compose.field.clone();
            Some((field, compose.project, compose.due, compose.stage))
        }) else {
            return;
        };
        let start = stage.map(|stage| stage_state(&self.engine.model(), project, stage));
        if start == Some(None) {
            return self.show_toast(NO_STATUS, cx);
        }
        let typed = field.read(cx).value();
        if let Some(title) = self.add_task(&typed, (project, start.flatten()), due, cx) {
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
