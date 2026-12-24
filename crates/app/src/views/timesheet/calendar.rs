//! The Calendar tab: the week's time on its hours, a block per entry in its task's soft colour.
//! `drag` moves, stretches and draws blocks, `editor` is the popover that changes one.
use std::{cell::Cell, rc::Rc, time::Duration};

use client::now_ms;
use domain::{Day, clock_text, day_clock_text, total_text};
use gpui_kit::{
    AnyElement, App, BorderStyle, Bounds, BoxShadow, Corners, Div, Edges, FocusHandle, FontWeight,
    KeyDownEvent, MouseButton, MouseDownEvent, PaintQuad, Pixels, Rgba, Role, ScrollEvent,
    ScrollHandle, SharedString, Stateful, Task, Window, canvas, component::tooltip::Tooltip, div,
    point, prelude::*, relative, size, transparent_black,
};

use super::{
    Open, Screen, arrow, card,
    grid::sum_text,
    sheet::{Block, Sheet, place_in},
    weekday,
};
use crate::{
    icons::Icon,
    motion,
    scale::{design, px},
    theme,
    ui::{self, tokens},
    views::{
        ColumnLeft, ColumnRight, MoveDown, MoveLeft, MoveRight, MoveUp, NextIssue, PreviousIssue,
        Workspace,
        planning::{date_text, minute_of_day, today},
    },
};

mod drag;
mod editor;

pub(super) use drag::archive_op;
use drag::{Grab, Slot};

/// Pixels a minute takes: 72 for an hour.
const MINUTE: f32 = 1.2;
const DAY_HEIGHT: f32 = 1440. * MINUTE;
/// The hours' column.
const GUTTER: f32 = 80.;
/// The narrowest a day stays readable; fewer days show where seven would be narrower.
const DAY_WIDTH: f32 = 124.;
/// The calendar opens with this minute at its top: half an hour before eight.
const MORNING: u16 = 450;
/// A shorter entry still draws this many minutes, enough for a line of text.
const SHORTEST: u16 = 15;
/// A block narrower than this keeps its title on one line and drops the project's name; one
/// narrower than `SLIM` keeps no picture either.
const NARROW: f32 = 92.;
const SLIM: f32 = 44.;
/// The space between today's dots.
const DOTS: f32 = 6.;

pub(super) struct Calendar {
    scroll: ScrollHandle,
    /// Where the shown days were drawn, from midnight to midnight, and how wide the card is.
    body: Rc<Cell<Bounds<Pixels>>>,
    width: Rc<Cell<Pixels>>,
    /// The first day shown when not all fit, 0 for Monday; until picked, today is the last one.
    first: Option<usize>,
    /// Earlier days, later days.
    steps: [FocusHandle; 2],
    held: Option<drag::Held>,
    /// The week whose working hours were scrolled to.
    opened: Option<Day>,
    editor: editor::Editor,
    /// Redraws as each minute turns, for the time now.
    _clock: Task<()>,
}

impl Calendar {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let clock = cx.spawn(async move |this, cx| {
            loop {
                let left = 60_000 - now_ms().rem_euclid(60_000);
                // A little past the turn, so an early wake never redraws the old minute.
                let wait = Duration::from_millis(u64::try_from(left + 20).unwrap_or(1));
                cx.background_executor().timer(wait).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        Self {
            scroll: ScrollHandle::new(),
            body: Rc::default(),
            width: Rc::default(),
            first: None,
            steps: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            held: None,
            opened: None,
            editor: editor::Editor::new(window, cx),
            _clock: clock,
        }
    }

    /// Lets go of what is held, and opens at the working hours next time.
    pub(super) fn leave(&mut self) {
        self.held = None;
        self.opened = None;
        self.first = None;
    }

    /// Follows `sheet`: a week shown for the first time opens at its working hours, or at now.
    pub(super) fn sync(&mut self, sheet: &Sheet, window: &Window) {
        let gone = |held: &drag::Held| {
            held.id
                .is_some_and(|id| sheet.blocks.iter().all(|block| block.id != id))
        };
        if self.held.as_ref().is_some_and(gone) || sheet.locked() {
            self.held = None;
        }
        if self.opened == Some(sheet.monday) {
            return;
        }
        self.opened = Some(sheet.monday);
        let first = sheet.blocks.iter().filter_map(|block| block.start).min();
        let top = first.map_or(MORNING, |at| at.saturating_sub(30).min(MORNING));
        let now = now_on(sheet).unwrap_or(0);
        // Late in the day, the morning gives way to what leaves an hour under now.
        let top = y(top).max(y(now + 60) - tall(window));
        self.scroll.set_offset(point(px(0.), px(-top)));
    }

    /// Scrolls the hours, then `page` they are on, just enough to show the minutes from `start` to
    /// `end`.
    fn reveal(&self, start: u16, end: u16, page: &ScrollHandle) {
        let shown = design(self.scroll.bounds().size.height);
        let at = -design(self.scroll.offset().y);
        let (top, bottom) = (
            f32::from(start).mul_add(MINUTE, -12.),
            f32::from(end).mul_add(MINUTE, 12.),
        );
        let to = at.max(bottom - shown).min(top).max(0.);
        self.scroll.set_offset(point(px(0.), px(-to)));
        let (hours, seen, was) = (self.scroll.bounds(), page.bounds(), page.offset());
        let (top, bottom) = (hours.top() + px(top - to), hours.top() + px(bottom - to));
        let by = if top < seen.top() {
            seen.top() - top
        } else {
            (seen.bottom() - bottom).min(Pixels::ZERO)
        };
        page.set_offset(point(was.x, was.y + by));
    }

    /// The days shown: how many fit, and the first.
    fn days(&self, monday: Day) -> std::ops::Range<usize> {
        let width = design(self.width.get());
        let fit = (1_u8..=7)
            .rev()
            .find(|days| f32::from(*days).mul_add(DAY_WIDTH, GUTTER) <= width)
            // Before the first draw nothing is measured yet.
            .unwrap_or(if width > 0. { 1 } else { 7 });
        let fit = usize::from(fit);
        let today = place_in(monday, today());
        let first = self
            .first
            .unwrap_or_else(|| today.map_or(0, |today| (today + 1).saturating_sub(fit)))
            .min(7 - fit);
        first..first + fit
    }

    /// How wide each shown day is.
    fn column(&self, monday: Day) -> f32 {
        let days = u8::try_from(self.days(monday).len()).unwrap_or(7);
        ((design(self.width.get()) - GUTTER) / f32::from(days)).max(DAY_WIDTH)
    }
}

/// The minute it is, when `sheet` is this week's.
fn now_on(sheet: &Sheet) -> Option<u16> {
    place_in(sheet.monday, sheet.today)?;
    minute_of_day(now_ms())
}

/// What a block stands on: its task's colour, taken most of the way to the card's.
fn soft(colour: Rgba, p: &theme::Palette) -> Rgba {
    let page = tokens::page(p.mode);
    let share = match p.mode {
        theme::Mode::Light => 0.13,
        theme::Mode::Dark => 0.2,
    };
    motion::lerp_color(page.card, colour, share)
}

/// How much of the hours shows at once.
fn tall(window: &Window) -> f32 {
    (design(window.viewport_size().height) - 250.).clamp(360., 760.)
}

fn y(minute: u16) -> f32 {
    f32::from(minute) * MINUTE
}

/// Where each of `spans` (start and end minutes, by start) stands when some overlap: its lane, and
/// how many lanes it shares the day's width with.
fn lanes(spans: &[(u16, u16)]) -> Vec<(u8, u8)> {
    let mut placed: Vec<(u8, u8)> = Vec::with_capacity(spans.len());
    // The run of entries that touch each other, and when each of its lanes is free again.
    let (mut run, mut free): (usize, Vec<u16>) = (0, Vec::new());
    for (at, (start, end)) in spans.iter().enumerate() {
        if free.iter().all(|until| until <= start) {
            free.clear();
            run = at;
        }
        let lane = free.iter().position(|until| until <= start);
        let lane = lane.unwrap_or(free.len());
        if lane == free.len() {
            free.push(*end);
        } else {
            free[lane] = *end;
        }
        placed.push((u8::try_from(lane).unwrap_or(u8::MAX), 1));
        let of = u8::try_from(free.len()).unwrap_or(u8::MAX);
        for one in &mut placed[run..] {
            one.1 = of;
        }
    }
    placed
}

/// What the parts of the calendar are drawn from.
struct Scene<'a> {
    sheet: &'a Sheet,
    screen: &'a Screen,
    p: &'a theme::Palette,
    page: tokens::PageColors,
    days: std::ops::Range<usize>,
    /// How wide each of them is.
    column: f32,
    /// Whether time may change here.
    open: bool,
}

impl Scene<'_> {
    /// `block` as it is, or where it is being dragged.
    fn shown(&self, block: &Block) -> Block {
        let mut block = block.clone();
        if let Some(to) = self.dragged(&block) {
            (block.day, block.start, block.minutes) = (to.day, Some(to.start), to.minutes);
        }
        block
    }

    fn dragged(&self, block: &Block) -> Option<Slot> {
        let held = self.screen.calendar.held.as_ref()?;
        held.to.filter(|_| held.id == Some(block.id))
    }
}

/// The Calendar tab's card.
pub(super) fn render(
    sheet: &Sheet,
    screen: &Screen,
    window: &Window,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let calendar = &screen.calendar;
    let scene = Scene {
        sheet,
        screen,
        p,
        page,
        column: calendar.column(sheet.monday),
        days: calendar.days(sheet.monday),
        open: !sheet.locked(),
    };
    let columns: Vec<_> = scene
        .days
        .clone()
        .map(|at| day_column(at, &scene, cx))
        .collect();
    let body = calendar.body.clone();
    let hours = div()
        .relative()
        .h(px(DAY_HEIGHT))
        .children((1..24).map(|hour| {
            div()
                .absolute()
                .left(px(GUTTER - 8.))
                .right_0()
                .top(px(y(hour * 60)))
                .h(px(1.))
                .bg(page.line)
        }))
        .child(hour_labels(&scene))
        .children(now_on(sheet).map(|now| now_line(now, &page)))
        .child(
            div()
                .absolute()
                .left(px(GUTTER))
                .right_0()
                .top_0()
                .h_full()
                .flex()
                .child(
                    canvas(move |bounds, _, _| body.set(bounds), |_, (), _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .children(columns),
        );
    let scroll = calendar.scroll.clone();
    card("sheet-calendar", "Calendar", &page)
        .relative()
        .overflow_hidden()
        .font_features(theme::tabular())
        .child(heads(&scene, cx))
        .children(any_time(&scene, cx))
        .child(
            div()
                .relative()
                .child(
                    div()
                        .id("sheet-calendar-scroll")
                        .debug_selector(|| "sheet-calendar-scroll".to_owned())
                        .h(px(tall(window)))
                        .overflow_y_scroll()
                        .track_scroll(&calendar.scroll)
                        // The page behind takes the wheel only once the hours are at their end.
                        .on_scroll(move |_: &ScrollEvent, _, cx| {
                            let (at, last) = (scroll.offset().y, scroll.max_offset().y);
                            if at < Pixels::ZERO && at > -last {
                                cx.stop_propagation();
                            }
                        })
                        .child(hours),
                )
                .children(drag::shield(calendar)),
        )
        .child(drag::follow(calendar, cx))
}

fn hour_labels(scene: &Scene<'_>) -> Div {
    let now = now_on(scene.sheet);
    // The time now stands over the hour it is close to.
    let clear = |minute: u16| now.is_none_or(|now| now.abs_diff(minute) > 15);
    let labels = (1..24)
        .map(|hour| hour * 60)
        .filter(|minute| clear(*minute))
        .map(|minute| {
            div()
                .absolute()
                .right(px(14.))
                .top(px(y(minute) - 8.))
                .h(px(16.))
                .flex()
                .items_center()
                .whitespace_nowrap()
                .child(day_clock_text(minute))
        });
    div()
        .absolute()
        .left_0()
        .top_0()
        .w(px(GUTTER))
        .h_full()
        .text_size(px(11.5))
        .text_color(scene.page.mu)
        .children(labels)
}

/// The time now: a pill among the hours and a line across every day, under the entries.
fn now_line(now: u16, page: &tokens::PageColors) -> Stateful<Div> {
    let text = day_clock_text(now);
    div()
        .id("sheet-now")
        .debug_selector(|| "sheet-now".to_owned())
        .role(Role::Label)
        .aria_label(format!("Now, {text}"))
        .absolute()
        .left(px(6.))
        .right_0()
        .top(px(y(now) - 11.))
        .h(px(22.))
        .flex()
        .items_center()
        .child(
            div()
                .flex_none()
                .h_full()
                .px(px(7.))
                .rounded(px(6.))
                .bg(page.acc_fill)
                .text_color(tokens::WHITE)
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .flex()
                .items_center()
                .whitespace_nowrap()
                .child(text),
        )
        .child(div().flex_1().h(px(1.5)).bg(page.acc))
}

/// The days' names, which stay over the hours, with the arrows to the days that do not fit.
fn heads(scene: &Scene<'_>, cx: &mut Context<Workspace>) -> Div {
    let days = &scene.days;
    let fit = days.len();
    let step = |name, label, glyph, at: usize, to: Option<usize>| {
        let focus = &scene.screen.calendar.steps[at];
        arrow(name, label, glyph, to.is_some(), focus, scene.p)
            .size(px(30.))
            .when_some(to, |button, to| {
                button.on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(screen) = &mut this.timesheet {
                        screen.calendar.first = Some(to);
                        cx.notify();
                    }
                }))
            })
    };
    let steps = (fit < 7).then(|| {
        let earlier = (days.start > 0).then(|| days.start.saturating_sub(fit));
        let later = (days.end < 7).then(|| (days.start + fit).min(7 - fit));
        [
            step(
                "sheet-days-earlier",
                "Earlier days",
                Icon::Previous,
                0,
                earlier,
            ),
            step("sheet-days-later", "Later days", Icon::Chevron, 1, later),
        ]
    });
    div()
        .flex()
        .border_b_1()
        .border_color(scene.page.b1)
        .child(
            div()
                .w(px(GUTTER))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .children(steps.into_iter().flatten()),
        )
        .children(days.clone().map(|at| day_head(at, scene)))
}

/// A day's name, date and total; today's date stands on the accent.
fn day_head(at: usize, scene: &Scene<'_>) -> Stateful<Div> {
    let (sheet, page) = (scene.sheet, &scene.page);
    let day = sheet.day(at);
    let today = day == sheet.today;
    let total = sheet.week.days[at];
    let label = format!(
        "{}, {}{}, {} logged",
        weekday(at),
        date_text(day, day),
        if today { ", today" } else { "" },
        total_text(total)
    );
    div()
        .id(("sheet-day-head", at))
        .debug_selector(move || format!("sheet-day-head-{at}"))
        .role(Role::Heading)
        .aria_label(label)
        .flex_1()
        .min_w_0()
        .h(px(52.))
        .px(px(9.))
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(13.))
        .child(
            div()
                .text_color(if today { page.acc_tx } else { page.mu })
                .font_weight(FontWeight::MEDIUM)
                .child(super::short_weekday(at)),
        )
        .child(
            div()
                .min_w(px(24.))
                .h(px(24.))
                .px(px(5.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .font_weight(FontWeight::SEMIBOLD)
                .map(|date| {
                    if today {
                        date.bg(page.acc_fill).text_color(tokens::WHITE)
                    } else {
                        date.text_color(page.tx)
                    }
                })
                .child(day.ymd().2.to_string()),
        )
        .child(div().flex_1())
        .child(
            div()
                .text_size(px(12.5))
                .text_color(if total > 0 { page.tx3 } else { page.mu })
                .child(sum_text(total)),
        )
}

/// The week's entries nobody gave a start, over the hours of their day.
fn any_time(scene: &Scene<'_>, cx: &mut Context<Workspace>) -> Option<Stateful<Div>> {
    let page = &scene.page;
    let loose: Vec<Block> = scene
        .sheet
        .blocks
        .iter()
        .map(|block| scene.shown(block))
        .filter(|block| block.start.is_none() && scene.days.contains(&block.day))
        .collect();
    // While its last entry is dragged out, the strip keeps its place under the pointer.
    let leaving = scene.screen.calendar.held.as_ref();
    if loose.is_empty() && !leaving.is_some_and(drag::Held::was_loose) {
        return None;
    }
    let columns: Vec<_> = scene
        .days
        .clone()
        .map(|at| {
            let chips: Vec<_> = loose
                .iter()
                .filter(|block| block.day == at)
                .map(|block| chip(block, scene, cx))
                .collect();
            div()
                .flex_1()
                .min_w_0()
                .px(px(3.))
                .flex()
                .flex_col()
                .gap(px(3.))
                .children(chips)
        })
        .collect();
    let strip = div()
        .id("sheet-any-time")
        .debug_selector(|| "sheet-any-time".to_owned())
        .role(Role::Group)
        .aria_label("Any time: entries without a start")
        .flex()
        .py(px(6.))
        .min_h(px(38.))
        .max_h(px(122.))
        .overflow_y_scroll()
        .border_b_1()
        .border_color(page.b1)
        .bg(page.soft)
        .child(
            div()
                .w(px(GUTTER))
                .flex_none()
                .pr(px(14.))
                .pt(px(5.))
                .flex()
                .justify_end()
                .text_size(px(11.5))
                .text_color(page.mu)
                .child("Any time"),
        )
        .children(columns);
    Some(strip)
}

/// An entry without a start: one line, dragged into the hours to give it one.
fn chip(block: &Block, scene: &Scene<'_>, cx: &mut Context<Workspace>) -> Div {
    let page = &scene.page;
    let length = total_text(block.minutes.into());
    let label = format!(
        "{}, {} any time, {length}, {}",
        block.title,
        weekday(block.day),
        block.project
    );
    let face = div()
        .id(SharedString::from(format!("sheet-entry-{}", block.id)))
        .role(Role::Button)
        .aria_label(label)
        .h(px(25.))
        .w_full()
        .px(px(8.))
        .rounded(px(7.))
        .border_1()
        .border_color(transparent_black())
        .bg(soft(block.colour, scene.p))
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .text_color(page.tx)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(block.title.clone()),
        )
        .child(
            div()
                .flex_none()
                .text_color(page.tx3)
                .child(clock_text(block.minutes.into())),
        );
    let selector = format!("sheet-loose-{}-{}", block.day, block.minutes);
    div()
        .debug_selector(move || selector)
        .relative()
        .child(grip(face, block, scene, cx))
        .children(editor::popover(block, 25., scene, cx))
}

/// Everything an entry's box answers to: the pointer that drags or opens it, and the keys.
fn grip(
    face: Stateful<Div>,
    block: &Block,
    scene: &Scene<'_>,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let id = block.id;
    let Some(focus) = scene.screen.entries.get(&id).filter(|_| scene.open) else {
        return face;
    };
    let shadow = ui::hovered(scene.p);
    let grab = if block.running {
        Grab::Press
    } else {
        Grab::Move
    };
    let open = scene.screen.menu.is_open(Open::Entry(id));
    face.track_focus(focus)
        .aria_expanded(open)
        .cursor_pointer()
        .hover(move |face| face.shadow(shadow))
        .focus_visible(|face| face.border_color(tokens::FOCUS_RING))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.hold_entry(id, grab, event.position, window, cx);
            }),
        )
        // The pointer's click is told from a drag as the button goes up.
        .on_click(cx.listener(move |this, event, window, cx| {
            if matches!(event, gpui_kit::ClickEvent::Keyboard(_)) {
                this.open_entry_editor(id, window, cx);
            }
        }))
        .on_action(cx.listener(move |this, _: &NextIssue, window, cx| {
            this.step_entry(id, 1, 0, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &PreviousIssue, window, cx| {
            this.step_entry(id, -1, 0, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &ColumnLeft, window, cx| {
            this.step_entry(id, 0, -1, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &ColumnRight, window, cx| {
            this.step_entry(id, 0, 1, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &MoveUp, _, cx| this.nudge(id, 0, -1, cx)))
        .on_action(cx.listener(move |this, _: &MoveDown, _, cx| this.nudge(id, 0, 1, cx)))
        .on_action(cx.listener(move |this, _: &MoveLeft, _, cx| this.nudge(id, -1, 0, cx)))
        .on_action(cx.listener(move |this, _: &MoveRight, _, cx| this.nudge(id, 1, 0, cx)))
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
            let key = &event.keystroke;
            let by = match key.key.as_str() {
                "up" => -1,
                "down" => 1,
                _ => return,
            };
            if key.modifiers.shift && key.modifiers.number_of_modifiers() == 1 {
                cx.stop_propagation();
                this.stretch(id, by, cx);
            }
        }))
}

/// A day: its entries, and a press on the hours between them to log time there.
fn day_column(at: usize, scene: &Scene<'_>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let calendar = &scene.screen.calendar;
    let today = scene.sheet.day(at) == scene.sheet.today;
    let (dragged, blocks): (Vec<Block>, Vec<Block>) = scene
        .sheet
        .blocks
        .iter()
        .map(|block| scene.shown(block))
        .filter(|block| block.day == at && block.start.is_some())
        .partition(|block| scene.dragged(block).is_some());
    let spans: Vec<(u16, u16)> = blocks
        .iter()
        .filter_map(|block| {
            let start = block.start?;
            Some((start, start + block.minutes.max(SHORTEST)))
        })
        .collect();
    let mut faces: Vec<AnyElement> = blocks
        .iter()
        .zip(lanes(&spans))
        .map(|(block, lane)| entry(block, lane, scene, cx))
        .collect();
    faces.extend(dragged.iter().map(|block| entry(block, (0, 1), scene, cx)));
    let drawn = calendar
        .drawn(scene.screen.menu.is_open(Open::New))
        .filter(|slot| slot.day == at)
        .map(|slot| draft(slot, scene, cx));
    let dot = scene.page.b4;
    div()
        .id(("sheet-day", at))
        .debug_selector(move || format!("sheet-day-{at}"))
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .when(today, |column| column.child(dots(dot)))
        .when(scene.open, |column| {
            column.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.hold_hours(event.position, window, cx);
                }),
            )
        })
        .children(faces)
        .children(drawn)
}

/// Today's faint texture, painted only where it shows.
fn dots(ink: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window: &mut Window, _: &mut App| {
            let shown = window.content_mask().bounds.intersect(&bounds);
            let (gap, dot) = (px(DOTS), size(px(1.), px(1.)));
            let mut y = bounds.top() + gap * ((shown.top() - bounds.top()) / gap).floor();
            while y < shown.bottom() {
                let mut x = bounds.left() + gap / 2.;
                while x < bounds.right() {
                    window.paint_quad(PaintQuad {
                        bounds: Bounds::new(point(x, y), dot),
                        corner_radii: Corners::default(),
                        background: ink.into(),
                        border_widths: Edges::default(),
                        border_color: transparent_black(),
                        border_style: BorderStyle::default(),
                    });
                    x += gap;
                }
                y += gap;
            }
        },
    )
    .absolute()
    .inset_0()
}

/// Where a block of `minutes` from `start` stands in its day's column.
fn placed(start: u16, minutes: u16, (lane, of): (u8, u8)) -> (Div, f32) {
    // A timer that ran past midnight ends with its day here.
    let minutes = minutes.max(SHORTEST).min(1440 - start.min(1440 - SHORTEST));
    let height = f32::from(minutes).mul_add(MINUTE, -2.);
    let share = 1. / f32::from(of);
    let place = div()
        .absolute()
        .left(relative(f32::from(lane) * share))
        .w(relative(share))
        .px(px(2.))
        .top(px(y(start) + 1.))
        .h(px(height));
    (place, height)
}

/// "09:00 AM – 10:30 AM", or since when the timer runs.
fn times(block: &Block) -> String {
    match block.start {
        Some(start) if block.running => format!("{} – now", day_clock_text(start)),
        Some(start) => Slot {
            day: block.day,
            start,
            minutes: block.minutes,
        }
        .times(),
        None => "Any time".to_owned(),
    }
}

/// A block's title: on two lines where there is room.
fn title_line(block: &Block, tall: f32, wide: f32, page: &tokens::PageColors) -> Div {
    div()
        .w_full()
        .map(|title| {
            // A quarter of an hour is just tall enough for smaller words.
            if tall < 20. {
                title.text_size(px(11.)).line_height(px(13.))
            } else {
                title.text_size(px(12.5)).line_height(px(16.))
            }
        })
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .map(|title| {
            if tall > 84. && wide >= NARROW {
                title.line_clamp(2).text_ellipsis()
            } else {
                title.truncate()
            }
        })
        .child(block.title.clone())
}

/// Whose time a block is, and its project's name.
fn foot(block: &Block, wide: f32, scene: &Scene<'_>) -> Div {
    let (name, slot) = &scene.sheet.me;
    let (fill, ink) = tokens::avatar(*slot, scene.p.mode);
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            ui::avatar(name, 20., false, scene.p)
                .bg(fill)
                .text_color(ink)
                .text_size(px(8.5)),
        )
        .when(wide >= NARROW, |foot| {
            foot.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.5))
                    .text_color(scene.page.tx3)
                    .child(block.project.clone()),
            )
        })
}

/// One entry on its hours. What it says shrinks with it, down to its title on one line.
fn entry(
    block: &Block,
    lane: (u8, u8),
    scene: &Scene<'_>,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = &scene.page;
    let (id, start) = (block.id, block.start.unwrap_or(0));
    let (place, tall) = placed(start, block.minutes, lane);
    let wide = scene.column / f32::from(lane.1);
    let held = scene.dragged(block).is_some();
    let lit = held || block.running || scene.screen.menu.is_open(Open::Entry(id));
    let when = times(block);
    let timer = if block.running { ", timer running" } else { "" };
    let label = format!(
        "{}, {} {when}{timer}, {}",
        block.title,
        weekday(block.day),
        block.project
    );
    let title = title_line(block, tall, wide, page);
    let foot = (tall > 60. && wide >= SLIM).then(|| foot(block, wide, scene));
    let group = SharedString::from(format!("sheet-block-{id}"));
    let face = div()
        .id(SharedString::from(format!("sheet-entry-{id}")))
        .role(Role::Button)
        .aria_label(label)
        .size_full()
        .px(px(if wide < NARROW { 4. } else { 8. }))
        .map(|face| {
            if tall > 44. {
                face.py(px(6.))
            } else {
                face.justify_center()
            }
        })
        .rounded(px(if tall > 30. { 8. } else { 5. }))
        .overflow_hidden()
        .border(px(1.5))
        .border_color(if lit {
            page.acc.into()
        } else {
            transparent_black()
        })
        .bg(soft(block.colour, scene.p))
        .when(held, |face| face.shadow(ui::lifted(scene.p)))
        .flex()
        .flex_col()
        .child(title)
        .when(tall > 32., |face| {
            face.child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(11.5))
                    .line_height(px(15.))
                    .text_color(page.tx3)
                    .child(when.clone()),
            )
        })
        .when_some(foot, |face, foot| face.child(div().flex_1()).child(foot))
        .when((tall <= 32. || wide < NARROW) && !held, |face| {
            let says = SharedString::from(format!("{} · {when}", block.title));
            face.tooltip(move |window, cx| Tooltip::new(says.clone()).build(window, cx))
        });
    let selector = format!("sheet-entry-{}-{start}", block.day);
    place
        .debug_selector(move || selector)
        .group(group.clone())
        .child(grip(face, block, scene, cx))
        .when(scene.open && !block.running, |place| {
            place.child(edge(block, tall, group, page, cx))
        })
        .when(held, |place| {
            place.child(live_label(start, &when, block.minutes, page))
        })
        .children(editor::popover(block, tall, scene, cx))
        .into_any_element()
}

/// The lower edge of an entry, dragged to change its length.
fn edge(
    block: &Block,
    tall: f32,
    group: SharedString,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let id = block.id;
    let selector = format!("sheet-edge-{}-{}", block.day, block.start.unwrap_or(0));
    div()
        .id(SharedString::from(format!("sheet-edge-{id}")))
        .debug_selector(move || selector)
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(if tall > 30. { 8. } else { 5. }))
        .cursor_ns_resize()
        .flex()
        .justify_center()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.hold_entry(id, Grab::Stretch, event.position, window, cx);
            }),
        )
        .child(
            div()
                .w(px(22.))
                .h(px(3.))
                .rounded_full()
                .bg(page.mu2)
                .opacity(0.)
                .group_hover(group, |bar| bar.opacity(0.8)),
        )
}

/// What letting go would make of a dragged entry, over it; under it at the top of the day.
fn live_label(start: u16, when: &str, minutes: u16, page: &tokens::PageColors) -> Stateful<Div> {
    let text = format!("{when} · {}", total_text(minutes.into()));
    div()
        .id("sheet-drag-label")
        .debug_selector(|| "sheet-drag-label".to_owned())
        .role(Role::Label)
        .aria_label(text.clone())
        .absolute()
        .left(px(2.))
        .map(|label| {
            if start < 30 {
                label.bottom(px(-28.))
            } else {
                label.top(px(-28.))
            }
        })
        .h(px(24.))
        .px(px(8.))
        .rounded(px(7.))
        .bg(page.pri)
        .text_color(page.onpri)
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .shadow(vec![
            BoxShadow::new(px(0.), px(4.), page.sh_h.into()).blur_radius(px(12.)),
        ])
        .flex()
        .items_center()
        .whitespace_nowrap()
        .child(text)
}

/// The hours being drawn for a new entry, and the popover that logs it.
fn draft(slot: Slot, scene: &Scene<'_>, cx: &mut Context<Workspace>) -> AnyElement {
    let page = &scene.page;
    let (place, tall) = placed(slot.start, slot.minutes, (0, 1));
    let holding = scene.screen.calendar.held.is_some();
    let times = slot.times();
    place
        .debug_selector(|| "sheet-draft".to_owned())
        .child(
            div()
                .size_full()
                .px(px(8.))
                .when(tall > 44., |face| face.py(px(6.)))
                .rounded(px(if tall > 30. { 8. } else { 5. }))
                .overflow_hidden()
                .border(px(1.5))
                .border_color(page.acc)
                .bg(motion::lerp_color(page.card, page.acc, 0.1))
                .text_size(px(12.5))
                .line_height(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(div().truncate().child("New entry"))
                .when(tall > 32., |face| {
                    face.child(
                        div()
                            .truncate()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(page.tx3)
                            .child(times.clone()),
                    )
                }),
        )
        .when(holding, |place| {
            place.child(live_label(slot.start, &times, slot.minutes, page))
        })
        .children(editor::draft_popover(slot, tall, scene, cx))
        .into_any_element()
}

#[cfg(test)]
mod tests;
