//! Timeline (Gantt): a project's issues as bars from start to due, with a today line, zoom by
//! day/week/month/quarter, drag to move a bar or resize its ends, and a drag from a bar's link dot
//! to another issue to make it a dependency. Chips on a row name what it waits on, in the danger
//! colour when the successor starts before its blocker ends.
use std::{collections::HashMap, fmt::Write as _};

use domain::{Day, Edge, IssueId, Scale, Span, StatusCategory, violated};
use gpui_kit::{
    AnyElement, Div, DragMoveEvent, FocusHandle, FontWeight, Role, SharedString, Stateful, Window,
    div, prelude::*, px, relative, uniform_list,
};
use protocol::{IssuePatch, Op, Set};

use super::{
    OpenTimeline, Workspace,
    planning::{self, date_text, today},
    sidebar::control,
};
use crate::theme;

/// Width of the issue column on the left.
const TREE: f32 = 280.;
/// Height of one row, and of the bars in it.
const ROW: f32 = 34.;
const BAR: f32 = 18.;

/// A bar being dragged: which issue, and which end (a `Start` grip resizes the start, an `End`
/// grip the end, and the body moves both by resizing neither: see `moved`).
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

/// The ghost bar on the chart is the drag's picture, so nothing follows the pointer.
impl Render for BarDrag {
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
            .rounded(px(5.))
            .bg(p.raised)
            .text_size(px(11.))
            .child("Link")
    }
}

pub(super) struct Timeline {
    /// The screen itself, focused while no row can be, so its keys still work.
    focus: FocusHandle,
    scale: Scale,
    /// One per row, in order.
    rows: Vec<FocusHandle>,
    /// Zoom out and in.
    zoom: [FocusHandle; 2],
    /// The portfolio button, and whether every project is shown rather than one.
    portfolio_focus: FocusHandle,
    portfolio: bool,
    active: Option<IssueId>,
    /// Where a dragged bar would land: issue, edge and days from where it started.
    drag: Option<(IssueId, Option<Edge>, i32)>,
    /// Where (window x) a bar's body was pressed: it moves by the days dragged from there.
    pressed: Option<f32>,
    /// The issue a dependency is being drawn from, and the row under the pointer.
    linking: Option<(IssueId, Option<IssueId>)>,
}

/// One issue's row as the timeline draws it.
struct Row {
    issue: IssueId,
    key: String,
    title: String,
    span: Span,
    category: StatusCategory,
    /// What it waits on: key, and whether that blocker overlaps it.
    waits: Vec<(String, bool)>,
}

impl Row {
    fn label(&self) -> String {
        let mut label = format!(
            "{} {}, {} to {}",
            self.key, self.title, self.span.start, self.span.end
        );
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
                zoom: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                portfolio_focus: cx.focus_handle().tab_stop(true),
                portfolio: false,
                active: None,
                drag: None,
                pressed: None,
                linking: None,
            };
            screen.focus.focus(window, cx);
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

    /// The bars: every live issue of the project, earliest first.
    fn bars(&self) -> Vec<Row> {
        let Some(selected) = self.selected else {
            return Vec::new();
        };
        // The portfolio shows every project the member sees, one lane each.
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
        let mut rows: Vec<Row> = model
            .issues()
            .filter(|issue| {
                project.is_none_or(|project| issue.project == project)
                    && !issue.archived
                    && !issue.triage
            })
            .map(|issue| {
                let span = Span::from(issue.start, issue.due, day);
                let waits = model
                    .blockers(issue.id)
                    .into_iter()
                    .filter_map(|id| {
                        let other = model.issue(id)?;
                        let other_span = Span::from(other.start, other.due, day);
                        Some((
                            format!("{} {}", key(other.project), other.number),
                            violated(other_span, span),
                        ))
                    })
                    .collect();
                Row {
                    issue: issue.id,
                    key: format!("{}-{}", key(issue.project), issue.number),
                    title: issue.title.clone(),
                    span,
                    category: states
                        .get(&issue.state)
                        .copied()
                        .unwrap_or(StatusCategory::Todo),
                    waits,
                }
            })
            .collect();
        // One lane per project: its issues together, earliest first inside.
        rows.sort_by_key(|row| {
            (
                row.key.split('-').next().unwrap_or_default().to_owned(),
                row.span.start,
                row.key.clone(),
            )
        });
        rows
    }

    /// The day range the bars cover, with a little room either side, and its length.
    fn range(&self) -> (Day, i32) {
        let bars = self.bars();
        let day = today();
        let first = bars.iter().map(|row| row.span.start).min().unwrap_or(day);
        let last = bars.iter().map(|row| row.span.end).max().unwrap_or(day);
        let start = first.min(day).plus(-2);
        let days = (last.max(day).days() - start.days() + 3).max(7);
        (start, days)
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
        if let Some(screen) = &mut self.timeline
            && let Some(focus) = screen.rows.get(next)
        {
            focus.focus(window, cx);
            screen.active = issue;
        }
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
        self.write_span(issue, span, cx);
    }

    /// Writes both dates of a bar, as dragged or keyed: one undo step.
    fn write_span(&mut self, issue: IssueId, span: Span, cx: &mut Context<Self>) {
        self.write_span_saying(issue, span, "Moved the bar.", cx);
    }

    fn write_span_saying(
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

    fn zoom_timeline(&mut self, step: isize, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.timeline {
            screen.scale = screen.scale.zoomed(step);
        }
        cx.notify();
    }

    /// A bar was dropped: where the drag said it would land.
    fn drop_bar(&mut self, drag: &BarDrag, cx: &mut Context<Self>) {
        let Some(screen) = &mut self.timeline else {
            return;
        };
        screen.pressed = None;
        let Some((_, _, delta)) = screen.drag.take() else {
            return;
        };
        let span = {
            let model = self.engine.model();
            let Some(row) = model.issue(drag.issue) else {
                return;
            };
            Span::from(row.start, row.due, today())
        };
        if delta == 0 {
            return cx.notify();
        }
        let (span, said) = match drag.edge {
            Some(edge) => (span.resized(edge, delta), "Resized the bar."),
            None => (span.moved(delta), "Moved the bar."),
        };
        self.write_span_saying(drag.issue, span, said, cx);
    }

    /// A dependency drag ended on `blocked`: `from` now blocks it.
    fn drop_link(&mut self, from: IssueId, blocked: IssueId, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.timeline {
            screen.linking = None;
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

    /// The day under `x` pixels from the row's left edge, with `width` the row's whole width.
    fn day_at(&self, x: f32, width: f32) -> Day {
        let (origin, days) = self.range();
        let per_day = (width - TREE).max(1.) / span_f32(days);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a day count is far inside i32"
        )]
        // The day whose column holds x: its floor, not the nearest edge.
        let offset = ((x - TREE) / per_day).floor() as i32;
        origin.plus(offset)
    }

    /// Tracks where a dragged bar would land.
    fn drag_over_bar(&mut self, event: &DragMoveEvent<BarDrag>, cx: &mut Context<Workspace>) {
        if !event.bounds.contains(&event.event.position) {
            return;
        }
        let x = f32::from(event.event.position.x - event.bounds.left());
        let day = self.day_at(x, f32::from(event.bounds.size.width));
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
            .map_or(day, |pressed| {
                let x = pressed - f32::from(event.bounds.left());
                self.day_at(x, f32::from(event.bounds.size.width))
            });
        // A grip follows the pointer; the body moves by how far it was dragged.
        let delta = match drag.edge {
            Some(Edge::End) => day.days() - span.end.days(),
            Some(Edge::Start) => day.days() - span.start.days(),
            None => day.days() - grabbed.days(),
        };
        if let Some(screen) = &mut self.timeline
            && screen.drag != Some((drag.issue, drag.edge, delta))
        {
            screen.drag = Some((drag.issue, drag.edge, delta));
            cx.notify();
        }
    }

    /// Tracks the row under a dependency drag.
    fn drag_over_link(
        &mut self,
        blocked: IssueId,
        event: &DragMoveEvent<LinkDrag>,
        cx: &mut Context<Workspace>,
    ) {
        if !event.bounds.contains(&event.event.position) {
            return;
        }
        let from = event.drag(cx).from;
        if let Some(screen) = &mut self.timeline
            && screen.linking != Some((from, Some(blocked)))
        {
            screen.linking = Some((from, Some(blocked)));
            cx.notify();
        }
    }

    /// One row per issue, for the virtualized list.
    fn timeline_slots(
        &mut self,
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = theme::palette(cx);
        let bars = self.bars();
        let (origin, days) = self.range();
        let active = self.timeline.as_ref().and_then(|screen| screen.active);
        let drag = self.timeline.as_ref().and_then(|screen| screen.drag);
        let handles: Vec<FocusHandle> = self
            .timeline
            .as_ref()
            .map_or_else(Vec::new, |screen| screen.rows.clone());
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
                Some(Self::bar_row(
                    row,
                    at,
                    (origin, days),
                    active == Some(row.issue),
                    preview,
                    &focus,
                    &p,
                    cx,
                ))
            })
            .collect()
    }

    /// A row: the issue on the left, its bar (with grips and a link dot) on the right.
    #[allow(clippy::too_many_arguments)]
    fn bar_row(
        row: &Row,
        at: usize,
        (origin, days): (Day, i32),
        active: bool,
        preview: Option<Span>,
        focus: &FocusHandle,
        p: &theme::Palette,
        cx: &mut Context<Workspace>,
    ) -> AnyElement {
        let place = |span: Span| {
            (
                share(span.start.days() - origin.days(), days),
                share(span.days().try_into().unwrap_or(i32::MAX), days),
            )
        };
        let (left, width) = place(row.span);
        let issue = row.issue;
        let ghost = preview.map(|span| {
            let (left, width) = place(span);
            ghost(span, left, width, p.status(row.category), p)
        });
        let waits: Vec<Div> = row
            .waits
            .iter()
            .map(|(blocker, broken)| {
                div()
                    .text_size(px(11.))
                    .px(px(5.))
                    .rounded(px(4.))
                    .bg(p.raised)
                    .text_color(if *broken { p.bad } else { p.text_muted })
                    .child(if *broken {
                        format!("! {blocker}")
                    } else {
                        blocker.clone()
                    })
            })
            .collect();
        let bar = Self::bar(row, at, left, width, focus, p)
            .when(ghost.is_some(), |bar| bar.opacity(0.35))
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(|this, event: &gpui_kit::MouseDownEvent, _, _| {
                    if let Some(screen) = &mut this.timeline {
                        screen.pressed = Some(f32::from(event.position.x));
                    }
                }),
            );
        div()
            .id(SharedString::from(format!("row-{at}")))
            .debug_selector(move || format!("timeline-row-{at}"))
            .role(Role::ListItem)
            .aria_label(row.label())
            .aria_selected(active)
            // A list row is as wide as its content unless told otherwise; without this the chart
            // column had no width and every bar and the today line sat on its left edge.
            .w_full()
            .h(px(ROW))
            .flex()
            .items_center()
            .border_b_1()
            .border_color(p.border)
            .on_drag_move::<BarDrag>(cx.listener(move |this, event, _, cx| {
                this.drag_over_bar(event, cx);
            }))
            .on_drag_move::<LinkDrag>(cx.listener(move |this, event, _, cx| {
                this.drag_over_link(issue, event, cx);
            }))
            .on_drop::<BarDrag>(cx.listener(move |this, drag, _, cx| this.drop_bar(drag, cx)))
            .on_drop::<LinkDrag>(cx.listener(move |this, drag: &LinkDrag, _, cx| {
                this.drop_link(drag.from, issue, cx);
            }))
            .child(
                div()
                    .w(px(TREE))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.text_faint)
                            .child(row.key.clone()),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(row.title.clone()))
                    .children(waits),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .left(relative(share(today().days() - origin.days(), days)))
                            .top_0()
                            .h_full()
                            .w(px(1.))
                            .bg(p.accent),
                    )
                    .child(bar)
                    .children(ghost),
            )
            .into_any_element()
    }

    /// The bar: drag the body to move it, the grips to resize, the dot to link it.
    fn bar(
        row: &Row,
        at: usize,
        left: f32,
        width: f32,
        focus: &FocusHandle,
        p: &theme::Palette,
    ) -> Stateful<Div> {
        let issue = row.issue;
        let colour = p.status(row.category);
        let group = SharedString::from(format!("bar-group-{at}"));
        // A grip is a handle inside each end: faint until the bar is hovered, then plain, with
        // the resize cursor, which stays for the whole drag.
        let grip = |which: Edge| {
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
                        .bg(p.on_accent)
                        .opacity(0.)
                        .group_hover(group.clone(), |handle| handle.opacity(0.9)),
                )
        };
        div()
            .absolute()
            .left(relative(left))
            .w(relative(width))
            .min_w(px(6.))
            .h(px(BAR))
            .top(px((ROW - BAR) / 2.))
            .id(SharedString::from(format!("bar-{at}")))
            .group(group.clone())
            .rounded(px(5.))
            .bg(colour)
            .cursor_grab()
            .hover(gpui_kit::Styled::shadow_sm)
            .on_drag(BarDrag { issue, edge: None }, |drag, _, _, cx| {
                cx.new(|_| drag.clone())
            })
            .track_focus(focus)
            .debug_selector(move || format!("bar-{at}"))
            .child(grip(Edge::Start))
            .child(grip(Edge::End))
            .child(
                div()
                    .id(SharedString::from(format!("link-{at}")))
                    .absolute()
                    .right(px(-4.))
                    .top(px(5.))
                    .size(px(8.))
                    .rounded_full()
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border)
                    .cursor_pointer()
                    .on_drag(LinkDrag { from: issue }, |drag, _, _, cx| {
                        cx.new(|_| drag.clone())
                    }),
            )
    }
}

/// Switches the timeline between one project and the portfolio.
fn portfolio_button(
    portfolio: bool,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    control(
        "timeline-portfolio",
        Role::Button,
        if portfolio {
            "This project"
        } else {
            "All projects"
        },
        focus,
        p,
    )
    .h(px(26.))
    .px_2()
    .debug_selector(|| "timeline-portfolio".to_owned())
    .on_click(cx.listener(|this, _, _, cx| {
        if let Some(screen) = &mut this.timeline {
            screen.portfolio = !screen.portfolio;
        }
        cx.notify();
    }))
    .child(div().text_color(p.text_2).child(if portfolio {
        "This project"
    } else {
        "All projects"
    }))
}

/// Where a dragged bar will land: a dashed outline over the new days, and beside it the dates
/// it will hold. Nothing is written until the drop.
fn ghost(span: Span, left: f32, width: f32, colour: gpui_kit::Rgba, p: &theme::Palette) -> Div {
    let day = today();
    let count = span.days();
    let unit = if count == 1 { "day" } else { "days" };
    let (from, to) = (date_text(span.start, day), date_text(span.end, day));
    let said = format!("{from} to {to}, {count} {unit}");
    div()
        .absolute()
        .left(relative(left))
        .w(relative(width))
        .min_w(px(6.))
        .h(px(BAR))
        .top(px((ROW - BAR) / 2.))
        .rounded(px(5.))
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
                .left(relative(1.))
                .ml(px(8.))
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

/// A part of the whole, from 0 to 1.
fn share(part: i32, whole: i32) -> f32 {
    if whole <= 0 {
        return 0.;
    }
    let part = part.clamp(0, whole);
    #[expect(
        clippy::cast_precision_loss,
        reason = "day counts are far inside f32's exact integers"
    )]
    let value = part as f32 / whole as f32;
    value.clamp(0., 1.)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "day counts are far inside f32's exact integers"
)]
fn span_f32(days: i32) -> f32 {
    days as f32
}

pub(super) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    // A drag let go anywhere but on a row ends without a drop: forget where it would have landed.
    if !cx.has_active_drag()
        && let Some(screen) = this.timeline.as_mut()
    {
        screen.drag = None;
        screen.linking = None;
    }
    this.timeline.as_ref()?;
    let p = theme::palette(cx);
    let count = this.bars().len();
    let (origin, days) = this.range();
    let day = today();
    let starts: Vec<FocusHandle> = {
        let screen = this.timeline.as_mut()?;
        while screen.rows.len() < count {
            screen.rows.push(cx.focus_handle().tab_stop(true));
        }
        screen.rows.truncate(count);
        screen.rows.clone()
    };
    let scale = this.timeline.as_ref().map_or(Scale::Week, |s| s.scale);
    let portfolio = this.timeline.as_ref().is_some_and(|s| s.portfolio);
    let portfolio_focus = this.timeline.as_ref()?.portfolio_focus.clone();
    let [out, into] = match this.timeline.as_ref() {
        Some(screen) => screen.zoom.clone(),
        None => [cx.focus_handle(), cx.focus_handle()],
    };
    let screen_focus = this.timeline.as_ref()?.focus.clone();
    let list = uniform_list(
        "timeline-rows",
        count,
        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            this.timeline_slots(range, cx)
        }),
    )
    .size_full();
    let switch = portfolio_button(portfolio, &portfolio_focus, &p, cx);
    let zoom = |id: &'static str, label: &'static str, focus: &FocusHandle, step: isize| {
        control(id, Role::Button, label, focus, &p)
            .h(px(26.))
            .px_2()
            .on_click(cx.listener(move |this, _, _, cx| this.zoom_timeline(step, cx)))
            .child(div().text_color(p.text_2).child(label))
    };
    let _ = starts;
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
            .rounded(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_3()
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
                    .child(
                        div()
                            .text_color(p.text_muted)
                            .child(format!("{count} issues · from {}", date_text(origin, day))),
                    )
                    .child(div().flex_1())
                    .child(switch)
                    .child(zoom("zoom-out", "Zoom out", &out, -1))
                    .child(
                        div()
                            .id("timeline-scale")
                            .role(Role::Label)
                            .aria_label(format!("Zoom: {}", scale.name()))
                            .text_color(p.text_muted)
                            .child(scale.name()),
                    )
                    .child(zoom("zoom-in", "Zoom in", &into, 1)),
            )
            .child(date_header(origin, days, &p))
            .child(div().flex_1().min_h_0().child(list))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests;

/// 0 for Monday … 6 for Sunday; day 0 (1970-01-01) was a Thursday.
const fn weekday(day: Day) -> i32 {
    (day.days() + 3).rem_euclid(7)
}

/// The chart's date header: a mark per day (per Monday when the range is long), the month where
/// it starts or changes, weekends shaded and today in the accent.
fn date_header(origin: Day, days: i32, p: &theme::Palette) -> Stateful<Div> {
    let today = today();
    let daily = days <= 45;
    let mut marks = Vec::new();
    let mut month = None;
    for offset in 0..days {
        let day = origin.plus(offset);
        let (_, m, date) = day.ymd();
        let left = relative(share(offset, days));
        let width = relative(share(1, days));
        if weekday(day) >= 5 && daily {
            marks.push(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(left)
                    .w(width)
                    .bg(p.raised),
            );
        }
        if !(daily || weekday(day) == 0) {
            continue;
        }
        let new_month = month != Some(m);
        month = Some(m);
        let text = if new_month {
            let name = planning::MONTHS[usize::try_from(m - 1).unwrap_or(0)];
            format!("{name} {date}")
        } else {
            date.to_string()
        };
        let current = day == today;
        marks.push(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(left)
                .pl(px(3.))
                .flex()
                .items_center()
                .text_size(px(11.))
                .whitespace_nowrap()
                .font_features(theme::tabular())
                .text_color(if current { p.accent_text } else { p.text_faint })
                .when(new_month || current, |mark| {
                    mark.font_weight(FontWeight::MEDIUM)
                })
                .border_l_1()
                .border_color(p.border)
                .child(text),
        );
    }
    div()
        .id("timeline-dates")
        .role(Role::Group)
        .aria_label("Dates")
        .w_full()
        .h(px(30.))
        .flex_none()
        .flex()
        .border_b_1()
        .border_color(p.border)
        .child(
            div()
                .w(px(TREE))
                .flex_none()
                .px_3()
                .flex()
                .items_center()
                .text_size(px(11.5))
                .text_color(p.text_muted)
                .child("Issue"),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .relative()
                .overflow_hidden()
                .children(marks),
        )
}
