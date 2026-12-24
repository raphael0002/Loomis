//! Dragging on the calendar: an entry to another time or day, its lower edge to another length, or
//! empty hours to log time there. Nothing is saved until the button goes up. The keys do the same
//! to the entry they are on.
use std::time::Duration;

use domain::{
    Day, TimeEntryId, day_clock_text, duration_text, snapped_length, snapped_start, swept,
    total_text,
};
use gpui_kit::{
    DispatchPhase, Div, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point, Task, Window,
    canvas, div, point, prelude::*,
};
use protocol::{Op, Set};

use super::{
    super::{Open, Tab, sheet::day_at, weekday},
    Calendar, MINUTE, SHORTEST,
};
use crate::{
    icons::Icon,
    scale::{design, px},
    views::{
        Workspace,
        confirm::{self, Question},
        planning::ms_at,
    },
};

/// How far the pointer goes before a press is a drag.
const THRESHOLD: f32 = 4.;
/// The hours scroll by `PULL` px every `TICK` while something is held this near their edges.
const EDGE: f32 = 32.;
const PULL: f32 = 8.;
const TICK: Duration = Duration::from_millis(16);
/// Minutes a press on empty hours asks for.
const NEW: u16 = 60;
/// When an entry without a start is given one by the keys: 9:00.
const WORK_START: u16 = 540;

/// A day (0 for Monday), a start in minutes after midnight, and a length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) struct Slot {
    pub(in super::super) day: usize,
    pub(in super::super) start: u16,
    pub(in super::super) minutes: u16,
}

impl Slot {
    /// "09:00 AM – 10:30 AM".
    pub(super) fn times(self) -> String {
        let end = self.start.saturating_add(self.minutes);
        format!("{} – {}", day_clock_text(self.start), day_clock_text(end))
    }
}

/// What a press took hold of.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Grab {
    /// An entry that stays where it is: the running timer. The press only opens it.
    Press,
    Move,
    /// Its lower edge.
    Stretch,
    /// Empty hours.
    Draw,
}

pub(super) struct Held {
    grab: Grab,
    pub(super) id: Option<TimeEntryId>,
    /// Where it was pressed: in the window, and in minutes after midnight.
    from: Point<Pixels>,
    at: i32,
    /// The entry as it was: its day, its start if it has one, its length.
    day: usize,
    start: Option<u16>,
    minutes: u16,
    /// Where letting go would leave it, once it is a drag.
    pub(super) to: Option<Slot>,
    started: bool,
    /// The press closed a popover, which is all it is for unless it becomes a drag.
    spent: bool,
    pointer: Point<Pixels>,
    _pull: Task<()>,
}

impl Held {
    /// Whether it is an entry from the strip of those without a start.
    pub(super) fn was_loose(&self) -> bool {
        self.id.is_some() && self.start.is_none()
    }
}

impl Calendar {
    /// The hours being drawn, or those a new entry's popover is `open` for.
    pub(super) fn drawn(&self, open: bool) -> Option<Slot> {
        match &self.held {
            Some(held) if held.grab == Grab::Draw => held.to,
            _ => self.editor.slot.filter(|_| open),
        }
    }

    /// The day and the minute at a point of the window, held inside the days shown.
    fn spot(&self, at: Point<Pixels>, first: usize, days: usize) -> (usize, i32) {
        let body = self.body.get();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a window is a few thousand pixels at most"
        )]
        let minute = (design(at.y - body.top()) / MINUTE).round() as i32;
        let column = (1..days)
            .take_while(|n| {
                let share = f32::from(u8::try_from(*n).unwrap_or(0))
                    / f32::from(u8::try_from(days).unwrap_or(1));
                at.x >= body.left() + body.size.width * share
            })
            .count();
        (first + column, minute)
    }
}

impl Workspace {
    /// A press on an entry.
    pub(super) fn hold_entry(
        &mut self,
        id: TimeEntryId,
        grab: Grab,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let block = self.entry_block(id);
        if let Some(screen) = &self.timesheet
            && let Some(focus) = screen.entries.get(&id)
        {
            focus.focus(window, cx);
        }
        if let Some(block) = block {
            self.hold(
                grab,
                Some(id),
                at,
                (block.day, block.start, block.minutes),
                cx,
            );
        }
    }

    /// A press on empty hours.
    pub(super) fn hold_hours(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(screen) = &self.timesheet {
            screen.focus.focus(window, cx);
        }
        self.hold(Grab::Draw, None, at, (0, None, 0), cx);
    }

    fn hold(
        &mut self,
        grab: Grab,
        id: Option<TimeEntryId>,
        from: Point<Pixels>,
        (day, start, minutes): (usize, Option<u16>, u16),
        cx: &mut Context<Self>,
    ) {
        let pull = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, Self::pull_hours).is_err() {
                    return;
                }
            }
        });
        let Some((first, days)) = self.shown_days() else {
            return;
        };
        if let Some(screen) = &mut self.timesheet {
            // Pressing an entry while another's popover is open moves on to it.
            let spent = screen
                .menu
                .closed_by(from)
                .is_some_and(|kind| id.is_none_or(|id| kind == Open::Entry(id)));
            let (pressed, at) = screen.calendar.spot(from, first, days);
            screen.calendar.held = Some(Held {
                grab,
                id,
                from,
                at,
                day: if id.is_some() { day } else { pressed },
                start,
                minutes,
                to: None,
                started: false,
                spent,
                pointer: from,
                _pull: pull,
            });
            cx.notify();
        }
    }

    /// The first day shown, and how many are.
    fn shown_days(&self) -> Option<(usize, usize)> {
        let screen = self.timesheet.as_ref()?;
        let days = screen.calendar.days(screen.monday);
        Some((days.start, days.len()))
    }

    /// The entry `id` as the calendar shows it.
    pub(super) fn entry_block(&self, id: TimeEntryId) -> Option<super::super::sheet::Block> {
        let monday = self.timesheet.as_ref()?.monday;
        let sheet = self.sheet(monday, &[]);
        sheet.blocks.into_iter().find(|block| block.id == id)
    }

    /// Scrolls the hours while what is held stays near their top or bottom.
    fn pull_hours(&mut self, cx: &mut Context<Self>) {
        let Some(screen) = &self.timesheet else {
            return;
        };
        let calendar = &screen.calendar;
        let Some(held) = calendar.held.as_ref().filter(|held| held.started) else {
            return;
        };
        let (shown, at) = (calendar.scroll.bounds(), held.pointer);
        // An entry on its way out of the strip above is not asking for earlier hours.
        let by = if at.y > shown.bottom() - px(EDGE) {
            -PULL
        } else if at.y < shown.top() + px(EDGE) && !(held.was_loose() && held.to.is_none()) {
            PULL
        } else {
            return;
        };
        let was = calendar.scroll.offset();
        let last = calendar.scroll.max_offset().y;
        let to = (was.y + px(by)).clamp(-last, Pixels::ZERO);
        if to == was.y {
            return;
        }
        calendar.scroll.set_offset(point(was.x, to));
        // The days move under a pointer that stays still.
        let mut body = calendar.body.get();
        body.origin.y += to - was.y;
        calendar.body.set(body);
        self.drag_entry(at, cx);
        cx.notify();
    }

    fn drag_entry(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((first, days)) = self.shown_days() else {
            return;
        };
        let Some(calendar) = self.timesheet.as_mut().map(|s| &mut s.calendar) else {
            return;
        };
        let (day, minute) = calendar.spot(at, first, days);
        let over_hours = at.y >= calendar.scroll.bounds().top();
        let Some(held) = &mut calendar.held else {
            return;
        };
        held.pointer = at;
        let (x, y) = (design(at.x - held.from.x), design(at.y - held.from.y));
        held.started |= x.hypot(y) >= THRESHOLD && held.grab != Grab::Press;
        if !held.started {
            return;
        }
        let to = match (held.grab, held.start) {
            (Grab::Press, _) | (Grab::Stretch, None) => None,
            (Grab::Move, Some(start)) => Some(Slot {
                day,
                start: snapped_start(i32::from(start) + minute - held.at, held.minutes),
                minutes: held.minutes,
            }),
            // Out of the strip, it hangs from the pointer once it is over the hours.
            (Grab::Move, None) => over_hours.then(|| Slot {
                day,
                start: snapped_start(minute, held.minutes),
                minutes: held.minutes,
            }),
            (Grab::Stretch, Some(start)) => Some(Slot {
                day: held.day,
                start,
                minutes: snapped_length(
                    start,
                    i32::from(start) + i32::from(held.minutes) + minute - held.at,
                ),
            }),
            (Grab::Draw, _) => {
                let (start, minutes) = swept(held.at, minute);
                Some(Slot {
                    day: held.day,
                    start,
                    minutes,
                })
            }
        };
        if held.to != to {
            held.to = to;
            cx.notify();
        }
    }

    fn entry_dragged(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let holding = self.timesheet.as_mut().map(|s| &mut s.calendar.held);
        let Some(held) = holding.filter(|held| held.is_some()) else {
            return;
        };
        // The button went up where the window could not see it.
        if event.pressed_button != Some(MouseButton::Left) {
            *held = None;
            return cx.notify();
        }
        self.drag_entry(event.position, cx);
    }

    /// The button goes up: saves what was dragged. A press that moved nothing opens the entry, or
    /// a new one on those hours.
    fn drop_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.timesheet.as_mut().and_then(|s| s.calendar.held.take());
        let Some(held) = held else {
            return;
        };
        cx.notify();
        if held.spent && !held.started {
            return;
        }
        match (held.id, held.to) {
            (Some(id), Some(to)) => self.place_entry(id, to, cx),
            (Some(id), None) if !held.started => self.open_entry_editor(id, window, cx),
            (Some(_), None) => {}
            (None, to) => {
                let slot = to.unwrap_or_else(|| Slot {
                    day: held.day,
                    start: swept(held.at, held.at).0.min(1440 - NEW),
                    minutes: NEW,
                });
                self.open_new_entry(slot, window, cx);
            }
        }
    }

    /// True if something was held; it goes back where it was.
    pub(in crate::views) fn let_go(&mut self, cx: &mut Context<Self>) -> bool {
        let held = self.timesheet.as_mut().and_then(|s| s.calendar.held.take());
        if held.is_some() {
            cx.notify();
        }
        held.is_some()
    }

    /// Moves or stretches entry `id` to `to`, with an Undo.
    pub(super) fn place_entry(&mut self, id: TimeEntryId, to: Slot, cx: &mut Context<Self>) {
        let (Some(block), Some(monday)) = (
            self.entry_block(id),
            self.timesheet.as_ref().map(|s| s.monday),
        ) else {
            return;
        };
        let moved = (block.day, block.start) != (to.day, Some(to.start));
        let longer = block.minutes != to.minutes;
        if !moved && !longer {
            return;
        }
        let day = day_at(monday, to.day);
        let started_ms = if moved {
            let Some(start) = ms_at(day, to.start) else {
                return;
            };
            Some(Set::To(start))
        } else {
            None
        };
        let op = entry_op(
            id,
            longer.then_some(to.minutes),
            (block.day != to.day).then_some(day),
            started_ms,
        );
        let text = if longer {
            format!("Now {}", total_text(to.minutes.into()))
        } else {
            format!("Moved to {}, {}", weekday(to.day), day_clock_text(to.start))
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(text, step, cx);
        }
        if let Some(screen) = &self.timesheet {
            let end = to.start.saturating_add(to.minutes.max(SHORTEST));
            screen.calendar.reveal(to.start, end, &screen.scroll);
        }
    }

    /// Ctrl and an arrow on an entry: a day or a step of time over. One without a start gets one.
    pub(super) fn nudge(
        &mut self,
        id: TimeEntryId,
        days: isize,
        steps: i32,
        cx: &mut Context<Self>,
    ) {
        let Some(block) = self.entry_block(id).filter(|block| !block.running) else {
            return;
        };
        let Some(day) = block.day.checked_add_signed(days).filter(|day| *day < 7) else {
            return;
        };
        match block.start {
            Some(start) => {
                let by = steps * i32::from(domain::TIME_STEP);
                let start = if steps == 0 {
                    start
                } else {
                    snapped_start(i32::from(start) + by, block.minutes)
                };
                let to = Slot {
                    day,
                    start,
                    minutes: block.minutes,
                };
                self.place_entry(id, to, cx);
            }
            None if steps != 0 => {
                let to = Slot {
                    day,
                    start: snapped_start(WORK_START.into(), block.minutes),
                    minutes: block.minutes,
                };
                self.place_entry(id, to, cx);
            }
            None => self.move_loose(id, day, cx),
        }
        self.show_day(day, cx);
    }

    /// An entry without a start goes to another day, still without one.
    fn move_loose(&mut self, id: TimeEntryId, day: usize, cx: &mut Context<Self>) {
        let Some(monday) = self.timesheet.as_ref().map(|s| s.monday) else {
            return;
        };
        let op = entry_op(id, None, Some(day_at(monday, day)), None);
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("Moved to {}", weekday(day)), step, cx);
        }
    }

    /// Shift and Up or Down on an entry: a step shorter or longer.
    pub(super) fn stretch(&mut self, id: TimeEntryId, by: i32, cx: &mut Context<Self>) {
        let Some(block) = self.entry_block(id).filter(|block| !block.running) else {
            return;
        };
        let start = block.start.unwrap_or(0);
        let end = i32::from(start) + i32::from(block.minutes);
        let minutes = snapped_length(start, end + by * i32::from(domain::TIME_STEP));
        match block.start {
            Some(start) => {
                let to = Slot {
                    day: block.day,
                    start,
                    minutes,
                };
                self.place_entry(id, to, cx);
            }
            None => self.relength(id, minutes, cx),
        }
    }

    fn relength(&mut self, id: TimeEntryId, minutes: u16, cx: &mut Context<Self>) {
        let op = entry_op(id, Some(minutes), None, None);
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("Now {}", total_text(minutes.into())), step, cx);
        }
    }

    /// Brings `day` among the days shown.
    fn show_day(&mut self, day: usize, cx: &mut Context<Self>) {
        let Some((first, days)) = self.shown_days() else {
            return;
        };
        if let Some(screen) = &mut self.timesheet
            && !(first..first + days).contains(&day)
        {
            screen.calendar.first = Some(if day < first { day } else { day + 1 - days });
            cx.notify();
        }
    }

    /// An arrow on an entry: the next or previous one of its day, or the one nearest in time on the
    /// next day over that has any.
    pub(super) fn step_entry(
        &mut self,
        id: TimeEntryId,
        rows: isize,
        days: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(monday) = self.timesheet.as_ref().map(|s| s.monday) else {
            return;
        };
        let blocks = self.sheet(monday, &[]).blocks;
        let Some(at) = blocks.iter().position(|block| block.id == id) else {
            return;
        };
        let here = &blocks[at];
        let next = if rows == 0 {
            let away = |day: usize| day.abs_diff(here.day);
            let side = |day: usize| (day > here.day) == (days > 0) && day != here.day;
            let time = |start: Option<u16>| start.map_or(0, |start| start + 1);
            blocks
                .iter()
                .filter(|block| side(block.day))
                .min_by_key(|block| {
                    (
                        away(block.day),
                        time(block.start).abs_diff(time(here.start)),
                    )
                })
        } else {
            at.checked_add_signed(rows)
                .and_then(|to| blocks.get(to))
                .filter(|block| block.day == here.day)
        };
        let Some(next) = next else {
            return;
        };
        let (id, day, start, minutes) = (next.id, next.day, next.start, next.minutes);
        self.show_day(day, cx);
        if let Some(screen) = &self.timesheet {
            if let Some(focus) = screen.entries.get(&id) {
                focus.focus(window, cx);
            }
            if let Some(start) = start {
                let end = start.saturating_add(minutes.max(SHORTEST));
                screen.calendar.reveal(start, end, &screen.scroll);
            }
        }
        cx.notify();
    }

    /// Takes entry `id` off the sheet; Undo brings it back.
    pub(in crate::views) fn delete_entry(
        &mut self,
        id: TimeEntryId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let minutes = self
            .engine
            .model()
            .time_entry(id)
            .map(|entry| entry.minutes);
        let Some(minutes) = minutes else {
            return;
        };
        if self.permitted(vec![archive_op(id)], cx).is_empty() {
            return;
        }
        let question = Question {
            title: "Delete this entry?".to_owned(),
            text: format!("{} leaves your timesheet.", duration_text(minutes.into())),
            verb: "Delete",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(step) = this.edit(vec![archive_op(id)], cx) {
                this.show_undo("Entry deleted", step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Up or Down on the page itself: the keys go to the calendar's first entry.
    pub(in crate::views) fn enter_calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((first, days)) = self.shown_days() else {
            return;
        };
        let Some(screen) = self
            .timesheet
            .as_ref()
            .filter(|screen| screen.tab == Tab::Calendar)
        else {
            return;
        };
        let blocks = self.sheet(screen.monday, &[]).blocks;
        let next = blocks
            .iter()
            .find(|block| (first..first + days).contains(&block.day));
        if let Some(next) = next
            && let Some(focus) = screen.entries.get(&next.id)
        {
            focus.focus(window, cx);
            if let Some(start) = next.start {
                let end = start.saturating_add(next.minutes.max(SHORTEST));
                screen.calendar.reveal(start, end, &screen.scroll);
            }
            cx.notify();
        }
    }
}

/// Another length, day or start for entry `id`.
fn entry_op(
    id: TimeEntryId,
    minutes: Option<u16>,
    day: Option<Day>,
    started_ms: Option<Set<i64>>,
) -> Op {
    Op::UpdateTimeEntry {
        id,
        billable: None,
        minutes,
        archived: None,
        note: None,
        day,
        started_ms,
    }
}

/// Takes entry `id` off the sheet.
pub(in crate::views) fn archive_op(id: TimeEntryId) -> Op {
    Op::UpdateTimeEntry {
        id,
        billable: None,
        minutes: None,
        archived: Some(true),
        note: None,
        day: None,
        started_ms: None,
    }
}

/// Measures the card and follows the button that holds something, wherever the pointer goes.
pub(super) fn follow(calendar: &Calendar, cx: &Context<Workspace>) -> impl IntoElement {
    let width = calendar.width.clone();
    let page = cx.entity();
    let measured = cx.entity_id();
    canvas(
        move |bounds, _, cx| {
            // How many days fit follows the card's width.
            if width.replace(bounds.size.width) != bounds.size.width {
                cx.defer(move |cx| cx.notify(measured));
            }
        },
        move |_, (), window, _| {
            let moved = page.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    moved.update(cx, |this, cx| this.entry_dragged(event, cx));
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    page.update(cx, |this, cx| this.drop_entry(window, cx));
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// Over the hours while something is dragged, so the pointer keeps its shape and nothing under it
/// lights up.
pub(super) fn shield(calendar: &Calendar) -> Option<Div> {
    let held = calendar.held.as_ref().filter(|held| held.started)?;
    let shield = div().absolute().inset_0().occlude();
    Some(match held.grab {
        Grab::Stretch | Grab::Draw => shield.cursor_ns_resize(),
        Grab::Move | Grab::Press => shield.cursor_grabbing(),
    })
}
