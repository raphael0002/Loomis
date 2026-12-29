//! One month of days to pick from: under a date field, and beside a date picker's choices. The
//! arrow keys walk the days, and a day the rules refuse is dimmed. Its title leads to the months
//! of the year, and theirs to the years; a pick there leads back.
use crate::ui::Clickable as _;
use std::rc::Rc;

use domain::Day;
use gpui_kit::{
    EventEmitter, FocusHandle, Focusable, FontWeight, Hsla, Role, Stateful, Toggled, Window,
    actions, div, prelude::*, transparent_black,
};

use crate::{
    icons::Icon,
    scale::px,
    theme,
    ui::{self, tokens},
    views::{
        Dismiss,
        planning::{LONG_MONTHS, WEEKDAYS, long_date, today, weekday},
    },
};

mod wide;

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

/// The days' key context, which the arrow keys walk.
pub(in crate::views) const DAYS: &str = "Days";

const CELL: f32 = 32.;
/// How wide a month is.
pub(in crate::views) const WIDTH: f32 = CELL * 7.;
/// Always six weeks, so the month keeps its height.
const CELLS: i32 = 42;
/// The line of weekdays over them.
const WEEK: f32 = 22.;

/// What there is to pick from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Level {
    Days,
    /// The months of the year on view.
    Months,
    Years,
}

/// How far an arrow key goes.
#[derive(Clone, Copy)]
enum Reach {
    One,
    Row,
    /// All that is on view.
    Page,
}

/// Whether a day may be picked.
pub(in crate::views) type Allowed = Rc<dyn Fn(Day) -> bool>;

/// The day that was picked.
pub(in crate::views) struct Took(pub(in crate::views) Day);

pub(in crate::views) struct Month {
    level: Level,
    /// The first day of the month on view.
    first: Day,
    /// The day the arrow keys are on.
    cursor: Day,
    /// The day chosen, or the first and last of several.
    from: Option<Day>,
    to: Option<Day>,
    allowed: Allowed,
    days: FocusHandle,
}

impl EventEmitter<Took> for Month {}

impl Focusable for Month {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.days.clone()
    }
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
    format!("{name}, {}", long_date(day))
}

impl Month {
    /// The month of `chosen`, or this one.
    pub(in crate::views) fn new(
        chosen: Option<Day>,
        allowed: Allowed,
        cx: &mut Context<Self>,
    ) -> Self {
        let cursor = chosen.unwrap_or_else(today);
        Self {
            level: Level::Days,
            first: first_of(cursor),
            cursor,
            from: chosen,
            to: chosen,
            allowed,
            days: cx.focus_handle().tab_stop(true),
        }
    }

    /// Marks the days from `from` to `to`, either of which may be open.
    pub(in crate::views) fn mark(
        &mut self,
        from: Option<Day>,
        to: Option<Day>,
        cx: &mut Context<Self>,
    ) {
        (self.from, self.to) = (from, to);
        cx.notify();
    }

    /// Which days may be picked from now on.
    pub(in crate::views) fn allow(&mut self, allowed: Allowed, cx: &mut Context<Self>) {
        self.allowed = allowed;
        cx.notify();
    }

    /// Turns to `day` and puts the arrow keys on it.
    pub(in crate::views) fn turn_to(&mut self, day: Day, cx: &mut Context<Self>) {
        self.level = Level::Days;
        self.go_to(day, cx);
    }

    fn go_to(&mut self, day: Day, cx: &mut Context<Self>) {
        if let Ok(day) = day.checked() {
            (self.cursor, self.first) = (day, first_of(day));
            cx.notify();
        }
    }

    /// `by` steps of `reach` on, or back when negative.
    fn walk(&mut self, reach: Reach, by: i32, cx: &mut Context<Self>) {
        let months = |months: i32| months_on(self.cursor, months * by);
        let day = match (self.level, reach) {
            (Level::Days, Reach::One) => self.cursor.plus(by),
            (Level::Days, Reach::Row) => self.cursor.plus(7 * by),
            (Level::Days, Reach::Page) | (Level::Months, Reach::One) => months(1),
            (Level::Months, Reach::Row) => months(wide::ACROSS),
            (Level::Months, Reach::Page) | (Level::Years, Reach::One) => months(12),
            (Level::Years, Reach::Row) => months(12 * wide::ACROSS),
            (Level::Years, Reach::Page) => months(12 * wide::YEARS),
        };
        self.go_to(day, cx);
    }

    /// Shows the days, the months or the years, with the arrow keys on them.
    fn show(&mut self, level: Level, window: &mut Window, cx: &mut Context<Self>) {
        self.level = level;
        self.days.focus(window, cx);
        cx.notify();
    }

    /// Enter on what the arrow keys are on.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.level {
            Level::Days => self.take(self.cursor, cx),
            Level::Months => self.show(Level::Days, window, cx),
            Level::Years => self.show(Level::Months, window, cx),
        }
    }

    /// Esc: from the years to the months, from those to the days, and from there out.
    fn back(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        match self.level {
            Level::Days => cx.propagate(),
            Level::Months | Level::Years => self.enter(window, cx),
        }
    }

    fn take(&mut self, day: Day, cx: &mut Context<Self>) {
        if (self.allowed)(day) {
            self.turn_to(day, cx);
            cx.emit(Took(day));
        }
    }

    /// What is on view, which leads a level up, and the arrows to what is before and after it.
    fn head(&self, p: &theme::Palette, cx: &mut Context<Self>) -> gpui_kit::Div {
        let (year, month, _) = self.first.ymd();
        let years = wide::years(year);
        let (name, up, before, after) = match self.level {
            Level::Days => (
                format!("{} {year}", month_name(month)),
                Some((Level::Months, "choose a month")),
                "Month before",
                "Next month",
            ),
            Level::Months => (
                year.to_string(),
                Some((Level::Years, "choose a year")),
                "Year before",
                "Next year",
            ),
            Level::Years => (
                format!("{} to {}", years.start, years.end - 1),
                None,
                "Earlier years",
                "Later years",
            ),
        };
        let turn = |id: &'static str, label: &'static str, icon: Icon, by: i32| {
            ui::icon_button(id, label, icon, p)
                .debug_selector(move || id.to_owned())
                .on_click(cx.listener(move |this, _, _, cx| this.walk(Reach::Page, by, cx)))
        };
        let (before, after) = (
            turn("month-before", before, Icon::Back, -1),
            turn("month-after", after, Icon::Chevron, 1),
        );
        div()
            .flex()
            .items_center()
            .child(div().flex_1().flex().child(Self::title(&name, up, p, cx)))
            .child(before)
            .child(after)
    }

    fn title(
        name: &str,
        up: Option<(Level, &'static str)>,
        p: &theme::Palette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let page = tokens::page(p.mode);
        let hov = page.hov;
        let title = div()
            .h(px(28.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(name.to_owned());
        let Some((level, does)) = up else {
            return title.into_any_element();
        };
        title
            .id("month-title")
            .debug_selector(|| "month-title".to_owned())
            .role(Role::Button)
            .aria_label(format!("{name}, {does}"))
            .tab_index(0)
            .rounded(px(8.))
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .hover(move |title| title.bg(hov))
            .active(|title| title.opacity(tokens::PRESSED))
            .focus_visible(|title| title.border_color(tokens::FOCUS_RING))
            .on_click(cx.listener(move |this, _, window, cx| this.show(level, window, cx)))
            .child(ui::icon(Icon::ChevronDown, 12., page.mu))
            .into_any_element()
    }

    /// The tint from one end to the other, square between the ends.
    fn band(&self, day: Day, p: &theme::Palette) -> Option<gpui_kit::Div> {
        let (from, to) = self.from.zip(self.to).filter(|(from, to)| from < to)?;
        if !(from..=to).contains(&day) {
            return None;
        }
        let left = if day == from { px(CELL / 2.) } else { px(0.) };
        let right = if day == to { px(CELL / 2.) } else { px(0.) };
        Some(
            div()
                .absolute()
                .top(px(2.))
                .bottom(px(2.))
                .left(left)
                .right(right)
                .bg(p.accent.opacity(0.16)),
        )
    }

    fn day(
        &self,
        day: Day,
        walked: bool,
        p: &theme::Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        let page = tokens::page(p.mode);
        let on = self.from == Some(day) || self.to == Some(day);
        let today = day == today();
        let free = (self.allowed)(day);
        let ink = if on {
            p.on_accent
        } else if !free {
            page.mu.opacity(0.4)
        } else if today {
            p.accent_text
        } else if first_of(day) == self.first {
            page.tx
        } else {
            page.mu.opacity(0.7)
        };
        let hov = page.hov;
        let mut label = spoken(day);
        if today {
            label.push_str(", today");
        }
        if !free {
            label.push_str(", not available");
        }
        let (_, _, date) = day.ymd();
        let face = div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .border_1()
            .border_color(if walked && self.cursor == day {
                Hsla::from(tokens::FOCUS_RING)
            } else {
                transparent_black()
            })
            .when(on, |face| face.bg(p.accent))
            .when(free && !on, |face| face.hover(move |face| face.bg(hov)))
            .child(date.to_string());
        div()
            .id(("day", day.days().unsigned_abs()))
            .debug_selector(move || format!("day-{day}"))
            .role(Role::Button)
            .aria_label(label)
            .aria_toggled(Toggled::from(on))
            .relative()
            .size(px(CELL))
            .text_size(px(12.5))
            .text_color(ink)
            .when(today || on, |cell| cell.font_weight(FontWeight::SEMIBOLD))
            .when(free, |cell| {
                cell.clickable()
                    .active(|cell| cell.opacity(tokens::PRESSED))
                    .on_click(cx.listener(move |this, _, _, cx| this.take(day, cx)))
            })
            .children(self.band(day, p))
            .child(face)
    }
}

fn month_name(month: u32) -> &'static str {
    LONG_MONTHS[(month as usize).saturating_sub(1) % 12]
}

impl Month {
    /// Six weeks of days under their weekdays.
    fn weeks(&self, walked: bool, p: &theme::Palette, cx: &mut Context<Self>) -> gpui_kit::Div {
        let start = self.first.plus(-weekday(self.first));
        // Weeks of their own, so that a day never wraps where a pixel is missing.
        let weeks: Vec<_> = (0..CELLS)
            .step_by(7)
            .map(|week| {
                let days = (week..week + 7).map(|at| self.day(start.plus(at), walked, p, cx));
                div().flex().children(days.collect::<Vec<_>>())
            })
            .collect();
        let ink = tokens::page(p.mode).mu;
        let names = WEEKDAYS.iter().map(|day| {
            div()
                .w(px(CELL))
                .flex()
                .justify_center()
                .text_size(px(11.))
                .text_color(ink)
                .child(&day[..2])
        });
        div()
            .child(div().h(px(WEEK)).flex().items_center().children(names))
            .children(weeks)
    }
}

impl Render for Month {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let walked = self.days.is_focused(window);
        let (year, month, _) = self.cursor.ymd();
        let month = month_name(month);
        let (shown, label) = match self.level {
            Level::Days => (
                self.weeks(walked, &p, cx),
                format!("{month} {year}. {}", spoken(self.cursor)),
            ),
            Level::Months => (
                self.months(walked, &p, cx),
                format!("Months of {year}. {month}"),
            ),
            Level::Years => (self.years(walked, &p, cx), format!("Years. {year}")),
        };
        let walk = |reach: Reach, by: i32| {
            move |this: &mut Self, cx: &mut Context<Self>| this.walk(reach, by, cx)
        };
        let (before, after) = (walk(Reach::One, -1), walk(Reach::One, 1));
        let (up, down) = (walk(Reach::Row, -1), walk(Reach::Row, 1));
        let (last, next) = (walk(Reach::Page, -1), walk(Reach::Page, 1));
        let grid = div()
            .id("days")
            .debug_selector(|| "days".to_owned())
            .role(Role::Group)
            .aria_label(label)
            .key_context(DAYS)
            .track_focus(&self.days)
            .on_action(cx.listener(move |this, _: &DayBefore, _, cx| before(this, cx)))
            .on_action(cx.listener(move |this, _: &DayAfter, _, cx| after(this, cx)))
            .on_action(cx.listener(move |this, _: &WeekBefore, _, cx| up(this, cx)))
            .on_action(cx.listener(move |this, _: &WeekAfter, _, cx| down(this, cx)))
            .on_action(cx.listener(move |this, _: &MonthBefore, _, cx| last(this, cx)))
            .on_action(cx.listener(move |this, _: &MonthAfter, _, cx| next(this, cx)))
            .on_action(cx.listener(|this, _: &TakeDay, window, cx| this.enter(window, cx)))
            .child(shown);
        div()
            .flex_none()
            .w(px(WIDTH))
            .on_action(cx.listener(Self::back))
            .child(self.head(&p, cx))
            .child(grid)
    }
}

#[cfg(test)]
mod tests;
