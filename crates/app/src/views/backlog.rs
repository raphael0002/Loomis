//! Backlog (G then B): where the open project's work is planned. The running sprint, the ones to
//! come and what waits stand under each other as groups that fold; tasks are dragged between them
//! and put in order. A sprint is a cycle; planning sets a task's cycle, unplanning clears it.
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use domain::{
    Action, BacklogOrder, CycleId, CyclePhase, Day, IssueId, IssueType, Priority, ProjectId,
    SortKey, StatusCategory, Target, UserId, can, in_backlog, phase, plan_target,
};
use gpui_kit::{
    AnyElement, ClickEvent, Div, Entity, FocusHandle, FontWeight, Pixels, Point, Rgba, Role,
    Stateful, Subscription, Task, Window,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
};

use super::{
    ChooseAll, NewSprint, OpenBacklog, Workspace,
    planning::{issue_key, today},
    project_header::{self, avatar_slots},
    sprints::{
        kit::{self, Person},
        lines::Walk,
        menu::{self, Look, Menus, Row},
        picks, sprint_name,
    },
};
use crate::{
    components::{
        charts::THIN,
        segmented::{self, Size},
    },
    icons::Icon,
    scale::px,
    theme::{self, Palette, StatusLook},
    ui::{self, tokens},
};

mod act;
mod charts;
mod drag;
mod group;
mod insights;
mod row;

/// A new sprint runs two weeks.
const SPRINT_DAYS: i32 = 14;

/// The type tabs. Improvements count as features and tasks as chores.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    All,
    Feature,
    Bug,
    Chore,
}

const KINDS: [(Kind, &str, &str); 4] = [
    (Kind::All, "All", "backlog-type-all"),
    (Kind::Feature, "Features", "backlog-type-features"),
    (Kind::Bug, "Bugs", "backlog-type-bugs"),
    (Kind::Chore, "Chores", "backlog-type-chores"),
];

/// What a new task can be, as the design names them.
const NEW_KINDS: [(IssueType, &str, Icon); 3] = [
    (IssueType::Feature, "Feature", Icon::TypeFeature),
    (IssueType::Bug, "Bug", Icon::TypeBug),
    (IssueType::Task, "Chore", Icon::TypeChore),
];

const ORDERS: [(BacklogOrder, &str); 4] = [
    (BacklogOrder::Manual, "Your order"),
    (BacklogOrder::Priority, "Priority"),
    (BacklogOrder::Smallest, "Smallest first"),
    (BacklogOrder::Newest, "Newest"),
];

impl Kind {
    const fn of(kind: IssueType) -> Self {
        match kind {
            IssueType::Feature | IssueType::Improvement => Self::Feature,
            IssueType::Bug => Self::Bug,
            IssueType::Task => Self::Chore,
        }
    }

    fn holds(self, kind: IssueType) -> bool {
        self == Self::All || self == Self::of(kind)
    }
}

pub(super) struct Screen {
    /// The screen itself, focused while it has no rows, so keys still work.
    pub(super) focus: FocusHandle,
    pub(super) walk: Walk,
    pub(super) menus: Menus,
    /// Narrows every group to tasks whose key, title or label holds it.
    search: Entity<InputState>,
    query: String,
    /// Whose tasks show; empty for everyone's.
    pub(super) people: Vec<UserId>,
    kind: Kind,
    kinds: [FocusHandle; 4],
    order: BacklogOrder,
    sort: FocusHandle,
    /// Whether the figures and charts show, and the button that opens them.
    insights: (bool, FocusHandle),
    /// Create sprint.
    create: FocusHandle,
    /// The groups folded away; `None` is what waits.
    folded: HashSet<Option<CycleId>>,
    /// Where the open field for a new task puts it, that task's title and its type.
    adding: Option<act::Place>,
    draft: Entity<InputState>,
    new_kind: IssueType,
    /// The sprint pressed with the right button, and where.
    aim: Option<(CycleId, Point<Pixels>)>,
    /// The task the pointer last lifted.
    drag: Option<IssueId>,
    /// Which way the page moves on under a dragged task, and what moves it.
    edge: f32,
    moving: Option<Task<()>>,
    /// The page as last worked out, and what from.
    plan: Option<(Source, Rc<Plan>)>,
    _inputs: [Subscription; 2],
}

pub(super) fn actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &OpenBacklog, window, cx| this.open_backlog(window, cx)))
        .on_action(cx.listener(|this, _: &NewSprint, window, cx| this.create_sprint(window, cx)))
}

/// One task as the page lists it.
struct Item {
    id: IssueId,
    key: String,
    title: String,
    number: u32,
    kind: IssueType,
    priority: Priority,
    points: Option<u16>,
    who: Option<Person>,
    label: Option<String>,
    /// Its status, and which of the look's pills shows it.
    status: (String, usize),
    sort_key: SortKey,
    /// Done work stays in its sprint: it has no way back to the backlog.
    done: bool,
    /// Whether it is part of another task.
    sub: bool,
}

impl Item {
    /// Whether it goes to one of `people`; an empty list holds all.
    fn is_for(&self, people: &[UserId]) -> bool {
        people.is_empty() || (self.who.as_ref()).is_some_and(|who| people.contains(&who.user))
    }

    /// Whether "key title label" holds `query` (already lowercase); an empty query holds all.
    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || format!(
                "{} {} {}",
                self.key,
                self.title,
                self.label.as_deref().unwrap_or_default()
            )
            .to_lowercase()
            .contains(query)
    }
}

/// The running sprint and every coming one: their tasks are planned already.
pub(super) fn open_sprints(cycles: &[&protocol::CycleRow], day: Day) -> HashSet<CycleId> {
    cycles
        .iter()
        .filter(|cycle| phase(cycle.starts, cycle.ends, cycle.completed, day) != CyclePhase::Ended)
        .map(|cycle| cycle.id)
        .collect()
}

/// A sprint that runs or is to come.
struct Sprint {
    id: CycleId,
    name: String,
    goal: String,
    starts: Day,
    ends: Day,
    phase: CyclePhase,
    /// The first of those to come.
    next: bool,
}

/// The tasks of one sprint, or those that wait.
struct Group {
    sprint: Option<Sprint>,
    items: Vec<Rc<Item>>,
}

impl Group {
    fn id(&self) -> Option<CycleId> {
        self.sprint.as_ref().map(|sprint| sprint.id)
    }

    fn name(&self) -> String {
        let sprint = self.sprint.as_ref();
        sprint.map_or_else(|| "Backlog".to_owned(), |sprint| sprint.name.clone())
    }

    fn points(&self) -> u32 {
        points(&self.items)
    }
}

/// What the plan is worked out from.
#[derive(PartialEq)]
struct Source {
    version: u64,
    project: ProjectId,
    today: Day,
    order: BacklogOrder,
}

/// The whole page: the running sprint, the ones to come by date, and last what waits.
struct Plan {
    groups: Vec<Group>,
    /// The points the team usually finishes, once a sprint has ended.
    capacity: Option<u32>,
    /// The sprint that a waiting task's button plans it into.
    target: Option<(CycleId, String)>,
    running: bool,
}

fn points(items: &[Rc<Item>]) -> u32 {
    items
        .iter()
        .filter_map(|item| item.points)
        .map(u32::from)
        .sum()
}

/// "1 item", "6 items".
fn count(n: usize) -> String {
    if n == 1 {
        "1 item".to_owned()
    } else {
        format!("{n} items")
    }
}

/// "1 point", "36 points".
pub(super) fn point_count(n: u32) -> String {
    if n == 1 {
        "1 point".to_owned()
    } else {
        format!("{n} points")
    }
}

impl Plan {
    /// Every group in one pass over the tasks. A sprint has the sub-tasks planned into it, which its
    /// figures count; in the backlog they stay with their parents.
    fn read(this: &Workspace, source: &Source) -> Self {
        let capacity = this.velocity_points(source.project);
        let model = this.engine.model();
        let slots = avatar_slots(&model);
        let states: HashMap<_, _> = model.states().map(|state| (state.id, state)).collect();
        let cycles = model.cycles(source.project);
        let phase_of = |cycle: &protocol::CycleRow| {
            phase(cycle.starts, cycle.ends, cycle.completed, source.today)
        };
        let target = plan_target(&cycles, |cycle| phase_of(cycle));
        let next = target.filter(|cycle| phase_of(cycle) == CyclePhase::Upcoming);
        let mut open: Vec<_> = cycles
            .iter()
            .filter(|cycle| phase_of(cycle) != CyclePhase::Ended)
            .collect();
        open.sort_by_key(|cycle| cycle.starts);
        let mut groups: Vec<Group> = open
            .iter()
            .map(|cycle| Group {
                sprint: Some(Sprint {
                    id: cycle.id,
                    name: sprint_name(cycle),
                    goal: cycle.goal.clone(),
                    starts: cycle.starts,
                    ends: cycle.ends,
                    phase: phase_of(cycle),
                    next: next.is_some_and(|next| next.id == cycle.id),
                }),
                items: Vec::new(),
            })
            .collect();
        groups.push(Group {
            sprint: None,
            items: Vec::new(),
        });
        let rest = groups.len() - 1;
        let places: HashMap<_, _> = open.iter().enumerate().map(|(at, c)| (c.id, at)).collect();
        for issue in model.issues() {
            if issue.project != source.project || issue.archived || issue.triage {
                continue;
            }
            let look = states.get(&issue.state).map(|state| StatusLook::of(state));
            let category = look.map_or(StatusCategory::Todo, |look| look.category);
            let place = issue.cycle.and_then(|cycle| places.get(&cycle).copied());
            let at = match place {
                // Committed work: not canceled, as on Sprints.
                Some(at) if category != StatusCategory::Canceled => at,
                None if in_backlog(category, issue.parent.is_none(), false) => rest,
                _ => continue,
            };
            let named = states.get(&issue.state).map(|state| state.name.clone());
            let who = issue.assignee.and_then(|user| model.member(user));
            let label = issue.labels.first().and_then(|label| model.label(*label));
            groups[at].items.push(Rc::new(Item {
                id: issue.id,
                key: issue_key(&model, issue),
                title: issue.title.clone(),
                number: issue.number,
                kind: issue.issue_type,
                priority: issue.priority,
                points: issue.estimate,
                who: who.map(|member| Person {
                    user: member.user,
                    name: member.name.clone(),
                    slot: slots.get(&member.user).copied(),
                }),
                label: label.map(|label| label.name.clone()),
                status: (
                    named.unwrap_or_else(|| "No status".to_owned()),
                    look.map_or(0, StatusLook::slot),
                ),
                sort_key: issue.sort_key.clone(),
                done: category == StatusCategory::Done,
                sub: issue.parent.is_some(),
            }));
        }
        for group in &mut groups {
            let rank = |item: &Item| source.order.rank(item.priority, item.points, item.number);
            (group.items).sort_by(|a, b| {
                (rank(a), &a.sort_key, a.number).cmp(&(rank(b), &b.sort_key, b.number))
            });
        }
        Self {
            running: open
                .iter()
                .any(|cycle| phase_of(cycle) == CyclePhase::Current),
            target: target.map(|cycle| (cycle.id, sprint_name(cycle))),
            groups,
            capacity,
        }
    }

    fn items(&self) -> impl Iterator<Item = &Rc<Item>> {
        self.groups.iter().flat_map(|group| &group.items)
    }
}

impl Screen {
    /// Whether the tabs, the search and the people picked let `item` through.
    fn lets(&self, item: &Item) -> bool {
        self.kind.holds(item.kind) && item.matches(&self.query) && item.is_for(&self.people)
    }
}

impl Workspace {
    pub(super) fn open_backlog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast(self.no_project_yet(), cx);
        }
        if self.backlog.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search tasks"));
            let searched = cx.subscribe_in(&search, window, |this, search, event, _, cx| {
                if let InputEvent::Change = event
                    && let Some(screen) = &mut this.backlog
                {
                    screen.query = search.read(cx).value().trim().to_lowercase();
                    cx.notify();
                }
            });
            let hint = "What needs doing? Enter adds it";
            let draft = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            let added = cx.subscribe_in(&draft, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.add_backlog_item(window, cx);
                }
            });
            let screen = Screen {
                focus: cx.focus_handle(),
                walk: Walk::new(),
                menus: Menus::default(),
                search,
                query: String::new(),
                people: Vec::new(),
                kind: Kind::All,
                kinds: [(); 4].map(|()| cx.focus_handle().tab_stop(true)),
                order: BacklogOrder::Manual,
                sort: cx.focus_handle().tab_stop(true),
                insights: (false, cx.focus_handle().tab_stop(true)),
                create: cx.focus_handle().tab_stop(true),
                folded: HashSet::new(),
                adding: None,
                draft,
                new_kind: IssueType::Feature,
                aim: None,
                drag: None,
                edge: 0.,
                moving: None,
                plan: None,
                _inputs: [searched, added],
            };
            screen.focus.focus(window, cx);
            self.backlog = Some(screen);
        }
        cx.notify();
    }

    /// True if the page was open; the issues come back.
    pub(super) fn close_backlog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.backlog.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// The page's groups, worked out again only when something they are read from has changed.
    fn backlog_plan(&mut self, project: ProjectId) -> Option<Rc<Plan>> {
        let source = Source {
            version: self.engine.watch().borrow().version,
            project,
            today: today(),
            order: self.backlog.as_ref()?.order,
        };
        if let Some((from, plan)) = &self.backlog.as_ref()?.plan
            && *from == source
        {
            return Some(plan.clone());
        }
        let plan = Rc::new(Plan::read(self, &source));
        self.backlog.as_mut()?.plan = Some((source, plan.clone()));
        Some(plan)
    }

    /// The tasks that show, from the top of the page down.
    fn backlog_order(&mut self) -> Vec<IssueId> {
        let plan = self.selected.and_then(|project| self.backlog_plan(project));
        let (Some(plan), Some(screen)) = (plan, &self.backlog) else {
            return Vec::new();
        };
        let open = (plan.groups.iter()).filter(|group| !screen.folded.contains(&group.id()));
        open.flat_map(|group| &group.items)
            .filter(|item| screen.lets(item))
            .map(|item| item.id)
            .collect()
    }

    fn pick_backlog(&mut self, cx: &mut Context<Self>) {
        let all = self.backlog_order();
        if let Some(screen) = &mut self.backlog {
            screen.walk.picked = all;
            cx.notify();
        }
    }

    /// J and K: the next or previous task, from one group into the next.
    pub(super) fn step_backlog(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panel_shown() {
            return;
        }
        let order = self.backlog_order();
        if let Some(screen) = &mut self.backlog {
            screen.walk.step(&order, delta, window, cx);
        }
    }

    /// Whether the user may plan `project`'s issues, and whether they may start sprints.
    pub(super) fn may_plan(&self, project: ProjectId) -> (bool, bool) {
        let model = self.engine.model();
        let (Some(actor), Some(row)) = (model.actor(Some(project)), model.project(project)) else {
            return (false, false);
        };
        let target = Target {
            visibility: row.visibility,
            assignee: None,
        };
        (
            can(&actor, Action::EditIssue, &target),
            can(&actor, Action::ManageProject, &target),
        )
    }

    fn show_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.backlog {
            screen.kind = kind;
            cx.notify();
        }
    }

    /// Folds a group away, or opens it.
    fn fold_backlog(&mut self, group: Option<CycleId>, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.backlog {
            if !screen.folded.remove(&group) {
                screen.folded.insert(group);
            }
            cx.notify();
        }
    }
}

/// The Backlog page in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.backlog.as_ref()?;
    let p = theme::palette(cx);
    let project = this.selected?;
    let width = this.page_width(window);
    let may = this.may_plan(project);
    let plan = this.backlog_plan(project)?;
    let shows = this.backlog.as_ref()?.insights.0;
    let insights = shows.then(|| insights::render(this, project, &plan, width, &p, window, cx));
    let toolbar = toolbar(this, &plan, window, &p, cx);
    let create = this.backlog.as_ref().filter(|_| may.1).map(|screen| {
        ui::primary("sprint-new", "Create sprint", &screen.create, &p)
            .on_click(cx.listener(|this, _, window, cx| this.create_sprint(window, cx)))
            .child(ui::icon(Icon::Plus, 14., p.on_primary))
            .child(ui::words("Create sprint"))
            .into_any_element()
    });
    let header = project_header::top(this, project, ("backlog-team", create), window, &p, cx);
    let none = (plan.groups.len() == 1).then(|| no_sprint(may.1, &tokens::page(p.mode)));
    let mut listed = Vec::new();
    let mut groups = Vec::new();
    for (at, group) in plan.groups.iter().enumerate() {
        let screen = this.backlog.as_ref()?;
        let rows = (!screen.folded.contains(&group.id())).then(|| {
            let items = group.items.iter().filter(|item| screen.lets(item));
            let target = plan.target.clone().filter(|_| group.sprint.is_none());
            row::rows(
                items.cloned().collect(),
                (width, group.id(), target),
                may.0,
                cx,
            )
        });
        if let Some((ids, _)) = &rows {
            listed.extend_from_slice(ids);
        }
        let drawn = group::Shown {
            at,
            group,
            rows,
            capacity: plan.capacity,
            may,
            running: plan.running,
        };
        groups.push(group::render(this, drawn, window, &p, cx));
    }
    let bar = picks::bulk_bar(this, &listed, &p, cx);
    let menu = group::head_menu(this, &p, cx);
    let screen = this.backlog.as_ref()?;
    let scroll = div()
        .id("backlog-scroll")
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&screen.walk.scroll)
        .child(
            div()
                .pt(px(22.))
                .px(px(28.))
                .pb(px(72.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(header)
                .child(toolbar)
                .children(insights)
                .children(none)
                .children(groups),
        );
    let root = div()
        .id("backlog")
        .key_context("Backlog")
        .track_focus(&screen.focus)
        .role(Role::Region)
        .aria_label("Backlog")
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .on_action(cx.listener(|this, _: &ChooseAll, _, cx| this.pick_backlog(cx)))
        .child(scroll)
        .children(bar)
        .children(menu);
    let root = drag::follow(act::keys(root, cx), cx);
    Some(picks::keys(root, cx).into_any_element())
}

/// What sprints are for, while the project has none that runs or is to come.
fn no_sprint(may_start: bool, page: &tokens::PageColors) -> Stateful<Div> {
    let text = if may_start {
        "A sprint is two weeks of work picked from the backlog. Press Create sprint, then drag \
         tasks into it."
    } else {
        "A sprint is two weeks of work picked from the backlog. Project leads create them."
    };
    div()
        .id("no-sprint")
        .debug_selector(|| "no-sprint".to_owned())
        .role(Role::Label)
        .aria_label(text)
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(16.))
        .py(px(14.))
        .rounded(px(14.))
        .border_1()
        .border_dashed()
        .border_color(page.b2)
        .text_size(px(13.))
        .text_color(page.mu)
        .child(ui::icon(Icon::Bolt, 15., page.mu))
        .child(div().flex_1().min_w_0().child(text))
}

/// The type tabs with their counts, the search, the order and Insights.
fn toolbar(
    this: &mut Workspace,
    plan: &Plan,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let Some(screen) = &this.backlog else {
        return div();
    };
    let kind = screen.kind;
    let narrow = this.page_width(window) <= THIN;
    let tabs: Vec<_> = KINDS
        .iter()
        .zip(&screen.kinds)
        .map(|((each, name, id), handle)| {
            let each = *each;
            let n = plan.items().filter(|item| each.holds(item.kind)).count();
            segmented::tab(
                (*id).into(),
                format!("{name}, {n}"),
                each == kind,
                handle,
                Size::Large,
                p.mode,
            )
            .px(px(if narrow { 6. } else { 13. }))
            .gap(px(if narrow { 4. } else { 7. }))
            .on_click(cx.listener(move |this, _, _, cx| this.show_kind(each, cx)))
            .child(*name)
            .child(
                div()
                    .font_features(theme::tabular())
                    .text_size(px(12.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(page.mu)
                    .child(n.to_string()),
            )
        })
        .collect();
    let search = screen.search.clone();
    let (shows, focus) = screen.insights.clone();
    let insights = ui::outlined("backlog-insights", "Insights", &focus, p)
        .px(px(12.))
        .rounded(px(10.))
        .border_color(page.b2)
        .gap(px(7.))
        .when(shows, |button| button.bg(page.hov))
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(screen) = &mut this.backlog {
                screen.insights.0 = !screen.insights.0;
                cx.notify();
            }
        }))
        .child(ui::icon(Icon::Trend, 15., page.tx))
        .child(ui::words("Insights"));
    let sort = sort_button(this, p, cx);
    let search = kit::search_field(
        ("backlog-search", "Search the backlog and its sprints"),
        (&search, 200.),
        window,
        &page,
        cx,
    );
    div()
        .flex()
        .flex_wrap()
        .justify_end()
        .items_center()
        .gap(px(10.))
        .child(
            segmented::track("backlog-types", "Type", Size::Large, p.mode)
                .mr_auto()
                .children(tabs),
        )
        .child(search)
        .child(sort)
        .child(insights)
}

/// "Sort: Your order" and its menu.
fn sort_button(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let Some(screen) = &this.backlog else {
        return div();
    };
    let (order, focus) = (screen.order, screen.sort.clone());
    let look = Look {
        title: "Sort by".into(),
        width: 180.,
        right: false,
        under: 36.,
    };
    let rows = |_: &Workspace| {
        let row = |(each, name): &(BacklogOrder, &'static str)| {
            let each = *each;
            Row::new(*name, move |this, _, cx| {
                if let Some(screen) = &mut this.backlog {
                    screen.order = each;
                    cx.notify();
                }
            })
            .on(each == order)
        };
        ORDERS.iter().map(row).collect()
    };
    let menu = menu::under(this, "backlog-sort", &look, rows, p, cx);
    let button = ui::outlined("backlog-sort", "Sort by", &focus, p)
        .px(px(12.))
        .rounded(px(10.))
        .border_color(page.b2)
        .gap(px(7.))
        .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
            this.press_menu(&"backlog-sort".into(), event, window, cx);
        }))
        .child(ui::icon(Icon::Sort, 15., page.tx))
        .child(ui::words(format!("Sort: {}", order_name(order))))
        .child(ui::icon(Icon::ChevronDown, 12., page.tx));
    div().relative().child(button).children(menu)
}

fn order_name(order: BacklogOrder) -> &'static str {
    let found = ORDERS.iter().find(|(each, _)| *each == order);
    found.map_or("Your order", |(_, name)| *name)
}

/// Each person's planned points in join order with their colour, then nobody's; none at 0.
fn by_person(items: &[Rc<Item>], p: &Palette) -> Vec<(u32, Rgba)> {
    let page = tokens::page(p.mode);
    let mut people: Vec<(Option<&Person>, u32)> = Vec::new();
    for item in items {
        let points = u32::from(item.points.unwrap_or(0));
        match people.iter_mut().find(|(who, _)| *who == item.who.as_ref()) {
            Some((_, sum)) => *sum += points,
            None => people.push((item.who.as_ref(), points)),
        }
    }
    people.retain(|(_, points)| *points > 0);
    people.sort_by_key(|(who, _)| who.map_or((true, None), |person| (false, person.slot)));
    let ink = |who: Option<&Person>| {
        let face = who.and_then(|person| person.slot);
        face.map_or(page.mu2, |face| tokens::person(face.slot))
    };
    people
        .into_iter()
        .map(|(who, points)| (points, ink(who)))
        .collect()
}
