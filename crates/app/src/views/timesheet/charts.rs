//! The week's days by project against 8 hours, and each project's part of it
//! (`Timesheet.dc.html:155-160`).
use domain::{Money, WeekHours, logged_text};
use gpui_kit::{App, Div, Window, div, prelude::*};

use super::{
    super::home::hours::{Spent, bars},
    sheet::{Sheet, place_in},
};
use crate::{
    components::charts::{
        card::{card, card_head, none, row},
        donut::{Donut, Look, Part},
    },
    motion,
    theme::{self, Palette, wave::zone},
    ui::tokens,
};

/// What the ring's card says under its name: the week's worth for finance members, else how much
/// was logged.
fn worth(sheet: &Sheet) -> String {
    let Some(money) = sheet.money.as_ref().filter(|money| money.minor > 0) else {
        return format!("{} by project", logged_text(sheet.week.total));
    };
    let value = Money::new(money.minor, money.currency).short();
    match money.per_hour() {
        Some(rate) => format!("{value} to bill at {rate} an hour"),
        None => format!("{value} to bill"),
    }
}

pub(super) fn render(
    sheet: &Sheet,
    width: f32,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let play = sheet.monday.to_string();
    let spent = |p: &Palette| -> Vec<Spent> {
        let page = tokens::page(p.mode);
        let projects = sheet.projects.iter();
        projects
            .map(|project| Spent {
                name: project.name.clone().into(),
                ink: tokens::series(theme::hex(&project.colour, page.acc), p.mode),
                days: project.days,
            })
            .collect()
    };
    let days = zone("sheet-days", p, |p| {
        let page = tokens::page(p.mode);
        // The sheet's own `today` is the shown week's Monday.
        let week = WeekHours {
            today: place_in(sheet.monday, sheet.today).unwrap_or(usize::MAX),
            ..sheet.week
        };
        let chart = bars("sheet-days", play.clone(), &week, &spent(p), true);
        card("sheet-day-by-day", "Day by day", &page)
            .h_full()
            .child(card_head(
                ("Day by day", "Each day by project"),
                div(),
                &page,
            ))
            .child(chart.render(&page, window, cx))
    });
    let split = zone("sheet-split", p, |p| {
        let page = tokens::page(p.mode);
        let title = "Where the week went";
        let shell = card("sheet-by-project", title, &page).h_full();
        if sheet.projects.is_empty() {
            return shell
                .child(card_head((title, "Each project’s part"), div(), &page))
                .child(none("sheet-split-empty", "Nothing logged yet.", &page));
        }
        let ring = Donut {
            id: "sheet-projects",
            label: format!("{title}, by project"),
            play: play.clone(),
            parts: sheet
                .projects
                .iter()
                .zip(spent(p))
                .map(|(project, spent)| Part {
                    name: spent.name,
                    ink: spent.ink,
                    amount: project.minutes.into(),
                    text: logged_text(project.minutes),
                })
                .collect(),
            total: (
                logged_text(sheet.week.total),
                if sheet.this_week() {
                    "this week"
                } else {
                    "that week"
                },
            ),
            look: Look::Beside,
        };
        shell
            .child(card_head((title, worth(sheet)), div(), &page))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .child(ring.render(&page, window, cx)),
            )
    });
    let cells = [
        motion::rise_over("sheet-days-in", days, 60, 300).into_any_element(),
        motion::rise_over("sheet-split-in", split, 90, 300).into_any_element(),
    ];
    row([1.45, 1.], width, cells)
}
