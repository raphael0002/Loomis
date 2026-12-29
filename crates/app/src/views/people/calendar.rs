//! The company calendar in General (`Settings.dc.html:122`): the days the company works, how long
//! one is, and its days off. The timeline skips the other days.
use crate::ui::Clickable as _;
use std::{collections::HashSet, rc::Rc};

use domain::{Day, can_run_workspace, check_work_week, day_off_name};
use gpui_kit::{
    Div, FontWeight, Role, Stateful, Toggled, Window, div, prelude::*, transparent_black,
};
use protocol::{CalendarRow, Op};

use super::{
    super::{
        Workspace,
        confirm::{self, Question},
        panel::Aim,
        picker::{Picker, Typed, Value},
        planning::{WEEKDAYS, full_date, plain, today},
    },
    kit,
};
use crate::{
    icons::Icon,
    scale::px,
    ui::{self, tokens},
};

/// The design's lengths of a working day, in minutes.
const LENGTHS: [u16; 4] = [360, 420, 450, 480];

/// "7.5 hours".
fn hours(minutes: u16) -> String {
    format!("{} hours", f32::from(minutes) / 60.)
}

/// A day off as its date and name, such as "2026-12-24 Office closed".
fn parse_day_off(text: &str) -> Option<(Day, &str)> {
    let (day, name) = text.trim().split_once(' ')?;
    Some((day.parse().ok()?, day_off_name(name).ok()?))
}

impl Workspace {
    fn may_set_calendar(&self) -> bool {
        self.engine
            .model()
            .actor(None)
            .is_some_and(|actor| can_run_workspace(&actor))
    }

    /// Saves a change to the calendar, with Undo.
    fn change_calendar(&mut self, op: Op, done: String, cx: &mut Context<Self>) {
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(done, step, cx);
        }
    }

    fn ask_to_remove_day_off(day: Day, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: format!("Remove the day off \u{201c}{name}\u{201d}?"),
            text: format!(
                "{} counts as a normal day again for everyone. You can add it back.",
                full_date(day)
            ),
            verb: "Remove day off",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let op = Op::SetDayOff { day, name: None };
            this.change_calendar(op, format!("{name} removed"), cx);
        };
        confirm::ask(question, yes, window, cx);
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
            hint: "Pick the day and type its name, such as Office closed.",
        };
        let taken: HashSet<Day> = {
            let model = self.engine.model();
            model
                .calendar()
                .days_off
                .iter()
                .map(|off| off.day)
                .collect()
        };
        let free = Rc::new(move |day| !taken.contains(&day));
        // The next day that can still be one.
        let first = (0..366).map(|by| today().plus(by)).find(|day| free(*day));
        // A name may come with its own date in front.
        let join = |text: &str, day: Day| {
            if parse_day_off(text).is_some() {
                text.to_owned()
            } else {
                format!("{day} {text}")
            }
        };
        self.show_picker(Aim::DayOff, window, cx, |window, cx| {
            Picker::new("Name of the day off", Vec::new(), None, window, cx)
                .typed(typed)
                .on_day(first.unwrap_or_else(today), free, join, cx)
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
                    .clickable()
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
    let line = "The timeline and planned work skip the other days";
    let days = kit::setting("Working days", line, true, page).child(
        div()
            .flex()
            .gap(px(4.))
            .children(week(calendar.week, may, page, cx)),
    );
    let name = "Hours in a day";
    let day = kit::setting(name, "Used for capacity and planned work", false, page);
    let day = if may {
        let press = Workspace::open_day_hours;
        day.child(kit::select("day-hours", name, length, page, press, cx))
    } else {
        day.child(kit::plain(length, page))
    };
    let off = calendar.days_off.into_iter().enumerate().map(|(at, off)| {
        let line = kit::setting(off.name.clone(), full_date(off.day), false, page);
        line.when(may, |line| {
            let label = format!("Remove {}", off.name);
            let id = format!("remove-day-off-{at}");
            let remove = move |_: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
                Workspace::ask_to_remove_day_off(off.day, off.name.clone(), window, cx);
            };
            line.child(kit::button(id, label, page, remove, cx).child("Remove"))
        })
    });
    let off: Vec<Div> = off.collect();
    let add = may.then(|| {
        let press = Workspace::open_day_off;
        let add = kit::button("add-day-off", "Add a day off", page, press, cx)
            .child(ui::icon(Icon::PlusThin, 15., page.tx))
            .child("Add a day off");
        div()
            .px(px(12.))
            .py(px(10.))
            .border_t_1()
            .border_color(page.b1)
            .flex()
            .child(add)
    });
    let card = kit::card(page).child(days).child(day);
    kit::part("Company calendar", card.children(off).children(add))
}
