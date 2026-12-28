//! Backlog (G then B): the open project's unplanned items beside the sprint they are planned into
//! (`Backlog.dc.html`). A sprint is a cycle; planning sets an issue's cycle, unplanning clears
//! it. Project leads make the next two-week sprint from here when none is planned.
use std::collections::{HashMap, HashSet};

use domain::{
    Action, BacklogHealth, BacklogOrder, CycleId, CyclePhase, Day, IssueId, IssueType, Priority,
    ProjectId, StatusCategory, Target, UserId, can, held_days, in_backlog, over_capacity, phase,
    plan_target, rounded_percent, unfinished,
};
use gpui_kit::{
    AnyElement, ClickEvent, Div, Entity, FocusHandle, Focusable as _, FontWeight, Rgba, Role,
    SharedString, Stateful, Subscription, Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    relative, transparent_black,
};
use protocol::{IssuePatch, Op, Set};
use uuid::Uuid;

use super::{
    ChooseAll, OpenBacklog, Workspace,
    board::DraggedCard,
    panel::type_label,
    planning::{day_text, issue_key, today},
    project_header::avatar_slots,
    sprints::{
        self, dates,
        kit::{self, Figure, Person},
        lines::{Line, Rows, Walk, lines},
        menu::{self, Look, Mark, Menus, Row},
        picks::{self, check, glyph},
        sprint_name,
    },
    team,
};
use crate::{
    components::{
        charts::{THIN, card},
        segmented::{self, Size},
    },
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
};

mod charts;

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

/// What a new item can be, as the design names them.
const NEW_KINDS: [(IssueType, &str, Icon); 3] = [
    (IssueType::Feature, "Feature", Icon::TypeFeature),
    (IssueType::Bug, "Bug", Icon::TypeBug),
    (IssueType::Task, "Chore", Icon::TypeChore),
];

const ORDERS: [(BacklogOrder, &str); 3] = [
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
    /// Narrows both lists to items whose key, title or label holds it.
    search: Entity<InputState>,
    query: String,
    /// Whose items show; empty for everyone's.
    pub(super) people: Vec<UserId>,
    kind: Kind,
    kinds: [FocusHandle; 4],
    order: BacklogOrder,
    sort: FocusHandle,
    /// Whether the charts show, and the button that hides them.
    charts: (bool, FocusHandle),
    view: FocusHandle,
    new_item: FocusHandle,
    /// The next item's title, added by Enter, and its type.
    draft: Entity<InputState>,
    new_kind: IssueType,
    new_kind_focus: FocusHandle,
    /// Start sprint, or New sprint when there is none.
    start: FocusHandle,
    /// The item the pointer last lifted.
    drag: Option<IssueId>,
    _inputs: [Subscription; 2],
}

pub(super) fn actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &OpenBacklog, window, cx| this.open_backlog(window, cx)))
}

/// One issue as the page lists it.
#[derive(Clone)]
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
    /// Done work stays in its sprint: it has no way back to the backlog.
    done: bool,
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

/// The sprint the backlog plans into: the next one, else the running one.
struct Planned {
    id: CycleId,
    name: String,
    starts: Day,
    ends: Day,
    phase: CyclePhase,
    /// A sprint runs, this one or an earlier one: no other starts before it ends.
    running: bool,
    /// The points still open in the other sprints that run or are to come.
    elsewhere: u32,
    items: Vec<Item>,
}

fn points(items: &[Item]) -> u32 {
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
fn point_count(n: u32) -> String {
    if n == 1 {
        "1 point".to_owned()
    } else {
        format!("{n} points")
    }
}

/// How many items of each type.
fn type_counts(planned: &[Item], backlog: &[Item]) -> [usize; 4] {
    KINDS.map(|(each, _, _)| {
        let all = planned.iter().chain(backlog);
        all.filter(|item| each.holds(item.kind)).count()
    })
}

impl Workspace {
    pub(super) fn open_backlog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast(self.no_project_yet(), cx);
        }
        if self.backlog.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search backlog"));
            let searched = cx.subscribe_in(&search, window, |this, search, event, _, cx| {
                if let InputEvent::Change = event
                    && let Some(screen) = &mut this.backlog
                {
                    screen.query = search.read(cx).value().trim().to_lowercase();
                    cx.notify();
                }
            });
            let draft =
                cx.new(|cx| InputState::new(window, cx).placeholder("Add an item and press Enter"));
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
                order: BacklogOrder::Priority,
                sort: cx.focus_handle().tab_stop(true),
                charts: (true, cx.focus_handle().tab_stop(true)),
                view: cx.focus_handle().tab_stop(true),
                new_item: cx.focus_handle().tab_stop(true),
                draft,
                new_kind: IssueType::Feature,
                new_kind_focus: cx.focus_handle().tab_stop(true),
                start: cx.focus_handle().tab_stop(true),
                drag: None,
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

    /// Both lists' items the tabs and the search let through, as drawn: the backlog, then the
    /// sprint.
    fn backlog_order(&self) -> Vec<IssueId> {
        let (Some(project), Some(screen)) = (self.selected, &self.backlog) else {
            return Vec::new();
        };
        let (backlog, target) = self.plan_board(project);
        let planned = target.map_or_else(Vec::new, |target| target.items);
        backlog
            .iter()
            .chain(&planned)
            .filter(|item| {
                screen.kind.holds(item.kind)
                    && item.matches(&screen.query)
                    && item.is_for(&screen.people)
            })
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

    /// J and K: the next or previous item, through the backlog's rows into the sprint's.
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

    /// Starts a sprint after the last one, or today if none is still running.
    fn new_sprint(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        let day = today();
        let (starts, clash) = {
            let model = self.engine.model();
            let cycles = model.cycles(project);
            let starts = cycles
                .iter()
                .filter_map(|cycle| held_days(cycle.starts, cycle.ends, cycle.completed))
                .map(|(_, last)| last.plus(1))
                .max()
                .map_or(day, |next| next.max(day));
            let ends = starts.plus(SPRINT_DAYS - 1);
            let clash = model.cycle_on(project, None, (starts, ends)).is_some();
            (starts, clash)
        };
        if clash {
            return self.show_toast("Those days overlap another sprint.", cx);
        }
        let ends = starts.plus(SPRINT_DAYS - 1);
        let op = Op::CreateCycle {
            id: CycleId::from_uuid(Uuid::now_v7()),
            project,
            starts,
            ends,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            let text = format!(
                "New sprint from {} to {}.",
                day_text(starts, day),
                day_text(ends, day)
            );
            self.show_undo(text, step, cx);
        }
    }

    /// Puts `issue` in `sprint`, or back in the backlog with `None`, and says so.
    fn plan(
        &mut self,
        issue: IssueId,
        sprint: Option<(CycleId, String)>,
        key: &str,
        cx: &mut Context<Self>,
    ) {
        let op = Op::UpdateIssue {
            id: issue,
            patch: IssuePatch {
                cycle: Some(sprint.as_ref().map_or(Set::Clear, |(id, _)| Set::To(*id))),
                ..IssuePatch::default()
            },
        };
        if let Some(step) = self.edit(vec![op], cx) {
            let text = sprint.map_or_else(
                || format!("{key} moved back to the backlog"),
                |(_, name)| format!("{key} planned in {name}"),
            );
            self.show_undo(text, step, cx);
        }
    }

    /// Start sprint brings its first day forward to today; its last day stays. One planned over
    /// the team's pace waits until something moves back.
    fn start_sprint(
        &mut self,
        id: CycleId,
        name: &str,
        ends: Day,
        (planned, capacity): (u32, Option<u32>),
        cx: &mut Context<Self>,
    ) {
        if let Some(over) = over(planned, capacity) {
            let text = format!(
                "{name} is {} over. Move something back first.",
                point_count(over)
            );
            return self.show_toast(text, cx);
        }
        let text = format!("{name} started today with {}", point_count(planned));
        self.set_sprint_days(id, (today(), ends), Some(text), cx);
    }

    fn show_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.backlog {
            screen.kind = kind;
            cx.notify();
        }
    }

    /// Enter in the add row: a new item in the project's To do, and the row ready for the next.
    /// The tabs go back to All, or the item could vanish under them.
    fn add_backlog_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(project), Some(screen)) = (self.selected, &self.backlog) else {
            return;
        };
        let (draft, issue_type) = (screen.draft.clone(), screen.new_kind);
        let title = draft.read(cx).value().trim().to_owned();
        if title.is_empty() || !self.can_write(cx) {
            return;
        }
        let place = self
            .group_state(project, 0)
            .and_then(|state| Some((state, self.end_of(project, state)?)));
        let Some((state, sort_key)) = place else {
            return self.show_toast("The project is still loading. Try again in a moment.", cx);
        };
        let op = Op::CreateIssue {
            id: IssueId::from_uuid(Uuid::now_v7()),
            project,
            title: title.clone(),
            description_md: String::new(),
            state,
            issue_type,
            priority: Priority::None,
            assignee: None,
            sort_key,
        };
        if !self.mutate(op, cx) {
            return;
        }
        draft.update(cx, |draft, cx| draft.set_value("", window, cx));
        self.show_kind(Kind::All, cx);
        // The server numbers it, so it has no key to name yet.
        self.show_toast(format!("“{title}” added to the backlog"), cx);
    }

    /// The backlog (open top-level issues in no running or coming sprint, in the order picked)
    /// and the sprint it plans into. Sub-issues stay with their parents.
    fn plan_board(&self, project: ProjectId) -> (Vec<Item>, Option<Planned>) {
        let model = self.engine.model();
        let day = today();
        let slots = avatar_slots(&model);
        let states: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
        let cycles = model.cycles(project);
        let target = plan_target(&cycles, |cycle| {
            phase(cycle.starts, cycle.ends, cycle.completed, day)
        });
        let planned = open_sprints(&cycles, day);
        let mut issues: Vec<_> = model
            .issues()
            .filter(|issue| issue.project == project && !issue.archived && !issue.triage)
            .collect();
        issues.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        let category = |issue: &protocol::IssueRow| {
            states
                .get(&issue.state)
                .copied()
                .unwrap_or(StatusCategory::Todo)
        };
        let item = |issue: &protocol::IssueRow| Item {
            id: issue.id,
            done: category(issue) == StatusCategory::Done,
            key: issue_key(&model, issue),
            title: issue.title.clone(),
            number: issue.number,
            kind: issue.issue_type,
            priority: issue.priority,
            points: issue.estimate,
            who: issue
                .assignee
                .and_then(|user| model.member(user))
                .map(|member| Person {
                    user: member.user,
                    name: member.name.clone(),
                    slot: slots.get(&member.user).copied(),
                }),
            label: issue
                .labels
                .first()
                .and_then(|label| model.label(*label))
                .map(|label| label.name.clone()),
        };
        let mut backlog: Vec<Item> = issues
            .iter()
            .filter(|issue| {
                in_backlog(
                    category(issue),
                    issue.parent.is_none(),
                    issue.cycle.is_some_and(|cycle| planned.contains(&cycle)),
                )
            })
            .map(|issue| item(issue))
            .collect();
        let order = self
            .backlog
            .as_ref()
            .map_or(BacklogOrder::Priority, |screen| screen.order);
        // Stable, so equal items keep their order.
        backlog.sort_by_key(|item| order.rank(item.priority, item.points, item.number));
        let running = cycles.iter().any(|cycle| {
            phase(cycle.starts, cycle.ends, cycle.completed, day) == CyclePhase::Current
        });
        let target = target.map(|cycle| Planned {
            id: cycle.id,
            name: sprint_name(cycle),
            starts: cycle.starts,
            ends: cycle.ends,
            phase: phase(cycle.starts, cycle.ends, cycle.completed, day),
            running,
            elsewhere: issues
                .iter()
                .filter(|issue| {
                    issue
                        .cycle
                        .is_some_and(|of| of != cycle.id && planned.contains(&of))
                        && issue.parent.is_none()
                        && unfinished(category(issue))
                })
                .filter_map(|issue| issue.estimate)
                .map(u32::from)
                .sum(),
            // Committed work: top level, not canceled (as on Sprints).
            items: issues
                .iter()
                .filter(|issue| {
                    issue.cycle == Some(cycle.id)
                        && issue.parent.is_none()
                        && category(issue) != StatusCategory::Canceled
                })
                .map(|issue| item(issue))
                .collect(),
        });
        (backlog, target)
    }
}

/// How many points `planned` stands above `capacity`, when it does.
fn over(planned: u32, capacity: Option<u32>) -> Option<u32> {
    over_capacity(planned, capacity?)
}

/// Where a row's button or a drag sends an item.
#[derive(Clone)]
enum Move {
    Into(CycleId, String),
    Out,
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
    let (may_plan, may_start) = this.may_plan(project);
    let (backlog, target) = this.plan_board(project);
    let capacity = this.velocity_points(project);
    let screen = this.backlog.as_ref()?;
    let (query, kind, charts) = (screen.query.clone(), screen.kind, screen.charts.0);
    let people = screen.people.clone();
    let planned = target.as_ref().map_or(&[][..], |target| &target.items[..]);
    let counts = type_counts(planned, &backlog);
    let strip = {
        let figures = health(planned, &backlog, target.as_ref(), &p);
        kit::figures("backlog-health", "Backlog health", figures, &p)
    };
    let all_points = points(planned) + points(&backlog);
    let summary = format!("{} \u{b7} {}", count(counts[0]), point_count(all_points));
    let lists = (target.as_ref(), &backlog[..]);
    let charts =
        charts.then(|| charts::render(this, project, lists, (capacity, width), &p, window, cx));
    // Which list the item under the pointer comes from: true for the sprint.
    let from_sprint = screen
        .drag
        .filter(|_| cx.has_active_drag())
        .map(|id| planned.iter().any(|item| item.id == id));
    let shown = |item: &Item| kind.holds(item.kind) && item.matches(&query) && item.is_for(&people);
    let sprint_rows = rows(
        planned.iter().filter(|item| shown(item)).cloned().collect(),
        (width, true),
        move |item| (may_plan && !item.done).then_some(Move::Out),
        cx,
    );
    let into = target
        .as_ref()
        .filter(|_| may_plan)
        .map(|target| Move::Into(target.id, target.name.clone()));
    let rest = (backlog.len(), points(&backlog));
    let backlog_rows = rows(
        backlog.into_iter().filter(shown).collect(),
        (width, false),
        move |_| into.clone(),
        cx,
    );
    // Not `backlog_order`, which would read every issue again.
    let listed = [&backlog_rows.0[..], &sprint_rows.0[..]].concat();
    let toolbar = toolbar(this, counts, window, &p, cx);
    let header = header(this, project, summary, &p, cx);
    let left = rest_card(this, backlog_rows, rest, (may_plan, window), &p, cx);
    let right = match &target {
        Some(target) => sprint_card(
            this,
            target,
            sprint_rows,
            (capacity, may_start, from_sprint == Some(false)),
            &p,
            cx,
        ),
        None => no_sprint(this, may_start, &p, cx),
    };
    let bar = picks::bulk_bar(this, &listed, &p, cx);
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
                .pb(px(40.))
                .flex()
                .flex_col()
                .gap(px(18.))
                .child(header)
                .child(sprints::rise("backlog-health-in", strip, 0))
                .children(charts)
                .child(toolbar)
                .child(columns(width, left, right)),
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
        .children(bar);
    Some(picks::keys(root, cx).into_any_element())
}

/// The two cards side by side, equally wide; one under the other on a narrow page.
fn columns(width: f32, left: Stateful<Div>, right: Stateful<Div>) -> Div {
    let columns = div().flex().gap(px(16.));
    if width <= 980. {
        return columns
            .flex_col()
            .child(sprints::rise("backlog-rest-in", left, 0))
            .child(sprints::rise("backlog-sprint-in", right, 50));
    }
    let half = |card: Stateful<Div>| card.flex_grow(1.).flex_basis(px(0.));
    columns
        .items_start()
        .child(sprints::rise("backlog-rest-in", half(left), 0))
        .child(sprints::rise("backlog-sprint-in", half(right), 50))
}

/// Waiting to be planned, planned for the sprint, high priority and without an owner.
fn health(
    planned: &[Item],
    backlog: &[Item],
    target: Option<&Planned>,
    p: &Palette,
) -> [Figure; 4] {
    let page = tokens::page(p.mode);
    let mut health = BacklogHealth::default();
    for (items, is_planned) in [(backlog, false), (planned, true)] {
        for item in items {
            health.add(item.priority, item.points, item.who.is_some(), is_planned);
        }
    }
    let all_points = health.waiting_points + health.planned_points;
    let share = |part: u32, all: u32| ui::share(part.into(), all.into());
    let figure = |name: SharedString, meta: String, value: String, (part, all, ink)| Figure {
        name,
        meta,
        meta_ink: page.mu,
        value,
        parts: vec![(share(part, all), ink)],
        mark: None,
    };
    let items = |n: u32| count(usize::try_from(n).unwrap_or(usize::MAX));
    let owners = figure(
        "Without an owner".into(),
        if health.unowned > 0 {
            "Assign before planning".to_owned()
        } else {
            "All assigned".to_owned()
        },
        items(health.unowned),
        (health.unowned, health.items(), tokens::MARK_DOING),
    );
    [
        figure(
            "Waiting to be planned".into(),
            items(health.waiting),
            format!("{} pts", health.waiting_points),
            (health.waiting_points, all_points, page.b4),
        ),
        figure(
            target.map_or_else(
                || "Planned".into(),
                |target| format!("Planned for {}", target.name).into(),
            ),
            items(health.planned),
            format!("{} pts", health.planned_points),
            (health.planned_points, all_points, page.acc),
        ),
        figure(
            "High priority".into(),
            format!("{} of {}", health.high, health.items()),
            items(health.high),
            (health.high, health.items(), tokens::MARK_LATE),
        ),
        Figure {
            meta_ink: if health.unowned > 0 {
                page.warn_fg
            } else {
                page.ok_fg
            },
            ..owners
        },
    ]
}

/// Breadcrumb, title and summary, the team and View sprints.
fn header(
    this: &mut Workspace,
    project: ProjectId,
    summary: String,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let stack = team::stack(this, project, "backlog-team", p, cx);
    let name = this
        .engine
        .model()
        .project(project)
        .map_or_else(String::new, |row| row.name.clone());
    let view = this.backlog.as_ref().map(|screen| {
        ui::outlined("backlog-view-sprints", "View sprints", &screen.view, p)
            .px(px(12.))
            .rounded(px(10.))
            .border_color(page.b2)
            .gap(px(7.))
            .on_click(cx.listener(|this, _, window, cx| this.open_sprints(window, cx)))
            .child(ui::icon(Icon::Bolt, 15., page.tx))
            .child(ui::words("View sprints"))
    });
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap_x(px(16.))
        .gap_y(px(12.))
        .child(
            div()
                .flex_1()
                .min_w(px(240.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(ui::breadcrumb(
                    "backlog-crumbs",
                    [this.title.clone(), name.into()],
                    "Backlog",
                    &page,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(10.))
                        .gap_y(px(8.))
                        .child(kit::title("backlog-title", "Backlog".to_owned(), &page))
                        .child(
                            div()
                                .id("backlog-summary")
                                .role(Role::Label)
                                .aria_label(SharedString::from(summary.clone()))
                                .text_size(px(13.))
                                .text_color(page.mu)
                                .child(summary),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .child(stack)
                .children(view),
        )
}

/// The type tabs with their counts, the search, the order and New item.
fn toolbar(
    this: &mut Workspace,
    counts: [usize; 4],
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
        .zip(counts)
        .map(|(((each, name, id), handle), n)| {
            let each = *each;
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
    let (search, new_item) = (screen.search.clone(), screen.new_item.clone());
    let (charts, focus) = screen.charts.clone();
    let charts = card::toggle("backlog-charts", charts, &focus, p).on_click(cx.listener(
        |this, _, _, cx| {
            if let Some(screen) = &mut this.backlog {
                screen.charts.0 = !screen.charts.0;
                cx.notify();
            }
        },
    ));
    let sort = sort_button(this, p, cx);
    let search = kit::search_field(
        ("backlog-search", "Search backlog"),
        (&search, 200.),
        window,
        &page,
        cx,
    );
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .child(segmented::track("backlog-types", "Type", Size::Large, p.mode).children(tabs))
        .child(div().flex_1())
        .child(search)
        .child(charts)
        .child(sort)
        .child(
            ui::primary("backlog-new-item", "New item", &new_item, p)
                .on_click(cx.listener(|this, _, window, cx| {
                    let draft = this.backlog.as_ref().map(|screen| screen.draft.clone());
                    if let Some(draft) = draft {
                        draft.focus_handle(cx).focus(window, cx);
                    }
                }))
                .child(ui::icon(Icon::Plus, 14., page.onpri))
                .child(ui::words("New item")),
        )
}

/// "Sort: Priority" and its menu.
fn sort_button(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let Some(screen) = &this.backlog else {
        return div();
    };
    let (order, focus) = (screen.order, screen.sort.clone());
    let name = ORDERS
        .iter()
        .find(|(each, _)| *each == order)
        .map_or("Priority", |(_, name)| *name);
    let look = Look {
        title: "Sort by".into(),
        width: 180.,
        right: false,
        under: 36.,
    };
    let menu = menu::under(
        this,
        "backlog-sort",
        &look,
        |_| {
            ORDERS
                .iter()
                .map(|(each, name)| {
                    let each = *each;
                    Row::new(*name, move |this, _, cx| {
                        if let Some(screen) = &mut this.backlog {
                            screen.order = each;
                            cx.notify();
                        }
                    })
                    .on(each == order)
                })
                .collect()
        },
        p,
        cx,
    );
    div()
        .relative()
        .child(
            ui::outlined("backlog-sort", "Sort by", &focus, p)
                .px(px(12.))
                .rounded(px(10.))
                .border_color(page.b2)
                .gap(px(7.))
                .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                    this.press_menu(&"backlog-sort".into(), event, window, cx);
                }))
                .child(ui::icon(Icon::Sort, 15., page.tx))
                .child(ui::words(format!("Sort: {name}")))
                .child(ui::icon(Icon::ChevronDown, 12., page.tx)),
        )
        .children(menu)
}

/// A ring inside a card while an item that can land there is dragged over it.
fn drop_ring(from_other: impl Fn(IssueId) -> bool + 'static, page: &tokens::PageColors) -> Div {
    let ink = page.acc;
    div()
        .absolute()
        .inset_0()
        .rounded(px(13.))
        .border_2()
        .border_color(transparent_black())
        .drag_over::<DraggedCard>(move |ring, card, _, _| {
            if from_other(card.id) {
                ring.border_color(ink)
            } else {
                ring
            }
        })
}

/// "Not planned yet 6  …  25 points", the add row, then its items. An item dragged here from the
/// sprint goes back to the backlog.
fn rest_card(
    this: &mut Workspace,
    (shown, rows): (Vec<IssueId>, AnyElement),
    (all, pts): (usize, u32),
    (may_plan, window): (bool, &Window),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let head = div()
        .h(px(52.))
        .px(px(16.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .id("backlog-rest-title")
                .role(Role::Heading)
                .aria_label(format!("Not planned yet, {all}"))
                .flex_1()
                .flex()
                .gap(px(4.))
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child("Not planned yet")
                .child(
                    div()
                        .font_features(theme::tabular())
                        .font_weight(FontWeight::NORMAL)
                        .text_color(page.mu)
                        .child(all.to_string()),
                ),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(point_count(pts)),
        );
    let add = may_plan.then(|| add_row(this, window, p, cx));
    let label = format!("Backlog, {}", count(shown.len()));
    let none = shown.is_empty();
    kit::card(&page)
        .id("backlog-rest")
        .debug_selector(|| "backlog-rest".to_owned())
        .relative()
        .overflow_hidden()
        .child(head)
        .children(add)
        .child(
            div()
                .id("backlog-list")
                .role(Role::List)
                .aria_label(label)
                .child(rows)
                .when(none, |list| {
                    list.child(
                        kit::nothing(
                            "Nothing here",
                            "Everything that matches is already planned.",
                            &page,
                        )
                        .border_t_1()
                        .border_color(page.line),
                    )
                }),
        )
        .children(ui::corners(14., page.b1, page.bg))
        .child(drop_ring(move |id| !shown.contains(&id), &page))
        .on_drop::<DraggedCard>(cx.listener(|this, card, _, cx| {
            this.drop_item(card, false, cx);
        }))
}

/// "Add an item and press Enter", and the type it will have.
fn add_row(this: &mut Workspace, window: &Window, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let Some(screen) = &this.backlog else {
        return div();
    };
    let (draft, kind, focus) = (
        screen.draft.clone(),
        screen.new_kind,
        screen.new_kind_focus.clone(),
    );
    let typing = draft.focus_handle(cx).is_focused(window);
    let name = NEW_KINDS
        .iter()
        .find(|(each, _, _)| *each == kind)
        .map_or("Feature", |(_, name, _)| *name);
    let look = Look {
        title: "Type".into(),
        width: 170.,
        right: true,
        under: 28.,
    };
    let menu = menu::under(
        this,
        "backlog-new-kind",
        &look,
        |_| {
            NEW_KINDS
                .iter()
                .map(|(each, name, icon)| {
                    let each = *each;
                    Row::new(*name, move |this, _, cx| {
                        if let Some(screen) = &mut this.backlog {
                            screen.new_kind = each;
                            cx.notify();
                        }
                    })
                    .mark(Mark::Icon(*icon))
                    .on(each == kind)
                })
                .collect()
        },
        p,
        cx,
    );
    div()
        .h(px(44.))
        .pl(px(15.))
        .pr(px(8.))
        .flex()
        .items_center()
        .gap(px(10.))
        .border_t_1()
        .border_color(page.line)
        .when(typing, |row| {
            row.border_b_1()
                .border_color(page.acc)
                .shadow(kit::typing_ring(&page))
        })
        .child(ui::icon(Icon::Plus, 16., page.mu))
        .child(
            div()
                .debug_selector(|| "backlog-add".to_owned())
                .flex_1()
                .min_w_0()
                .child(
                    Input::new(&draft)
                        .aria_label("New backlog item")
                        .appearance(false)
                        .p_0()
                        .text_size(px(13.5)),
                ),
        )
        .child(
            div()
                .relative()
                .child(
                    ui::outlined("backlog-new-kind", "Type of the new item", &focus, p)
                        .h(px(28.))
                        .px(px(9.))
                        .rounded(px(8.))
                        .border_color(page.b2)
                        .gap(px(6.))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(page.tx2)
                        .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                            this.press_menu(&"backlog-new-kind".into(), event, window, cx);
                        }))
                        .child(ui::words(name))
                        .child(ui::icon(Icon::ChevronDown, 11., page.tx2)),
                )
                .children(menu),
        )
}

/// The sprint: its name and days, Start sprint before it runs, how full it is and by whom, its
/// items, and where to drop more.
fn sprint_card(
    this: &Workspace,
    target: &Planned,
    (shown, rows): (Vec<IssueId>, AnyElement),
    (capacity, may_start, offered): (Option<u32>, bool, bool),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let planned = points(&target.items);
    let (id, name, ends) = (target.id, target.name.clone(), target.ends);
    let start = this
        .backlog
        .as_ref()
        .filter(|_| may_start && !target.running)
        .map(|screen| {
            ui::primary("backlog-start", "Start sprint", &screen.start, p)
                .h(px(32.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.start_sprint(id, &name, ends, (planned, capacity), cx);
                }))
                .child(ui::words("Start sprint"))
        });
    // With only the running sprint, the next one can be made to plan into.
    let next = this
        .backlog
        .as_ref()
        .filter(|_| may_start && target.phase == CyclePhase::Current)
        .map(|screen| {
            ui::outlined("sprint-new", "Plan the next sprint", &screen.start, p)
                .h(px(32.))
                .on_click(cx.listener(|this, _, _, cx| this.new_sprint(cx)))
                .child(ui::words("Plan the next sprint"))
        });
    let over = over(planned, capacity).is_some();
    let room = match capacity {
        _ if over => "This is more than the team usually finishes. Move something back.".to_owned(),
        Some(capacity) => format!(
            "Drag items here. There is room for about {}.",
            match capacity - planned {
                1 => "1 more point".to_owned(),
                room => format!("{room} more points"),
            }
        ),
        None => "Drag items here.".to_owned(),
    };
    let own: Vec<IssueId> = target.items.iter().map(|item| item.id).collect();
    kit::card(&page)
        .id("backlog-sprint")
        .debug_selector(|| "backlog-sprint".to_owned())
        .role(Role::Group)
        .aria_label(SharedString::from(target.name.clone()))
        .relative()
        .overflow_hidden()
        .child(
            div()
                .pt(px(12.))
                .pr(px(12.))
                .pb(px(14.))
                .pl(px(16.))
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(
                    kit::card_head(
                        &target.name,
                        Some(kit::sub(
                            "backlog-sprint-dates",
                            dates(target.starts, target.ends),
                            &page,
                        )),
                        &page,
                    )
                    .children(start)
                    .children(next),
                )
                .child(capacity_block(&target.items, capacity, p)),
        )
        .child(
            div()
                .id("backlog-planned")
                .role(Role::List)
                .aria_label(format!("{} items, {}", target.name, shown.len()))
                .child(rows),
        )
        .child(
            div()
                .id("backlog-drop")
                .role(Role::Label)
                .aria_label(SharedString::from(room.clone()))
                .m(px(12.))
                .p(px(16.))
                .rounded(px(11.))
                .border(px(1.5))
                .border_dashed()
                .border_color(if offered { page.acc } else { page.b2 })
                .text_size(px(13.))
                .line_height(relative(1.5))
                .text_color(page.mu)
                .text_center()
                .child(room),
        )
        .children(ui::corners(14., page.b1, page.bg))
        .child(drop_ring(move |id| !own.contains(&id), &page))
        .on_drop::<DraggedCard>(cx.listener(|this, card, _, cx| {
            this.drop_item(card, true, cx);
        }))
}

/// The sprint card when none is running or planned: New sprint for those who may start one.
fn no_sprint(
    this: &Workspace,
    may_start: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let text = if may_start {
        "No sprint yet. Start one to plan the backlog into it."
    } else {
        "No sprint yet. Project leads start sprints."
    };
    let start = this.backlog.as_ref().filter(|_| may_start).map(|screen| {
        ui::primary("sprint-new", "New sprint", &screen.start, p)
            .h(px(32.))
            .on_click(cx.listener(|this, _, _, cx| this.new_sprint(cx)))
            .child(ui::words("New sprint"))
    });
    kit::card(&page)
        .id("backlog-sprint")
        .debug_selector(|| "backlog-sprint".to_owned())
        .pt(px(12.))
        .pr(px(12.))
        .pb(px(14.))
        .pl(px(16.))
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .id("no-sprint")
                .role(Role::Label)
                .aria_label(text)
                .flex_1()
                .min_w_0()
                .text_size(px(13.))
                .text_color(page.mu)
                .child(text),
        )
        .children(start)
}

/// "Planned  11 of 31 pts" over a bar with one part per person, and who they are. Without a
/// velocity yet the bar measures against what is planned.
fn capacity_block(items: &[Item], capacity: Option<u32>, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let planned = points(items);
    let over = over(planned, capacity);
    let text = match (capacity, over) {
        (None, _) => format!("{planned} pts"),
        (Some(capacity), None) => format!("{planned} of {capacity} pts"),
        (Some(capacity), Some(over)) => format!("{planned} of {capacity} pts, {over} over"),
    };
    let all = capacity.unwrap_or(0).max(planned);
    let parts = by_person(items, p);
    let label = format!(
        "Planned, {text}, {}%",
        rounded_percent(planned, capacity.unwrap_or(planned))
    );
    div()
        .id("backlog-capacity")
        .role(Role::Label)
        .aria_label(SharedString::from(label))
        .flex()
        .flex_col()
        .gap(px(7.))
        .child(
            div()
                .flex()
                .text_size(px(12.5))
                .child(div().flex_1().text_color(page.mu).child("Planned"))
                .child(
                    div()
                        .font_features(theme::tabular())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if over.is_some() {
                            page.bad_fg
                        } else {
                            page.tx2
                        })
                        .child(text),
                ),
        )
        .child(
            div()
                .h(px(8.))
                .flex()
                .gap(px(2.))
                .overflow_hidden()
                .rounded(px(4.))
                .bg(page.track)
                .children(parts.iter().map(|(_, points, ink)| {
                    div()
                        .h_full()
                        .w(relative(ui::share((*points).into(), all.into())))
                        .rounded(px(4.))
                        .bg(*ink)
                })),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(14.))
                .gap_y(px(4.))
                .text_size(px(12.))
                .text_color(page.mu)
                .children(parts.into_iter().map(|(name, points, ink)| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().size(px(8.)).rounded(px(3.)).bg(ink))
                        .child(name)
                        .child(
                            div()
                                .font_features(theme::tabular())
                                .text_color(page.tx2)
                                .child(points.to_string()),
                        )
                })),
        )
}

/// Each person's planned points in join order with their colour, then nobody's; none at 0.
fn by_person(items: &[Item], p: &Palette) -> Vec<(String, u32, Rgba)> {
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
    people
        .into_iter()
        .map(|(who, points)| {
            who.map_or_else(
                || ("Unassigned".to_owned(), points, page.mu2),
                |person| {
                    let ink = person
                        .slot
                        .map_or(page.mu2, |face| tokens::person(face.slot));
                    (person.first_name(), points, ink)
                },
            )
        })
        .collect()
}

impl Workspace {
    /// An item dropped on the sprint or on the backlog moves there; one that is there already,
    /// or done, stays.
    fn drop_item(&mut self, card: &DraggedCard, to_sprint: bool, cx: &mut Context<Self>) {
        let Some(project) = self.selected.filter(|project| self.may_plan(*project).0) else {
            return;
        };
        let (backlog, target) = self.plan_board(project);
        let Some(target) = target else {
            return;
        };
        let from = if to_sprint { &backlog } else { &target.items };
        let Some(item) = from.iter().find(|item| item.id == card.id && !item.done) else {
            return;
        };
        let to = to_sprint.then_some((target.id, target.name));
        self.plan(item.id, to, &item.key, cx);
    }
}

/// The rows of one list, and which they are.
fn rows(
    items: Vec<Item>,
    (page, planned): (f32, bool),
    action: impl Fn(&Item) -> Option<Move> + 'static,
    cx: &mut Context<Workspace>,
) -> (Vec<IssueId>, AnyElement) {
    let ids = items.iter().map(|item| item.id).collect();
    let rows = Rows {
        items,
        height: kit::ROW,
        id: |item: &Item| item.id,
        walk: |this| this.backlog.as_mut().map(|screen| &mut screen.walk),
    };
    let drawn = lines(
        rows,
        move |this, item, line, cx| row(this, item, line, (page, planned, action(item)), cx),
        cx,
    );
    (ids, drawn)
}

/// The type's tile: star, bug or wrench.
fn type_tile(item: &Item, page: &tokens::PageColors) -> Stateful<Div> {
    let (icon, fill, ink) = match Kind::of(item.kind) {
        Kind::Bug => (Icon::TypeBug, page.bad_bg, page.bad_fg),
        Kind::Chore => (Icon::TypeChore, page.seg, page.tx3),
        Kind::Feature | Kind::All => (Icon::TypeFeature, page.info_bg, page.info_fg),
    };
    div()
        .id(SharedString::from(format!("type-{}", item.key)))
        .role(Role::Image)
        .aria_label(type_label(item.kind))
        .flex_none()
        .size(px(24.))
        .rounded(px(7.))
        .bg(fill)
        .flex()
        .items_center()
        .justify_center()
        .child(ui::icon(icon, 13., ink))
}

/// Plan in the sprint, or move back to the backlog.
fn move_button(
    item: &Item,
    action: Move,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> ui::Button {
    let id = item.id;
    let key = item.key.clone();
    let (selector, label, icon, to) = match action {
        Move::Into(sprint, name) => (
            format!("plan-{key}"),
            format!("Plan in {name}"),
            Icon::Send,
            Some((sprint, name)),
        ),
        Move::Out => (
            format!("unplan-{key}"),
            "Move back to the backlog".to_owned(),
            Icon::ArrowLeft,
            None,
        ),
    };
    glyph(selector.into(), label, icon, page)
        .tab_stop(false)
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.plan(id, to.clone(), &key, cx);
        }))
}

/// One item. In the backlog it can be ticked and shows its priority and label.
fn row(
    this: &mut Workspace,
    item: &Item,
    line: &Line,
    (width, planned, action): (f32, bool, Option<Move>),
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(line.p.mode);
    let id = item.id;
    let at = (id, item.key.as_str());
    let (picked, lifted) = this.backlog.as_ref().map_or((false, false), |screen| {
        (
            screen.walk.picked.contains(&id),
            screen.drag == Some(id) && cx.has_active_drag(),
        )
    });
    let tracking = this
        .engine
        .model()
        .running_timer()
        .is_some_and(|entry| entry.issue == id);
    let (middle, wide) = (width > 720., width >= 1240.);
    let movable = action.is_some();
    let button = action.map(|action| move_button(item, action, &page, cx));
    let label = item.label.as_ref().filter(|_| wide && !planned);
    let row = kit::row(
        format!("plan-row-{id}").into(),
        (Role::ListItem, format!("{} {}", item.key, item.title)),
        line,
        (12., picked),
    )
    .debug_selector({
        let key = item.key.clone();
        move || format!("backlog-{key}")
    })
    .on_click(cx.listener(move |this, _, window, cx| this.open_panel(id, window, cx)))
    .when(middle, |row| row.child(kit::grip(line.focused, &page)))
    .when(!planned, |row| {
        row.child(check(at, picked, line.focused, &page, cx))
            .child(kit::priority(at, item.priority, line.p, cx))
    })
    .child(type_tile(item, &page))
    .when(middle, |row| row.child(kit::key(&item.key, &page)))
    .child(kit::task_title(&item.title, (item.done, tracking), &page))
    .children(label.map(|label| kit::chip(label, &page)))
    .when(middle, |row| {
        row.child(kit::estimate(at, item.points, &page, cx))
    })
    .child(kit::assignee(at, item.who.as_ref(), line.p, cx))
    .children(button)
    .when(lifted, |row| row.opacity(0.4));
    if !movable {
        return row.into_any_element();
    }
    let dragged = DraggedCard::new(id, &item.key.clone().into(), &item.title.clone().into());
    let workspace = cx.entity();
    row.on_drag(dragged.in_row(), move |card, _, _, cx| {
        workspace.update(cx, |this, _| {
            if let Some(screen) = &mut this.backlog {
                screen.drag = Some(id);
            }
        });
        cx.new(|_| card.clone())
    })
    .into_any_element()
}
