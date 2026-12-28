//! The months of a year and the years, for a day that is far from the month on view.
use std::ops::Range;

use domain::Day;
use gpui_kit::{Div, FontWeight, Role, Toggled, div, prelude::*, transparent_black};

use super::{CELL, Month, WEEK, month_name, months_on};
use crate::{
    scale::px,
    theme,
    ui::tokens,
    views::planning::{MONTHS, today},
};

/// How many stand side by side.
pub(super) const ACROSS: i32 = 3;
/// How many years are on view: as many as there are months.
pub(super) const YEARS: i32 = 12;
/// Any page of years begins some pages from here.
const FIRST: i32 = 2020;
/// As tall as the weeks of a month with their weekdays, so nothing jumps.
const ROW: f32 = (WEEK + CELL * 6.) / 4.;

/// The years on view together with `year`.
pub(super) const fn years(year: i32) -> Range<i32> {
    let first = FIRST + (year - FIRST).div_euclid(YEARS) * YEARS;
    first..first + YEARS
}

/// A month or a year to pick.
struct Cell {
    name: String,
    /// What a screen reader hears.
    whole: String,
    /// The first day of it, and of what comes after it.
    from: Day,
    until: Day,
    /// The day the arrow keys go on from.
    day: Day,
}

impl Month {
    pub(super) fn months(&self, walked: bool, p: &theme::Palette, cx: &mut Context<Self>) -> Div {
        let (year, month, _) = self.cursor.ymd();
        let now = i32::try_from(month).unwrap_or(1);
        let cells = (1..=12_i32).filter_map(|at| {
            let month = u32::try_from(at).ok()?;
            let from = Day::from_ymd(year, month, 1)?;
            Some(Cell {
                name: MONTHS[(month as usize).saturating_sub(1) % 12].to_owned(),
                whole: format!("{} {year}", month_name(month)),
                from,
                until: months_on(from, 1),
                day: months_on(self.cursor, at - now),
            })
        });
        self.grid(cells.collect(), walked, p, cx)
    }

    pub(super) fn years(&self, walked: bool, p: &theme::Palette, cx: &mut Context<Self>) -> Div {
        let (now, ..) = self.cursor.ymd();
        let cells = years(now).filter_map(|year| {
            let from = Day::from_ymd(year, 1, 1)?;
            Some(Cell {
                name: year.to_string(),
                whole: year.to_string(),
                from,
                until: months_on(from, 12),
                day: months_on(self.cursor, 12 * (year - now)),
            })
        });
        self.grid(cells.collect(), walked, p, cx)
    }

    fn grid(
        &self,
        cells: Vec<Cell>,
        walked: bool,
        p: &theme::Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut cells = cells.into_iter();
        let rows = (0..4).map(|_| {
            let row = cells.by_ref().take(3);
            let row: Vec<_> = row.map(|cell| self.cell(cell, walked, p, cx)).collect();
            div().h(px(ROW)).flex().items_center().children(row)
        });
        div().children(rows.collect::<Vec<_>>())
    }

    fn cell(
        &self,
        cell: Cell,
        walked: bool,
        p: &theme::Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let page = tokens::page(p.mode);
        let hov = page.hov;
        let held = |day: Day| (cell.from..cell.until).contains(&day);
        let on = self.from.is_some_and(held) || self.to.is_some_and(held);
        let now = held(today());
        let days = cell.until.days() - cell.from.days();
        // Dimmed, but it may be walked through to one that has some.
        let free = (0..days).any(|at| (self.allowed)(cell.from.plus(at)));
        let ink = if on {
            p.on_accent
        } else if !free {
            page.mu.opacity(0.4)
        } else if now {
            p.accent_text
        } else {
            page.tx
        };
        let ring = if walked && held(self.cursor) {
            tokens::FOCUS_RING.into()
        } else {
            transparent_black()
        };
        let mut label = cell.whole;
        if !free {
            label.push_str(", no day available");
        }
        let (name, day) = (cell.name, cell.day);
        let selector = format!("pick-{name}");
        div()
            .id(selector.clone())
            .debug_selector(move || selector)
            .role(Role::Button)
            .aria_label(label)
            .aria_toggled(Toggled::from(on))
            .flex_1()
            .h(px(38.))
            .mx(px(2.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .border_1()
            .border_color(ring)
            .text_size(px(13.))
            .text_color(ink)
            .cursor_pointer()
            .when(now || on, |cell| cell.font_weight(FontWeight::SEMIBOLD))
            .when(on, |cell| cell.bg(p.accent))
            .when(!on, |cell| cell.hover(move |cell| cell.bg(hov)))
            .active(|cell| cell.opacity(tokens::PRESSED))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.go_to(day, cx);
                this.enter(window, cx);
            }))
            .child(name)
    }
}
