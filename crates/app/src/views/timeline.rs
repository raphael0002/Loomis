//! Timeline (G then A, `Timeline.dc.html`): a project's tasks in milestone groups beside a chart
//! of days, with the links between them. The rules for dates and links are `domain::Schedule`'s:
//! a drag shows what the server will save.
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use domain::{Day, Edge, IssueId, PlanItem, ProjectId, Span, UserId};
use gpui_kit::{
    AnyElement, Bounds, Div, Entity, FocusHandle, Pixels, Point, Role, ScrollEvent, ScrollStrategy,
    Size, Stateful, Subscription, Task, UniformListScrollHandle, Window,
    component::{
        input::{InputEvent, InputState},
        scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode},
    },
    div, point,
    prelude::*,
    size, uniform_list,
};
use protocol::Op;

use super::{
    OpenTimeline, Workspace,
    picker::Value,
    planning::today,
    sprints::{kit, menu::Menus},
};
use crate::{
    scale::{design, px},
    theme::{self, Palette},
    ui::tokens,
};

mod chart;
pub(super) use chart::colour as task_colour;
mod drag;
mod head;
mod links;
mod menus;
mod plan;
mod settings;
mod sheet;

use links::Drawn;
use plan::{GroupKey, Item, Plan, Query, Show};
pub(super) use sheet::linked_tasks;

/// Height of one line.
const ROW: f32 = 52.;
/// The columns beside the chart, and the one that is left in a narrow window.
const SIDE: f32 = 432.;
const SIDE_NARROW: f32 = 214.;
const NARROW: f32 = 1100.;
/// Pixels per day at each zoom, and the one the page opens with.
const ZOOMS: [f32; 4] = [20., 30., 44., 60.];
const FIRST_ZOOM: usize = 2;
/// The chart covers at least these many days before and after today, and this many past the last
/// date on it.
const BEFORE: i32 = 23;
const AFTER: i32 = 34;
const PAST: i32 = 8;
/// Where Today and a zoom put today, as a share of the chart's width.
const TODAY_AT: f32 = 0.3;

#[expect(
    clippy::cast_precision_loss,
    reason = "day and line counts are far inside f32's exact integers"
)]
const fn float(n: i32) -> f32 {
    n as f32
}

/// The top of line `at`.
fn top_of(at: usize) -> f32 {
    float(i32::try_from(at).unwrap_or(i32::MAX)) * ROW
}

/// What part of the chart shows, in design pixels.
#[derive(Clone, Copy)]
struct View {
    today: Day,
    /// The chart's first day, and the one after its last.
    first: Day,
    end: Day,
    /// Days from today to the chart's left edge.
    left: f32,
    /// The width of a day, of the chart and of the columns beside it.
    day: f32,
    width: f32,
    side: f32,
}

impl View {
    /// Where `day` starts.
    fn x(&self, day: Day) -> f32 {
        (float(day.days() - self.today.days()) - self.left) * self.day
    }

    /// Where a bar starts, and how wide it is.
    fn bar(&self, span: Span) -> (f32, f32) {
        let days = span.end.days() - span.start.days() + 1;
        (self.x(span.start), float(days) * self.day)
    }

    /// Days from today to the chart's first day and to the furthest left edge.
    fn range(&self) -> (f32, f32) {
        let first = float(self.first.days() - self.today.days());
        let last = float(self.end.days() - self.today.days()) - self.width / self.day;
        (first, last.max(first))
    }

    fn scroll_to(&mut self, left: f32) {
        let (first, last) = self.range();
        self.left = left.clamp(first, last);
    }

    fn centre(&mut self) {
        self.scroll_to(-self.width * TODAY_AT / self.day);
    }
}

/// The sideways scrollbar's handle on the view. It runs under the columns too.
#[derive(Clone)]
struct Sideways(Rc<Cell<View>>);

impl ScrollbarHandle for Sideways {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        let view = self.0.get();
        Bounds::new(Point::default(), size(px(view.side + view.width), px(0.)))
    }

    fn offset(&self) -> Point<Pixels> {
        let view = self.0.get();
        point(px((view.range().0 - view.left) * view.day), px(0.))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let mut view = self.0.get();
        view.scroll_to(view.range().0 - design(offset.x) / view.day);
        self.0.set(view);
    }

    fn content_size(&self) -> Size<Pixels> {
        let view = self.0.get();
        let days = float(view.end.days() - view.first.days());
        size(px(days.mul_add(view.day, view.side)), px(0.))
    }
}

/// What the drawn plan was made from.
#[derive(PartialEq)]
struct Source {
    version: u64,
    project: ProjectId,
    today: Day,
    text: String,
    who: Vec<UserId>,
    show: HashSet<Show>,
    closed: HashSet<GroupKey>,
    moved: Vec<(PlanItem, Span)>,
}

/// One line's controls: its tick, its title and its bar.
#[derive(Clone)]
struct Handles {
    tick: FocusHandle,
    title: FocusHandle,
    bar: FocusHandle,
}

pub(super) struct Timeline {
    /// The page itself, focused when it opens so its keys work.
    pub(super) focus: FocusHandle,
    pub(super) menus: Menus,
    search: Entity<InputState>,
    /// Trimmed and in lower case.
    text: String,
    _search: Subscription,
    /// Whose tasks show; empty for everyone's.
    pub(super) who: Vec<UserId>,
    zoom: usize,
    show: HashSet<Show>,
    closed: HashSet<GroupKey>,
    plan: Option<(Source, Rc<Plan>)>,
    view: Rc<Cell<View>>,
    /// Today is put in its place on the first draw, once the page's width is known.
    placed: bool,
    /// Where the chart's lines were last drawn in the window.
    chart: Rc<Cell<Bounds<Pixels>>>,
    lines: HashMap<PlanItem, Handles>,
    /// The line the pointer was last on; its bar shows its grips and dots.
    hover: Option<PlanItem>,
    held: Option<drag::Held>,
    /// The pointer while something is dragged, and the task that scrolls near the chart's edges.
    pointer: Option<Point<Pixels>>,
    pull: Option<Task<()>>,
    links: Rc<Vec<Drawn>>,
    /// The link under the pointer.
    over: Option<(PlanItem, PlanItem)>,
    settings: Option<settings::Settings>,
    /// The bar whose menu is open, and where.
    aim: Option<(PlanItem, Point<Pixels>)>,
    pub(super) scroll: UniformListScrollHandle,
}

impl Timeline {
    fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search tasks"));
        let events = cx.subscribe_in(&search, window, |this, search, event, _, cx| {
            if let InputEvent::Change = event
                && let Some(screen) = &mut this.timeline
            {
                screen.text = search.read(cx).value().trim().to_lowercase();
                cx.notify();
            }
        });
        let today = today();
        Self {
            focus: cx.focus_handle(),
            menus: Menus::default(),
            search,
            text: String::new(),
            _search: events,
            who: Vec::new(),
            zoom: FIRST_ZOOM,
            show: HashSet::from([Show::Links, Show::SkipDaysOff]),
            closed: HashSet::new(),
            plan: None,
            view: Rc::new(Cell::new(View {
                today,
                first: today,
                end: today,
                left: 0.,
                day: ZOOMS[FIRST_ZOOM],
                width: 0.,
                side: SIDE,
            })),
            placed: false,
            chart: Rc::default(),
            lines: HashMap::new(),
            hover: None,
            held: None,
            pointer: None,
            pull: None,
            links: Rc::default(),
            over: None,
            settings: None,
            aim: None,
            scroll: UniformListScrollHandle::new(),
        }
    }

    fn handles(&mut self, item: PlanItem, cx: &mut Context<Workspace>) -> Handles {
        let handles = self.lines.entry(item).or_insert_with(|| {
            let stop = || cx.focus_handle().tab_stop(true);
            Handles {
                tick: stop(),
                title: stop(),
                bar: stop(),
            }
        });
        handles.clone()
    }

    /// The item whose bar has the keyboard.
    fn focused(&self, window: &Window) -> Option<PlanItem> {
        self.lines
            .iter()
            .find(|(_, handles)| handles.bar.is_focused(window))
            .map(|(item, _)| *item)
    }

    /// How far the lines are scrolled, in design pixels: zero or less.
    fn scrolled(&self) -> f32 {
        design(self.scroll.0.borrow().base_handle.offset().y)
    }

    /// Scrolls sideways until the start of `span` shows.
    fn reveal(&self, span: Span) {
        let mut view = self.view.get();
        let (x, width) = view.bar(span);
        if x < 0. || x + width.min(view.day) > view.width {
            view.scroll_to(float(span.start.days() - view.today.days() - 2));
            self.view.set(view);
        }
    }
}

pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &OpenTimeline, window, cx| {
        this.open_timeline(window, cx);
    }))
}

impl Workspace {
    pub(super) fn open_timeline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast(self.no_project_yet(), cx);
        }
        if self.timeline.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let screen = Timeline::new(window, cx);
            screen.focus.focus(window, cx);
            self.timeline = Some(screen);
        }
        cx.notify();
    }

    /// True if the page was open; the issues come back.
    pub(super) fn close_timeline(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.timeline.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// Esc: lets go of what is dragged, else closes the link's settings. True if there was either.
    pub(super) fn leave_timeline_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(screen) = &mut self.timeline else {
            return false;
        };
        if screen.held.take().is_some() {
            screen.pull = None;
            cx.notify();
            return true;
        }
        self.close_link_settings(window, cx)
    }

    fn shows(&self, what: Show) -> bool {
        self.timeline
            .as_ref()
            .is_some_and(|screen| screen.show.contains(&what))
    }

    /// The plan as the page shows it, made again only when something it reads has changed.
    fn timeline_plan(&mut self, project: ProjectId) -> Option<Rc<Plan>> {
        let version = self.engine.watch().borrow().version;
        let screen = self.timeline.as_mut()?;
        let moved = match &screen.held {
            Some(drag::Held::Bar(bar)) => bar.moved.clone(),
            _ => Vec::new(),
        };
        let source = Source {
            version,
            project,
            today: today(),
            text: screen.text.clone(),
            who: screen.who.clone(),
            show: screen.show.clone(),
            closed: screen.closed.clone(),
            moved,
        };
        if let Some((from, plan)) = &screen.plan
            && *from == source
        {
            return Some(plan.clone());
        }
        let query = Query {
            project,
            show: &source.show,
            closed: &source.closed,
            text: &source.text,
            who: &source.who,
            moved: &source.moved,
            today: source.today,
        };
        let plan = Rc::new(Plan::new(&self.engine.model(), &query));
        screen.plan = Some((source, plan.clone()));
        Some(plan)
    }

    /// Fits the view to the plan and the page's width; today keeps its place at first.
    fn timeline_view(&mut self, plan: &Plan, window: &Window) -> Option<View> {
        let page = self.page_width(window);
        let narrow = design(window.viewport_size().width) < NARROW;
        let screen = self.timeline.as_mut()?;
        let today = today();
        let mut view = screen.view.get();
        let left = view.left + float(view.today.days() - today.days());
        let (mut first, mut end) = (today.plus(-BEFORE), today.plus(AFTER));
        if let Some(reach) = plan.reach {
            first = first.min(reach.start.plus(-1));
            end = end.max(reach.end.plus(PAST));
        }
        // A bar dragged left must not push the chart along with it.
        if let Some(drag::Held::Bar(bar)) = &screen.held {
            first = bar.first;
        }
        let side = if narrow { SIDE_NARROW } else { SIDE };
        view = View {
            today,
            first,
            end,
            left,
            day: ZOOMS[screen.zoom],
            width: (page - side).max(0.),
            side,
        };
        if screen.placed {
            view.scroll_to(left);
        } else {
            view.centre();
            screen.placed = true;
        }
        screen.view.set(view);
        Some(view)
    }

    /// J/K between the bars.
    pub(super) fn step_timeline(
        &mut self,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(plan) = self.selected.and_then(|id| self.timeline_plan(id)) else {
            return;
        };
        let items: Vec<&Item> = plan.items().collect();
        let Some(screen) = &mut self.timeline else {
            return;
        };
        let now = screen.focused(window);
        let at = now.and_then(|now| items.iter().position(|item| item.item == now));
        let next = at.map_or(0, |at| at.saturating_add_signed(step));
        let Some(item) = items.get(next.min(items.len().saturating_sub(1))) else {
            return;
        };
        if let Some(line) = plan.at.get(&item.item) {
            screen.scroll.scroll_to_item(*line, ScrollStrategy::Nearest);
        }
        screen.reveal(item.span);
        screen.hover = Some(item.item);
        screen.handles(item.item, cx).bar.focus(window, cx);
        cx.notify();
    }

    /// Left and Right move the bar with the keyboard by a day.
    pub(super) fn shift_bar(&mut self, days: i32, window: &Window, cx: &mut Context<Self>) {
        let focused = (self.timeline.as_ref()).and_then(|screen| screen.focused(window));
        if let Some((item, span)) = focused.and_then(|item| Some((item, self.span_of(item)?))) {
            self.move_bar(item, span.moved(days), Said::Moved, cx);
        }
    }

    /// Shift+Left and Shift+Right change the day a task ends; a milestone has one day, so it moves.
    fn stretch_bar(&mut self, item: PlanItem, days: i32, cx: &mut Context<Self>) {
        let Some(span) = self.span_of(item) else {
            return;
        };
        let (to, said) = match item {
            PlanItem::Issue(_) => (span.resized(Edge::End, days), Said::Runs),
            PlanItem::Milestone(_) => (span.moved(days), Said::Moved),
        };
        if to != span {
            self.move_bar(item, to, said, cx);
        }
    }

    /// The dates `item`'s bar shows now.
    fn span_of(&self, item: PlanItem) -> Option<Span> {
        let (_, plan) = self.timeline.as_ref()?.plan.as_ref()?;
        plan.item(item).map(|item| item.span)
    }

    /// The project's schedule by the page's own switch for days off.
    fn page_schedule(&self) -> Option<domain::Schedule<PlanItem>> {
        let skip = self.shows(Show::SkipDaysOff);
        Some(self.engine.model().schedule(self.selected?, skip))
    }

    /// Whether this person may move and link the project's tasks.
    fn may_plan_timeline(&self) -> bool {
        self.selected
            .is_some_and(|project| plan::may_plan(&self.engine.model(), project))
    }

    /// Sends one change to the plan and says `said`, with Undo.
    fn plan_edit(&mut self, op: Op, said: String, cx: &mut Context<Self>) {
        if !self.may_plan_timeline() {
            return self.show_toast("You can view this plan but not change it.", cx);
        }
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(said, step, cx);
        }
    }

    /// Moves a task or milestone, and what is linked after it.
    fn move_bar(&mut self, item: PlanItem, to: Span, said: Said, cx: &mut Context<Self>) {
        let Some(schedule) = self.page_schedule() else {
            return;
        };
        let Some(name) = plan::title(&self.engine.model(), item) else {
            return;
        };
        let others = schedule
            .reschedule(item, to)
            .iter()
            .filter(|(moved, _)| *moved != item)
            .count();
        let (start, end) = (plan::short(to.start), plan::short(to.end));
        let mut text = match (item, said) {
            (PlanItem::Milestone(_), _) => format!("{name} moved to {end}"),
            (PlanItem::Issue(_), Said::Moved) => format!("{name} moved, {start} – {end}"),
            (PlanItem::Issue(_), Said::Runs) => format!("{name} now runs {start} – {end}"),
        };
        if others > 0 {
            let others = i32::try_from(others).unwrap_or(i32::MAX);
            text = format!("{text}. {} moved too", plan::count(others, "linked task"));
        }
        let skip_days_off = self.shows(Show::SkipDaysOff);
        let op = Op::Reschedule {
            item,
            to,
            skip_days_off,
        };
        self.plan_edit(op, text, cx);
    }

    /// What a due date can move to from the sheet while this page is open: today, or later than now
    /// (`duePop`, `Timeline.dc.html`).
    pub(super) fn timeline_due(&self, id: IssueId) -> Option<Vec<(&'static str, Day)>> {
        if !self.may_plan_timeline() {
            return None;
        }
        let end = self.span_of(PlanItem::Issue(id))?.end;
        let calendar = self.page_schedule()?.calendar;
        let week = |weeks: i32| calendar.step(end, 0).plus(weeks * 7);
        Some(vec![
            ("Today", calendar.step(today(), 0)),
            ("1 day later", calendar.step(end, 1)),
            ("2 days later", calendar.step(end, 2)),
            ("1 week later", week(1)),
            ("2 weeks later", week(2)),
        ])
    }

    /// Starts or ends a task's bar on the picked day with what is linked after it; false away
    /// from this page, and for any other pick.
    pub(super) fn run_dates(&mut self, id: IssueId, value: Value, cx: &mut Context<Self>) -> bool {
        let item = PlanItem::Issue(id);
        if self.span_of(item).is_none() || !self.may_plan_timeline() {
            return false;
        }
        let to = {
            let model = self.engine.model();
            model.issue(id).and_then(|issue| match value {
                Value::Due(Some(end)) => Some(Span {
                    start: model.start_by(issue, end, today()).unwrap_or(end),
                    end,
                }),
                Value::Start(Some(start)) => {
                    domain::due_for(start, issue.due).map(|end| Span { start, end })
                }
                _ => None,
            })
        };
        let Some(to) = to else {
            return false;
        };
        self.move_bar(item, to, Said::Runs, cx);
        true
    }

    /// The tick on a task's line: done, or back to work.
    fn tick_line(&mut self, id: IssueId, title: &str, done: bool, cx: &mut Context<Self>) {
        let Some(op) = self.done_op(id, cx) else {
            return;
        };
        let said = if done { "reopened" } else { "marked done" };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("{title} {said}"), step, cx);
        }
    }

    /// Picks a zoom, keeping the day `at` pixels into the chart where it is; with `None`, today
    /// goes to its place.
    fn zoom_timeline(&mut self, zoom: usize, at: Option<f32>, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.timeline {
            screen.zoom = zoom.min(ZOOMS.len() - 1);
            let mut view = screen.view.get();
            let was = view.day;
            view.day = ZOOMS[screen.zoom];
            match at {
                Some(at) => view.scroll_to(at / was + view.left - at / view.day),
                None => view.centre(),
            }
            screen.view.set(view);
        }
        cx.notify();
    }

    /// Shift+wheel or a sideways swipe scrolls the chart; Ctrl+wheel zooms around the pointer.
    fn scroll_chart(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(screen) = &mut self.timeline else {
            return;
        };
        let delta = event.delta.pixel_delta(px(20.));
        let (dx, dy) = (design(delta.x), design(delta.y));
        if event.modifiers.secondary(cx) {
            if dy == 0. {
                return;
            }
            let at = design(event.position.x - screen.chart.get().left());
            let zoom = if dy > 0. {
                screen.zoom + 1
            } else {
                screen.zoom.saturating_sub(1)
            };
            cx.stop_propagation();
            return self.zoom_timeline(zoom, Some(at.max(0.)), cx);
        }
        let sideways = if event.modifiers.shift && dx == 0. {
            dy
        } else if dx.abs() > dy.abs() {
            dx
        } else {
            return;
        };
        cx.stop_propagation();
        let mut view = screen.view.get();
        view.scroll_to(view.left - sideways / view.day);
        screen.view.set(view);
        cx.notify();
    }

    fn hover_line(&mut self, item: PlanItem, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.timeline
            && screen.held.is_none()
            && screen.hover != Some(item)
        {
            screen.hover = Some(item);
            cx.notify();
        }
    }
}

/// How a toast tells of a move.
#[derive(Clone, Copy)]
enum Said {
    Moved,
    Runs,
}

pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    // First: every page but this one asks on each draw, and a plan takes a pass over all tasks.
    this.timeline.as_ref()?;
    let project = this.selected?;
    let p = theme::palette(cx);
    let plan = this.timeline_plan(project)?;
    let view = this.timeline_view(&plan, window)?;
    let links = Rc::new(chart::links(this, &plan, &view, &p));
    let screen = this.timeline.as_mut()?;
    screen.links = links;
    let focus = screen.focus.clone();
    let critical = screen.show.contains(&Show::Critical);
    let head = head::render(this, project, &plan, window, &p, cx);
    let grid = grid(this, &plan, view, &p, cx)?;
    let menu = menus::bar_menu(this, &plan, &p, cx);
    let settings = settings::render(this, &p, cx);
    let help = if critical {
        "Outlined tasks have no spare time. If one slips, the project ends later."
    } else {
        "Hover a bar and drag a dot to another task to link them. Drag a bar to move it, or its \
         edges to change dates. Click a line to change or remove a link."
    };
    Some(
        div()
            .id("timeline")
            .key_context("Timeline")
            .track_focus(&focus)
            .role(Role::Region)
            .aria_label("Timeline")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(head)
            .child(grid)
            .child(
                div()
                    .flex_none()
                    .px(px(28.))
                    .pt(px(10.))
                    .pb(px(16.))
                    .text_size(px(12.5))
                    .text_color(tokens::page(p.mode).mu)
                    .child(help),
            )
            .children(menu)
            .children(settings)
            .into_any_element(),
    )
}

/// The dates over the lines, and the sideways scrollbar under them.
fn grid(
    this: &mut Workspace,
    plan: &Rc<Plan>,
    view: View,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let page = tokens::page(p.mode);
    let work = this.engine.model().calendar().calendar();
    let overlay = drag::overlay(this, plan, &view, p);
    let screen = this.timeline.as_ref()?;
    let count = plan.lines.len();
    let follow = drag::follow(screen, cx);
    let area = || {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .left(px(view.side))
            .overflow_hidden()
    };
    let lines = plan.clone();
    let list = uniform_list(
        "timeline-rows",
        count,
        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            chart::lines(this, &lines, &view, range, cx)
        }),
    )
    .track_scroll(&screen.scroll)
    .size_full();
    let scrolled = screen.scrolled();
    let bar = Scrollbar::horizontal(&Sideways(screen.view.clone()))
        .id("timeline-sideways")
        .mode(ScrollbarMode::Always)
        .viewport_from_layout();
    let body = if count == 0 {
        let text = if screen.text.is_empty() {
            "Add a task, or change what Filter hides."
        } else {
            "Try another word, or clear the search."
        };
        kit::nothing("No tasks to show", text, &page).flex_1()
    } else {
        div()
            .id("timeline-list")
            .role(Role::List)
            .aria_label("Tasks on the timeline")
            .relative()
            .h(px(top_of(count)))
            .flex_shrink(1.)
            .min_h_0()
            .child(area().child(follow).child(chart::backdrop(&view, &work, p)))
            .child(chart::link_layer(screen, plan, scrolled, cx).left(px(view.side)))
            .child(list)
            .child(area().children(overlay))
    };
    Some(
        div()
            .id("timeline-grid")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(page.b1)
            .bg(page.bg)
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                this.scroll_chart(event, cx);
            }))
            .child(chart::dates(
                &view,
                &work,
                screen.show.contains(&Show::Critical),
                p,
            ))
            .child(body)
            .child(div().flex_none().relative().h(px(12.)).w_full().child(bar)),
    )
}

#[cfg(test)]
mod tests;
