//! Board view: one column per workflow state, cards in `sort_key` order. Cards move by drag or
//! by Ctrl+arrows; either way one `MoveIssue` with one new sort key is written.
use crate::components::priority::bars as priority_bars;
use std::{collections::HashMap, ops::Range};

use crate::scale::px;
use client::Engine;
use domain::{Day, IssueId, Priority, ProjectId, SortKey, StatusCategory, UserId, WorkflowStateId};
use gpui_kit::{
    AnimationExt, AnyElement, Div, DragMoveEvent, FocusHandle, FontWeight, Role, ScrollStrategy,
    SharedString, Stateful, UniformListScrollHandle, Window, div, prelude::*, relative,
    uniform_list,
};
use protocol::{IssueRow, Op};

use super::{
    Workspace, planning,
    sidebar::control,
    view_bar::{self, ViewState, facets},
};
use crate::{icons::Icon, motion, theme, ui};

/// A card is 172 px tall with a 12 px gap below it; every slot in a column has this height.
// ponytail: fixed height keeps columns virtualised; measure text if short cards look hollow.
const SLOT: f32 = 184.;
const CARD: f32 = 172.;
const COLUMN: f32 = 272.;
/// Columns share the board's width between these, so a wide window gets wide cards.
const COLUMN_MAX: f32 = 440.;

struct Card {
    id: IssueId,
    sort_key: SortKey,
    label: SharedString,
    number: SharedString,
    title: SharedString,
    /// The first line of its description, when it has one.
    summary: Option<SharedString>,
    priority: Priority,
    /// The assignee's name.
    assignee: Option<SharedString>,
    /// "Jan 15", and whether it is overdue.
    due: Option<(SharedString, bool)>,
    /// Its labels' names and `#RRGGBB` colours.
    labels: Vec<(SharedString, String)>,
    /// Its estimate, in points.
    points: Option<u16>,
    /// Sub-issues done and counted, when it has any.
    subs: Option<(u32, u32)>,
    logged: u32,
    archived: bool,
}

/// One issue's card.
fn card_of(
    issue: &IssueRow,
    key: &str,
    names: &HashMap<UserId, &str>,
    closed: bool,
    today: Day,
    subs: Option<(u32, u32)>,
    labels: Vec<(SharedString, String)>,
) -> Card {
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
    let assignee = issue.assignee.map(|user| {
        SharedString::from(
            names
                .get(&user)
                .copied()
                .unwrap_or("Former member")
                .to_owned(),
        )
    });
    let due = issue.due.map(|day| {
        (
            planning::date_text(day, today).into(),
            day < today && !closed,
        )
    });
    Card {
        id: issue.id,
        sort_key: issue.sort_key.clone(),
        label: label.into(),
        number: number.into(),
        title: issue.title.clone().into(),
        summary: summary(&issue.description_md),
        priority: issue.priority,
        assignee,
        due,
        subs: subs.filter(|(_, counted)| *counted > 0),
        labels,
        points: issue.estimate,
        logged: issue.logged_minutes,
        archived: issue.archived,
    }
}

/// Sub-issues done and counted, by parent.
fn sub_issues(
    model: &client::Model,
    project: ProjectId,
    category: &HashMap<WorkflowStateId, StatusCategory>,
) -> HashMap<IssueId, (u32, u32)> {
    let mut subs: HashMap<IssueId, (u32, u32)> = HashMap::new();
    for child in model
        .issues()
        .filter(|i| i.project == project && !i.archived && !i.triage)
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
    state: WorkflowStateId,
    name: SharedString,
    category: StatusCategory,
    cards: Vec<Card>,
}

/// What is being dragged: enough to draw the lifted card.
#[derive(Clone)]
struct DraggedCard {
    id: IssueId,
    number: SharedString,
    title: SharedString,
}

impl Render for DraggedCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        div()
            .w(px(COLUMN - 16.))
            .h(px(CARD))
            .p(px(12.))
            .rounded(px(10.))
            .bg(p.card)
            .border_1()
            .border_color(p.accent_text)
            .shadow(ui::lifted(&p))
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
                    .line_clamp(2)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            )
    }
}

pub(super) struct Board {
    /// (model version, project) the columns were built for.
    built: Option<(u64, ProjectId, u64, Day)>,
    columns: Vec<Column>,
    /// Kept by state across rebuilds, so a column keeps its scroll position.
    scrolls: HashMap<WorkflowStateId, UniformListScrollHandle>,
    cards: HashMap<IssueId, FocusHandle>,
    active: Option<IssueId>,
    /// First card on the board: the Tab stop while none is active.
    first: Option<IssueId>,
    /// While a card is dragged over a column: that column and the slot it would land in.
    hover: Option<(WorkflowStateId, usize)>,
    /// The gap before `hover`, so the cards between them slide instead of jumping.
    was: Option<(WorkflowStateId, usize)>,
    dragging: Option<IssueId>,
    /// While a held card is near a column's top or bottom edge: that column and the way it
    /// scrolls (-1 up, 1 down); the task that scrolls it lives as long as this is set.
    edge: Option<(WorkflowStateId, f32)>,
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
            scrolls: HashMap::new(),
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
        state: WorkflowStateId,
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
        self.edge = Some((state, way));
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
                    let Some((state, way)) = board.edge.filter(|_| cx.has_active_drag()) else {
                        return false;
                    };
                    if let Some(scroll) = board.scrolls.get(&state) {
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
        let today = planning::today();
        if self.built == Some((version, project, view.rev, today)) {
            return;
        }
        self.built = Some((version, project, view.rev, today));
        let before = self.active.and_then(|id| self.position(id));
        let model = engine.model();
        let query = view.query.trim().to_lowercase();
        let mut states: Vec<_> = model.states().filter(|s| s.project == project).collect();
        states.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
        let mut issues: Vec<_> = model
            .issues()
            .filter(|i| {
                i.project == project
                    // Sub-issues show inside their parent (UX-06 D12).
                    && i.parent.is_none()
                    && (view.archived || !i.archived)
                    && !i.triage
                    && view.filter.matches(&facets(i))
                    && view_bar::matches_query(&query, key, i)
            })
            .collect();
        // The board keeps the hand-made order whatever the view's order: dragging sets it.
        // Equal keys (two clients appending at once) fall back to the id, so every window agrees.
        issues.sort_by(|a, b| (&a.sort_key, a.id).cmp(&(&b.sort_key, b.id)));
        let names: HashMap<_, _> = model.members().map(|m| (m.user, m.name.as_str())).collect();
        let category: HashMap<_, _> = states.iter().map(|s| (s.id, s.category)).collect();
        let subs = sub_issues(&model, project, &category);
        self.columns = states
            .iter()
            .map(|state| Column {
                state: state.id,
                name: state.name.clone().into(),
                category: state.category,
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
            let closed = matches!(
                category.get(&issue.state),
                Some(StatusCategory::Done | StatusCategory::Canceled)
            );
            let card = card_of(
                issue,
                key,
                &names,
                closed,
                today,
                subs.get(&issue.id).copied(),
                issue
                    .labels
                    .iter()
                    .filter_map(|id| model.label(*id))
                    .filter(|label| !label.archived)
                    .map(|label| (label.name.clone().into(), label.color.clone()))
                    .collect(),
            );
            self.columns[column].cards.push(card);
        }
        drop(model);
        let shown: std::collections::HashSet<_> = self
            .columns
            .iter()
            .flat_map(|c| c.cards.iter().map(|card| card.id))
            .collect();
        self.cards.retain(|id, _| shown.contains(id));
        for column in &self.columns {
            self.scrolls.entry(column.state).or_default();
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
            .and_then(|c| self.scrolls.get(&c.state))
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
        let keys: Vec<_> = column
            .cards
            .iter()
            .map(|card| (card.id, &card.sort_key))
            .collect();
        let sort_key = place(&keys, id, slot)?;
        Some(Op::MoveIssue {
            id,
            state: column.state,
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

    /// Tracks the slot under a dragged card; redraws only when it changes.
    fn drag_over(
        &mut self,
        column: usize,
        event: &DragMoveEvent<DraggedCard>,
        cx: &mut Context<Workspace>,
    ) {
        let Some(state) = self.columns.get(column).map(|c| c.state) else {
            return;
        };
        self.dragging = Some(event.drag(cx).id);
        let position = event.event.position;
        let hovered_here = self.hover.is_some_and(|(hovered, _)| hovered == state);
        if !event.bounds.contains(&position) && !hovered_here {
            // Every column hears every move; only the one under the pointer, or the one that
            // just lost it, has anything to do.
            return;
        }
        let mut hover = None;
        if !event.bounds.contains(&position) && self.edge.is_some_and(|(at, _)| at == state) {
            self.edge = None;
            self.autoscroll = None;
        }
        if event.bounds.contains(&position) {
            self.scroll_near_edge(state, position, event.bounds, cx);
            let scrolled = self.scrolls.get(&state).map_or(0., |scroll| {
                crate::scale::design(scroll.0.borrow().base_handle.offset().y)
            });
            let y = crate::scale::design(position.y - event.bounds.top()) - scrolled;
            // The slot boundary is the middle of a card; the gap already drawn counts as a slot.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "floored and clamped to 0 or more; a column holds far fewer slots than usize::MAX"
            )]
            let raw = (y / SLOT + 0.5).floor().max(0.) as usize;
            let slot = match self.hover {
                Some((hovered, gap)) if hovered == state && raw > gap => raw - 1,
                _ => raw,
            };
            hover = Some((state, slot.min(self.columns[column].cards.len())));
        }
        if hover != self.hover {
            self.was = self.hover;
            self.hover = hover;
            cx.notify();
        }
    }

    /// The drawn slots of a column: its cards plus, while a card hovers, the gap it would fill.
    fn slots(
        &mut self,
        column: usize,
        range: Range<usize>,
        cx: &mut Context<Workspace>,
    ) -> Vec<AnyElement> {
        let p = theme::palette(cx);
        let gap = self.gap(column);
        let was = self.was.and_then(|(state, slot)| {
            (Some(state) == self.columns.get(column).map(|c| c.state)).then_some(slot)
        });
        let dragging = self.dragging.filter(|_| cx.has_active_drag());
        range
            .map(|slot| {
                let row = match gap {
                    // The room the card will land in fades in as the cards below make way.
                    Some(gap) if slot == gap => {
                        return div()
                            .h(px(SLOT))
                            .px_2()
                            .pb(px(10.))
                            .child(
                                div()
                                    .h(px(CARD))
                                    .rounded(px(10.))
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
                // Where this card sat before the gap last moved, in slots from where it is now.
                let below = |gap: Option<usize>| gap.is_some_and(|gap| row >= gap);
                let shift = f32::from(u8::from(below(was))) - f32::from(u8::from(below(gap)));
                let dimmed = dragging.is_some_and(|id| {
                    self.columns[column]
                        .cards
                        .get(row)
                        .is_some_and(|c| c.id == id)
                });
                let card = div()
                    .h(px(SLOT))
                    .px_2()
                    .pb(px(10.))
                    .relative()
                    .when(dimmed, |slot| slot.opacity(0.4))
                    .child(self.card(column, row, &p, cx));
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
        let state = self.columns.get(column)?.state;
        self.hover
            .filter(|(hovered, _)| *hovered == state)
            .map(|(_, slot)| slot)
    }

    fn card(
        &mut self,
        column: usize,
        row: usize,
        p: &theme::Palette,
        cx: &mut Context<Workspace>,
    ) -> AnyElement {
        let total = self.columns[column].cards.len();
        let card = &self.columns[column].cards[row];
        let id = card.id;
        let focus = self
            .cards
            .entry(id)
            .or_insert_with(|| cx.focus_handle())
            .clone()
            // One Tab stop for the whole board: the arrows and J/K/H/L move within it.
            .tab_stop(self.active.map_or(self.first == Some(id), |active| active == id));
        let dragged = DraggedCard {
            id,
            number: card.number.clone(),
            title: card.title.clone(),
        };
        let number = card.number.clone();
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
        .px(px(14.))
        .py(px(12.))
        .flex()
        .flex_col()
        .gap(px(7.))
        .overflow_hidden()
        .bg(p.card)
        .border_color(p.card_border)
        .rounded(px(12.))
        .shadow_xs()
        .hover({
            let strong = p.border_strong;
            move |card| card.border_color(strong).shadow_md()
        })
        // Enter on a focused card arrives here too, as a keyboard click.
        .on_click(cx.listener({
            let focus = focus.clone();
            move |this, _, window, cx| {
                this.board.active = Some(id);
                focus.focus(window, cx);
                this.open_panel(id, window, cx);
            }
        }))
        .on_drag(dragged, |card, _, _, cx| cx.new(|_| card.clone()))
        .map(|card| super::list::with_issue_menu(card, id, &focus, |this, id| this.board.active = Some(id), cx))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .flex_none()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded(px(5.))
                        .bg(p.well)
                        .font_family(theme::MONO)
                        .text_color(p.text_muted)
                        .text_size(px(11.))
                        .child(card.number.clone()),
                )
                .child(label_chips(&card.labels, p))
                .when(card.archived, |line| line.child(planning::archived_tag(p)))
                .child(div().flex_1())
                .children(priority_bars(("priority", row), card.priority, p.mode)),
        )
        .child(
            div()
                .line_clamp(2)
                .text_size(px(14.))
                .line_height(px(19.))
                .font_weight(FontWeight::SEMIBOLD)
                .when(card.archived, |title| title.text_color(p.text_muted))
                .child(card.title.clone()),
        )
        .when_some(card.summary.clone(), |card_el, text| {
            card_el.child(
                div()
                    .line_clamp(2)
                    .text_size(px(12.5))
                    .line_height(px(17.))
                    .text_color(p.text_muted)
                    .child(text),
            )
        })
        .child(div().flex_1())
        .when_some(card.subs, |card_el, (done, counted)| {
            card_el.child(progress_bar(row, done, counted, p))
        })
        .child(meta(card, row, p).child(footer(card, row, p)))
        .into_any_element()
    }
}

/// The sort key that puts `moving` at `slot` of `column` (slots count `moving` itself when it
/// is in this column, as drawn). `None` when that is where it already is.
fn place(column: &[(IssueId, &SortKey)], moving: IssueId, slot: usize) -> Option<SortKey> {
    let mut slot = slot.min(column.len());
    if let Some(at) = column.iter().position(|(id, _)| *id == moving) {
        if slot == at || slot == at + 1 {
            return None;
        }
        if slot > at {
            slot -= 1;
        }
    }
    let others: Vec<&SortKey> = column
        .iter()
        .filter(|(id, _)| *id != moving)
        .map(|(_, key)| *key)
        .collect();
    let low = slot.checked_sub(1).map(|at| others[at]);
    // Equal keys (two clients appending at once) cannot take a key between them: skip past
    // the tie so the card lands right after it.
    let high = others[slot..]
        .iter()
        .copied()
        .find(|key| low.is_none_or(|low| *key > low));
    SortKey::between(low, high).ok()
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

/// The columns, side by side; the board scrolls sideways when they do not fit.
pub(super) fn body(this: &mut Workspace, cx: &mut Context<Workspace>) -> AnyElement {
    let p = theme::palette(cx);
    // A drag that ended outside every column leaves no gap behind.
    if !cx.has_active_drag() {
        this.board.end_drag();
    }
    let columns: Vec<_> = (0..this.board.columns.len())
        .map(|index| column(this, index, &p, cx))
        .collect();
    div()
        .id("board")
        .flex_1()
        .min_h(px(super::list::BODY_MIN))
        .min_w_0()
        .flex()
        .gap(px(12.))
        .px(px(28.))
        .pt(px(14.))
        .pb(px(20.))
        .overflow_x_scroll()
        .children(columns)
        .into_any_element()
}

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
    let may_create = this.list.can_create();
    let state = column.state;
    let add = ui::icon_button(
        ("column-add", index),
        format!("New issue in {name}"),
        Icon::Plus,
        p,
    )
    .debug_selector(move || format!("column-add-{index}"))
    .on_click(cx.listener(move |this, _, window, cx| {
        this.open_new_issue("", Some(state), window, cx);
    }));
    let scroll = board
        .scrolls
        .get(&column.state)
        .cloned()
        .unwrap_or_default();
    let hover_bg = p.raised;
    let body = div()
        .id(("column-body", index))
        .debug_selector(|| format!("column-{name}"))
        .role(Role::List)
        .aria_label(format!("{}, {count}", column.name))
        .flex_1()
        .min_h_0()
        .rounded(px(8.))
        .drag_over::<DraggedCard>(move |style, _, _, _| style.bg(hover_bg))
        .on_drag_move::<DraggedCard>(cx.listener(move |this, event, _, cx| {
            this.board.drag_over(index, event, cx);
        }))
        .on_drop::<DraggedCard>(cx.listener(move |this, card, window, cx| {
            this.drop_card(card, index, window, cx);
        }));
    let body = if slots == 0 {
        body.flex().justify_center().pt_6().child(
            div()
                .id(("no-issues", index))
                .role(Role::Label)
                .aria_label(EMPTY_COLUMN)
                .w_full()
                .px_3()
                .text_center()
                .text_color(p.text_faint)
                .child(EMPTY_COLUMN),
        )
    } else {
        body.child(
            uniform_list(
                ("cards", index),
                slots,
                cx.processor(move |this, range: Range<usize>, _, cx| {
                    this.board.slots(index, range, cx)
                }),
            )
            .track_scroll(&scroll)
            .size_full(),
        )
    };
    div()
        .flex_1()
        .min_w(px(COLUMN))
        .max_w(px(COLUMN_MAX))
        .h_full()
        .flex()
        .flex_col()
        .rounded(px(12.))
        .bg(p.well)
        .border_1()
        .border_color(p.card_border)
        .child(column_head(index, column, count, add, may_create, p, cx))
        .child(body)
        .into_any_element()
}

/// The column's coloured top edge, its name and count, and the button that adds to it.
fn column_head(
    index: usize,
    column: &Column,
    count: usize,
    add: ui::Button,
    may_create: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    div()
        .child(
            div()
                .h(px(3.))
                .rounded_t(px(12.))
                .bg(p.status(column.category)),
        )
        .child(
            div()
                .h(px(44.))
                .px(px(14.))
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(theme::status_icon(
                    ("column-status", index),
                    column.category,
                    cx,
                ))
                .child(column.name.clone())
                .child(
                    div()
                        .h(px(20.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .bg(p.raised)
                        .font_family(theme::MONO)
                        .text_size(px(11.5))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(p.text_muted)
                        .child(count.to_string()),
                )
                .child(div().flex_1())
                .when(may_create, |head| head.child(add)),
        )
}

/// The card's bottom row: due date and sub-issues done; the caller adds the footer.
fn meta(card: &Card, row: usize, p: &theme::Palette) -> Div {
    div()
        .h(px(22.))
        .flex()
        .items_center()
        .gap_2()
        .when_some(card.due.clone(), |meta, (text, overdue)| {
            let ink = if overdue { p.danger } else { p.text_muted };
            meta.child(
                div()
                    .id(("card-due", row))
                    .role(Role::Label)
                    .aria_label(if overdue {
                        format!("Overdue, due {text}")
                    } else {
                        format!("Due {text}")
                    })
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(ink)
                    .child(ui::icon(Icon::Calendar, 13., ink))
                    .child(text),
            )
        })
        .child(div().flex_1())
        .when_some(card.points, |meta, points| {
            let unit = if points == 1 { "point" } else { "points" };
            meta.child(
                div()
                    .id(("card-points", row))
                    .role(Role::Label)
                    .aria_label(format!("{points} {unit}"))
                    .h(px(20.))
                    .min_w(px(20.))
                    .px(px(6.))
                    .rounded(px(5.))
                    .bg(p.raised)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.))
                    .font_family(theme::MONO)
                    .text_color(p.text_muted)
                    .child(points.to_string()),
            )
        })
}

/// How much of the card's sub-issues are done, as a thin bar that turns green when all are.
fn progress_bar(row: usize, done: u32, counted: u32, p: &theme::Palette) -> Stateful<Div> {
    let percent = domain::progress_percent(done, counted);
    let fill = if done == counted {
        p.status(StatusCategory::Done)
    } else {
        p.accent
    };
    div()
        .id(("card-subs", row))
        .role(Role::Label)
        .aria_label(format!("{done} of {counted} sub-issues done"))
        .h(px(4.))
        .w_full()
        .rounded_full()
        .bg(p.raised)
        .child(
            div()
                .h_full()
                .w(relative(f32::from(percent) / 100.))
                .rounded_full()
                .bg(fill),
        )
}

/// The time logged on it, then who has it: an avatar, or a dashed ring when nobody does.
fn footer(card: &Card, row: usize, p: &theme::Palette) -> Div {
    let assignee = match card.assignee.clone() {
        Some(name) => div()
            .id(("assignee", row))
            .role(Role::Image)
            .aria_label(format!("Assigned to {name}"))
            .child(ui::avatar(&name, 22., false, p)),
        None => div()
            .id(("assignee", row))
            .role(Role::Image)
            .aria_label("Unassigned")
            .size(px(22.))
            .rounded_full()
            .border_1()
            .border_dashed()
            .border_color(p.border_strong),
    };
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .when(card.logged > 0, |footer| {
            let logged = super::budget::hours_text(i64::from(card.logged));
            footer.child(
                div()
                    .id(("card-logged", row))
                    .role(Role::Label)
                    .aria_label(format!("{logged} logged"))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(11.5))
                    .font_family(theme::MONO)
                    .text_color(p.text_muted)
                    .child(ui::icon(Icon::Clock, 12., p.text_muted))
                    .child(logged),
            )
        })
        .child(assignee)
}

/// An empty column says how a card gets there.
const EMPTY_COLUMN: &str = "No issues";

#[cfg(test)]
mod tests;

/// Up to two of the card's labels as coloured chips, then how many more there are.
fn label_chips(labels: &[(SharedString, String)], p: &theme::Palette) -> Div {
    let more = labels.len().saturating_sub(2);
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap_1()
        .overflow_hidden()
        .children(labels.iter().take(2).map(|(name, colour)| {
            let colour = theme::hex(colour, p.text_muted);
            div()
                .flex_none()
                .max_w(px(110.))
                .h(px(18.))
                .px(px(6.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded_full()
                .bg(colour.opacity(0.14))
                .text_size(px(11.))
                .text_color(p.text_2)
                .child(div().flex_none().size(px(6.)).rounded_full().bg(colour))
                .child(div().truncate().child(name.clone()))
        }))
        .when(more > 0, |chips| {
            chips.child(
                div()
                    .flex_none()
                    .text_size(px(11.))
                    .text_color(p.text_faint)
                    .child(format!("+{more}")),
            )
        })
}
