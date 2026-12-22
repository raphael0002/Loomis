//! Backlog (G then B): the open project's backlog under the sprint it plans into
//! (`Backlog.dc.html`). A sprint is a cycle; planning sets an issue's cycle, unplanning clears
//! it. Project leads start the next two-week sprint from here when none is running or planned.
use std::collections::HashMap;

use crate::scale::px;
use domain::{
    Action, CycleId, CyclePhase, Day, IssueId, IssueType, Load, Priority, ProjectId,
    StatusCategory, Target, backlog_rank, can, in_backlog, load, overlaps, phase, plan_target,
};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::{
    AnyElement, Bounds, Div, Entity, FocusHandle, FontWeight, Pixels, Role, ScrollHandle,
    SharedString, Stateful, Subscription, Window, canvas,
    component::input::{Input, InputEvent, InputState},
    div, point,
    prelude::*,
    relative, size,
};
use protocol::{IssuePatch, Op, Set};
use uuid::Uuid;

use super::{
    OpenBacklog, Workspace,
    conversation::initials,
    panel::{priority_label, type_label},
    planning::{date_text, day_text, today},
    project_header::avatar_slots,
    sidebar::control,
    sprints,
};
use crate::{
    components::{
        priority,
        segmented::{self, Size},
    },
    icons::Icon,
    theme,
    ui::{self, tokens},
};

/// Every row's height (`Backlog.dc.html:72`).
const ROW: f32 = 48.;
/// A new sprint runs two weeks.
const SPRINT_DAYS: i32 = 14;

/// The type tabs (`Backlog.dc.html:157`). Improvements count as features and tasks as chores.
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
    rows: HashMap<IssueId, FocusHandle>,
    scroll: ScrollHandle,
    /// The row last focused: J and K go on from it.
    here: Option<IssueId>,
    /// Narrows the backlog and the sprint to items whose key or title holds it.
    search: Entity<InputState>,
    query: String,
    _search: Subscription,
    kind: Kind,
    kinds: [FocusHandle; 4],
    view: FocusHandle,
    new_item: FocusHandle,
    /// Start sprint, or New sprint when there is none.
    start: FocusHandle,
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
    kind: IssueType,
    priority: Priority,
    points: Option<u16>,
    who: Option<(String, Option<usize>)>,
    labels: Vec<String>,
    /// Done work stays in its sprint: it has no button back to the backlog.
    done: bool,
}

impl Item {
    /// Whether "key title" holds `query` (already lowercase); an empty query holds all
    /// (`Backlog.dc.html:143`).
    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || format!("{} {}", self.key, self.title)
                .to_lowercase()
                .contains(query)
    }
}

/// The sprint the backlog plans into: the running one, else the next.
struct Planned {
    id: CycleId,
    /// "Sprint 15", or "Sprint …" until the server numbers it.
    name: String,
    starts: Day,
    ends: Day,
    phase: CyclePhase,
    items: Vec<Item>,
}

fn points(items: &[Item]) -> u32 {
    items
        .iter()
        .filter_map(|item| item.points)
        .map(u32::from)
        .sum()
}

/// How many items of each type, and "9 items · 36 points" (`Backlog.dc.html:149-157`).
fn totals(planned: &[Item], backlog: &[Item]) -> ([usize; 4], String) {
    let all: Vec<&Item> = planned.iter().chain(backlog).collect();
    let counts = KINDS.map(|(each, _, _)| all.iter().filter(|item| each.holds(item.kind)).count());
    let summary = format!(
        "{} \u{b7} {} points",
        count(all.len()),
        points(planned) + points(backlog)
    );
    (counts, summary)
}

/// "1 item", "6 items".
fn count(n: usize) -> String {
    if n == 1 {
        "1 item".to_owned()
    } else {
        format!("{n} items")
    }
}

impl Workspace {
    pub(super) fn open_backlog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast("Create a project first: press Ctrl+Shift+N.", cx);
        }
        if self.backlog.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search backlog"));
            let events = cx.subscribe_in(&search, window, |this, search, event, _, cx| {
                if let InputEvent::Change = event
                    && let Some(screen) = &mut this.backlog
                {
                    screen.query = search.read(cx).value().trim().to_lowercase();
                    cx.notify();
                }
            });
            let screen = Screen {
                focus: cx.focus_handle(),
                rows: HashMap::new(),
                scroll: ScrollHandle::new(),
                here: None,
                search,
                query: String::new(),
                _search: events,
                kind: Kind::All,
                kinds: [(); 4].map(|()| cx.focus_handle().tab_stop(true)),
                view: cx.focus_handle().tab_stop(true),
                new_item: cx.focus_handle().tab_stop(true),
                start: cx.focus_handle().tab_stop(true),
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

    fn row_focus(&mut self, id: IssueId, cx: &mut Context<Self>) -> Option<FocusHandle> {
        let rows = &mut self.backlog.as_mut()?.rows;
        let focus = rows.entry(id);
        Some(
            focus
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone(),
        )
    }

    fn row_focused(&self, id: IssueId, window: &Window) -> bool {
        let screen = self.backlog.as_ref();
        screen
            .and_then(|screen| screen.rows.get(&id))
            .is_some_and(|focus| focus.is_focused(window))
    }

    /// J and K: the next or previous item, through the sprint's rows into the backlog's.
    pub(super) fn step_backlog(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(project), Some(screen)) = (self.selected, &self.backlog) else {
            return;
        };
        if self.panel_shown() {
            return;
        }
        let (query, kind, here) = (screen.query.clone(), screen.kind, screen.here);
        let (backlog, target) = self.plan_board(project);
        let planned = target.map_or_else(Vec::new, |target| target.items);
        let order: Vec<IssueId> = planned
            .iter()
            .chain(&backlog)
            .filter(|item| kind.holds(item.kind) && item.matches(&query))
            .map(|item| item.id)
            .collect();
        // Back from an open task, no row has focus.
        let at = order
            .iter()
            .position(|id| self.row_focused(*id, window))
            .or_else(|| order.iter().position(|id| Some(*id) == here));
        let last = order.len().saturating_sub(1);
        let next = at.map_or(0, |at| at.saturating_add_signed(delta).min(last));
        let Some(&id) = order.get(next) else {
            return;
        };
        if let Some(focus) = self.row_focus(id, cx) {
            focus.focus(window, cx);
        }
        // Forgotten, so that a row scrolled out of view shows again even when J stays on it.
        if let Some(screen) = &mut self.backlog {
            screen.here = None;
        }
        cx.notify();
    }

    /// Which of `items` has focus, and `here` with it. A row focus just came to by a key is
    /// scrolled to show whole; under a click the page stands still.
    fn follow_focus(
        &mut self,
        items: &[Item],
        list: Bounds<Pixels>,
        height: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let at = items
            .iter()
            .position(|item| self.row_focused(item.id, window))?;
        let screen = self.backlog.as_mut()?;
        let moved = screen.here.replace(items[at].id) != Some(items[at].id);
        if moved && window.last_input_was_keyboard() {
            let (top, view) = (list.top() + height * at, screen.scroll.bounds());
            let by = if top < view.top() {
                view.top() - top
            } else {
                (view.bottom() - top - height).min(px(0.))
            };
            if by != px(0.) {
                let offset = screen.scroll.offset();
                screen.scroll.set_offset(point(offset.x, offset.y + by));
                // This frame is laid out already, and a notify while drawing is dropped.
                let workspace = cx.entity_id();
                cx.defer(move |cx| cx.notify(workspace));
            }
        }
        Some(at)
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
                .map(|cycle| cycle.ends.plus(1))
                .max()
                .map_or(day, |next| next.max(day));
            let ends = starts.plus(SPRINT_DAYS - 1);
            let clash = cycles
                .iter()
                .any(|cycle| overlaps((cycle.starts, cycle.ends), (starts, ends)));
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
                "Started a sprint from {} to {}.",
                day_text(starts, day),
                day_text(ends, day)
            );
            self.show_undo(text, step, cx);
        }
    }

    /// Puts `issue` in `sprint`, or back in the backlog with `None`, and says so
    /// (`Backlog.dc.html:148`).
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
                || format!("{key} moved to the backlog"),
                |(_, name)| format!("{key} added to {name}"),
            );
            self.show_undo(text, step, cx);
        }
    }

    /// Start sprint only says when the sprint starts and how full it is: sprints start on their
    /// first day (`Backlog.dc.html:160`).
    fn start_sprint(
        &mut self,
        name: &str,
        starts: Day,
        planned: u32,
        capacity: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        let over = capacity.and_then(|capacity| planned.checked_sub(capacity).filter(|n| *n > 0));
        let text = over.map_or_else(
            || {
                format!(
                    "{name} will start on {} with {planned} pts",
                    date_text(starts, starts)
                )
            },
            |over| format!("{name} is over capacity by {over} pts"),
        );
        self.show_toast(text, cx);
    }

    /// The workspace and project names for the breadcrumb.
    fn crumbs(&self, project: ProjectId) -> (SharedString, String) {
        let name = self
            .engine
            .model()
            .project(project)
            .map_or_else(String::new, |row| row.name.clone());
        (self.title.clone(), name)
    }

    fn show_kind(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.backlog {
            screen.kind = kind;
            cx.notify();
        }
    }

    /// Opens the new issue dialog here, so the new item lands in the backlog in view.
    fn new_backlog_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_write(cx) && !self.open_new_issue("", None, window, cx) {
            self.show_toast("The project is still loading. Try again in a moment.", cx);
        }
    }

    /// The backlog (open top-level issues in no running or coming sprint, by priority) and the
    /// sprint it plans into. Sub-issues stay with their parents.
    fn plan_board(&self, project: ProjectId) -> (Vec<Item>, Option<Planned>) {
        let model = self.engine.model();
        let day = today();
        let key = model
            .project(project)
            .map_or_else(String::new, |row| row.key.clone());
        let slots = avatar_slots(&model);
        let states: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
        let cycles = model.cycles(project);
        let target = plan_target(&cycles, |cycle| phase(cycle.starts, cycle.ends, day));
        let planned_into = target.map(|cycle| cycle.id);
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
            key: if issue.number == 0 {
                format!("{key}-…")
            } else {
                format!("{key}-{}", issue.number)
            },
            title: issue.title.clone(),
            kind: issue.issue_type,
            priority: issue.priority,
            points: issue.estimate,
            who: issue
                .assignee
                .and_then(|user| model.member(user))
                .map(|member| (member.name.clone(), slots.get(&member.user).copied())),
            labels: issue
                .labels
                .iter()
                .filter_map(|label| model.label(*label))
                .map(|label| label.name.clone())
                .collect(),
        };
        let mut backlog: Vec<Item> = issues
            .iter()
            .filter(|issue| {
                in_backlog(
                    category(issue),
                    issue.parent.is_none(),
                    planned_into.is_some() && issue.cycle == planned_into,
                )
            })
            .map(|issue| item(issue))
            .collect();
        // Stable, so equal priorities keep their order.
        backlog.sort_by_key(|item| backlog_rank(item.priority));
        let target = target.map(|cycle| Planned {
            id: cycle.id,
            name: if cycle.number == 0 {
                "Sprint …".to_owned()
            } else {
                format!("Sprint {}", cycle.number)
            },
            starts: cycle.starts,
            ends: cycle.ends,
            phase: phase(cycle.starts, cycle.ends, day),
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

/// The Backlog page in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.backlog.as_ref()?;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let project = this.selected?;
    let (may_plan, may_start) = this.may_plan(project);
    let (backlog, target) = this.plan_board(project);
    let capacity = this.velocity_points(project);
    let screen = this.backlog.as_mut()?;
    let (query, kind) = (screen.query.clone(), screen.kind);
    let (focus, search, kinds, view, new_item, start) = (
        screen.focus.clone(),
        screen.search.clone(),
        screen.kinds.clone(),
        screen.view.clone(),
        screen.new_item.clone(),
        screen.start.clone(),
    );
    let scroll = screen.scroll.clone();
    let planned = target.as_ref().map_or(&[][..], |target| &target.items[..]);
    let (counts, summary) = totals(planned, &backlog);
    let shown = |item: &Item| kind.holds(item.kind) && item.matches(&query);
    let sprint_rows = lines(
        planned.iter().filter(|item| shown(item)).cloned().collect(),
        move |item| (may_plan && !item.done).then_some(Move::Out),
        cx,
    );
    let into = target
        .as_ref()
        .filter(|_| may_plan)
        .map(|target| (target.id, target.name.clone()));
    let rest = (count(backlog.len()), points(&backlog));
    let backlog_rows = lines(
        backlog.into_iter().filter(shown).collect(),
        move |_| into.clone().map(|(id, name)| Move::Into(id, name)),
        cx,
    );
    let filters = filters(&kinds, counts, kind, &search, &p, cx);
    let header = header(this.crumbs(project), summary, [&view, &new_item], &p, cx);
    let sprint = sprint_card(
        target.as_ref(),
        sprint_rows,
        capacity,
        (may_start, &start),
        &p,
        cx,
    );
    let rest = rest_card(backlog_rows, rest, &p);
    Some(
        div()
            .id("backlog")
            .key_context("Backlog")
            .track_focus(&focus)
            .role(Role::Region)
            .aria_label("Backlog")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .bg(page.bg)
            .child(
                div()
                    .pt(px(22.))
                    .px(px(28.))
                    .pb(px(32.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .child(header)
                    .child(filters)
                    .child(sprints::rise("backlog-sprint-in", sprint, 0))
                    .child(sprints::rise("backlog-rest-in", rest, 60)),
            )
            .into_any_element(),
    )
}

/// Breadcrumb, title and summary, View sprints and New item (`Backlog.dc.html:46-53`).
fn header(
    (workspace, project): (SharedString, String),
    summary: String,
    [view, new_item]: [&FocusHandle; 2],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap_x(px(16.))
        .gap_y(px(12.))
        .child(
            div()
                .flex_1()
                .min_w(px(260.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(ui::breadcrumb(
                    "backlog-crumbs",
                    [workspace, project.into()],
                    "Backlog",
                    &page,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .id("backlog-title")
                                .role(Role::Heading)
                                .aria_label("Backlog")
                                .text_size(px(24.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(page.tx)
                                .child("Backlog"),
                        )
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
            ui::outlined("backlog-view-sprints", "View sprints", view, p)
                .px(px(12.))
                .rounded(px(10.))
                .border_color(page.b2)
                .on_click(cx.listener(|this, _, window, cx| this.open_sprints(window, cx)))
                .child("View sprints"),
        )
        .child(
            ui::primary("backlog-new-item", "New item", new_item, p)
                .on_click(cx.listener(|this, _, window, cx| this.new_backlog_item(window, cx)))
                .child(ui::icon(Icon::Plus, 14., page.onpri))
                .child("New item"),
        )
}

/// The type tabs with their counts, then the search (`Backlog.dc.html:54-60`).
fn filters(
    kinds: &[FocusHandle; 4],
    counts: [usize; 4],
    kind: Kind,
    search: &Entity<InputState>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let tabs = KINDS
        .iter()
        .zip(kinds)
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
            .min_w(px(84.))
            .px(px(12.))
            .on_click(cx.listener(move |this, _, _, cx| this.show_kind(each, cx)))
            .child(*name)
            .child(sprints::mono(n.to_string(), 11.).opacity(0.7))
        })
        .collect::<Vec<_>>();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .child(segmented::track("backlog-types", "Type", Size::Large, p.mode).children(tabs))
        .child(div().flex_1())
        .child(search_field(search, &page))
}

/// 260 by 36, the search glyph then the field (`Backlog.dc.html:59`).
fn search_field(search: &Entity<InputState>, page: &tokens::PageColors) -> Div {
    div()
        .debug_selector(|| "backlog-search".to_owned())
        .w(px(260.))
        .h(px(36.))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .child(ui::icon(Icon::Search, 15., page.mu))
        .child(
            div().flex_1().min_w_0().text_size(px(13.)).child(
                Input::new(search)
                    .aria_label("Search backlog")
                    .appearance(false),
            ),
        )
}

/// `border: 1px solid b1; border-radius: 14px; background: card; overflow: hidden`.
fn card(id: &'static str, page: &tokens::PageColors) -> Stateful<Div> {
    div()
        .id(id)
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .overflow_hidden()
}

/// A 22 px padded row under a 1 px rule, for a list with nothing to show.
fn empty_row(text: &'static str, page: &tokens::PageColors) -> Stateful<Div> {
    div()
        .id(text)
        .role(Role::Label)
        .aria_label(text)
        .p(px(22.))
        .border_t_1()
        .border_color(page.b1)
        .text_size(px(13.))
        .text_color(page.mu)
        .text_center()
        .child(text)
}

/// The sprint's name, days and how many items, its capacity and Start sprint, then its rows
/// (`Backlog.dc.html:62-86`). Without a sprint, New sprint for those who may start one.
fn sprint_card(
    target: Option<&Planned>,
    (shown, rows): (usize, AnyElement),
    capacity: Option<u32>,
    (may_start, start): (bool, &FocusHandle),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let tile = div()
        .flex_none()
        .size(px(30.))
        .rounded(px(9.))
        .bg(page.info_bg)
        .flex()
        .items_center()
        .justify_center()
        .child(ui::icon(Icon::Sprint, 15., page.info_fg));
    let head = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(14.))
        .gap_y(px(10.))
        .px(px(16.))
        .py(px(14.))
        .child(tile);
    let Some(target) = target else {
        return no_sprint(head, (may_start, start), p, cx);
    };
    let planned = points(&target.items);
    let range = format!(
        "{} \u{2013} {} \u{b7} {}",
        date_text(target.starts, target.starts),
        date_text(target.ends, target.ends),
        count(target.items.len())
    );
    let (name, starts) = (target.name.clone(), target.starts);
    let starting = may_start && target.phase == CyclePhase::Upcoming;
    card("backlog-sprint", &page)
        .role(Role::Group)
        .aria_label(SharedString::from(target.name.clone()))
        .child(
            head.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(page.tx)
                            .child(target.name.clone()),
                    )
                    .child(div().text_size(px(12.5)).text_color(page.mu).child(range)),
            )
            .child(div().flex_1())
            .child(capacity_block(planned, capacity, &page))
            .when(starting, |head| {
                head.child(
                    ui::primary("backlog-start", "Start sprint", start, p)
                        .h(px(34.))
                        .px(px(12.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.start_sprint(&name, starts, planned, capacity, cx);
                        }))
                        .child("Start sprint"),
                )
            }),
        )
        .child(
            div()
                .id("backlog-planned")
                .role(Role::List)
                .aria_label(format!("{} items, {shown}", target.name))
                .child(rows)
                .when(shown == 0, |list| {
                    list.child(empty_row(
                        "No items planned yet. Add items from the backlog below.",
                        &page,
                    ))
                }),
        )
}

/// The sprint card when none is running or planned: New sprint for those who may start one.
fn no_sprint(
    head: Div,
    (may_start, start): (bool, &FocusHandle),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let text = if may_start {
        "No sprint yet. Start one to plan the backlog into it."
    } else {
        "No sprint yet. Project leads start sprints."
    };
    card("backlog-sprint", &page).child(
        head.child(
            div()
                .id("no-sprint")
                .role(Role::Label)
                .aria_label(text)
                .flex_1()
                .text_size(px(13.))
                .text_color(page.mu)
                .child(text),
        )
        .when(may_start, |head| {
            head.child(
                ui::primary("sprint-new", "New sprint", start, p)
                    .h(px(34.))
                    .px(px(12.))
                    .on_click(cx.listener(|this, _, _, cx| this.new_sprint(cx)))
                    .child("New sprint"),
            )
        }),
    )
}

/// "Capacity  11 of 31 pts" over a bar that turns amber past 85% and red past all of it
/// (`Backlog.dc.html:159`). Without a velocity yet there is nothing to fill against.
fn capacity_block(planned: u32, capacity: Option<u32>, page: &tokens::PageColors) -> Stateful<Div> {
    let (text, fill, ink, share) = match capacity {
        None => (format!("{planned} pts"), page.acc, page.tx2, None),
        Some(capacity) => {
            let (fill, ink) = match load(planned, capacity) {
                Load::Under => (page.acc, page.tx2),
                Load::Near => (tokens::LOAD_NEAR, page.tx2),
                Load::Over => (tokens::LOAD_OVER, page.bad_fg),
            };
            let share = if planned == 0 {
                0.
            } else if capacity == 0 {
                1.
            } else {
                ui::share(planned.into(), capacity.into()).min(1.)
            };
            (
                format!("{planned} of {capacity} pts"),
                fill,
                ink,
                Some(share),
            )
        }
    };
    div()
        .id("backlog-capacity")
        .role(Role::Label)
        .aria_label(SharedString::from(format!("Capacity, {text}")))
        .w(px(260.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .text_size(px(12.5))
                .child(div().flex_1().text_color(page.mu).child("Capacity"))
                .child(sprints::mono(text, 12.5).text_color(ink)),
        )
        .when_some(share, |block, share| {
            block.child(
                div()
                    .relative()
                    .h(px(6.))
                    .rounded(px(3.))
                    .bg(page.track)
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(relative(share))
                            .rounded(px(3.))
                            .bg(fill),
                    ),
            )
        })
}

/// "Backlog  6 items · 25 pts  …  Ordered by priority", then its rows
/// (`Backlog.dc.html:88-106`).
fn rest_card(
    (shown, rows): (usize, AnyElement),
    (items, pts): (String, u32),
    p: &theme::Palette,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    card("backlog-rest", &page)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(16.))
                .py(px(14.))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child("Backlog"),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child(format!("{items} \u{b7} {pts} pts")),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child("Ordered by priority"),
                ),
        )
        .child(
            div()
                .id("backlog-list")
                .role(Role::List)
                .aria_label(format!("Backlog, {}", count(shown)))
                .child(rows)
                .when(shown == 0, |list| {
                    list.child(empty_row("Nothing matches.", &page))
                }),
        )
}

/// How many rows are drawn past each edge of the view.
const SPARE: f32 = 4.;

/// The rows of one list and how many there are. Only those in view are drawn, with both ends and
/// the focused row's neighbours, so that Tab enters, walks and leaves the list in order.
fn lines(
    items: Vec<Item>,
    action: impl Fn(&Item) -> Option<Move> + 'static,
    cx: &mut Context<Workspace>,
) -> (usize, AnyElement) {
    let (count, height) = (items.len(), px(ROW));
    let workspace = cx.entity();
    let drawn = canvas(
        move |bounds, window, cx| {
            let seen = window.content_mask().bounds;
            let (from, to) = (seen.top() - height * SPARE, seen.bottom() + height * SPARE);
            let mut rows = workspace.update(cx, |this, cx| {
                let focused = this.follow_focus(&items, bounds, height, window, cx);
                let p = theme::palette(cx);
                let mut rows = Vec::new();
                for (at, item) in items.iter().enumerate() {
                    let top = bounds.top() + height * at;
                    let near = at == 0
                        || at + 1 == items.len()
                        || focused.is_some_and(|focused| focused.abs_diff(at) <= 1);
                    if !near && !(from..to).contains(&top) {
                        continue;
                    }
                    if let Some(focus) = this.row_focus(item.id, cx) {
                        rows.push((top, row(item, &focus, action(item), &p, cx)));
                    }
                }
                rows
            });
            for (top, row) in &mut rows {
                let space = size(bounds.size.width.into(), height.into());
                row.layout_as_root(space, window, cx);
                row.prepaint_at(point(bounds.left(), *top), window, cx);
            }
            rows
        },
        |_, mut rows, window, cx| {
            for (_, row) in &mut rows {
                row.paint(window, cx);
            }
        },
    );
    (count, drawn.w_full().h(height * count).into_any_element())
}

/// Where an issue's button sends it.
enum Move {
    Into(CycleId, String),
    Out,
}

/// The type's tile: star, bug or wrench (`Backlog.dc.html:118`).
fn type_tile(item: &Item, page: &tokens::PageColors) -> Stateful<Div> {
    let (glyph, fill, ink) = match Kind::of(item.kind) {
        Kind::Bug => (Icon::TypeBug, page.bad_bg, page.bad_fg),
        Kind::Chore => (Icon::TypeChore, page.seg, page.tx2),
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
        .child(ui::icon(glyph, 13., ink))
}

/// The assignee's initials, or a dashed "?" (`Backlog.dc.html:145-147`).
fn avatar(item: &Item, p: &theme::Palette, page: &tokens::PageColors) -> Div {
    item.who.as_ref().map_or_else(
        || {
            div()
                .flex_none()
                .size(px(24.))
                .rounded_full()
                .border(px(1.5))
                .border_dashed()
                .border_color(page.b4)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(9.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.mu2)
                .child("?")
        },
        |(name, slot)| initials(name, *slot, 24., 9., p).flex_none(),
    )
}

/// Add to the sprint, or move back to the backlog (`Backlog.dc.html:81, 148`).
fn move_button(
    item: &Item,
    action: Move,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> ui::Button {
    let id = item.id;
    let key = item.key.clone();
    let (selector, label, glyph, to) = match action {
        Move::Into(sprint, name) => (
            format!("plan-{key}"),
            format!("Add {key} to {name}"),
            Icon::ToSprint,
            Some((sprint, name)),
        ),
        Move::Out => (
            format!("unplan-{key}"),
            format!("Move {key} back to the backlog"),
            Icon::ToBacklog,
            None,
        ),
    };
    ui::Button::new(SharedString::from(format!("{selector}-button")))
        .debug_selector(move || selector.clone())
        .ghost()
        .accessibility_label(label.clone())
        .tooltip(label)
        .tab_stop(false)
        .flex_none()
        .size(px(30.))
        .px_0()
        .rounded(px(8.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .child(ui::icon(glyph, 14., page.tx2))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.plan(id, to.clone(), &key, cx);
        }))
}

/// The item's labels, outlined, without their colours (`Backlog.dc.html:77`).
fn chips(labels: &[String], page: &tokens::PageColors) -> Div {
    div()
        .flex_none()
        .flex()
        .gap(px(4.))
        .children(labels.iter().map(|label| {
            div()
                .h(px(22.))
                .px(px(8.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .border_1()
                .border_color(page.b2)
                .text_size(px(11.5))
                .text_color(page.tx3)
                .child(label.clone())
        }))
}

/// One item: grip, type, key, title, labels, priority, estimate, assignee and the button that
/// moves it (`Backlog.dc.html:72-82`). A click opens the issue.
fn row(
    item: &Item,
    focus: &FocusHandle,
    action: Option<Move>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let id = item.id;
    let button = action.map(|action| move_button(item, action, &page, cx));
    let flag = priority::flag(
        SharedString::from(format!("priority-{}", item.key)),
        item.priority,
        13.,
        p.mode,
    );
    let word = (item.priority != Priority::None).then(|| priority_label(item.priority));
    let estimate = item
        .points
        .map_or_else(|| "\u{2013}".to_owned(), |points| points.to_string());
    control(
        SharedString::from(format!("plan-row-{id}")),
        Role::ListItem,
        format!("{} {}", item.key, item.title),
        focus,
        p,
    )
    .debug_selector({
        let key = item.key.clone();
        move || format!("backlog-{key}")
    })
    .w_full()
    .h(px(ROW))
    .pl(px(10.))
    .pr(px(12.))
    .border_t_1()
    .border_color(page.b1)
    .hover(move |row| row.bg(page.row_hov))
    .flex()
    .items_center()
    .gap(px(12.))
    .on_click(cx.listener(move |this, _, window, cx| this.open_panel(id, window, cx)))
    .child(ui::icon(Icon::Grip, 14., page.mu2))
    .child(type_tile(item, &page))
    .child(
        sprints::mono(item.key.clone(), 12.)
            .flex_none()
            .w(px(62.))
            .text_color(page.mu),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(page.tx)
            .child(item.title.clone()),
    )
    .when(!item.labels.is_empty(), |row| {
        row.child(chips(&item.labels, &page))
    })
    .child(
        div()
            .flex_none()
            .w(px(74.))
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.5))
            .text_color(page.tx2)
            .children(flag)
            .children(word),
    )
    .child(
        sprints::mono(estimate, 12.)
            .flex_none()
            .min_w(px(30.))
            .h(px(22.))
            .px(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(page.seg)
            .text_color(if item.points.is_some() {
                page.tx
            } else {
                page.mu
            }),
    )
    .child(avatar(item, p, &page))
    .children(button)
    .into_any_element()
}
