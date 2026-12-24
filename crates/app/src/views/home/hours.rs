//! Home's own week: each day by project against 8 hours (`Dashboard.dc.html:161-165`).
use domain::{DAY_TARGET_MINUTES, WeekHours, logged_text, nearest_percent};
use gpui_kit::{Div, Rgba, SharedString, Stateful, Window, div, prelude::*};

use super::{
    super::{
        Workspace,
        planning::{WEEKDAYS, date_text},
    },
    card, quiet, subtitle, title,
};
use crate::{
    components::charts::stacked::{Bar, Part, Stacked},
    scale::px,
    theme::Palette,
    ui::{self, tokens},
};

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
/// What a full bar holds: an hour more than the goal, or the longest day when that is more.
const FULL: u32 = DAY_TARGET_MINUTES + 60;

/// A project's minutes on each day of the week.
pub(in super::super) struct Spent {
    pub(in super::super) name: SharedString,
    pub(in super::super) ink: Rgba,
    pub(in super::super) days: [u32; 7],
}

/// The week's bars. Unless `whole`, the weekend has none while nothing was logged on it.
pub(in super::super) fn bars(
    id: &'static str,
    play: String,
    week: &WeekHours,
    spent: &[Spent],
    whole: bool,
) -> Stacked {
    let longest = week.days.iter().copied().max().unwrap_or(0);
    let full = i64::from(longest.max(FULL));
    let shown = week.days.iter().rposition(|minutes| *minutes > 0);
    let shown = if whole {
        6
    } else {
        shown.unwrap_or(0).max(week.today).clamp(4, 6)
    };
    let bars = DAYS.iter().zip(week.days).enumerate().take(shown + 1);
    Stacked {
        id,
        label: format!("Each day by project, {} in all", logged_text(week.total)),
        play,
        plot: 176.,
        goal: Some((ui::share(DAY_TARGET_MINUTES.into(), full), "8 hours")),
        none: "nothing logged",
        sparse: false,
        pick: None,
        bars: bars
            .map(|(at, (name, minutes))| Bar {
                short: SharedString::from(*name),
                long: format!(
                    "{}, {}",
                    WEEKDAYS[at],
                    date_text(
                        week.monday.plus(i32::try_from(at).unwrap_or(0)),
                        week.monday
                    )
                ),
                today: at == week.today,
                total: logged_text(minutes),
                parts: spent
                    .iter()
                    .filter(|project| project.days[at] > 0)
                    .map(|project| Part {
                        name: project.name.clone(),
                        ink: project.ink,
                        share: ui::share(project.days[at].into(), full),
                        text: logged_text(project.days[at]),
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// The card: the week's total and how much of it is billable, over its days.
pub(super) fn render(
    week: &WeekHours,
    spent: &[Spent],
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let total = logged_text(week.total);
    let said = if week.total == 0 {
        "Nothing logged yet".to_owned()
    } else {
        let billable = nearest_percent(week.billable.into(), week.total.into());
        format!("{total}, {billable}% billable")
    };
    let chart = bars("home-days", String::new(), week, spent, false).render(&page, window, cx);
    card("home-hours", format!("Hours this week, {said}"), &page)
        .h_full()
        .pt(px(13.))
        .px(px(16.))
        .pb(px(14.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(12.))
                .gap_y(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(140.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(title("Your hours this week", &page))
                        .child(subtitle(said, &page)),
                )
                .child(
                    quiet("home-open-timesheet", "Open timesheet", &page).on_click(
                        cx.listener(|this, _, window, cx| this.open_timesheet(window, cx)),
                    ),
                ),
        )
        .child(chart)
}
