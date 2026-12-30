//! The toolbar's Dates menu: one week or one month of the project's tasks, with arrows to walk
//! from one to the next.
use domain::{CountBy, Day, Every, Period};
use gpui_kit::{
    ClickEvent, Div, FocusHandle, MouseDownEvent, SharedString, Window, assets::IconName,
    component::button::Button, div, prelude::*, svg,
};

use super::{
    super::{
        Workspace,
        menu::{self, Mark, Menu, Text},
        planning::{LONG_MONTHS, date_text, today},
    },
    menu_button,
};
use crate::{icons::Icon, scale::px, ui::tokens};

pub(super) struct Dates {
    button: FocusHandle,
    back: FocusHandle,
    on: FocusHandle,
    pub(super) menu: Menu<()>,
}

impl Dates {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        let stop = || cx.focus_handle().tab_stop(true);
        Self {
            button: stop(),
            back: stop(),
            on: stop(),
            menu: Menu::new(),
        }
    }
}

/// What a row of the menu does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Show(Option<Period>),
    Count(CountBy),
}

/// Last, this and next of `every`.
fn near(every: Every, today: Day) -> [Period; 3] {
    let this = Period::holding(every, today);
    [this.previous(), this, this.next()]
}

/// "Dec 28 – Jan 3, 2027", or "December 2026".
fn days_text(period: Period, today: Day) -> String {
    let (year, month, _) = period.first().ymd();
    match period.every() {
        Every::Week => {
            let last = period.last();
            // The year is said once: "Jan 4 – Jan 10, 2027".
            let beside = if last.ymd().0 == year { last } else { today };
            let first = date_text(period.first(), beside);
            format!("{first} – {}", date_text(last, today))
        }
        Every::Month => {
            let index = usize::try_from(month.saturating_sub(1)).unwrap_or(0);
            format!("{} {year}", LONG_MONTHS[index.min(11)])
        }
    }
}

/// "This week"; `None` for one further away.
fn near_name(period: Period, today: Day) -> Option<&'static str> {
    let names = match period.every() {
        Every::Week => ["Last week", "This week", "Next week"],
        Every::Month => ["Last month", "This month", "Next month"],
    };
    let at = near(period.every(), today)
        .iter()
        .position(|one| *one == period)?;
    names.get(at).copied()
}

fn rows(shown: Option<Period>, today: Day) -> Vec<Row> {
    let mut rows = vec![Row::Show(None)];
    for every in [Every::Week, Every::Month] {
        let [last, this, next] = near(every, today);
        rows.extend([this, next, last].map(|period| Row::Show(Some(period))));
    }
    if shown.is_some() {
        rows.extend([CountBy::Due, CountBy::Plan, CountBy::Made].map(Row::Count));
    }
    rows
}

impl Workspace {
    fn toggle_dates(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let dates = &mut self.bar.dates;
        if dates.menu.just_closed(event).is_some() || self.close_dates_menu(window, cx) {
            return;
        }
        let rows = rows(self.view.period, today());
        let at = rows
            .iter()
            .position(|row| *row == Row::Show(self.view.period));
        let menu = &mut self.bar.dates.menu;
        menu.open((), rows.len(), at.unwrap_or(0), window, cx);
        cx.notify();
    }

    /// True if the Dates menu was open; focus goes back to its button.
    pub(in super::super) fn close_dates_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let was = self.bar.dates.menu.close().is_some();
        if was {
            self.bar.dates.button.focus(window, cx);
            cx.notify();
        }
        was
    }

    pub(in super::super) fn show_period(&mut self, period: Option<Period>, cx: &mut Context<Self>) {
        self.change_view(cx, |view| view.period = period);
    }

    fn step_period(&mut self, forward: bool, cx: &mut Context<Self>) {
        let step = if forward {
            Period::next
        } else {
            Period::previous
        };
        self.show_period(self.view.period.map(step), cx);
    }
}

/// The Dates button with its menu, between two arrows once a week or month is shown.
pub(super) fn render(
    this: &Workspace,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let (dates, today, shown) = (&this.bar.dates, today(), this.view.period);
    let open = dates.menu.is_open(());
    let (label, spoken) = shown.map_or_else(
        || ("Dates".to_owned(), "Dates: all".to_owned()),
        |period| {
            let days = days_text(period, today);
            let name = near_name(period, today);
            let spoken = name.map_or_else(
                || format!("Dates: {days}"),
                |name| format!("Dates: {name}, {days}"),
            );
            (name.map_or(days, str::to_owned), spoken)
        },
    );
    let button = menu_button(
        "dates",
        label,
        Icon::Calendar.path().into(),
        &dates.button,
        page,
    )
    .accessibility_label(spoken)
    .aria_expanded(open)
    .when(shown.is_some(), |button| button.bg(page.seg))
    .on_click(cx.listener(Workspace::toggle_dates));
    let arrow = |forward: bool, focus: &FocusHandle, cx: &mut Context<Workspace>| {
        let (id, label, icon) = match (forward, shown.map(Period::every)) {
            (false, Some(Every::Month)) => ("dates-back", "Month before", IconName::ChevronLeft),
            (false, _) => ("dates-back", "Week before", IconName::ChevronLeft),
            (true, Some(Every::Month)) => ("dates-on", "Month after", IconName::ChevronRight),
            (true, _) => ("dates-on", "Week after", IconName::ChevronRight),
        };
        Button::new(id)
            .debug_selector(move || id.to_owned())
            .outline()
            .accessibility_label(label)
            .tooltip(label)
            .track_focus(focus)
            .flex_none()
            .size(px(36.))
            .p_0()
            .rounded(px(10.))
            .border_color(page.b2)
            .bg(page.card)
            .child(svg().path(icon.path()).size(px(15.)).text_color(page.tx))
            .on_click(cx.listener(move |this, _, _, cx| this.step_period(forward, cx)))
    };
    let back = shown.map(|_| arrow(false, &dates.back, cx));
    let on = shown.map(|_| arrow(true, &dates.on, cx));
    let panel = open.then(|| panel(this, today, page, cx));
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(4.))
        .children(back)
        .child(div().relative().flex_none().child(button).children(panel))
        .children(on)
}

fn panel(
    this: &Workspace,
    today: Day,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let (shown, count_by) = (this.view.period, this.view.count_by);
    let step: menu::Step =
        |this, forward, window, cx| this.bar.dates.menu.step(forward, window, cx);
    let line = || div().h(px(1.)).mx(px(8.)).my(px(5.)).bg(page.b1);
    let focuses = this.bar.dates.menu.rows();
    let mut panel = menu::panel("Show tasks of", 270., page, step, cx).on_mouse_down_out(
        cx.listener(|this, event: &MouseDownEvent, window, cx| {
            this.bar.dates.menu.pressed_outside(event.position);
            this.close_dates_menu(window, cx);
        }),
    );
    for (at, row) in rows(shown, today).into_iter().enumerate() {
        let (name, hint, chosen) = match row {
            Row::Show(None) => ("All dates", String::new(), shown.is_none()),
            Row::Show(Some(period)) => (
                near_name(period, today).unwrap_or_default(),
                days_text(period, today),
                shown == Some(period),
            ),
            Row::Count(by) => {
                let name = match by {
                    CountBy::Due => "Due date",
                    CountBy::Plan => "Start to due date",
                    CountBy::Made => "Date created",
                };
                (name, String::new(), count_by == by)
            }
        };
        panel = match row {
            Row::Show(Some(period)) if near(period.every(), today)[1] == period => {
                panel.child(line())
            }
            Row::Count(CountBy::Due) => panel.child(line()).child(menu::title("Go by", page)),
            Row::Show(_) | Row::Count(_) => panel,
        };
        let text = Text {
            name: name.to_owned(),
            sub: None,
            hint,
            mark: Mark::None,
            danger: false,
        };
        panel = panel.child(
            menu::item(
                SharedString::from(format!("dates-{at}")),
                focuses.get(at),
                text,
                chosen,
                page,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close_dates_menu(window, cx);
                match row {
                    Row::Show(period) => this.show_period(period, cx),
                    Row::Count(by) => this.change_view(cx, |view| view.count_by = by),
                }
            })),
        );
    }
    menu::under(36., menu::Side::Right, panel)
}

/// Why the list is empty while a week or month is shown.
pub(in super::super) fn nothing_text(period: Period) -> String {
    let today = today();
    let days = near_name(period, today).map_or_else(|| days_text(period, today), str::to_lowercase);
    match near_name(period, today) {
        Some(_) => format!("No tasks {days}. Choose All dates to see the others."),
        None => format!("No tasks in {days}. Choose All dates to see the others."),
    }
}

#[cfg(test)]
mod tests;
