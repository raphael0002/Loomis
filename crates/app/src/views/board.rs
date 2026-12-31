//! Board view: one column per workflow state, cards in `sort_key` order. Cards move by drag or
//! by Ctrl+arrows; either way one `MoveIssue` with one new sort key is written. My tasks shows
//! the same board of every project's tasks: its columns are what a status is in any project, and
//! its cards keep the page's own order.
use std::{
    collections::HashMap,
    ops::Range,
    time::{Duration, Instant},
};

use crate::scale::px;
use client::Engine;
use domain::{
    Day, IssueId, MilestoneId, MilestoneKind, Priority, ProjectId, SortKey, StatusCategory,
    Urgency, UserId, WorkflowStateId, is_late, place,
};
use gpui_kit::{
    Along, AnimationExt, AnyElement, Axis, Bounds, CursorStyle, Div, DragMoveEvent, FocusHandle,
    FontWeight, HitboxBehavior, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    OngoingScroll, Pixels, Point, Rgba, Role, ScrollEvent, ScrollHandle, ScrollStrategy,
    SharedString, Size, Stateful, TouchPhase, UniformListScrollHandle, Window, canvas,
    component::{
        scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode, ScrollbarThumbStyle},
        tooltip::Tooltip,
    },
    div, fill, point,
    prelude::*,
    relative, size, svg, transparent_black, uniform_list,
};
use protocol::{IssueRow, Op};

use super::{
    Workspace,
    github::Pulls,
    list::{Built, Group, GroupKey, Projects, Tag, plan_names},
    mine::Kind,
    planning,
    sidebar::control,
    view_bar::{self, ViewState, facets},
};
use crate::{components::priority, icons::Icon, motion, theme, ui, ui::tokens};

/// A card is 197.25 px: 12 + 18 (the ID row with the priority's tag) + 6 + two title lines
/// (13.5 × 1.35) + 6 + two description lines (12.5 × 1.5) + 6 + 22 (the due row) + 10, then a
/// 41 px footer and its 1 px edges (`Main.dc.html:120-136`). A slot adds the 6 px gap below.
// ponytail: fixed height keeps columns virtualised; the design's cards hug one-line titles (GAPS BC2).
const CARD: f32 = 197.25;
const SLOT: f32 = CARD + 6.;
/// From a column's top edge to its first slot: the 1 px edge, 6 px padding, the 38 px head and
/// the 6 px gap below it.
const HEAD: f32 = 51.;
/// The narrowest column, from the design's `minmax(230px, 1fr)`.
const COLUMN: f32 = 230.;
/// Between two columns.
const GAP: f32 = 14.;

/// A card's place on the board. What it says is read when it is drawn: a change to a board of
/// thousands then costs the text of the few dozen cards in view.
struct Entry {
    id: IssueId,
    sort_key: SortKey,
}

struct Card {
    id: IssueId,
    label: SharedString,
    number: SharedString,
    /// Its project, on a page that shows several.
    project: Option<Tag>,
    title: SharedString,
    /// The first line of its description, when it has one.
    summary: Option<SharedString>,
    priority: Priority,
    urgency: Option<Urgency>,
    /// The assignee's name and avatar slot (UX-06 D10).
    assignee: Option<(SharedString, ui::Face)>,
    /// "Jan 15", and whether it is overdue.
    due: Option<(SharedString, bool)>,
    /// Work done, 0 to 100 (UX-06 D9): its sub-issues, or the card itself when it has none.
    percent: u8,
    milestone: Option<SharedString>,
    release: Option<SharedString>,
    /// Its pull requests on GitHub.
    pulls: Option<Pulls>,
    archived: bool,
}

/// What a card reads besides its issue.
struct Lookup {
    projects: Projects,
    names: HashMap<UserId, SharedString>,
    slots: HashMap<UserId, ui::Face>,
    category: HashMap<WorkflowStateId, StatusCategory>,
    subs: HashMap<IssueId, (u32, u32)>,
    milestones: HashMap<MilestoneId, SharedString>,
    releases: HashMap<MilestoneId, SharedString>,
    /// Today and the minutes since its midnight.
    now: (Day, u16),
}

impl Lookup {
    /// For one project, or for all of them.
    fn new(
        model: &client::Model,
        projects: Projects,
        project: Option<ProjectId>,
        now: (Day, u16),
    ) -> Self {
        let category = model
            .states()
            .filter(|s| project.is_none_or(|project| s.project == project))
            .map(|s| (s.id, s.category))
            .collect();
        Self {
            projects,
            names: model
                .members()
                .map(|m| (m.user, m.name.clone().into()))
                .collect(),
            slots: super::project_header::avatar_slots(model),
            subs: sub_issues(model, project, &category),
            milestones: plan_names(model, project, MilestoneKind::Goal),
            releases: plan_names(model, project, MilestoneKind::Release),
            category,
            now,
        }
    }
}

/// One issue's card.
fn card_of(issue: &IssueRow, lookup: &Lookup, pulls: Option<Pulls>) -> Card {
    let (number, label, project) = lookup.projects.name(issue);
    let category = lookup.category.get(&issue.state).copied();
    let closed = matches!(
        category,
        Some(StatusCategory::Done | StatusCategory::Canceled)
    );
    let assignee = issue.assignee.map(|user| {
        let name = lookup.names.get(&user).cloned();
        let slot = lookup.slots.get(&user).copied().unwrap_or_default();
        (name.unwrap_or_else(|| "Former member".into()), slot)
    });
    let due = issue.due.map(|day| {
        (
            planning::due_text((day, issue.due_minute), lookup.now.0).into(),
            is_late(day, issue.due_minute, lookup.now) && !closed,
        )
    });
    let subs = lookup.subs.get(&issue.id).copied().unwrap_or_default();
    Card {
        id: issue.id,
        label,
        number,
        project,
        title: issue.title.clone().into(),
        summary: summary(&issue.description_md),
        priority: issue.priority,
        urgency: domain::urgency(
            issue.priority,
            closed || issue.archived,
            issue.due,
            lookup.now.0,
        ),
        assignee,
        due,
        percent: domain::task_percent(subs, category),
        milestone: (issue.milestone).and_then(|id| lookup.milestones.get(&id).cloned()),
        release: (issue.release).and_then(|id| lookup.releases.get(&id).cloned()),
        pulls,
        archived: issue.archived,
    }
}

/// Sub-issues done and counted, by parent, in one project or in all.
pub(super) fn sub_issues(
    model: &client::Model,
    project: Option<ProjectId>,
    category: &HashMap<WorkflowStateId, StatusCategory>,
) -> HashMap<IssueId, (u32, u32)> {
    let mut subs: HashMap<IssueId, (u32, u32)> = HashMap::new();
    for child in model
        .issues()
        .filter(|i| project.is_none_or(|project| i.project == project))
        .filter(|i| !i.archived && !i.triage)
    {
        if let (Some(parent), Some(&c)) = (child.parent, category.get(&child.state)) {
            let (done, counted) = domain::progress_step(c);
            let entry = subs.entry(parent).or_default();
            entry.0 += done;
            entry.1 += counted;
        }
    }
    subs
}

/// The first line of Markdown with its block markers taken off, at most 160 characters.
pub(super) fn summary(markdown: &str) -> Option<SharedString> {
    let line = markdown
        .lines()
        .map(|line| line.trim_start_matches(['#', '>', '-', '*', ' ']).trim())
        .find(|line| !line.is_empty())?;
    Some(line.chars().take(160).collect::<String>().into())
}

struct Column {
    /// Its workflow state, or on My tasks what a status is in any project.
    key: GroupKey,
    name: SharedString,
    look: Option<theme::StatusLook>,
    cards: Vec<Entry>,
}

/// What is being dragged: enough to draw the lifted card.
#[derive(Clone)]
pub(super) struct DraggedCard {
    pub(super) id: IssueId,
    pub(super) number: SharedString,
    title: SharedString,
    /// A list row's drag: one line, row height, instead of the card.
    row: bool,
}

impl DraggedCard {
    pub(super) fn new(id: IssueId, number: &SharedString, title: &SharedString) -> Self {
        Self {
            id,
            number: number.clone(),
            title: title.clone(),
            row: false,
        }
    }

    /// The same, drawn as a list row while it moves.
    pub(super) fn in_row(mut self) -> Self {
        self.row = true;
        self
    }
}

impl Render for DraggedCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let row = self.row;
        div()
            .when(row, |ghost| {
                ghost
                    .h(px(44.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
            })
            .when(!row, |card| card.w(px(COLUMN - 16.)).h(px(CARD)).p(px(12.)))
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.accent_text)
            .text_color(p.text)
            .text_size(px(13.))
            .font_family(theme::FONT)
            .child(
                div()
                    .font_features(theme::tabular())
                    .text_color(p.text_muted)
                    .text_size(px(12.))
                    .child(self.number.clone()),
            )
            .child(
                div()
                    .when(row, Styled::whitespace_nowrap)
                    .when(!row, |title| title.line_clamp(2).text_ellipsis())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            )
            .with_animation(
                "lift",
                gpui_kit::Animation::new(motion::QUICK).with_easing(motion::ease_standard),
                move |card, t| card.shadow(ui::lifting(&p, t)),
            )
    }
}

/// What one scroll moves: a column's cards up and down, the board sideways, or the page the
/// board stands on up and down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mover {
    Column(GroupKey),
    Board,
    Page,
}

/// How long a pause ends a scroll. Until then it keeps what it moves, whatever comes under the
/// pointer, and a column that reaches its end does not hand it on.
const PAUSE: Duration = Duration::from_millis(250);

/// The scroll under way.
#[derive(Default)]
struct Wheel {
    /// Keeps slanted fingers to one direction.
    lock: OngoingScroll,
    held: Option<Hold>,
}

/// What a scroll moves until it ends.
#[derive(Clone, Copy)]
struct Hold {
    mover: Mover,
    along: Axis,
    /// Where the pointer was when it took this.
    at: Point<Pixels>,
    last: Instant,
}

impl Hold {
    /// Whether the scroll that `event` is part of keeps what it moves. Where a column could go on
    /// (`next`), a page or a board has to let go of it once the pointer is taken elsewhere or it
    /// has no `room` left; it never hands on to the other.
    fn lasts(
        &self,
        event: &ScrollEvent,
        along: Axis,
        now: Instant,
        (next, room): (bool, bool),
    ) -> bool {
        let fresh = self.along == along && now.duration_since(self.last) < PAUSE;
        let away = event.position - self.at;
        let here = away.x.abs().max(away.y.abs()) < px(AWAY);
        fresh && (matches!(self.mover, Mover::Column(_)) || !next || here && room)
    }
}

/// What a scroll along `axis` moves. `column` is the column under the pointer when it has more
/// cards than fit, with whether it can still go the way of the scroll. `board` says that a scroll
/// up or down may take the board along where no such column is. `held` is what the scroll under
/// way moves.
fn mover(axis: Axis, column: Option<(GroupKey, bool)>, board: bool, held: Option<Mover>) -> Mover {
    if axis == Axis::Horizontal {
        return Mover::Board;
    }
    let left = |held: &Mover| match held {
        Mover::Column(key) => column.is_none_or(|(under, _)| under != *key),
        Mover::Board | Mover::Page => false,
    };
    if let Some(held) = held.filter(|held| !left(held)) {
        return held;
    }
    match column {
        Some((key, true)) => Mover::Column(key),
        None if board => Mover::Board,
        _ => Mover::Page,
    }
}

/// A mouse button held down on the board, which then follows the mouse like a sheet of paper.
struct Held {
    button: MouseButton,
    from: Point<Pixels>,
    /// What it moves and where that was, once the mouse went far enough to tell.
    moves: Option<(ScrollHandle, Axis, Point<Pixels>)>,
}

/// How far the pointer goes until a scroll is one at another place; a hand on a wheel shakes.
const AWAY: f32 = 24.;

/// How far the mouse goes before the board follows. A card starts to be dragged sooner, and is.
const SLACK: f32 = 4.;

/// Where `by` takes `handle` along `axis`; `None` when it is at that end already. However little
/// `by` is, it counts: a touchpad sends a slow scroll in steps of a fraction of a pixel.
fn moved(handle: &ScrollHandle, axis: Axis, by: Pixels) -> Option<Point<Pixels>> {
    let now = handle.offset();
    let end = -handle.max_offset().along(axis);
    let left = if by < Pixels::ZERO {
        now.along(axis) - end
    } else {
        -now.along(axis)
    };
    (by != Pixels::ZERO && left >= gpui_kit::px(0.5))
        .then(|| now.apply_along(axis, |at| (at + by).clamp(end, Pixels::ZERO)))
}

pub(super) struct Board {
    built: Option<Built>,
    columns: Vec<Column>,
    lookup: Option<Lookup>,
    /// Kept by column across rebuilds, so each keeps its scroll position.
    scrolls: HashMap<GroupKey, UniformListScrollHandle>,
    /// The board's own scroll, sideways, and that of the page around it, up and down.
    across: ScrollHandle,
    pub(super) page: ScrollHandle,
    wheel: Wheel,
    held: Option<Held>,
    /// The place of the column under the pointer: only that one shows its scroll bar.
    pointed: Option<usize>,
    cards: HashMap<IssueId, FocusHandle>,
    active: Option<IssueId>,
    /// First card on the board: the Tab stop while none is active.
    first: Option<IssueId>,
    /// While a card is dragged over a column: that column and the slot it would land in.
    hover: Option<(GroupKey, usize)>,
    /// The gap before `hover`, so the cards between them slide instead of jumping.
    was: Option<(GroupKey, usize)>,
    dragging: Option<IssueId>,
    /// While a held card is near a column's top or bottom edge: that column and the way it
    /// scrolls (-1 up, 1 down); the task that scrolls it lives as long as this is set.
    edge: Option<(GroupKey, f32)>,
    autoscroll: Option<gpui_kit::Task<()>>,
}

/// How near a column's edge a held card starts scrolling it, and how far each frame goes.
const EDGE: f32 = 32.;
const EDGE_STEP: f32 = 12.;

impl Board {
    pub(super) fn new() -> Self {
        Self {
            built: None,
            columns: Vec::new(),
            lookup: None,
            scrolls: HashMap::new(),
            across: ScrollHandle::new(),
            page: ScrollHandle::new(),
            wheel: Wheel::default(),
            held: None,
            pointed: None,
            cards: HashMap::new(),
            active: None,
            first: None,
            hover: None,
            was: None,
            dragging: None,
            edge: None,
            autoscroll: None,
        }
    }

    /// The scroll of the column at `at` and that column, when it has more cards than fit. Its
    /// head and the gap after it belong to it.
    fn long_column(&self, at: Point<Pixels>) -> Option<(GroupKey, ScrollHandle)> {
        self.columns
            .iter()
            .filter(|column| !column.cards.is_empty())
            .find_map(|column| {
                let scroll = self.scrolls.get(&column.key)?.0.borrow();
                let list = scroll.base_handle.bounds();
                // The gap, and the column's edge on either side of it.
                let over = (list.left()..list.right() + px(GAP + 2.)).contains(&at.x);
                let long = scroll.base_handle.max_offset().y >= gpui_kit::px(1.);
                (over && long).then(|| (column.key, scroll.base_handle.clone()))
            })
    }

    /// Moves the one thing `event` is for; returns whether anything moved.
    fn turn(&mut self, event: &ScrollEvent, line: Pixels, now: Instant) -> bool {
        let mut delta = event.delta.pixel_delta(line);
        // Windows does this for a mouse, not for a touchpad.
        if event.modifiers.shift && delta.x == Pixels::ZERO {
            delta = point(delta.y, Pixels::ZERO);
        }
        if event.delta.precise() {
            self.wheel.lock.filter(&mut delta, event.touch_phase);
        }
        let axis = if delta.x.abs() > delta.y.abs() {
            Axis::Horizontal
        } else {
            Axis::Vertical
        };
        let by = delta.along(axis);
        if event.touch_phase == TouchPhase::Started {
            // New fingers may come without a step; a page or a board does not keep them.
            (self.wheel.held).take_if(|held| !matches!(held.mover, Mover::Column(_)));
        }
        if by == Pixels::ZERO {
            return false;
        }
        let column = self.long_column(event.position);
        let room = |handle: &ScrollHandle, axis| moved(handle, axis, by).is_some();
        let under = column
            .as_ref()
            .map(|(key, scroll)| (*key, room(scroll, Axis::Vertical)));
        let held = self.wheel.held.filter(|held| {
            let room = match held.mover {
                Mover::Board => room(&self.across, Axis::Horizontal),
                Mover::Column(_) | Mover::Page => room(&self.page, Axis::Vertical),
            };
            let next = under.is_some_and(|(_, room)| room);
            held.lasts(event, axis, now, (next, room))
        });
        // A Mac's fingers go any way they like; a wheel only turns up and down, and would take
        // the board to where nobody sent it.
        let board = cfg!(target_os = "macos") && room(&self.across, Axis::Horizontal);
        let mover = mover(axis, under, board, held.map(|held| held.mover));
        let goes_on = held.filter(|held| held.mover == mover);
        let along = axis;
        let (handle, axis) = match (mover, &column) {
            (Mover::Column(_), Some((_, scroll))) => (scroll, Axis::Vertical),
            (Mover::Column(_) | Mover::Page, _) => (&self.page, Axis::Vertical),
            (Mover::Board, _) => (&self.across, Axis::Horizontal),
        };
        let to = moved(handle, axis, by);
        if let Some(to) = to {
            handle.set_offset(to);
        }
        // What cannot move is not held on to: the way back is for what can.
        self.wheel.held = (goes_on.is_some() || to.is_some()).then(|| Hold {
            mover,
            along,
            at: goes_on.map_or(event.position, |held| held.at),
            last: now,
        });
        to.is_some()
    }

    /// Follows a mouse that was pressed on the board to `at`; returns whether anything moved.
    fn pull(&mut self, at: Point<Pixels>) -> bool {
        let Some(from) = self.held.as_ref().map(|held| held.from) else {
            return false;
        };
        let by = at - from;
        let column = self.long_column(from);
        let Some(held) = &mut self.held else {
            return false;
        };
        if held.moves.is_none() && by.x.abs().max(by.y.abs()) >= px(SLACK) {
            let (handle, axis) = match column {
                _ if by.x.abs() > by.y.abs() => (self.across.clone(), Axis::Horizontal),
                Some((_, scroll)) => (scroll, Axis::Vertical),
                None => (self.page.clone(), Axis::Vertical),
            };
            let was = handle.offset();
            held.moves = Some((handle, axis, was));
        }
        let Some((handle, axis, was)) = &held.moves else {
            return false;
        };
        let so_far = handle.offset().along(*axis) - was.along(*axis);
        let to = moved(handle, *axis, by.along(*axis) - so_far);
        if let Some(to) = to {
            handle.set_offset(to);
        }
        to.is_some()
    }

    /// Forgets a drag that ended: no gap, no slide, no scrolling.
    fn end_drag(&mut self) {
        self.hover = None;
        self.was = None;
        self.dragging = None;
        self.edge = None;
        self.autoscroll = None;
    }

    /// Scrolls the column under a card held near its edge, a step per frame, until the card
    /// leaves the edge or the drag ends.
    fn scroll_near_edge(
        &mut self,
        key: GroupKey,
        position: gpui_kit::Point<gpui_kit::Pixels>,
        bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
        cx: &mut Context<Workspace>,
    ) {
        let y = f32::from(position.y - bounds.top());
        let height = f32::from(bounds.size.height);
        let way = if y < EDGE {
            -1.
        } else if y > height - EDGE {
            1.
        } else {
            0.
        };
        if way == 0. {
            self.edge = None;
            self.autoscroll = None;
            return;
        }
        self.edge = Some((key, way));
        if self.autoscroll.is_some() {
            return;
        }
        self.autoscroll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
                let going = this.update(cx, |this, cx| {
                    let board = &mut this.board;
                    let Some((key, way)) = board.edge.filter(|_| cx.has_active_drag()) else {
                        return false;
                    };
                    if let Some(scroll) = board.scrolls.get(&key) {
                        let handle = scroll.0.borrow().base_handle.clone();
                        let (now, max) = (handle.offset(), handle.max_offset());
                        let y = (f32::from(now.y) - way * EDGE_STEP).clamp(-f32::from(max.y), 0.);
                        handle.set_offset(gpui_kit::point(now.x, gpui_kit::px(y)));
                    }
                    cx.notify();
                    true
                });
                if !matches!(going, Ok(true)) {
                    let _ = this.update(cx, |this, _| {
                        this.board.edge = None;
                        this.board.autoscroll = None;
                    });
                    break;
                }
            }
        }));
    }

    /// Rebuilds the columns when the model or the project changed since the last frame.
    pub(super) fn refresh(
        &mut self,
        engine: &Engine,
        project: ProjectId,
        key: &str,
        view: &ViewState,
    ) {
        let version = engine.watch().borrow().version;
        let clock = planning::day_and_minute();
        let built = (version, Some(project), view.rev, clock);
        if self.built == Some(built) {
            return;
        }
        let model = engine.model();
        let query = view.query.trim().to_lowercase();
        let mut states: Vec<_> = model.states().filter(|s| s.project == project).collect();
        states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        let within = view.within(&model, project);
        let mut issues: Vec<_> = model
            .issues()
            .filter(|i| {
                i.project == project
                    // Sub-issues show inside their parent (UX-06 D12).
                    && i.parent.is_none()
                    && (view.archived || !i.archived)
                    && !i.triage
                    && view.filter.matches(&facets(i, &model))
                    && within.as_ref().is_none_or(|within| within.contains(&i.id))
                    && view_bar::matches_query(&query, key, i)
            })
            .collect();
        // The board keeps the hand-made order whatever the view's order: dragging sets it.
        // Equal keys (two clients appending at once) fall back to the id, so every window agrees.
        issues.sort_by(|a, b| (&a.sort_key, a.id).cmp(&(&b.sort_key, b.id)));
        let lookup = Lookup::new(&model, Projects::One(key.to_owned()), Some(project), clock);
        let mut columns: Vec<Column> = states
            .iter()
            .map(|state| Column {
                key: GroupKey::State(state.id),
                name: state.name.clone().into(),
                look: Some(theme::StatusLook::of(state)),
                cards: Vec::new(),
            })
            .collect();
        let column_of: HashMap<_, _> = states
            .iter()
            .enumerate()
            .map(|(index, state)| (state.id, index))
            .collect();
        for issue in issues {
            let Some(&column) = column_of.get(&issue.state) else {
                continue;
            };
            columns[column].cards.push(Entry {
                id: issue.id,
                sort_key: issue.sort_key.clone(),
            });
        }
        drop(model);
        self.fill(built, columns, lookup);
    }

    /// My tasks: a column for each of `groups`, of any project's issues, as read for `built`.
    pub(super) fn show(&mut self, engine: &Engine, built: Built, groups: &[Group]) {
        if self.built == Some(built) {
            return;
        }
        let model = engine.model();
        let lookup = Lookup::new(
            &model,
            Projects::all(&model),
            None,
            planning::day_and_minute(),
        );
        let entry = |id: &IssueId| {
            Some(Entry {
                id: *id,
                sort_key: model.issue(*id)?.sort_key.clone(),
            })
        };
        let columns = groups
            .iter()
            .map(|group| Column {
                key: group.key,
                name: group.heading.name.clone(),
                look: group.heading.icon,
                cards: group.ids.iter().filter_map(entry).collect(),
            })
            .collect();
        drop(model);
        self.fill(built, columns, lookup);
    }

    fn fill(&mut self, built: Built, columns: Vec<Column>, lookup: Lookup) {
        let before = self.active.and_then(|id| self.position(id));
        self.built = Some(built);
        self.columns = columns;
        self.lookup = Some(lookup);
        let shown: std::collections::HashSet<_> = self
            .columns
            .iter()
            .flat_map(|c| c.cards.iter().map(|card| card.id))
            .collect();
        self.cards.retain(|id, _| shown.contains(id));
        for column in &self.columns {
            self.scrolls.entry(column.key).or_default();
        }
        self.first = self
            .columns
            .iter()
            .find_map(|c| c.cards.first().map(|card| card.id));
        match self.active.and_then(|id| self.position(id)) {
            // Gone (archived, another project): the board's Tab stop goes back to its first card.
            None => self.active = None,
            // The selected card moved (a drop, a new status elsewhere): keep it on screen.
            Some(after) if Some(after) != before => self.scroll_to(after),
            Some(_) => {}
        }
    }

    /// The selected issue; `refresh` clears it when its card leaves the board.
    pub(super) const fn active(&self) -> Option<IssueId> {
        self.active
    }

    /// (column, row) of `id`'s card.
    fn position(&self, id: IssueId) -> Option<(usize, usize)> {
        self.columns.iter().enumerate().find_map(|(column, c)| {
            c.cards
                .iter()
                .position(|card| card.id == id)
                .map(|row| (column, row))
        })
    }

    fn scroll_to(&self, (column, row): (usize, usize)) {
        if let Some(scroll) = self
            .columns
            .get(column)
            .and_then(|c| self.scrolls.get(&c.key))
        {
            scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
    }

    /// Selects and focuses `id`'s card. A card not on the board takes no focus: the window
    /// falls back to the workspace rather than to a handle nothing draws.
    pub(super) fn focus_card(
        &mut self,
        id: IssueId,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let Some(at) = self.position(id) else {
            return;
        };
        self.active = Some(id);
        self.scroll_to(at);
        self.cards
            .entry(id)
            .or_insert_with(|| cx.focus_handle())
            .focus(window, cx);
        cx.notify();
    }

    /// J/K and the arrows: `delta` cards down the selected card's column.
    pub(super) fn step_row(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let next = match self.active.and_then(|id| self.position(id)) {
            None => self.first,
            Some((column, row)) => {
                let cards = &self.columns[column].cards;
                let row = row
                    .saturating_add_signed(delta)
                    .min(cards.len().saturating_sub(1));
                cards.get(row).map(|card| card.id)
            }
        };
        if let Some(id) = next {
            self.focus_card(id, window, cx);
        }
    }

    /// H/L and the arrows: to the next column with cards, in the same row where it can be.
    pub(super) fn step_column(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let Some((column, row)) = self.active.and_then(|id| self.position(id)) else {
            if let Some(id) = self.first {
                self.focus_card(id, window, cx);
            }
            return;
        };
        let mut at = column;
        let next = loop {
            match at.checked_add_signed(delta) {
                Some(next) if next < self.columns.len() => at = next,
                _ => break None,
            }
            let cards = &self.columns[at].cards;
            if let Some(card) = cards.get(row.min(cards.len().saturating_sub(1))) {
                break Some(card.id);
            }
        };
        if let Some(id) = next {
            self.focus_card(id, window, cx);
        }
    }

    /// The write that moves `id` into column `to` at `slot`; `None` when nothing changes.
    fn move_to(&self, id: IssueId, to: usize, slot: usize) -> Option<Op> {
        let column = self.columns.get(to)?;
        let GroupKey::State(state) = column.key else {
            return None;
        };
        let keys: Vec<_> = column
            .cards
            .iter()
            .map(|card| (card.id, &card.sort_key))
            .collect();
        let sort_key = place(&keys, id, slot)?;
        Some(Op::MoveIssue {
            id,
            state,
            sort_key,
        })
    }

    /// Ctrl+arrows: the selected card one row up or down, or into the neighbour column.
    fn keyboard_move(&self, rows: isize, columns: isize) -> Option<(IssueId, Op)> {
        let id = self.active?;
        let (column, row) = self.position(id)?;
        let op = if columns == 0 {
            // Slots count the card itself: one down is the slot below the next card.
            let slot = if rows > 0 {
                row + 2
            } else {
                row.checked_sub(1)?
            };
            self.move_to(id, column, slot)?
        } else {
            let to = column.checked_add_signed(columns)?;
            let len = self.columns.get(to)?.cards.len();
            self.move_to(id, to, row.min(len))?
        };
        Some((id, op))
    }

    /// The nearest column `way` of the selected card's that `fits`, with the card.
    pub(super) fn beside(
        &self,
        way: isize,
        fits: impl Fn(GroupKey) -> bool,
    ) -> Option<(IssueId, GroupKey)> {
        let id = self.active?;
        let (mut at, _) = self.position(id)?;
        loop {
            at = at.checked_add_signed(way)?;
            let key = self.columns.get(at)?.key;
            if fits(key) {
                return Some((id, key));
            }
        }
    }

    /// The issues of `column` in order, with what the column stands for.
    pub(super) fn cards_in(&self, column: usize) -> Option<(GroupKey, Vec<IssueId>)> {
        let column = self.columns.get(column)?;
        Some((
            column.key,
            column.cards.iter().map(|card| card.id).collect(),
        ))
    }

    /// Tracks the slot under a dragged card; redraws only when it changes. On a page that keeps
    /// its own order the card `lands` in the same slot wherever it is held.
    fn drag_over(
        &mut self,
        column: usize,
        event: &DragMoveEvent<DraggedCard>,
        lands: Option<usize>,
        cx: &mut Context<Workspace>,
    ) {
        let Some(key) = self.columns.get(column).map(|c| c.key) else {
            return;
        };
        self.dragging = Some(event.drag(cx).id);
        let position = event.event.position;
        let hovered_here = self.hover.is_some_and(|(hovered, _)| hovered == key);
        if !event.bounds.contains(&position) && !hovered_here {
            // Every column hears every move; only the one under the pointer, or the one that
            // just lost it, has anything to do.
            return;
        }
        let mut hover = None;
        if !event.bounds.contains(&position) && self.edge.is_some_and(|(at, _)| at == key) {
            self.edge = None;
            self.autoscroll = None;
        }
        if event.bounds.contains(&position) {
            self.scroll_near_edge(key, position, event.bounds, cx);
            let scrolled = self.scrolls.get(&key).map_or(0., |scroll| {
                crate::scale::design(scroll.0.borrow().base_handle.offset().y)
            });
            let y = crate::scale::design(position.y - event.bounds.top()) - HEAD - scrolled;
            // The slot boundary is the middle of a card; the gap already drawn counts as a slot.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "floored and clamped to 0 or more; a column holds far fewer slots than usize::MAX"
            )]
            let raw = (y / SLOT + 0.5).floor().max(0.) as usize;
            let slot = match self.hover {
                Some((hovered, gap)) if hovered == key && raw > gap => raw - 1,
                _ => raw,
            };
            let slot = lands.unwrap_or(slot);
            hover = Some((key, slot.min(self.columns[column].cards.len())));
        }
        if hover != self.hover {
            self.was = self.hover;
            self.hover = hover;
            cx.notify();
        }
    }

    /// What the card at `row` says now; `None` once its task is gone, until the next refresh.
    fn read_card(&self, engine: &Engine, column: usize, row: usize) -> Option<Card> {
        let id = self.columns.get(column)?.cards.get(row)?.id;
        let model = engine.model();
        let pulls = Pulls::of(&model, id);
        Some(card_of(model.issue(id)?, self.lookup.as_ref()?, pulls))
    }

    /// The drawn slots of a column: its cards plus, while a card hovers, the gap it would fill.
    fn slots(
        &mut self,
        engine: &Engine,
        column: usize,
        range: Range<usize>,
        cx: &mut Context<Workspace>,
    ) -> Vec<AnyElement> {
        let p = theme::palette(cx);
        let gap = self.gap(column);
        let was = self.was.and_then(|(key, slot)| {
            (Some(key) == self.columns.get(column).map(|c| c.key)).then_some(slot)
        });
        let dragging = self.dragging.filter(|_| cx.has_active_drag());
        range
            .map(|slot| {
                let row = match gap {
                    // The room the card will land in fades in as the cards below make way.
                    Some(gap) if slot == gap => {
                        return div()
                            .h(px(SLOT))
                            .px(px(6.))
                            .pb(px(6.))
                            .child(
                                div()
                                    .h(px(CARD))
                                    .rounded(px(12.))
                                    .border_1()
                                    .border_dashed()
                                    .border_color(p.accent_text)
                                    .bg(p.accent_text.opacity(0.06))
                                    .with_animation(
                                        SharedString::from(format!("gap-{column}-{gap}")),
                                        gpui_kit::Animation::new(motion::QUICK)
                                            .with_easing(motion::ease_standard),
                                        gpui_kit::Styled::opacity,
                                    ),
                            )
                            .into_any_element();
                    }
                    Some(gap) if slot > gap => slot - 1,
                    _ => slot,
                };
                let Some(card) = self.read_card(engine, column, row) else {
                    return div().h(px(SLOT)).into_any_element();
                };
                // Where this card sat before the gap last moved, in slots from where it is now.
                let below = |gap: Option<usize>| gap.is_some_and(|gap| row >= gap);
                let shift = f32::from(u8::from(below(was))) - f32::from(u8::from(below(gap)));
                let dimmed = dragging == Some(card.id);
                let card = div()
                    .h(px(SLOT))
                    .px(px(6.))
                    .pb(px(6.))
                    .relative()
                    // The card in hand stays behind at 0.45 (`Main.dc.html:396`).
                    .when(dimmed, |slot| slot.opacity(0.45))
                    .child(self.card(&card, (column, row), &p, cx));
                if shift == 0. || dragging.is_none() {
                    return card.into_any_element();
                }
                card.with_animation(
                    SharedString::from(format!("room-{column}-{row}-{gap:?}-{was:?}")),
                    gpui_kit::Animation::new(motion::QUICK).with_easing(motion::ease_standard),
                    move |card, t| card.top(px(shift * SLOT * (1. - t))),
                )
                .into_any_element()
            })
            .collect()
    }

    /// The hover slot in `column`, while a drag is on.
    fn gap(&self, column: usize) -> Option<usize> {
        let key = self.columns.get(column)?.key;
        self.hover
            .filter(|(hovered, _)| *hovered == key)
            .map(|(_, slot)| slot)
    }

    /// The selected card's handle, once drawn.
    pub(super) fn active_focus(&self) -> Option<&FocusHandle> {
        self.cards.get(&self.active?)
    }

    fn card(
        &mut self,
        card: &Card,
        (column, row): (usize, usize),
        p: &theme::Palette,
        cx: &mut Context<Workspace>,
    ) -> AnyElement {
        let total = self.columns[column].cards.len();
        let id = card.id;
        let focus = self
            .cards
            .entry(id)
            .or_insert_with(|| cx.focus_handle())
            .clone()
            // One Tab stop for the whole board: the arrows and J/K/H/L move within it.
            .tab_stop(self.active.map_or(self.first == Some(id), |active| active == id));
        let dragged = DraggedCard::new(id, &card.number, &card.title);
        let number = card.number.clone();
        let page = tokens::page(p.mode);
        let (rest, under) = priority::frame(card.urgency, p.mode).unwrap_or((page.b3, page.b4));
        control(
            id.as_uuid(),
            Role::ListItem,
            card.label.clone(),
            &focus,
            p,
        )
        .debug_selector(move || format!("card-{number}"))
        .aria_selected(self.active == Some(id))
        .aria_position_in_set(row + 1)
        .aria_size_of_set(total)
        .h(px(CARD))
        .flex()
        .flex_col()
        .relative()
        .overflow_hidden()
        .bg(page.card)
        .border_color(rest)
        .rounded(px(12.))
        .shadow(ui::resting(p))
        .cursor_grab()
        .hover({
            let lifted = ui::hovered(p);
            move |card| card.border_color(under).shadow(lifted.clone())
        })
        // Enter on a focused card arrives here too, as a keyboard click.
        .on_click(cx.listener({
            let focus = focus.clone();
            move |this, event, window, cx| {
                this.board.active = Some(id);
                focus.focus(window, cx);
                this.press_task(id, event, window, cx);
            }
        }))
        .on_drag(dragged, |card, _, _, cx| cx.new(|_| card.clone()))
        .map(|card| super::list::with_issue_menu(card, id, &focus, |this, id| this.board.active = Some(id), cx))
        .children(priority::glow("card-glow", card.urgency, 11., p.mode))
        .child(card_body(card, row, p))
        .child(card_footer(card, row, p))
        .into_any_element()
    }
}

impl Workspace {
    /// Ctrl+arrows: moves the selected card and keeps the keyboard on it.
    pub(super) fn move_card(
        &mut self,
        rows: isize,
        columns: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.showing(Kind::MyIssues) {
            return self.move_mine(columns, window, cx);
        }
        let Some((id, op)) = self.board.keyboard_move(rows, columns) else {
            return;
        };
        if self.edit(vec![op], cx).is_some() {
            self.board.focus_card(id, window, cx);
        }
    }

    fn drop_card(
        &mut self,
        card: &DraggedCard,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The slot comes from the last move over this column; a drop without one lands nowhere.
        let slot = self.board.gap(column);
        self.board.end_drag();
        cx.notify();
        let Some(slot) = slot else {
            return;
        };
        let key = self.board.columns.get(column).map(|column| column.key);
        if let Some(key @ GroupKey::Stage(_)) = key {
            self.put_in(&[card.id], key, cx);
            return self.board.focus_card(card.id, window, cx);
        }
        // The card must still be live and in the project on screen (the user may have switched
        // projects mid-drag): its column is one of this project's states.
        let shown = self
            .engine
            .model()
            .issue(card.id)
            .is_some_and(|issue| !issue.archived && Some(issue.project) == self.selected);
        if !shown {
            return;
        }
        let Some(op) = self.board.move_to(card.id, column, slot) else {
            return;
        };
        if self.edit(vec![op], cx).is_some() {
            self.board.focus_card(card.id, window, cx);
        }
    }
}

/// Takes the wheel over the board before anything on it does: GPUI hands one turn to every
/// scrolling area under the pointer, and a column and the board would move at once.
fn wheel_layer(cx: &Context<Workspace>) -> impl IntoElement {
    let this = cx.weak_entity();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let line = window.line_height();
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if !phase.bubble() || !hitbox.should_handle_scroll(window) {
                    return;
                }
                cx.stop_propagation();
                let _ = this.update(cx, |this, cx| {
                    if this.board.turn(event, line, Instant::now()) {
                        cx.notify();
                    }
                });
            });
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

/// Moves the board with a mouse held down on an empty place, or with the middle button anywhere.
/// It lies under the columns, so a card in hand and a press on a button come first.
fn paper(board: &Board, cx: &Context<Workspace>) -> impl IntoElement + use<> {
    let follows = (board.held.as_ref()).is_some_and(|held| held.moves.is_some());
    let this = cx.weak_entity();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            if follows {
                window.set_window_cursor_style(CursorStyle::ClosedHand);
            }
            let board = this.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                let holds = matches!(event.button, MouseButton::Left | MouseButton::Middle);
                if !phase.bubble() || !holds || !hitbox.is_hovered(window) {
                    return;
                }
                let held = Held {
                    button: event.button,
                    from: event.position,
                    moves: None,
                };
                let _ = board.update(cx, |this, _| this.board.held = Some(held));
            });
            let board = this.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if !phase.bubble() {
                    return;
                }
                let _ = board.update(cx, |this, cx| {
                    let Some(held) = &this.board.held else {
                        return;
                    };
                    if event.pressed_button != Some(held.button) || cx.has_active_drag() {
                        this.board.held = None;
                        cx.notify();
                    } else if this.board.pull(event.position) {
                        cx.notify();
                    }
                });
            });
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if !phase.bubble() {
                    return;
                }
                let _ = this.update(cx, |this, cx| {
                    if this.board.held.take().is_some() {
                        cx.notify();
                    }
                });
            });
        },
    )
    .absolute()
    .inset_0()
    .size_full()
}

/// `page` with the board at its end. The bar that moves the board sideways stands at the foot of
/// the page's view, so it is in reach while a short window shows only the board's top.
pub(super) fn under(
    page: Stateful<Div>,
    this: &mut Workspace,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let colors = tokens::page(theme::palette(cx).mode);
    let page = page
        .size_full()
        .track_scroll(&this.board.page)
        .child(body(this, cx));
    let across = this.board.across.clone();
    let bar = Scrollbar::horizontal(&Columns(across.clone()))
        .id("board-sideways")
        // Of the bar, not of the columns it moves.
        .viewport_from_layout()
        .mode(ScrollbarMode::Always)
        .styles(|bar| {
            bar.track(|track| track.width(px(BAR)))
                .track_hover(|track| track.bg(transparent_black()))
                .track_active(|track| track.bg(transparent_black()))
                .thumb(|thumb| slim(thumb, BAR_THUMB))
                .thumb_hover(|thumb| slim(thumb, BAR_HELD))
                .thumb_active(|thumb| slim(thumb, BAR_HELD))
        });
    // What the thumb runs in, while there is somewhere to go.
    let groove = canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            if across.max_offset().x >= gpui_kit::px(1.) {
                window.paint_quad(fill(bounds, colors.b1).corner_radii(px(BAR_THUMB / 2.)));
            }
        },
    )
    .absolute()
    .left_0()
    .right_0()
    .bottom(px((BAR - BAR_THUMB) / 2.))
    .h(px(BAR_THUMB));
    div()
        .id("board-page")
        .relative()
        .flex_1()
        .size_full()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .child(page)
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(px(BAR))
                .flex()
                .justify_center()
                .child(
                    div()
                        .debug_selector(|| "board-bar".to_owned())
                        .relative()
                        .w(px(BAR_LONG))
                        .h_full()
                        .child(groove)
                        .child(bar),
                ),
        )
}

/// The bar under the board: the strip that takes the mouse and how long it is, and what is seen
/// of it, alone and under the pointer.
const BAR: f32 = 14.;
const BAR_LONG: f32 = 220.;
const BAR_THUMB: f32 = 4.;
const BAR_HELD: f32 = 6.;

fn slim(thumb: ScrollbarThumbStyle, wide: f32) -> ScrollbarThumbStyle {
    thumb
        .width(px(wide))
        .inset(px((BAR - wide) / 2.))
        .radius(px(wide / 2.))
        .min_length(px(48.))
}

/// Left and right of the columns.
const EDGES: f32 = 28.;

/// The board's sideways scroll for a bar that is shorter than the board: everything is as much
/// smaller as the bar is.
#[derive(Clone)]
struct Columns(ScrollHandle);

impl Columns {
    fn scale(&self) -> f32 {
        px(BAR_LONG) / self.0.bounds().size.width.max(px(BAR_LONG))
    }
}

impl ScrollbarHandle for Columns {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.viewport_bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        ScrollbarHandle::offset(&self.0) * self.scale()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let full = point(offset.x / self.scale(), ScrollbarHandle::offset(&self.0).y);
        ScrollbarHandle::set_offset(&self.0, full);
    }

    fn content_size(&self) -> Size<Pixels> {
        let all = self.0.content_size();
        size(all.width * self.scale(), all.height)
    }
}

/// The columns, side by side; the board scrolls sideways when they do not fit.
fn body(this: &mut Workspace, cx: &mut Context<Workspace>) -> AnyElement {
    let p = theme::palette(cx);
    // A drag that ended outside every column leaves no gap behind.
    if !cx.has_active_drag() {
        this.board.end_drag();
    }
    let count = this.board.columns.len();
    this.board.pointed.take_if(|at| *at >= count);
    let columns: Vec<_> = (0..count)
        .map(|index| column(this, index, &p, cx))
        .collect();
    // The header's 16 px bottom and these 2 px make the design's 18 px gap (`Main.dc.html:44`).
    let across = &this.board.across;
    let row = div()
        .id("board")
        .debug_selector(|| "board".to_owned())
        .size_full()
        .flex()
        .items_start()
        .gap(px(GAP))
        .px(px(EDGES))
        .pt(px(2.))
        .pb(px(32.))
        .overflow_x_scroll()
        .track_scroll(across)
        .children(columns);
    div()
        .relative()
        .flex_1()
        .min_h(px(super::list::BODY_MIN))
        .min_w_0()
        .child(paper(&this.board, cx))
        .child(row)
        // Last: what is painted last hears of the wheel first. An open menu comes before it.
        .child(wheel_layer(cx))
        .into_any_element()
}

/// A column hugs its cards and scrolls once it reaches the board's height
/// (`Main.dc.html:111`); while a card hovers over it, it takes the drop colours.
fn column(
    this: &mut Workspace,
    index: usize,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let board = &this.board;
    let column = &board.columns[index];
    let count = column.cards.len();
    let slots = count + usize::from(board.gap(index).is_some());
    let name = column.name.clone();
    let page = tokens::page(p.mode);
    let over = board.gap(index).is_some();
    let pointed = board.pointed == Some(index);
    let scroll = board.scrolls.get(&column.key).cloned().unwrap_or_default();
    let body = div()
        .id(("column-body", index))
        .relative()
        .debug_selector(|| format!("column-{name}"))
        .role(Role::List)
        .aria_label(format!("{}, {count}", column.name))
        .min_h_0();
    // An empty column keeps its drop zone while a card hovers; the zone takes the drop.
    let body = if count == 0 {
        body.px(px(6.)).pb(px(6.)).child(drop_here(index, &page))
    } else {
        let rows = f32::from(u16::try_from(slots).unwrap_or(u16::MAX));
        body.h(px(rows * SLOT)).child(
            uniform_list(
                ("cards", index),
                slots,
                cx.processor(move |this, range: Range<usize>, _, cx| {
                    this.board.slots(&this.engine, index, range, cx)
                }),
            )
            .track_scroll(&scroll)
            .size_full(),
        )
        // In the room beside the cards; it draws nothing while they all fit.
        .child(
            Scrollbar::vertical(&scroll)
                .id(("column-bar", index))
                .mode(ScrollbarMode::Always)
                .styles(|bar| {
                    bar.track(|track| track.width(px(6.))).thumb(|thumb| {
                        let thumb = thumb.width(px(4.)).inset(px(1.)).radius(px(2.));
                        if pointed {
                            thumb
                        } else {
                            thumb.bg(transparent_black())
                        }
                    })
                }),
        )
    };
    let head = column_head(this, index, p, cx);
    div()
        .id(("column", index))
        .on_hover(cx.listener(move |this, on: &bool, _, cx| {
            if *on {
                this.board.pointed = Some(index);
            } else if this.board.pointed == Some(index) {
                this.board.pointed = None;
            }
            cx.notify();
        }))
        // The whole column takes the drop (`Main.dc.html:111`), its head included.
        .on_drag_move(cx.listener(move |this, event: &DragMoveEvent<DraggedCard>, _, cx| {
            let lands = event
                .bounds
                .contains(&event.event.position)
                .then(|| this.landing(event.drag(cx).id, index))
                .flatten();
            this.board.drag_over(index, event, lands, cx);
        }))
        .on_drop::<DraggedCard>(cx.listener(move |this, card, window, cx| {
            this.drop_card(card, index, window, cx);
        }))
        .flex_1()
        .min_w(px(COLUMN))
        .max_h_full()
        .flex()
        .flex_col()
        .gap(px(6.))
        .pt(px(6.))
        .rounded(px(16.))
        .border_1()
        .bg(if over { page.drop_bg } else { page.col })
        .border_color(if over { page.drop_bd } else { page.col_bd })
        .child(head)
        .child(body)
    .into_any_element()
}

/// The column's status glyph, name and count, and the button that adds a task to it.
fn column_head(
    this: &Workspace,
    index: usize,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let column = &this.board.columns[index];
    let page = tokens::page(p.mode);
    let key = column.key;
    let adds = match key {
        GroupKey::Stage(_) => this.task_project().is_some(),
        _ => this.list.can_create(),
    };
    let add = adds.then(|| {
        let label = format!("Add a task to {}", column.name);
        div()
            .id(("column-add", index))
            .debug_selector(move || format!("column-add-{index}"))
            .role(Role::Button)
            .aria_label(label.clone())
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .flex_none()
            .size(px(26.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .text_color(page.mu)
            .hover(move |button| button.bg(page.hov).text_color(page.tx))
            .on_click(cx.listener(move |this, _, window, cx| match key {
                GroupKey::State(state) => {
                    this.open_new_issue("", Some(state), window, cx);
                }
                GroupKey::Stage(stage) => this.compose_in(stage, window, cx),
                _ => {}
            }))
            .child(
                svg()
                    .path(Icon::ColumnAdd.path())
                    .size(px(16.))
                    .text_color(page.mu),
            )
    });
    div()
        .flex_none()
        .mx(px(6.))
        .h(px(38.))
        .pl(px(8.))
        .pr(px(6.))
        .flex()
        .items_center()
        .gap(px(8.))
        .children(
            column
                .look
                .map(|look| theme::status_icon(("column-status", index), look, cx)),
        )
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(column.name.clone()),
        )
        .child(
            div()
                .font_family(theme::MONO)
                .font_features(theme::tabular())
                .text_size(px(12.))
                .text_color(page.mu)
                .child(column.cards.len().to_string()),
        )
        .child(div().flex_1())
        .children(add)
}

/// The card's upper part: ID, project where cards come from several, and priority, title,
/// description, then the due date and how much is done (`Main.dc.html:121-129`).
fn card_body(card: &Card, row: usize, p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    div()
        .flex_1()
        .min_h_0()
        .pt(px(12.))
        .px(px(12.))
        .pb(px(10.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex_none()
                .h(px(18.))
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .flex_none()
                        .font_family(theme::MONO)
                        .font_features(theme::tabular())
                        .text_size(px(11.))
                        .text_color(page.tx3)
                        .child(card.number.clone()),
                )
                .children(card.project.clone().map(|tag| {
                    tag.chip(p)
                        .ml(px(2.))
                        .text_size(px(11.5))
                        .text_color(page.tx3)
                }))
                .when(card.archived, |line| line.child(planning::archived_tag(p)))
                .child(div().flex_1())
                .children(priority::tag(("priority", row), card.priority, p.mode)),
        )
        .child(
            div()
                .flex_none()
                .line_clamp(2)
                .text_ellipsis()
                .text_size(px(13.5))
                .line_height(relative(1.35))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if card.archived { page.mu } else { page.tx })
                .child(card.title.clone()),
        )
        .when_some(card.summary.clone(), |body, text| {
            body.child(
                div()
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_size(px(12.5))
                    .line_height(relative(1.5))
                    .text_color(page.tx3)
                    .child(text),
            )
        })
        .child(
            div()
                .flex_none()
                .mt_auto()
                .h(px(22.))
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(12.))
                .when_some(card.due.clone(), |line, (text, late)| {
                    let ink = if late { page.late } else { page.tx3 };
                    line.child(
                        div()
                            .id(("card-due", row))
                            .role(Role::Label)
                            .aria_label(if late {
                                format!("Overdue, due {text}")
                            } else {
                                format!("Due {text}")
                            })
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_color(ink)
                            .child(ui::icon(Icon::Due, 14., ink))
                            .child(text),
                    )
                })
                .child(plan_marks(card, row, p))
                .child(done_pill(card.percent, row, p)),
        )
}

/// The card's milestone and release, with the room the date and the figure leave.
fn plan_marks(card: &Card, row: usize, p: &theme::Palette) -> Div {
    let goal = card.milestone.clone();
    let release = card.release.clone();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .children(goal.map(|name| plan_mark(("milestone", row), Icon::Flag, name, p)))
        .children(release.map(|name| plan_mark(("release", row), Icon::Release, name, p)))
}

/// The milestone or release a card is for: its icon and name, cut short where there is no room.
fn plan_mark(
    (kind, row): (&'static str, usize),
    icon: Icon,
    name: SharedString,
    p: &theme::Palette,
) -> Stateful<Div> {
    let ink = tokens::page(p.mode).tx3;
    let text = format!("In {kind} {name}");
    div()
        .id((kind, row))
        .role(Role::Label)
        .aria_label(text.clone())
        .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
        .min_w(px(18.))
        .flex()
        .items_center()
        .gap(px(4.))
        .text_color(ink)
        .child(ui::icon(icon, 13., ink))
        .child(div().min_w_0().truncate().child(name))
}

/// How much is done: a ring and the number, amber below 60 %, green from there
/// (`Main.dc.html:128, 384-385`).
fn done_pill(percent: u8, row: usize, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (ink, fill) = match percent {
        0 => (page.mu, None),
        1..60 => (page.warn_fg, Some(tokens::MARK_DOING)),
        _ => (page.ok_fg, Some(page.status_icons[3])),
    };
    let arcs: Vec<(f32, Rgba)> = fill
        .map(|fill| (f32::from(percent) / 100., fill))
        .into_iter()
        .collect();
    let track = page.track;
    // The design's ring is r 5.5, 2 wide in a 14-unit box drawn at 13 px.
    let band = ui::Band {
        radius: 5.5 * 13. / 14.,
        width: 2. * 13. / 14.,
        round: true,
    };
    div()
        .id(("card-done", row))
        .role(Role::Label)
        .aria_label(format!("{percent}% done"))
        .flex_none()
        .h(px(22.))
        .px(px(7.))
        .flex()
        .items_center()
        .gap(px(5.))
        .rounded(px(7.))
        .border_1()
        .border_color(page.b1)
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .font_features(theme::tabular())
        .text_color(ink)
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| ui::ring(&arcs, track, band, bounds, window),
            )
            .flex_none()
            .size(px(13.)),
        )
        .child(format!("{percent}%"))
}

/// Who has it, then its linked pull requests (`Main.dc.html:131-135`).
fn card_footer(card: &Card, row: usize, p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    let (person, name) = if let Some((name, slot)) = card.assignee.clone() {
        let avatar = ui::avatar(&name, Some(slot), 24., p);
        let person = div()
            .id(("assignee", row))
            .role(Role::Image)
            .aria_label(format!("Assigned to {name}"))
            .child(avatar);
        (person, name)
    } else {
        let person = div()
            .id(("assignee", row))
            .role(Role::Image)
            .aria_label("Unassigned")
            .flex_none()
            .size(px(24.))
            .rounded_full()
            .border_1()
            .border_dashed()
            .border_color(page.b4);
        (person, SharedString::from("Unassigned"))
    };
    div()
        .flex_none()
        .h(px(41.))
        .border_t_1()
        .border_color(page.b1)
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(6.))
        .child(person)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.))
                .text_color(page.tx3)
                .child(name),
        )
        .children(
            card.pulls
                .map(|pulls| pulls.mark(("card-pulls", row), &page)),
        )
}

/// An empty column's drop zone (`Main.dc.html:139`).
fn drop_here(index: usize, page: &tokens::PageColors) -> Stateful<Div> {
    div()
        .id(("no-issues", index))
        .role(Role::Label)
        .aria_label(EMPTY_COLUMN)
        .h(px(72.))
        .rounded(px(12.))
        .border(px(1.5))
        .border_dashed()
        .border_color(page.dash)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.5))
        .text_color(page.mu)
        .child(EMPTY_COLUMN)
}

/// An empty column says how a card gets there.
const EMPTY_COLUMN: &str = "Drop a task here";

#[cfg(test)]
mod tests;
