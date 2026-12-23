//! Dragging on the Timeline: a bar to new days, one end of it, or a link from its dot to another
//! bar (`begin` and `beginLink`, `Timeline.dc.html`). Nothing is saved until the button goes up.
use std::{collections::HashSet, time::Duration};

use domain::{Day, Edge, Link, LinkRule, PlanItem, Schedule, Span};
use gpui_kit::{
    AnyElement, BoxShadow, DispatchPhase, FontWeight, MouseButton, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, Role, Window, canvas, div, prelude::*,
};
use protocol::Op;

use super::{
    super::Workspace,
    ROW, Said, Timeline, View,
    chart::end_of,
    links::{self, Dot},
    plan::{self, Line, Plan, Show},
    top_of,
};
use crate::{
    scale::{design, px},
    theme::Palette,
    ui::tokens,
};

/// How far beside a bar a link may still land on it.
const NEAR: f32 = 34.;
/// How far a link being drawn starts from its bar: the middle of the dot.
const DOT: f32 = 14.;
/// The chart scrolls by `PULL` px every `TICK` while something is held this near its edges.
const PULL: f32 = 9.;
const TICK: Duration = Duration::from_millis(16);
const RIGHT: f32 = 44.;
const LEFT: std::ops::Range<f32> = -60.0..30.;

pub(super) enum Held {
    Bar(Bar),
    Link(Draft),
}

/// A bar under the pressed button.
pub(super) struct Bar {
    pub(super) item: PlanItem,
    /// The end being changed; `None` moves all of it.
    edge: Option<Edge>,
    /// Where it was pressed, in days from today.
    from: f32,
    span: Span,
    /// The chart's first day, held still while dragging.
    pub(super) first: Day,
    /// The plan as it was; `None` for someone who may only look.
    base: Option<Schedule<PlanItem>>,
    /// Where it and what is linked after it would go.
    pub(super) moved: Vec<(PlanItem, Span)>,
    pub(super) started: bool,
}

impl Bar {
    fn to(&self) -> Option<Span> {
        let own = self.moved.iter().find(|(item, _)| *item == self.item);
        own.map(|(_, span)| *span).filter(|span| *span != self.span)
    }
}

/// A link being drawn.
pub(super) struct Draft {
    pub(super) from: PlanItem,
    edge: Edge,
    /// What it could join without closing a loop.
    pub(super) linkable: HashSet<PlanItem>,
    /// The pointer on the chart.
    at: Dot,
    hit: Option<(PlanItem, Edge)>,
}

impl Draft {
    /// The bar it would join, when it may.
    pub(super) fn target(&self) -> Option<PlanItem> {
        self.hit
            .map(|(item, _)| item)
            .filter(|item| self.linkable.contains(item))
    }

    /// Whether it starts or would land on this end of `item`.
    pub(super) fn touches(&self, item: PlanItem, edge: Edge) -> bool {
        (self.from, self.edge) == (item, edge)
            || (self.target().is_some() && self.hit == Some((item, edge)))
    }
}

/// Everything that comes before `item` along the links, or after it.
pub(super) fn linked(links: &[Link<PlanItem>], item: PlanItem, before: bool) -> HashSet<PlanItem> {
    let mut found = HashSet::new();
    let mut next = vec![item];
    while let Some(at) = next.pop() {
        for link in links {
            let (from, to) = if before {
                (link.after, link.before)
            } else {
                (link.before, link.after)
            };
            if from == at && found.insert(to) {
                next.push(to);
            }
        }
    }
    found
}

/// The bar's end under `at`, a little beyond its ends too; a milestone is always joined at its
/// start.
fn aim(plan: &Plan, view: &View, (x, y): Dot, from: PlanItem) -> Option<(PlanItem, Edge)> {
    if y < 0. {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked above to be positive, and far fewer lines than usize holds"
    )]
    let line = (y / ROW) as usize;
    let Line::Item(item) = plan.lines.get(line)? else {
        return None;
    };
    let two_milestones = item.is_milestone() && matches!(from, PlanItem::Milestone(_));
    let (start, width) = view.bar(item.span);
    let near = x > start - NEAR && x < start + width + NEAR;
    if item.item == from || two_milestones || !near {
        return None;
    }
    let edge = if item.is_milestone() || x < start + width / 2. {
        Edge::Start
    } else {
        Edge::End
    };
    Some((item.item, edge))
}

impl Timeline {
    /// A point of the window on the chart: x from its left edge, y from its first line.
    pub(super) fn on_chart(&self, at: Point<Pixels>) -> Dot {
        let chart = self.chart.get();
        (
            design(at.x - chart.left()),
            design(at.y - chart.top()) - self.scrolled(),
        )
    }

    /// Days from today at a point of the window.
    fn day_at(&self, at: Point<Pixels>) -> f32 {
        let view = self.view.get();
        self.on_chart(at).0 / view.day + view.left
    }
}

impl Workspace {
    /// A press on a bar, or on one of its ends.
    pub(super) fn hold_bar(
        &mut self,
        item: PlanItem,
        edge: Option<Edge>,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let base = self.page_schedule().filter(|_| self.may_plan_timeline());
        let Some(span) = self.span_of(item) else {
            return;
        };
        if let Some(screen) = &mut self.timeline {
            let bar = Bar {
                item,
                edge,
                from: screen.day_at(at),
                span,
                first: screen.view.get().first,
                base,
                moved: Vec::new(),
                started: false,
            };
            screen.held = Some(Held::Bar(bar));
        }
        self.start_pull(at, cx);
    }

    /// A press on one of a bar's dots.
    pub(super) fn hold_link(
        &mut self,
        from: PlanItem,
        edge: Edge,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(schedule) = self.page_schedule() else {
            return;
        };
        let before = linked(&schedule.links, from, true);
        let Some(screen) = &mut self.timeline else {
            return;
        };
        let Some((_, plan)) = &screen.plan else {
            return;
        };
        let milestone = matches!(from, PlanItem::Milestone(_));
        let linkable = plan
            .items()
            .filter(|item| item.item != from && !before.contains(&item.item))
            .filter(|item| !(milestone && item.is_milestone()))
            .map(|item| item.item)
            .collect();
        let draft = Draft {
            from,
            edge,
            linkable,
            at: screen.on_chart(at),
            hit: None,
        };
        screen.held = Some(Held::Link(draft));
        self.start_pull(at, cx);
    }

    /// Scrolls the chart while what is held stays near its edges.
    fn start_pull(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let pull = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, Self::pull).is_err() {
                    return;
                }
            }
        });
        if let Some(screen) = &mut self.timeline {
            screen.pointer = Some(at);
            screen.pull = Some(pull);
        }
        cx.notify();
    }

    fn pull(&mut self, cx: &mut Context<Self>) {
        let Some(screen) = &self.timeline else {
            return;
        };
        let Some(at) = screen.pointer else {
            return;
        };
        let (x, mut view) = (screen.on_chart(at).0, screen.view.get());
        let by = if x > view.width - RIGHT {
            PULL
        } else if LEFT.contains(&x) {
            -PULL
        } else {
            return;
        };
        if matches!(&screen.held, Some(Held::Bar(bar)) if !bar.started) {
            return;
        }
        view.scroll_to(view.left + by / view.day);
        screen.view.set(view);
        self.drag_to(at, cx);
        cx.notify();
    }

    fn drag_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(screen) = &mut self.timeline else {
            return;
        };
        let (day, on_chart) = (screen.day_at(at), screen.on_chart(at));
        let view = screen.view.get();
        match &mut screen.held {
            None => return,
            Some(Held::Bar(bar)) => {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "a drag covers a few thousand days at most"
                )]
                let days = (day - bar.from).round() as i32;
                let Some(base) = bar.base.as_ref().filter(|_| days != 0 || bar.started) else {
                    return;
                };
                let mut to = match bar.edge {
                    None => bar.span.moved(days),
                    Some(edge) => bar.span.resized(edge, days),
                };
                let floor = bar.span.start.min(bar.first);
                if to.start < floor {
                    if bar.edge.is_none() {
                        to.end = to.end.plus(floor.days() - to.start.days());
                    }
                    to.start = floor;
                }
                if bar.started && bar.to().unwrap_or(bar.span) == to {
                    return;
                }
                bar.started = true;
                bar.moved = base.clone().reschedule(bar.item, to);
            }
            Some(Held::Link(draft)) => {
                draft.at = on_chart;
                let plan = screen.plan.as_ref().map(|(_, plan)| plan);
                draft.hit = plan.and_then(|plan| aim(plan, &view, on_chart, draft.from));
            }
        }
        cx.notify();
    }

    fn drag_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(screen) = self
            .timeline
            .as_mut()
            .filter(|screen| screen.held.is_some())
        else {
            return;
        };
        // The button went up where the window could not see it.
        if event.pressed_button != Some(MouseButton::Left) {
            screen.held = None;
            screen.pull = None;
            return cx.notify();
        }
        screen.pointer = Some(event.position);
        self.drag_to(event.position, cx);
    }

    /// The button goes up: saves what was dragged. A press that moved nothing opens the task.
    fn drop_held(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(screen) = &mut self.timeline else {
            return;
        };
        screen.pull = None;
        match screen.held.take() {
            None => return,
            Some(Held::Bar(bar)) => match (bar.started, bar.to(), bar.item) {
                (true, Some(to), item) => self.move_bar(item, to, Said::Runs, cx),
                (false, _, PlanItem::Issue(id)) => self.open_panel(id, window, cx),
                _ => {}
            },
            Some(Held::Link(draft)) => {
                screen.hover = None;
                if let Some((after, edge)) = draft.hit {
                    let link = Link {
                        before: draft.from,
                        after,
                        rule: links::rule(draft.edge, edge),
                        gap: 0,
                    };
                    self.join(link, cx);
                }
            }
        }
        cx.notify();
    }

    /// Links two tasks and says what that moved, or why it cannot be.
    pub(super) fn join(&mut self, link: Link<PlanItem>, cx: &mut Context<Self>) {
        let Some(schedule) = self.page_schedule() else {
            return;
        };
        let (before, after) = {
            let model = self.engine.model();
            let title = |item| plan::title(&model, item);
            match (title(link.before), title(link.after)) {
                (Some(before), Some(after)) => (before, after),
                _ => return,
            }
        };
        let Some(moved) = schedule.with_link(link) else {
            let text = format!("That would make a loop: {after} already comes before {before}");
            return self.show_toast(text, cx);
        };
        let mut said = plan::sentence(link.rule, &before, &format!("{after} now"));
        if let Some((_, to)) = moved.iter().find(|(item, _)| *item == link.after) {
            let (start, end) = (plan::short(to.start), plan::short(to.end));
            said = match link.after {
                PlanItem::Milestone(_) => format!("{said}. Moved to {end}"),
                PlanItem::Issue(_) => format!("{said}. Moved to {start} – {end}"),
            };
        }
        let skip_days_off = self.shows(Show::SkipDaysOff);
        self.plan_edit(
            Op::LinkTasks {
                link,
                skip_days_off,
            },
            said,
            cx,
        );
    }
}

/// Measures the chart and follows the button that holds something, wherever the pointer goes.
pub(super) fn follow(screen: &Timeline, cx: &Context<Workspace>) -> impl IntoElement {
    let chart = screen.chart.clone();
    let page = cx.entity();
    canvas(
        move |bounds, _, _| chart.set(bounds),
        move |_, (), window, _| {
            let moved = page.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    moved.update(cx, |this, cx| this.drag_moved(event, cx));
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    page.update(cx, |this, cx| this.drop_held(window, cx));
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// A dark label on the chart (`background: var(--pri)`).
fn label(id: &'static str, text: String, p: &Palette) -> gpui_kit::Stateful<gpui_kit::Div> {
    let page = tokens::page(p.mode);
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Label)
        .aria_label(text.clone())
        .absolute()
        .bg(page.pri)
        .text_color(page.onpri)
        .text_size(px(12.))
        .shadow(vec![
            BoxShadow::new(px(0.), px(16.), page.pop_sh.into()).blur_radius(px(40.)),
        ])
        .child(text)
}

/// What shows over the lines while something is held: the new dates, or the link being drawn.
pub(super) fn overlay(this: &Workspace, plan: &Plan, view: &View, p: &Palette) -> Vec<AnyElement> {
    let Some(screen) = &this.timeline else {
        return Vec::new();
    };
    let scrolled = screen.scrolled();
    let shield = || div().absolute().inset_0().occlude();
    match &screen.held {
        Some(Held::Bar(bar)) if bar.started => {
            let shield = if bar.edge.is_some() {
                shield().cursor_ew_resize()
            } else {
                shield().cursor_grabbing()
            };
            let tip = plan.item(bar.item).zip(plan.at.get(&bar.item));
            let tip = tip.map(|(item, line)| {
                let start = plan::short(item.span.start);
                let text = if item.is_milestone() {
                    start
                } else {
                    let days = plan::count(item.days, "day");
                    format!("{start} – {} · {days}", plan::short(item.span.end))
                };
                label("timeline-tip", text, p)
                    .left(px(view.x(item.span.start)))
                    .top(px(top_of(*line) + scrolled - 21.))
                    .h(px(26.))
                    .px(px(9.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .font_weight(FontWeight::MEDIUM)
                    .into_any_element()
            });
            std::iter::once(shield.into_any_element())
                .chain(tip)
                .collect()
        }
        Some(Held::Link(draft)) => {
            let shield = shield().cursor_crosshair().into_any_element();
            let ghost = ghost(draft, plan, view, scrolled, p);
            std::iter::once(shield)
                .chain(ghost.into_iter().flatten())
                .collect()
        }
        _ => Vec::new(),
    }
}

/// The dashed line from the dot to the pointer, and what letting go would do.
fn ghost(
    draft: &Draft,
    plan: &Plan,
    view: &View,
    scrolled: f32,
    p: &Palette,
) -> Option<[AnyElement; 2]> {
    let page = tokens::page(p.mode);
    let beside = |item, edge| {
        let (x, y) = end_of(plan, view, item, edge)?;
        Some((links::side(edge).mul_add(DOT, x), y))
    };
    let from = beside(draft.from, draft.edge)?;
    let source = plan.item(draft.from)?;
    let target = draft.target().and(draft.hit);
    let loops = draft.hit.is_some() && target.is_none();
    let to = target.and_then(|(item, edge)| Some((beside(item, edge)?, Some(edge))));
    let text = match (target, loops) {
        (_, true) => "This would make a loop".to_owned(),
        (Some((item, edge)), _) => {
            let rule: LinkRule = links::rule(draft.edge, edge);
            plan::sentence(rule, &source.title, &plan.item(item)?.title)
        }
        (None, false) => "Drop on the start or end of a task".to_owned(),
    };
    let (x, y) = draft.at;
    let left = if view.width - x < 300. {
        x - 296.
    } else {
        x + 16.
    };
    let line = links::paint_draft(
        (from, draft.edge),
        to.unwrap_or((draft.at, None)),
        if loops { page.bad } else { page.acc },
        (0., scrolled),
    );
    let says = label("timeline-link-tip", text, p)
        .left(px(left))
        .top(px(y + scrolled + 18.))
        .max_w(px(280.))
        .px(px(10.))
        .py(px(6.))
        .rounded(px(9.))
        .line_height(px(16.8));
    Some([line.into_any_element(), says.into_any_element()])
}
