//! The month beside a date picker's quick choices, and the time of the day under both.
use domain::{Day, minute_of_day, parse_clock};
use gpui_kit::{
    Div, Entity, FocusHandle, Focusable as _, FontWeight, Role, SharedString, Stateful,
    Subscription, Toggled, Window, actions,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    transparent_black,
};

use super::{Picker, PickerEvent, Value};
use crate::{
    icons::Icon,
    scale::px,
    theme,
    ui::{self, tokens},
    views::{
        FocusNext, FocusPrevious,
        people::{clock, kit::stay_inside},
        planning::{LONG_MONTHS, WEEKDAYS, next_day_at, today, weekday},
    },
};

actions!(
    dates,
    [
        DayBefore,
        DayAfter,
        WeekBefore,
        WeekAfter,
        MonthBefore,
        MonthAfter,
        TakeDay
    ]
);

/// The picker's own key context and one more, so that Tab goes on from its fields.
pub(super) const KEYS: &str = "Picker Dates";
/// The month, which the arrow keys walk.
pub(in crate::views) const DAYS: &str = "Days";

/// The quick choices, beside the month.
pub(super) const LIST_WIDTH: f32 = 206.;
const CELL: f32 = 32.;
const MONTH_WIDTH: f32 = CELL * 7. + 24.;
pub(super) const WIDTH: f32 = LIST_WIDTH + MONTH_WIDTH;
/// Always six weeks, so the picker keeps its height from month to month.
const CELLS: i32 = 42;
/// Times one click gives, in minutes after midnight.
const TIMES: [u16; 3] = [9 * 60, 12 * 60, 17 * 60];

pub(super) struct Dates {
    /// The first day of the month on view.
    month: Day,
    /// The day the arrow keys are on.
    cursor: Day,
    chosen: Option<Day>,
    value: fn(Option<Day>) -> Value,
    days: FocusHandle,
    all: FocusHandle,
    pub(super) time: Option<Time>,
}

pub(super) struct Time {
    minute: Option<u16>,
    field: Entity<InputState>,
    /// The field's text, when that is no time.
    wrong: Option<SharedString>,
    _events: Subscription,
}

fn first_of(day: Day) -> Day {
    let (_, _, date) = day.ymd();
    day.plus(1 - i32::try_from(date).unwrap_or(1))
}

/// The same date `by` months away, or that month's last day.
pub(in crate::views) fn months_on(day: Day, by: i32) -> Day {
    let (year, month, date) = day.ymd();
    let months = year * 12 + i32::try_from(month).unwrap_or(1) - 1 + by;
    let month = u32::try_from(months.rem_euclid(12) + 1).unwrap_or(1);
    (1..=date)
        .rev()
        .find_map(|date| Day::from_ymd(months.div_euclid(12), month, date))
        .unwrap_or(day)
}

/// "Monday, January 5, 2027".
fn spoken(day: Day) -> String {
    let at = usize::try_from(weekday(day)).unwrap_or(0);
    let name = WEEKDAYS.get(at).copied().unwrap_or_default();
    format!("{name}, {}", crate::views::planning::long_date(day))
}

impl Picker {
    /// Shows a month beside the choices, `chosen` marked; a day picked there is `value`'s.
    pub(in crate::views) fn dated(
        mut self,
        chosen: Option<Day>,
        value: fn(Option<Day>) -> Value,
        cx: &mut Context<Self>,
    ) -> Self {
        let cursor = chosen.unwrap_or_else(today);
        self.dates = Some(Dates {
            month: first_of(cursor),
            cursor,
            chosen,
            value,
            days: cx.focus_handle().tab_stop(true),
            all: cx.focus_handle(),
            time: None,
        });
        self
    }

    /// Takes a time of the day too. The picker then stays open after a day, for the time.
    pub(in crate::views) fn timed(
        mut self,
        minute: Option<u16>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("Add a time"));
        if let Some(minute) = minute {
            field.update(cx, |field, cx| field.set_value(clock(minute), window, cx));
        }
        let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } | InputEvent::Blur => {
                this.take_typed_time(window, cx);
            }
            // Enter sends one too, with the text as it was.
            InputEvent::Change => {
                if let Some(time) = this.time()
                    && let Some(wrong) = &time.wrong
                    && *wrong != time.field.read(cx).value()
                {
                    time.wrong = None;
                    cx.notify();
                }
            }
            InputEvent::Focus => {}
        });
        if let Some(dates) = &mut self.dates {
            dates.time = Some(Time {
                minute,
                field,
                wrong: None,
                _events: events,
            });
        }
        self
    }

    /// Tab goes round the picker's own controls: what lies behind it waits until it is closed.
    pub(super) fn go_round(&self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(dates) = &self.dates else {
            return root;
        };
        let forward = (dates.all.clone(), self.query.focus_handle(cx));
        let back = forward.clone();
        root.track_focus(&dates.all)
            .on_action(cx.listener(move |_, _: &FocusNext, window, cx| {
                window.focus_next(cx);
                stay_inside(&forward, window, cx);
            }))
            .on_action(cx.listener(move |_, _: &FocusPrevious, window, cx| {
                window.focus_prev(cx);
                stay_inside(&back, window, cx);
            }))
    }

    fn time(&mut self) -> Option<&mut Time> {
        self.dates.as_mut()?.time.as_mut()
    }

    fn take_day(&mut self, day: Day, cx: &mut Context<Self>) {
        let Some(dates) = &mut self.dates else {
            return;
        };
        (dates.chosen, dates.cursor, dates.month) = (Some(day), day, first_of(day));
        let value = (dates.value)(Some(day));
        cx.emit(if dates.time.is_some() {
            PickerEvent::Kept(value)
        } else {
            PickerEvent::Picked(value)
        });
        cx.notify();
    }

    fn take_time(&mut self, minute: Option<u16>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dates) = &mut self.dates else {
            return;
        };
        let Some(time) = &mut dates.time else {
            return;
        };
        time.wrong = None;
        let text = minute.map_or_else(String::new, clock);
        time.field
            .update(cx, |field, cx| field.set_value(text, window, cx));
        time.minute = minute;
        // Whoever takes the value gives each task without a date this one, too.
        if let Some(minute) = minute
            && dates.chosen.is_none()
        {
            let day = next_day_at(minute);
            (dates.chosen, dates.cursor, dates.month) = (Some(day), day, first_of(day));
        }
        cx.emit(PickerEvent::Kept(Value::DueTime(minute)));
        cx.notify();
    }

    /// The time field's text as the time; false when it is none, which the field then says.
    pub(super) fn take_typed_time(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(time) = self.time() else {
            return true;
        };
        let text = time.field.read(cx).value().trim().to_owned();
        let minute = parse_clock(&text).and_then(minute_of_day);
        if minute.is_none() && !text.is_empty() {
            time.wrong = Some(time.field.read(cx).value());
            cx.notify();
            return false;
        }
        // Of several tasks the first one's is shown; untouched it must not reach the others.
        if time.minute != minute {
            self.take_time(minute, window, cx);
        }
        true
    }

    fn walk(&mut self, to: impl FnOnce(Day) -> Day, cx: &mut Context<Self>) {
        if let Some(dates) = &mut self.dates
            && let Ok(day) = to(dates.cursor).checked()
        {
            (dates.cursor, dates.month) = (day, first_of(day));
            cx.notify();
        }
    }

    pub(super) fn month(&self, window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let dates = self.dates.as_ref()?;
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let (year, month, _) = dates.month.ymd();
        let name = LONG_MONTHS[(month as usize).saturating_sub(1) % 12];
        let first = dates.month.plus(-weekday(dates.month));
        let walked = dates.days.is_focused(window);
        let cells: Vec<_> = (0..CELLS)
            .filter_map(|at| self.day(first.plus(at), walked, &p, cx))
            .collect();
        let turn = |id: &'static str, label: &'static str, icon: Icon, by: i32| {
            ui::icon_button(id, label, icon, &p)
                .debug_selector(move || id.to_owned())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.walk(|day| months_on(day, by), cx);
                }))
        };
        let grid = div()
            .id("days")
            .debug_selector(|| "days".to_owned())
            .role(Role::Group)
            .aria_label(format!("{name} {year}. {}", spoken(dates.cursor)))
            .key_context(DAYS)
            .track_focus(&dates.days)
            .on_action(cx.listener(|this, _: &DayBefore, _, cx| this.walk(|day| day.plus(-1), cx)))
            .on_action(cx.listener(|this, _: &DayAfter, _, cx| this.walk(|day| day.plus(1), cx)))
            .on_action(cx.listener(|this, _: &WeekBefore, _, cx| this.walk(|day| day.plus(-7), cx)))
            .on_action(cx.listener(|this, _: &WeekAfter, _, cx| this.walk(|day| day.plus(7), cx)))
            .on_action(
                cx.listener(|this, _: &MonthBefore, _, cx| this.walk(|day| months_on(day, -1), cx)),
            )
            .on_action(
                cx.listener(|this, _: &MonthAfter, _, cx| this.walk(|day| months_on(day, 1), cx)),
            )
            .on_action(cx.listener(|this, _: &TakeDay, _, cx| {
                if let Some(day) = this.dates.as_ref().map(|dates| dates.cursor) {
                    this.take_day(day, cx);
                }
            }))
            .flex()
            .flex_wrap()
            .w(px(CELL * 7.))
            .children(cells);
        let week = WEEKDAYS.iter().map(|day| {
            div()
                .w(px(CELL))
                .flex()
                .justify_center()
                .text_size(px(11.))
                .text_color(page.mu)
                .child(&day[..2])
        });
        Some(
            div()
                .id("month")
                .w(px(MONTH_WIDTH))
                .flex_none()
                .p(px(12.))
                .pt(px(8.))
                .border_l_1()
                .border_color(p.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .pl(px(8.))
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("{name} {year}")),
                        )
                        .child(turn("month-before", "Month before", Icon::Back, -1))
                        .child(turn("month-after", "Next month", Icon::Chevron, 1)),
                )
                .child(div().flex().pt(px(4.)).pb(px(2.)).children(week))
                .child(grid),
        )
    }

    fn day(
        &self,
        day: Day,
        walked: bool,
        p: &theme::Palette,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let page = tokens::page(p.mode);
        let dates = self.dates.as_ref()?;
        let on = dates.chosen == Some(day);
        let today = day == today();
        let inside = first_of(day) == dates.month;
        let ink = match (on, today, inside) {
            (true, ..) => p.on_accent,
            (false, true, _) => p.accent_text,
            (false, false, true) => page.tx,
            (false, false, false) => page.mu.opacity(0.55),
        };
        let hov = page.hov;
        let (_, _, date) = day.ymd();
        Some(
            div()
                .id(("day", day.days().unsigned_abs()))
                .debug_selector(move || format!("day-{day}"))
                .role(Role::Button)
                .aria_label(if today {
                    format!("{}, today", spoken(day))
                } else {
                    spoken(day)
                })
                .aria_toggled(Toggled::from(on))
                .size(px(CELL))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .border_1()
                .border_color(if walked && dates.cursor == day {
                    gpui_kit::Hsla::from(tokens::FOCUS_RING)
                } else {
                    transparent_black()
                })
                .text_size(px(12.5))
                .text_color(ink)
                .when(today || on, |cell| cell.font_weight(FontWeight::SEMIBOLD))
                .cursor_pointer()
                .when(on, |cell| cell.bg(p.accent))
                .when(!on, |cell| cell.hover(move |cell| cell.bg(hov)))
                .active(|cell| cell.opacity(tokens::PRESSED))
                .on_click(cx.listener(move |this, _, _, cx| this.take_day(day, cx)))
                .child(date.to_string()),
        )
    }

    /// The time field, common times, and the way to take the time off again.
    pub(super) fn time_row(&self, cx: &mut Context<Self>) -> Option<Div> {
        let time = self.dates.as_ref()?.time.as_ref()?;
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let hov = page.hov;
        let chips = TIMES.map(|minute| {
            let on = time.minute == Some(minute);
            let label = clock(minute);
            div()
                .id(("time", u32::from(minute)))
                .debug_selector(move || format!("time-{minute}"))
                .role(Role::Button)
                .aria_label(SharedString::from(format!("Due at {label}")))
                .aria_toggled(Toggled::from(on))
                .tab_index(0)
                .h(px(30.))
                .px(px(9.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .border_1()
                .border_color(p.border)
                .text_size(px(12.))
                .whitespace_nowrap()
                .cursor_pointer()
                .when(on, |chip| chip.bg(p.active))
                .when(!on, |chip| chip.hover(move |chip| chip.bg(hov)))
                .focus_visible(|chip| chip.border_color(tokens::FOCUS_RING))
                .active(|chip| chip.opacity(tokens::PRESSED))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.take_time(Some(minute), window, cx);
                }))
                .child(label)
        });
        let clear = time.minute.is_some().then(|| {
            ui::icon_button("time-clear", "Remove the time", Icon::X, &p)
                .debug_selector(|| "time-clear".to_owned())
                .on_click(cx.listener(|this, _, window, cx| this.take_time(None, window, cx)))
        });
        let wrong = time.wrong.is_some().then(|| {
            div()
                .id("time-wrong")
                .role(Role::Alert)
                .aria_label("Type a time such as 5pm or 17:30.")
                .text_size(px(12.))
                .text_color(page.bad_fg)
                .child("Type a time such as 5pm or 17:30.")
        });
        Some(
            div()
                .px(px(12.))
                .py(px(10.))
                .border_t_1()
                .border_color(p.border)
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(ui::icon(Icon::Clock, 15., page.mu))
                        .child(
                            div()
                                .debug_selector(|| "time-field".to_owned())
                                .w(px(122.))
                                .child(Input::new(&time.field).aria_label("Time it is due")),
                        )
                        .children(chips)
                        .children(clear),
                )
                .children(wrong),
        )
    }
}
