//! Timeline (Gantt, G then A): an issue grid beside a chart, split by a draggable edge. The chart
//! has a fixed width per day at each zoom (Days, Weeks, Months, Quarters) and scrolls sideways
//! with Shift+wheel or a sideways swipe; Ctrl+wheel zooms around the pointer. Bars move by their
//! body and resize by their ends, with a ghost and the new dates shown until the drop; the dot at
//! a bar's end draws a finish-to-start dependency, drawn as an arrow, red when the successor
//! starts too early. Rows keep outline order (sub-issues under their parent), so a moved bar
//! stays in its row.
use crate::components::segmented::{self, Size};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    fmt::Write as _,
    rc::Rc,
};

use crate::scale::px;
use domain::{Day, Edge, IssueId, Scale, Span, StatusCategory, violated};
use gpui_kit::{
    AnyElement, Bounds, Div, DragMoveEvent, FocusHandle, FontWeight, PathBuilder, Pixels, Rgba,
    Role, ScrollEvent, SharedString, Stateful, UniformListScrollHandle, Window, canvas, div, point,
    prelude::*, uniform_list,
};
use protocol::{IssuePatch, Op, Set};

use super::{
    OpenTimeline, Workspace,
    planning::{MONTHS, date_text, today, weekday},
    sidebar::control,
};
use crate::{icons::Icon, spots, theme, ui};

/// The issue grid's width at first, and how far its edge may be dragged.
const GRID: f32 = 360.;
const GRID_MIN: f32 = 220.;
const GRID_MAX: f32 = 680.;
/// The Start and Due columns show once the grid is this wide.
const GRID_DATES: f32 = 420.;
/// Height of one row, and of the bars in it.
const ROW: f32 = 36.;
const BAR: f32 = 22.;
/// One tier of the date header, and the milestone lane under it.
const TIER: f32 = 24.;
const LANE: f32 = 24.;
/// Bars this wide or wider carry their title inside.
const LABEL_INSIDE: f32 = 72.;

/// Pixels per day at each zoom.
const fn day_width(scale: Scale) -> f32 {
    match scale {
        Scale::Day => 48.,
        Scale::Week => 24.,
        Scale::Month => 8.,
        Scale::Quarter => 3.,
    }
}

const SCALES: [Scale; 4] = [Scale::Day, Scale::Week, Scale::Month, Scale::Quarter];

const fn scale_label(scale: Scale) -> &'static str {
    match scale {
        Scale::Day => "Days",
        Scale::Week => "Weeks",
        Scale::Month => "Months",
        Scale::Quarter => "Quarters",
    }
}

/// A bar being dragged: which issue, and which end (a `Start` grip resizes the start, an `End`
/// grip the end, and the body moves both).
#[derive(Clone)]
struct BarDrag {
    issue: IssueId,
    edge: Option<Edge>,
}

/// A dependency being drawn: from this issue's end to whichever issue is dropped on.
#[derive(Clone)]
struct LinkDrag {
    from: IssueId,
}

/// The grid's edge being dragged.
#[derive(Clone)]
struct GridEdge;

/// The ghost bar on the chart is the drag's picture, so nothing follows the pointer.
impl Render for BarDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Render for GridEdge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Render for LinkDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        div()
            .px(px(8.))
            .py(px(3.))
            .rounded(px(6.))
            .bg(p.text)
            .text_color(p.surface)
            .text_size(px(11.))
            .shadow_sm()
            .child("Drop on the issue that waits")
    }
}

pub(super) struct Timeline {
    /// The screen itself, focused while no row can be, so its keys still work.
    pub(super) focus: FocusHandle,
    scale: Scale,
    /// One per row, in order.
    rows: Vec<FocusHandle>,
    /// The zoom tabs and Today.
    scales: [FocusHandle; 4],
    today_focus: FocusHandle,
    /// The portfolio button, and whether every project is shown rather than one.
    portfolio_focus: FocusHandle,
    portfolio: bool,
    active: Option<IssueId>,
    /// Where a dragged bar would land: issue, edge and days from where it started.
    drag: Option<(IssueId, Option<Edge>, i32)>,
    /// Where (window x) a bar's body was pressed: it moves by the days dragged from there.
    pressed: Option<f32>,
    /// While a bar is dragged: the pointer's x on the chart, so the bar follows it exactly.
    pointer: Option<f32>,
    /// While a dependency is drawn: the pointer on the chart (x, and y down the rows).
    link_to: Option<(f32, f32)>,
    /// The issue a dependency is being drawn from, and the row under the pointer.
    linking: Option<(IssueId, Option<IssueId>)>,
    /// The issue grid's width.
    grid: f32,
    /// The day (days since 1970, fractional) at the chart's left edge.
    left: f32,
    /// The chart's window x and width, as last laid out.
    chart: Rc<Cell<(f32, f32)>>,
    pub(super) scroll: UniformListScrollHandle,
}

/// One issue's row as the timeline draws it.
struct Row {
    issue: IssueId,
    key: String,
    title: String,
    span: Span,
    /// False for an issue with no dates: its bar is a dashed placeholder on today.
    scheduled: bool,
    category: StatusCategory,
    /// Sub-issue depth in the outline.
    depth: usize,
    /// What it waits on: key, and whether that blocker overlaps it.
    waits: Vec<(String, bool)>,
    blockers: Vec<IssueId>,
}

impl Row {
    fn label(&self) -> String {
        let mut label = if self.scheduled {
            format!(
                "{} {}, {} to {}",
                self.key, self.title, self.span.start, self.span.end
            )
        } else {
            format!("{} {}, no dates", self.key, self.title)
        };
        for (blocker, broken) in &self.waits {
            let _ = if *broken {
                write!(label, ", waits on {blocker}, starts too early")
            } else {
                write!(label, ", waits on {blocker}")
            };
        }
        label
    }
}

/// Indices of `items` (id, parent, order key) in outline order with their depth: each issue
/// right after its parent, siblings by key. An issue whose parent is not listed is a root; one
/// caught in a parent loop is listed last, at the top level.
fn outline<K: Ord>(items: &[(IssueId, Option<IssueId>, K)]) -> Vec<(usize, usize)> {
    let ids: HashSet<IssueId> = items.iter().map(|item| item.0).collect();
    let mut children: HashMap<Option<IssueId>, Vec<usize>> = HashMap::new();
    for (at, (_, parent, _)) in items.iter().enumerate() {
        let parent = parent.filter(|parent| ids.contains(parent));
        children.entry(parent).or_default().push(at);
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| items[*a].2.cmp(&items[*b].2));
    }
    let mut out = Vec::with_capacity(items.len());
    let mut seen = vec![false; items.len()];
    let mut stack: Vec<(usize, usize)> = children.get(&None).map_or_else(Vec::new, |roots| {
        roots.iter().rev().map(|at| (*at, 0)).collect()
    });
    while let Some((at, depth)) = stack.pop() {
        if std::mem::replace(&mut seen[at], true) {
            continue;
        }
        out.push((at, depth));
        if let Some(kids) = children.get(&Some(items[at].0)) {
            stack.extend(kids.iter().rev().map(|kid| (*kid, depth + 1)));
        }
    }
    let mut loose: Vec<usize> = (0..items.len()).filter(|at| !seen[*at]).collect();
    loose.sort_by(|a, b| items[*a].2.cmp(&items[*b].2));
    out.extend(loose.into_iter().map(|at| (at, 0)));
    out
}

/// A dependency arrow's corners, from the blocker's end at `from` to the successor's start at
/// `to`: out to the right, down the rows, and in from the left. When the successor starts
/// before the blocker ends, the arrow turns back between the rows.
fn route(from: (f32, f32), to: (f32, f32)) -> Vec<(f32, f32)> {
    const OUT: f32 = 10.;
    let (x0, y0) = from;
    let (x1, y1) = to;
    if x1 - OUT >= x0 + OUT {
        vec![(x0, y0), (x0 + OUT, y0), (x0 + OUT, y1), (x1, y1)]
    } else {
        let between = y0 + (y1 - y0).signum() * ROW / 2.;
        vec![
            (x0, y0),
            (x0 + OUT, y0),
            (x0 + OUT, between),
            (x1 - OUT, between),
            (x1 - OUT, y1),
            (x1, y1),
        ]
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "day counts are far inside f32's exact integers"
)]
const fn day_f32(day: Day) -> f32 {
    day.days() as f32
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a chart spans a few thousand days at most"
)]
fn floor_day(at: f32) -> Day {
    Day::from_days(at.floor() as i32)
}

/// How far `day`'s left edge sits from the chart's left edge, `left` being the day there.
fn day_x(day: Day, left: f32, dw: f32) -> f32 {
    (day_f32(day) - left) * dw
}

/// A width of `days` days.
fn days_wide(days: u32, dw: f32) -> f32 {
    (f32::from(u16::try_from(days).unwrap_or(u16::MAX)) * dw).max(6.)
}

fn month_name(month: u32) -> &'static str {
    MONTHS[usize::try_from(month.saturating_sub(1))
        .unwrap_or(0)
        .min(11)]
}

pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &OpenTimeline, window, cx| {
        this.open_timeline(window, cx);
    }))
}

impl Workspace {
    pub(super) fn open_timeline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast("Create a project first: press Ctrl+Shift+N.", cx);
        }
        self.close_people(window, cx);
        self.close_inbox(window, cx);
        self.close_budget(window, cx);
        self.close_insights(window, cx);
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        self.close_github(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_triage(window, cx);
        if self.timeline.is_none() {
            self.close_picker(window, cx);
            let screen = Timeline {
                focus: cx.focus_handle(),
                scale: Scale::Week,
                rows: Vec::new(),
                scales: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                today_focus: cx.focus_handle().tab_stop(true),
                portfolio_focus: cx.focus_handle().tab_stop(true),
                portfolio: false,
                active: None,
                drag: None,
                pressed: None,
                pointer: None,
                link_to: None,
                linking: None,
                grid: GRID,
                left: day_f32(today()) - 6.,
                chart: Rc::new(Cell::new((0., 0.))),
                scroll: UniformListScrollHandle::new(),
            };
            self.timeline = Some(screen);
        }
        if let Some(screen) = &self.timeline {
            screen.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// True if the screen was open; the issues come back.
    pub(super) fn close_timeline(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.timeline.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// The rows: every live issue of the project (of every project in the portfolio), in
    /// outline order.
    fn bars(&self) -> Vec<Row> {
        let Some(selected) = self.selected else {
            return Vec::new();
        };
        let project = if self
            .timeline
            .as_ref()
            .is_some_and(|screen| screen.portfolio)
        {
            None
        } else {
            Some(selected)
        };
        let model = self.engine.model();
        let day = today();
        let states: HashMap<_, _> = model.states().map(|s| (s.id, s.category)).collect();
        let key = |project| {
            model
                .project(project)
                .map_or_else(String::new, |row| row.key.clone())
        };
        let issues: Vec<_> = model
            .issues()
            .filter(|issue| {
                project.is_none_or(|project| issue.project == project)
                    && model.is_open(issue.project)
                    && !issue.archived
                    && !issue.triage
            })
            .collect();
        let items: Vec<_> = issues
            .iter()
            .map(|issue| (issue.id, issue.parent, (key(issue.project), issue.number)))
            .collect();
        outline(&items)
            .into_iter()
            .map(|(at, depth)| {
                let issue = issues[at];
                let span = Span::from(issue.start, issue.due, day);
                let blockers = model.blockers(issue.id);
                let waits = blockers
                    .iter()
                    .filter_map(|id| {
                        let other = model.issue(*id)?;
                        let other_span = Span::from(other.start, other.due, day);
                        Some((
                            format!("{}-{}", key(other.project), other.number),
                            violated(other_span, span),
                        ))
                    })
                    .collect();
                Row {
                    issue: issue.id,
                    key: format!("{}-{}", key(issue.project), issue.number),
                    title: issue.title.clone(),
                    span,
                    scheduled: issue.start.is_some() || issue.due.is_some(),
                    category: states
                        .get(&issue.state)
                        .copied()
                        .unwrap_or(StatusCategory::Todo),
                    depth,
                    waits,
                    blockers,
                }
            })
            .collect()
    }

    /// J/K between rows.
    pub(super) fn step_timeline(
        &mut self,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.bars().len();
        if count == 0 {
            return;
        }
        let at = self
            .timeline
            .as_ref()
            .and_then(|screen| {
                screen
                    .rows
                    .iter()
                    .position(|focus| focus.is_focused(window))
            })
            .unwrap_or(0);
        let next = at.saturating_add_signed(step).min(count.saturating_sub(1));
        let issue = self.bars().get(next).map(|row| row.issue);
        if let Some(screen) = &mut self.timeline {
            screen
                .scroll
                .scroll_to_item(next, gpui_kit::ScrollStrategy::Center);
            if let Some(focus) = screen.rows.get(next) {
                focus.focus(window, cx);
                screen.active = issue;
            }
        }
        cx.notify();
    }

    /// Left/Right shifts the active bar by that many days.
    pub(super) fn shift_bar(&mut self, days: i32, cx: &mut Context<Self>) {
        let Some(issue) = self.timeline.as_ref().and_then(|screen| screen.active) else {
            return;
        };
        let span = {
            let model = self.engine.model();
            let Some(row) = model.issue(issue) else {
                return;
            };
            Span::from(row.start, row.due, today()).moved(days)
        };
        self.write_span(issue, span, "Moved the bar.", cx);
    }

    /// Writes both dates of a bar, as dragged or keyed: one undo step.
    fn write_span(
        &mut self,
        issue: IssueId,
        span: Span,
        said: &'static str,
        cx: &mut Context<Self>,
    ) {
        let op = Op::UpdateIssue {
            id: issue,
            patch: IssuePatch {
                start: Some(Set::To(span.start)),
                due: Some(Set::To(span.end)),
                ..IssuePatch::default()
            },
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(said, step, cx);
        }
    }

    /// Picks a zoom, keeping the day at `anchor` (a fraction of the chart's width) in place.
    fn set_scale(&mut self, scale: Scale, anchor: f32, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.timeline {
            let (_, width) = screen.chart.get();
            let width = if width > 0. { width } else { 800. };
            let (old, new) = (day_width(screen.scale), day_width(scale));
            let pinned = screen.left + width * anchor / old;
            screen.left = pinned - width * anchor / new;
            screen.scale = scale;
        }
        cx.notify();
    }

    /// Scrolls the chart so today sits near its left.
    fn go_to_today(&mut self, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.timeline {
            let (_, width) = screen.chart.get();
            let shown = (if width > 0. { width } else { 800. }) / day_width(screen.scale);
            screen.left = day_f32(today()) - (shown * 0.2).max(1.);
        }
        cx.notify();
    }

    /// Shift+wheel or a sideways swipe scrolls the chart; Ctrl+wheel zooms around the pointer.
    fn scroll_chart(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(screen) = &mut self.timeline else {
            return;
        };
        let delta = event.delta.pixel_delta(px(20.));
        let (dx, dy) = (crate::scale::design(delta.x), crate::scale::design(delta.y));
        if event.modifiers.control {
            let (chart_x, width) = screen.chart.get();
            if dy == 0. || width <= 0. {
                return;
            }
            let anchor = ((crate::scale::design(event.position.x) - chart_x) / width).clamp(0., 1.);
            let at = SCALES.iter().position(|s| *s == screen.scale).unwrap_or(1);
            let next = if dy > 0. {
                at.saturating_sub(1)
            } else {
                (at + 1).min(SCALES.len() - 1)
            };
            cx.stop_propagation();
            return self.set_scale(SCALES[next], anchor, cx);
        }
        let sideways = if event.modifiers.shift {
            dy
        } else if dx.abs() > dy.abs() {
            dx
        } else {
            return;
        };
        cx.stop_propagation();
        screen.left -= sideways / day_width(screen.scale);
        cx.notify();
    }

    /// A bar was dropped: where the drag said it would land.
    fn drop_bar(&mut self, drag: &BarDrag, cx: &mut Context<Self>) {
        let Some(screen) = &mut self.timeline else {
            return;
        };
        screen.pressed = None;
        screen.pointer = None;
        let Some((_, _, delta)) = screen.drag.take() else {
            return;
        };
        if delta == 0 {
            return cx.notify();
        }
        let span = {
            let model = self.engine.model();
            let Some(row) = model.issue(drag.issue) else {
                return;
            };
            Span::from(row.start, row.due, today())
        };
        let (span, said) = match drag.edge {
            Some(edge) => (span.resized(edge, delta), "Resized the bar."),
            None => (span.moved(delta), "Moved the bar."),
        };
        self.write_span(drag.issue, span, said, cx);
    }

    /// A dependency drag ended on `blocked`: `from` now blocks it.
    fn drop_link(&mut self, from: IssueId, blocked: IssueId, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.timeline {
            screen.linking = None;
            screen.link_to = None;
        }
        if from == blocked {
            return;
        }
        let op = Op::AddDependency {
            blocker: from,
            blocked,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo("Linked the issues.", step, cx);
        }
    }

    /// The day under window x `x`.
    fn day_at(&self, x: f32) -> Option<Day> {
        let screen = self.timeline.as_ref()?;
        let (chart_x, _) = screen.chart.get();
        Some(floor_day(
            screen.left + (x - chart_x) / day_width(screen.scale),
        ))
    }

    /// Tracks where a dragged bar would land.
    fn drag_over_bar(&mut self, event: &DragMoveEvent<BarDrag>, cx: &mut Context<Workspace>) {
        if !event.bounds.contains(&event.event.position) {
            return;
        }
        let Some(day) = self.day_at(crate::scale::design(event.event.position.x)) else {
            return;
        };
        let drag = event.drag(cx).clone();
        let span = {
            let model = self.engine.model();
            let Some(row) = model.issue(drag.issue) else {
                return;
            };
            Span::from(row.start, row.due, today())
        };
        let grabbed = self
            .timeline
            .as_ref()
            .and_then(|screen| screen.pressed)
            .and_then(|pressed| self.day_at(pressed))
            .unwrap_or(day);
        // A grip follows the pointer; the body moves by how far it was dragged.
        let delta = match drag.edge {
            Some(Edge::End) => day.days() - span.end.days(),
            Some(Edge::Start) => day.days() - span.start.days(),
            None => day.days() - grabbed.days(),
        };
        // Every move redraws: the bar follows the pointer, the ghost snaps to whole days.
        if let Some(screen) = &mut self.timeline {
            let (chart_x, _) = screen.chart.get();
            screen.pointer = Some(crate::scale::design(event.event.position.x) - chart_x);
            screen.drag = Some((drag.issue, drag.edge, delta));
            cx.notify();
        }
    }

    /// Tracks the row under a dependency drag.
    fn drag_over_link(
        &mut self,
        (blocked, at): (IssueId, usize),
        event: &DragMoveEvent<LinkDrag>,
        cx: &mut Context<Workspace>,
    ) {
        let position = event.event.position;
        if !event.bounds.contains(&position) {
            return;
        }
        let from = event.drag(cx).from;
        if let Some(screen) = &mut self.timeline {
            // The live arrow ends at the pointer: x on the chart, y down the rows.
            let (chart_x, _) = screen.chart.get();
            #[expect(clippy::cast_precision_loss, reason = "row counts are far inside f32")]
            let row_top = at as f32 * ROW;
            let y = row_top + crate::scale::design(position.y - event.bounds.top());
            screen.link_to = Some((crate::scale::design(position.x) - chart_x, y));
            screen.linking = Some((from, Some(blocked)));
            cx.notify();
        }
    }

    /// One row per issue, for the virtualized list.
    fn timeline_slots(
        &mut self,
        bars: &[Row],
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = theme::palette(cx);
        let Some(screen) = self.timeline.as_ref() else {
            return Vec::new();
        };
        let view = View {
            left: screen.left,
            dw: day_width(screen.scale),
            grid: screen.grid,
            active: screen.active,
            linking: screen.linking.and_then(|(_, to)| to),
            live: screen
                .drag
                .zip(screen.pointer)
                .map(|((issue, edge, _), pointer)| {
                    let (chart_x, _) = screen.chart.get();
                    let pressed = screen.pressed.map_or(pointer, |pressed| pressed - chart_x);
                    (issue, edge, pointer, pressed)
                }),
        };
        let drag = screen.drag;
        let handles = screen.rows.clone();
        range
            .filter_map(|at| {
                let row = bars.get(at)?;
                let focus = handles.get(at)?.clone();
                let preview = drag.filter(|(issue, ..)| *issue == row.issue).map(
                    |(_, edge, delta)| match edge {
                        Some(edge) => row.span.resized(edge, delta),
                        None => row.span.moved(delta),
                    },
                );
                Some(bar_row(row, at, &view, preview, &focus, &p, cx))
            })
            .collect()
    }
}

/// What every row needs to place itself.
struct View {
    left: f32,
    dw: f32,
    grid: f32,
    active: Option<IssueId>,
    /// The row a dependency drag is over.
    linking: Option<IssueId>,
    /// The bar being dragged: its issue, which end (none: the body), and the pointer's x now
    /// and where it was pressed, both on the chart.
    live: Option<(IssueId, Option<Edge>, f32, f32)>,
}

/// Where the bar from `x`, `width` wide, is drawn while dragged: the body follows the pointer
/// from where it was pressed; a grip puts its end under the pointer, never past the other end.
fn live_place(
    (x, width): (f32, f32),
    edge: Option<Edge>,
    (pointer, pressed): (f32, f32),
    dw: f32,
) -> (f32, f32) {
    match edge {
        None => (x + pointer - pressed, width),
        Some(Edge::End) => (x, (pointer - x).max(dw)),
        Some(Edge::Start) => {
            let end = x + width;
            let start = pointer.min(end - dw);
            (start, end - start)
        }
    }
}

/// A row: the issue's grid cells on the left, its bar on the chart.
fn bar_row(
    row: &Row,
    at: usize,
    view: &View,
    preview: Option<Span>,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let issue = row.issue;
    let active = view.active == Some(issue);
    let target = view.linking == Some(issue);
    let ghost = preview.map(|span| ghost(span, view, p.status(row.category), p));
    let base = (
        day_x(row.span.start, view.left, view.dw),
        days_wide(row.span.days(), view.dw),
    );
    let live = view
        .live
        .filter(|(dragged, ..)| *dragged == issue)
        .map(|(_, edge, pointer, pressed)| live_place(base, edge, (pointer, pressed), view.dw));
    let bar = bar(row, at, live.unwrap_or(base), live.is_some(), p).on_mouse_down(
        gpui_kit::MouseButton::Left,
        cx.listener(|this, event: &gpui_kit::MouseDownEvent, _, _| {
            if let Some(screen) = &mut this.timeline {
                screen.pressed = Some(crate::scale::design(event.position.x));
            }
        }),
    );
    let (hover, selected, linked) = (
        p.text.opacity(0.035),
        p.accent_text.opacity(0.08),
        p.accent_text.opacity(0.14),
    );
    div()
        .id(SharedString::from(format!("row-{at}")))
        .debug_selector(move || format!("timeline-row-{at}"))
        .role(Role::ListItem)
        .aria_label(row.label())
        .aria_selected(active)
        .track_focus(focus)
        .child(spots::spot(Some(focus)))
        .w_full()
        .h(px(ROW))
        .flex()
        .border_b_1()
        .border_color(p.border.opacity(0.6))
        .when(active, |line| line.bg(selected))
        .when(target, |line| line.bg(linked))
        .hover(move |line| line.bg(hover))
        .on_click(cx.listener(move |this, _, window, cx| {
            if let Some(screen) = &mut this.timeline {
                screen.active = Some(issue);
            }
            this.open_panel(issue, window, cx);
        }))
        .on_drag_move::<BarDrag>(cx.listener(move |this, event, _, cx| {
            this.drag_over_bar(event, cx);
        }))
        .on_drag_move::<LinkDrag>(cx.listener(move |this, event, _, cx| {
            this.drag_over_link((issue, at), event, cx);
        }))
        .on_drop::<BarDrag>(cx.listener(move |this, drag, _, cx| this.drop_bar(drag, cx)))
        .on_drop::<LinkDrag>(cx.listener(move |this, drag: &LinkDrag, _, cx| {
            this.drop_link(drag.from, issue, cx);
        }))
        .child(grid_cells(row, view.grid, p))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .relative()
                .overflow_hidden()
                .child(bar)
                .children(ghost),
        )
        .into_any_element()
}

/// The issue's status dot, key and title, and its dates when the grid is wide enough.
fn grid_cells(row: &Row, grid: f32, p: &theme::Palette) -> Div {
    let dates = grid >= GRID_DATES;
    let day = today();
    let date = |text: Option<String>| {
        div()
            .w(px(62.))
            .flex_none()
            .text_size(px(12.))
            .font_features(theme::tabular())
            .text_color(p.text_muted)
            .child(text.unwrap_or_else(|| "—".to_owned()))
    };
    let depth = f32::from(u16::try_from(row.depth.min(6)).unwrap_or(6));
    let colour = p.status(row.category);
    div()
        .w(px(grid))
        .flex_none()
        .h_full()
        .flex()
        .items_center()
        .gap_2()
        .pl(px(depth.mul_add(16., 12.)))
        .pr_2()
        .border_r_1()
        .border_color(p.border)
        .child(ui::halo_dot(7., colour, colour.opacity(0.22)))
        .child(
            div()
                .flex_none()
                .font_family(theme::MONO)
                .text_size(px(11.))
                .text_color(p.text_faint)
                .child(row.key.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(row.depth == 0, |title| {
                    title.font_weight(FontWeight::MEDIUM)
                })
                .child(row.title.clone()),
        )
        .when(dates, |cells| {
            cells
                .child(date(row.scheduled.then(|| date_text(row.span.start, day))))
                .child(date(row.scheduled.then(|| date_text(row.span.end, day))))
        })
}

/// The bar: drag the body to move it, the grips to resize, the dot to link it. An issue with no
/// dates is a dashed placeholder on today; dragging it gives it dates.
fn bar(
    row: &Row,
    at: usize,
    (x, width): (f32, f32),
    lifted: bool,
    p: &theme::Palette,
) -> Stateful<Div> {
    let issue = row.issue;
    let colour = p.status(row.category);
    let group = SharedString::from(format!("bar-group-{at}"));
    let inside = width >= LABEL_INSIDE;
    let handle = if row.scheduled { p.on_accent } else { colour };
    let text = if row.scheduled {
        row.title.clone()
    } else {
        format!("{} · no dates", row.title)
    };
    let label = div()
        .text_size(px(11.5))
        .whitespace_nowrap()
        .font_weight(FontWeight::MEDIUM)
        .child(text);
    let ink = if row.scheduled {
        p.on_accent
    } else {
        p.text_muted
    };
    div()
        .absolute()
        .left(px(x))
        .w(px(width))
        .h(px(BAR))
        .top(px((ROW - BAR) / 2.))
        .id(SharedString::from(format!("bar-{at}")))
        .debug_selector(move || format!("bar-{at}"))
        .group(group.clone())
        .rounded(px(6.))
        .map(|bar| {
            if row.scheduled {
                bar.bg(colour).shadow_xs()
            } else {
                bar.border_1()
                    .border_dashed()
                    .border_color(colour)
                    .bg(colour.opacity(0.08))
            }
        })
        // A dragged bar rises over the rows and follows the pointer; the ghost shows the dates.
        .when(lifted, |bar| bar.shadow_lg().cursor_grabbing())
        .cursor_grab()
        .hover(gpui_kit::Styled::shadow_sm)
        .on_drag(BarDrag { issue, edge: None }, |drag, _, _, cx| {
            cx.new(|_| drag.clone())
        })
        .flex()
        .items_center()
        .map(|bar| {
            if inside {
                // A bar that starts off the chart keeps its title at the chart's edge.
                bar.pr(px(10.))
                    .pl(px((10. - x).clamp(10., (width - LABEL_INSIDE).max(10.))))
                    .overflow_hidden()
                    .child(label.truncate().text_color(ink))
            } else {
                bar.child(
                    label
                        .absolute()
                        .left(px(width + 16.))
                        .text_color(p.text_muted),
                )
            }
        })
        .child(grip(Edge::Start, issue, at, &group, handle))
        .child(grip(Edge::End, issue, at, &group, handle))
        .child(link_dot(issue, at, colour, group, p))
}

/// Where a dragged bar will land: a dashed outline over the new days, and beside it the dates
/// it will hold. Nothing is written until the drop.
fn ghost(span: Span, view: &View, colour: Rgba, p: &theme::Palette) -> Div {
    let day = today();
    let count = span.days();
    let unit = if count == 1 { "day" } else { "days" };
    let (from, to) = (date_text(span.start, day), date_text(span.end, day));
    let said = format!("{from} to {to}, {count} {unit}");
    let width = days_wide(count, view.dw);
    div()
        .absolute()
        .left(px(day_x(span.start, view.left, view.dw)))
        .w(px(width))
        .h(px(BAR))
        .top(px((ROW - BAR) / 2.))
        .rounded(px(6.))
        .border_1()
        .border_dashed()
        .border_color(colour)
        .bg(colour.opacity(0.18))
        .debug_selector(|| "timeline-ghost".to_owned())
        .child(
            div()
                .id("timeline-preview")
                .role(Role::Status)
                .aria_label(said)
                .absolute()
                .left(px(width + 8.))
                .top(px(-1.))
                .px(px(6.))
                .py(px(1.))
                .rounded(px(5.))
                .bg(p.text)
                .text_color(p.surface)
                .text_size(px(11.))
                .whitespace_nowrap()
                .shadow_sm()
                .child(format!("{from} → {to} · {count} {unit}")),
        )
}

/// How many days a chart `width` wide shows, plus one either side.
fn days_shown(width: f32, dw: f32) -> i32 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a chart shows a few thousand days at most"
    )]
    let days = (width / dw).ceil() as i32;
    days + 2
}

/// One mark of the date header: a line on its left and its text.
fn tick(x: f32, text: String, strong: bool, p: &theme::Palette) -> Div {
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(x))
        .pl(px(5.))
        .flex()
        .items_center()
        .border_l_1()
        .border_color(p.border)
        .whitespace_nowrap()
        .font_features(theme::tabular())
        .text_size(px(11.))
        .text_color(if strong { p.text } else { p.text_faint })
        .when(strong, |tick| tick.font_weight(FontWeight::MEDIUM))
        .child(text)
}

/// The bottom tier's text for `day`, if the zoom marks it.
fn day_mark(scale: Scale, day: Day) -> Option<String> {
    const WEEKDAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
    let (_, month, date) = day.ymd();
    match scale {
        Scale::Day => Some(format!(
            "{} {date}",
            WEEKDAYS[usize::try_from(weekday(day)).unwrap_or(0)]
        )),
        Scale::Week => Some(date.to_string()),
        Scale::Month => (weekday(day) == 0).then(|| date.to_string()),
        Scale::Quarter => (date == 1).then(|| month_name(month).to_owned()),
    }
}

/// The chart's two-tier date header: months (years when zoomed out) over days, weeks or months,
/// today marked.
fn date_header(left: f32, dw: f32, scale: Scale, width: f32, p: &theme::Palette) -> Div {
    let today = today();
    let first = floor_day(left);
    let wide = matches!(scale, Scale::Day | Scale::Week);
    let mut top = Vec::new();
    let mut bottom = Vec::new();
    for offset in 0..days_shown(width, dw) {
        let day = first.plus(offset);
        let (year, month, date) = day.ymd();
        let x = day_x(day, left, dw);
        // Top tier: the month (the year, zoomed out) where it starts, and once at the left.
        let starts = date == 1 && (wide || month == 1);
        if starts || offset == 0 {
            let text = if wide {
                format!("{} {year}", month_name(month))
            } else {
                year.to_string()
            };
            top.push(tick(x.max(0.), text, true, p));
        }
        if let Some(text) = day_mark(scale, day) {
            let current = day == today && wide;
            let weekend = weekday(day) >= 5 && wide;
            bottom.push(
                tick(x, text, false, p)
                    .when(wide, |tick| tick.w(px(dw)))
                    .when(weekend, |tick| tick.bg(p.raised))
                    .when(current, |tick| {
                        tick.bg(p.accent)
                            .text_color(p.on_accent)
                            .font_weight(FontWeight::SEMIBOLD)
                    }),
            );
        }
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(TIER))
                .relative()
                .overflow_hidden()
                .border_b_1()
                .border_color(p.border)
                .children(top),
        )
        .child(
            div()
                .h(px(TIER))
                .relative()
                .overflow_hidden()
                .children(bottom),
        )
}

/// Behind the rows: weekends, the day, week or month lines, milestones and today.
fn backdrop(
    left: f32,
    dw: f32,
    scale: Scale,
    width: f32,
    milestones: &[(Day, String)],
    p: &theme::Palette,
) -> Div {
    let first = floor_day(left);
    let wide = matches!(scale, Scale::Day | Scale::Week);
    let column = |x: f32, w: f32, fill: Rgba| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(x))
            .w(px(w))
            .bg(fill)
    };
    let mut layer = Vec::new();
    for offset in 0..days_shown(width, dw) {
        let day = first.plus(offset);
        let x = day_x(day, left, dw);
        let (_, _, date) = day.ymd();
        if wide && weekday(day) >= 5 {
            layer.push(column(x, dw, p.text.opacity(0.025)));
        }
        let line = match scale {
            Scale::Day => true,
            Scale::Week | Scale::Month => weekday(day) == 0,
            Scale::Quarter => date == 1,
        };
        if line {
            layer.push(column(x, 1., p.border.opacity(0.5)));
        }
    }
    for (day, _) in milestones {
        layer.push(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(day_x(*day, left, dw) + dw / 2.))
                .border_l_1()
                .border_dashed()
                .border_color(p.accent_text.opacity(0.55)),
        );
    }
    let x = day_x(today(), left, dw);
    if wide {
        layer.push(column(x, dw, p.accent_text.opacity(0.06)));
    }
    layer.push(column(x + dw / 2. - 1., 2., p.accent));
    div().absolute().inset_0().children(layer)
}

/// The project's dated milestones as diamonds with their names.
fn milestone_lane(
    milestones: &[(Day, String)],
    left: f32,
    dw: f32,
    p: &theme::Palette,
) -> Stateful<Div> {
    let day = today();
    let marks = milestones.iter().enumerate().map(|(at, (target, name))| {
        let label = format!("Milestone {name}, {}", date_text(*target, day));
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(day_x(*target, left, dw) + dw / 2. - 6.))
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id(("milestone", at))
                    .role(Role::Label)
                    .aria_label(label)
                    .child(ui::icon(Icon::Diamond, 12., p.accent_text)),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .whitespace_nowrap()
                    .text_color(p.text_2)
                    .child(name.clone()),
            )
    });
    div()
        .id("timeline-milestones")
        .role(Role::Group)
        .aria_label("Milestones")
        .h(px(LANE))
        .relative()
        .overflow_hidden()
        .border_t_1()
        .border_color(p.border)
        .children(marks)
}

/// The dependency arrows over the chart: corners per arrow and its colour.
fn arrow_routes(
    bars: &[Row],
    left: f32,
    dw: f32,
    top: f32,
    p: &theme::Palette,
) -> Vec<(Vec<(f32, f32)>, Rgba)> {
    let index: HashMap<IssueId, usize> = bars
        .iter()
        .enumerate()
        .map(|(at, row)| (row.issue, at))
        .collect();
    let centre = |at: usize| {
        #[expect(clippy::cast_precision_loss, reason = "row counts are far inside f32")]
        let y = (at as f32).mul_add(ROW, ROW / 2. + top);
        y
    };
    let mut lines = Vec::new();
    for (to, row) in bars.iter().enumerate() {
        for blocker in &row.blockers {
            let Some(&from) = index.get(blocker) else {
                continue;
            };
            let before = &bars[from];
            let start = (day_x(before.span.end.plus(1), left, dw), centre(from));
            let end = (day_x(row.span.start, left, dw), centre(to));
            let colour = if violated(before.span, row.span) {
                p.bad
            } else {
                p.text_faint
            };
            lines.push((route(start, end), colour));
        }
    }
    lines
}

/// Paints `lines` as arrows, each pointing into its last corner.
fn arrows(lines: Vec<(Vec<(f32, f32)>, Rgba)>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, (), window, _| {
            let at = |(x, y): (f32, f32)| point(bounds.left() + px(x), bounds.top() + px(y));
            for (corners, colour) in &lines {
                let (Some(first), Some(last)) = (corners.first(), corners.last()) else {
                    continue;
                };
                let mut path = PathBuilder::stroke(px(1.5));
                path.move_to(at(*first));
                for corner in &corners[1..] {
                    path.line_to(at(*corner));
                }
                path.move_to(at((last.0 - 5., last.1 - 4.)));
                path.line_to(at(*last));
                path.line_to(at((last.0 - 5., last.1 + 4.)));
                if let Ok(path) = path.build() {
                    window.paint_path(path, *colour);
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

/// Switches the timeline between one project and the portfolio.
fn portfolio_button(
    portfolio: bool,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let text = if portfolio {
        "This project"
    } else {
        "All projects"
    };
    control("timeline-portfolio", Role::Button, text, focus, p)
        .h(px(30.))
        .px_3()
        .flex()
        .items_center()
        .debug_selector(|| "timeline-portfolio".to_owned())
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(screen) = &mut this.timeline {
                screen.portfolio = !screen.portfolio;
            }
            cx.notify();
        }))
        .child(div().text_color(p.text_2).child(text))
}

/// The title, the portfolio switch, Today and the zoom tabs.
fn toolbar(
    screen: &Timeline,
    count: usize,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let tabs: Vec<AnyElement> = SCALES
        .iter()
        .zip(screen.scales.iter())
        .map(|(scale, focus)| {
            let scale = *scale;
            let name = scale_label(scale);
            segmented::tab(
                SharedString::from(format!("zoom-{}", name.to_lowercase())),
                name,
                scale == screen.scale,
                focus,
                Size::Small,
                p.mode,
            )
            .h(px(26.))
            .px(px(10.))
            .on_click(cx.listener(move |this, _, _, cx| this.set_scale(scale, 0.4, cx)))
            .child(name)
            .into_any_element()
        })
        .collect();
    let today_button = control(
        "timeline-today",
        Role::Button,
        "Today",
        &screen.today_focus,
        p,
    )
    .debug_selector(|| "timeline-today".to_owned())
    .h(px(30.))
    .px_3()
    .flex()
    .items_center()
    .on_click(cx.listener(|this, _, _, cx| this.go_to_today(cx)))
    .child(div().text_color(p.text_2).child("Today"));
    let issues = if count == 1 {
        "1 issue".to_owned()
    } else {
        format!("{count} issues")
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_4()
        .py(px(10.))
        .border_b_1()
        .border_color(p.border)
        .child(
            div()
                .id("timeline-title")
                .role(Role::Heading)
                .aria_label("Timeline")
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Timeline"),
        )
        .child(div().text_color(p.text_muted).child(issues))
        .child(div().flex_1())
        .child(portfolio_button(
            screen.portfolio,
            &screen.portfolio_focus,
            p,
            cx,
        ))
        .child(today_button)
        .child(
            div()
                .id("timeline-scale")
                .role(Role::Label)
                .aria_label(format!("Zoom: {}", scale_label(screen.scale)))
                .child(
                    segmented::track("timeline-zoom", "Zoom", Size::Small, p.mode).children(tabs),
                ),
        )
}

/// The column titles over the grid, and the dates (and milestones) over the chart.
fn head(
    grid: f32,
    header: Div,
    lane: Option<Stateful<Div>>,
    p: &theme::Palette,
) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .border_b_1()
        .border_color(p.border)
        .child(
            div()
                .w(px(grid))
                .flex_none()
                .flex()
                .items_end()
                .gap_2()
                .px_3()
                .pb(px(6.))
                .border_r_1()
                .border_color(p.border)
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_muted)
                .child(div().flex_1().child("Issue"))
                .when(grid >= GRID_DATES, |head| {
                    head.child(div().w(px(62.)).child("Start"))
                        .child(div().w(px(62.)).child("Due"))
                }),
        )
        .child(
            div()
                .id("timeline-dates")
                .role(Role::Group)
                .aria_label("Dates")
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().h(px(TIER * 2.)).child(header))
                .children(lane),
        )
}

/// The edge between the grid and the chart; drag it to resize the grid.
fn splitter(grid: f32, p: &theme::Palette) -> impl IntoElement {
    let (accent, line) = (p.accent, p.border);
    div()
        .id("timeline-splitter")
        .debug_selector(|| "timeline-splitter".to_owned())
        .role(Role::Splitter)
        .aria_label("Resize the issue column")
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(grid - 3.))
        .w(px(6.))
        .flex()
        .justify_center()
        .cursor_col_resize()
        .group("timeline-splitter")
        .on_drag(GridEdge, |edge, _, _, cx| cx.new(|_| edge.clone()))
        .child(
            div()
                .w(px(1.))
                .h_full()
                .bg(line)
                .group_hover("timeline-splitter", move |rule| rule.w(px(2.)).bg(accent)),
        )
}

/// The project's dated, live milestones (every project's in the portfolio), by date.
fn milestones(this: &Workspace) -> Vec<(Day, String)> {
    let model = this.engine.model();
    let portfolio = this.timeline.as_ref().is_some_and(|s| s.portfolio);
    let mut shown: Vec<(Day, String)> = model
        .projects()
        .filter(|project| !project.archived)
        .filter(|project| portfolio || Some(project.id) == this.selected)
        .flat_map(|project| model.milestones(project.id))
        .filter(|milestone| !milestone.archived)
        .filter_map(|milestone| Some((milestone.target?, milestone.name.clone())))
        .collect();
    shown.sort();
    shown
}

pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    // First: every page but this one asks on each draw, and the bars take a pass over all tasks.
    this.timeline.as_ref()?;
    if !cx.has_active_drag() {
        forget_drag(this);
    }
    let p = theme::palette(cx);
    let bars = Rc::new(this.bars());
    let count = bars.len();
    let milestones = milestones(this);
    let screen = this.timeline.as_mut()?;
    while screen.rows.len() < count {
        screen.rows.push(cx.focus_handle().tab_stop(true));
    }
    screen.rows.truncate(count);
    let (left, scale, grid) = (screen.left, screen.scale, screen.grid);
    let dw = day_width(scale);
    let (_, measured) = screen.chart.get();
    let width = if measured > 0. {
        measured
    } else {
        crate::scale::design(window.viewport_size().width)
    };
    let top = crate::scale::design(screen.scroll.0.borrow().base_handle.offset().y);
    let chart = screen.chart.clone();
    let scroll = screen.scroll.clone();
    let screen_focus = screen.focus.clone();
    let toolbar = toolbar(screen, count, &p, cx);
    let list = uniform_list(
        "timeline-rows",
        count,
        cx.processor({
            let bars = bars.clone();
            move |this, range: std::ops::Range<usize>, _, cx| this.timeline_slots(&bars, range, cx)
        }),
    )
    .track_scroll(&scroll)
    .size_full();
    let lane = (!milestones.is_empty()).then(|| milestone_lane(&milestones, left, dw, &p));
    let backdrop = backdrop(left, dw, scale, width, &milestones, &p);
    let link = this
        .timeline
        .as_ref()
        .and_then(|screen| live_link(screen, &bars, (left, dw, top), p.accent));
    let arrows = arrows(
        arrow_routes(&bars, left, dw, top, &p)
            .into_iter()
            .chain(link)
            .collect(),
    );
    let body = body(grid, list, backdrop, arrows, chart);
    Some(
        div()
            .id("timeline")
            .key_context("Timeline")
            .track_focus(&screen_focus)
            .role(Role::Region)
            .aria_label("Timeline")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(p.surface)
            .overflow_hidden()
            .child(toolbar)
            .child(
                div()
                    .id("timeline-split")
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .flex_col()
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                        this.scroll_chart(event, cx);
                    }))
                    .on_drag_move::<GridEdge>(cx.listener(
                        |this, event: &DragMoveEvent<GridEdge>, _, cx| {
                            let x =
                                crate::scale::design(event.event.position.x - event.bounds.left());
                            if let Some(screen) = &mut this.timeline {
                                screen.grid = x.clamp(GRID_MIN, GRID_MAX);
                            }
                            cx.notify();
                        },
                    ))
                    .child(head(
                        grid,
                        date_header(left, dw, scale, width, &p),
                        lane,
                        &p,
                    ))
                    .child(body)
                    .child(splitter(grid, &p)),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests;

/// A resize handle inside one end of bar `at`: faint until the bar is hovered, with the resize
/// cursor, which stays for the whole drag.
fn grip(
    which: Edge,
    issue: IssueId,
    at: usize,
    group: &SharedString,
    handle: Rgba,
) -> Stateful<Div> {
    let name = match which {
        Edge::Start => "start",
        Edge::End => "end",
    };
    let selector = format!("grip-{name}-{at}");
    div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .absolute()
        .top_0()
        .h_full()
        .w(px(10.))
        .map(|grip| match which {
            Edge::Start => grip.left_0(),
            Edge::End => grip.right_0(),
        })
        .flex()
        .items_center()
        .justify_center()
        .cursor_ew_resize()
        .on_drag(
            BarDrag {
                issue,
                edge: Some(which),
            },
            |drag, _, _, cx| cx.new(|_| drag.clone()),
        )
        .child(
            div()
                .w(px(3.))
                .h(px(10.))
                .rounded(px(2.))
                .bg(handle)
                .opacity(0.)
                .group_hover(group.clone(), |handle| handle.opacity(0.9)),
        )
}

/// The dot past a bar's end: drag it onto another row to make that issue wait on this one.
fn link_dot(
    issue: IssueId,
    at: usize,
    colour: Rgba,
    group: SharedString,
    p: &theme::Palette,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("link-{at}")))
        .debug_selector(move || format!("link-{at}"))
        .absolute()
        .right(px(-13.))
        .top(px((BAR - 10.) / 2.))
        .size(px(10.))
        .rounded_full()
        .bg(p.surface)
        .border_2()
        .border_color(colour)
        .cursor_crosshair()
        .opacity(0.)
        .group_hover(group, |dot| dot.opacity(1.))
        .on_drag(LinkDrag { from: issue }, |drag, _, _, cx| {
            cx.new(|_| drag.clone())
        })
}

/// The rows over the chart's backdrop and the dependency arrows, which pass under the bars. The backdrop also
/// measures the chart, for the pointer maths of drags and zooms.
fn body(
    grid: f32,
    list: impl IntoElement,
    backdrop: Div,
    arrows: impl IntoElement,
    chart: Rc<Cell<(f32, f32)>>,
) -> Div {
    let measure = canvas(
        move |bounds, _, _| {
            chart.set((
                crate::scale::design(bounds.left()),
                crate::scale::design(bounds.size.width),
            ));
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0();
    let chart_area = || {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .left(px(grid))
            .overflow_hidden()
    };
    div()
        .flex_1()
        .min_h_0()
        .relative()
        .child(chart_area().child(measure).child(backdrop).child(arrows))
        .child(
            div()
                .id("timeline-list")
                .role(Role::List)
                .aria_label("Issues on the timeline")
                .size_full()
                .child(list),
        )
}

/// The arrow being drawn from a bar's end to the pointer, while a dependency is dragged.
fn live_link(
    screen: &Timeline,
    bars: &[Row],
    (left, dw, top): (f32, f32, f32),
    colour: Rgba,
) -> Option<(Vec<(f32, f32)>, Rgba)> {
    let (to_x, to_y) = screen.link_to?;
    let (from, _) = screen.linking?;
    let at = bars.iter().position(|row| row.issue == from)?;
    #[expect(clippy::cast_precision_loss, reason = "row counts are far inside f32")]
    let y = (at as f32).mul_add(ROW, ROW / 2. + top);
    let start = (day_x(bars[at].span.end.plus(1), left, dw), y);
    Some((route(start, (to_x, to_y + top)), colour))
}

/// A drag let go anywhere but on a row ends without a drop: forget where it would have landed.
fn forget_drag(this: &mut Workspace) {
    if let Some(screen) = this.timeline.as_mut() {
        screen.drag = None;
        screen.linking = None;
        screen.pointer = None;
        screen.link_to = None;
    }
}
