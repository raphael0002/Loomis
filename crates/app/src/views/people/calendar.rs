//! The company calendar in General (`Settings.dc.html:122`): the days the company works, how long
//! one is, and its days off. The timeline skips the other days.
use std::rc::Rc;

use domain::{Day, can_set_time_zone, check_work_week, day_off_name};
use gpui_kit::{
    ClickEvent, Div, FontWeight, Role, SharedString, Stateful, Toggled, Window, div, prelude::*,
    transparent_black,
};
use protocol::{CalendarRow, Op};

use super::super::{
    Workspace,
    panel::Aim,
    picker::{Picker, Typed, Value},
    planning::{LONG_MONTHS, WEEKDAYS, plain, today, weekday},
};
use crate::{
    icons::Icon,
    scale::px,
    spots,
    ui::{self, tokens},
};

/// The design's lengths of a working day, in minutes.
const LENGTHS: [u16; 4] = [360, 420, 450, 480];

/// "7.5 hours".
fn hours(minutes: u16) -> String {
    format!("{} hours", f32::from(minutes) / 60.)
}

/// "Thursday, December 24", with the year when it is not this one.
fn full_date(day: Day) -> String {
    let (year, month, date) = day.ymd();
    let at = |index: i64| usize::try_from(index).unwrap_or(0);
    let weekday = WEEKDAYS[at(weekday(day).into()).min(6)];
    let month = LONG_MONTHS[at(i64::from(month) - 1).min(11)];
    if year == today().ymd().0 {
        format!("{weekday}, {month} {date}")
    } else {
        format!("{weekday}, {month} {date}, {year}")
    }
}

/// A day off typed as "2026-12-24 Office closed".
fn parse_day_off(text: &str) -> Option<(Day, &str)> {
    let (day, name) = text.trim().split_once(' ')?;
    Some((day.parse().ok()?, day_off_name(name).ok()?))
}

impl Workspace {
    fn may_set_calendar(&self) -> bool {
        self.engine
            .model()
            .actor(None)
            .is_some_and(|actor| can_set_time_zone(&actor))
    }

    /// Saves a change to the calendar, with Undo.
    fn change_calendar(&mut self, op: Op, done: String, cx: &mut Context<Self>) {
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(done, step, cx);
        }
    }

    fn toggle_work_day(&mut self, at: usize, cx: &mut Context<Self>) {
        let CalendarRow {
            mut week,
            day_minutes,
            ..
        } = self.engine.model().calendar().clone();
        week[at] = !week[at];
        if check_work_week(week, day_minutes).is_err() {
            return self.show_toast("A week needs a working day.", cx);
        }
        let done = if week[at] {
            format!("{} is a working day", WEEKDAYS[at])
        } else {
            format!("{} is off. The timeline skips it", WEEKDAYS[at])
        };
        self.change_calendar(Op::SetWorkWeek { week, day_minutes }, done, cx);
    }

    fn open_day_hours(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.engine.model().calendar().day_minutes;
        let choices = LENGTHS
            .iter()
            .map(|minutes| plain(hours(*minutes), Value::Minutes(*minutes)))
            .collect();
        self.show_picker(Aim::DayHours, window, cx, |window, cx| {
            let current = Value::Minutes(current);
            Picker::new("Hours in a day", choices, current, window, cx)
        });
    }

    pub(in super::super) fn set_day_hours(&mut self, value: Value, cx: &mut Context<Self>) {
        let CalendarRow {
            week, day_minutes, ..
        } = self.engine.model().calendar().clone();
        match value {
            Value::Minutes(minutes) if minutes != day_minutes => self.change_calendar(
                Op::SetWorkWeek {
                    week,
                    day_minutes: minutes,
                },
                format!("A day is now {}", hours(minutes)),
                cx,
            ),
            _ => {}
        }
    }

    fn open_day_off(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = Typed {
            offer: Rc::new(|query| {
                let (day, name) = parse_day_off(query)?;
                Some(format!("{name}, {}", full_date(day)))
            }),
            hint: "Type its date and name, such as 2026-12-24 Office closed.",
        };
        self.show_picker(Aim::DayOff, window, cx, |window, cx| {
            Picker::new("Add a day off", Vec::new(), None, window, cx).typed(typed)
        });
    }

    pub(in super::super) fn typed_day_off(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some((day, name)) = parse_day_off(text) {
            let done = format!("{name} added. The timeline skips it");
            let name = Some(name.to_owned());
            self.change_calendar(Op::SetDayOff { day, name }, done, cx);
        }
    }
}

/// A setting's name and what it does; its control follows at the end (`.srw`).
fn row(name: SharedString, line: SharedString, first: bool, page: &tokens::PageColors) -> Div {
    div()
        .min_h(px(62.))
        .px(px(16.))
        .py(px(11.))
        .when(!first, |row| row.border_t_1().border_color(page.b1))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(20.))
        .gap_y(px(8.))
        .child(
            div()
                .flex_1()
                .min_w(px(220.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(name),
                )
                .child(div().text_size(px(12.5)).text_color(page.mu).child(line)),
        )
}

/// An outlined button (`.bt`, `Settings.dc.html:122`).
fn button(
    id: impl Into<SharedString>,
    label: String,
    page: &tokens::PageColors,
    press: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (id, hov) = (id.into(), page.hov);
    div()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .relative()
        .h(px(36.))
        .px(px(12.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .flex()
        .items_center()
        .gap(px(7.))
        .whitespace_nowrap()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |button| button.bg(hov))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            spots::click(event);
            press(this, window, cx);
        }))
        .child(spots::spot(None))
}

/// The seven days; people who may not change them see which are on.
fn week(
    days: [bool; 7],
    may: bool,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> impl Iterator<Item = Stateful<Div>> {
    let (fill, edge, ink) = (page.acc_fill, page.b2, page.mu);
    days.into_iter().enumerate().map(move |(at, on)| {
        let name = WEEKDAYS[at];
        div()
            .id(("work-day", at))
            .debug_selector(move || format!("work-day-{at}"))
            .role(Role::Button)
            .aria_label(name)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .size(px(32.))
            .rounded(px(9.))
            .border_1()
            .border_color(if on { fill } else { edge })
            .bg(if on { fill.into() } else { transparent_black() })
            .text_color(if on { gpui_kit::white().into() } else { ink })
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .when(may, |day| {
                day.tab_index(0)
                    .cursor_pointer()
                    .focus_visible(|day| day.border_color(tokens::FOCUS_RING))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_work_day(at, cx)))
            })
            .child(&name[..1])
    })
}

pub(super) fn section(
    this: &Workspace,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let calendar = this.engine.model().calendar().clone();
    let may = this.may_set_calendar();
    let length = hours(calendar.day_minutes);
    let days = row(
        "Working days".into(),
        "The timeline and planned work skip the other days".into(),
        true,
        page,
    )
    .child(
        div()
            .flex()
            .gap(px(4.))
            .children(week(calendar.week, may, page, cx)),
    );
    let day = row(
        "Hours in a day".into(),
        "Used for capacity and planned work".into(),
        false,
        page,
    );
    let day = if may {
        let label = format!("Hours in a day: {length}. Change");
        day.child(
            button("day-hours", label, page, Workspace::open_day_hours, cx)
                .h(px(34.))
                .min_w(px(132.))
                .justify_between()
                .child(length)
                .child(ui::icon(Icon::ChevronDown, 12., page.mu)),
        )
    } else {
        day.child(div().text_size(px(13.)).child(length))
    };
    let off = calendar.days_off.into_iter().enumerate().map(|(at, off)| {
        let line = row(
            off.name.clone().into(),
            full_date(off.day).into(),
            false,
            page,
        );
        line.when(may, |line| {
            let label = format!("Remove {}", off.name);
            let id = format!("remove-day-off-{at}");
            let remove = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
                let op = Op::SetDayOff {
                    day: off.day,
                    name: None,
                };
                this.change_calendar(op, format!("{} removed", off.name), cx);
            };
            line.child(button(id, label, page, remove, cx).child("Remove"))
        })
    });
    let off: Vec<Div> = off.collect();
    div()
        .pt(px(2.))
        .child(
            div()
                .id("company-calendar")
                .role(Role::Heading)
                .aria_label("Company calendar")
                .mb(px(10.))
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Company calendar"),
        )
        .child(
            div()
                .rounded(px(14.))
                .border_1()
                .border_color(page.b1)
                .bg(page.card)
                .child(days)
                .child(day)
                .children(off)
                .when(may, |card| {
                    let label = "Add a day off".to_owned();
                    let add = button("add-day-off", label, page, Workspace::open_day_off, cx)
                        .child(ui::icon(Icon::PlusThin, 15., page.tx))
                        .child("Add a day off");
                    card.child(
                        div()
                            .px(px(12.))
                            .py(px(10.))
                            .border_t_1()
                            .border_color(page.b1)
                            .flex()
                            .child(add),
                    )
                }),
        )
}
