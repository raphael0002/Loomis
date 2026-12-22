//! Home's Hours this week: a bar per day against the 8 hour goal (`Dashboard.dc.html:136-141`).
use std::time::Duration;

use domain::{WeekHours, logged_text, nearest_percent};
use gpui_kit::{
    Animation, AnimationExt, Div, FocusHandle, FontWeight, Role, Stateful, Window, div, prelude::*,
};

use super::{super::Workspace, card, title};
use crate::{motion, scale::px, theme, ui, ui::tokens};

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
/// The chart, an 8 hour bar in it, and the room over a day's label (`Dashboard.dc.html:138, 332`).
const CHART: f32 = 132.;
const EIGHT_HOURS: f32 = 101.;
const ROOM: f32 = CHART - 14. - 7.;

/// A day's bar: 101 px per 8 hours, 3 px when nothing was logged, and never past the chart's top.
fn bar_height(minutes: u32) -> f32 {
    (ui::share(minutes.into(), 480) * EIGHT_HOURS)
        .round()
        .clamp(3., ROOM)
}

/// "6h 30m", or "Nothing logged".
fn day_text(minutes: u32) -> String {
    if minutes == 0 {
        "Nothing logged".to_owned()
    } else {
        logged_text(minutes)
    }
}

/// The card: the week's total, or the hovered or focused day's, over the chart, and the
/// billable share under it.
pub(super) fn render(
    week: &WeekHours,
    hovered: Option<usize>,
    days: &[FocusHandle; 7],
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let picked = hovered.or_else(|| days.iter().position(|day| day.is_focused(window)));
    let said = picked.map_or_else(
        || logged_text(week.total),
        |at| day_text(week.days.get(at).copied().unwrap_or(0)),
    );
    let columns: Vec<Stateful<Div>> = DAYS
        .into_iter()
        .zip(week.days)
        .zip(days)
        .enumerate()
        .map(|(at, ((name, minutes), focus))| {
            let day = Day {
                at,
                name,
                minutes,
                today: at == week.today,
                hovered: hovered == Some(at),
                picked: picked == Some(at),
            };
            column(&day, focus, &page, cx)
        })
        .collect();
    card("home-hours", format!("Hours this week, {said}"), &page)
        .pt(px(13.))
        .px(px(16.))
        .pb(px(14.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .min_h(px(30.))
                .child(title("Hours this week", &page).flex_1())
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .font_features(theme::tabular())
                        .text_color(page.tx)
                        .child(said),
                ),
        )
        .child(
            div()
                .relative()
                .h(px(CHART))
                .flex()
                .gap(px(8.))
                .child(goal_line(&page))
                .child(goal_label(&page))
                .children(columns),
        )
        .child(footer(week, &page, cx))
}

fn goal_line(page: &tokens::PageColors) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .top(px(10.))
        // CSS draws a 1 px top border. GPUI's quad shader reads a 1 px box's only pixel row as
        // its bottom half, so the box is 2 px.
        .h(px(2.))
        .border_t_1()
        .border_dashed()
        .border_color(page.b4)
}

fn goal_label(page: &tokens::PageColors) -> Div {
    div()
        .absolute()
        .right_0()
        .top(px(-7.))
        .pl(px(6.))
        .bg(page.card)
        .text_size(px(11.))
        .line_height(px(14.))
        .text_color(page.mu)
        .child("8h goal")
}

/// "Billable 26h 40m · 84%" and a way to the Timesheet.
fn footer(week: &WeekHours, page: &tokens::PageColors, cx: &mut Context<Workspace>) -> Div {
    let billable = logged_text(week.billable);
    let percent = nearest_percent(week.billable.into(), week.total.into());
    let line = page.b4;
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .pt(px(12.))
        .border_t_1()
        .border_color(page.line)
        .text_size(px(13.))
        .text_color(page.mu)
        .child(
            div()
                .id("billable")
                .role(Role::Label)
                .aria_label(format!("Billable, {billable}, {percent}%"))
                .flex_1()
                .flex()
                .gap(px(3.5))
                .child("Billable")
                .child(
                    div()
                        .text_color(page.tx)
                        .font_weight(FontWeight::MEDIUM)
                        .font_features(theme::tabular())
                        .child(billable),
                )
                .child(format!("· {percent}%")),
        )
        .child(
            div()
                .id("home-open-timesheet")
                .debug_selector(|| "home-open-timesheet".to_owned())
                .role(Role::Button)
                .aria_label("Open timesheet")
                .tab_index(0)
                .rounded(px(4.))
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .focus_visible(|link| link.border_color(tokens::FOCUS_RING))
                .cursor_pointer()
                .text_color(page.tx3)
                .hover(move |link| link.underline().text_decoration_color(line))
                .on_click(cx.listener(|this, _, window, cx| this.open_timesheet(window, cx)))
                .child("Open timesheet"),
        )
}

/// One day of the chart.
struct Day {
    at: usize,
    name: &'static str,
    minutes: u32,
    today: bool,
    hovered: bool,
    /// Under the pointer or focused: the heading says its time.
    picked: bool,
}

/// A day's column: a focusable picture read as "Mon, 6h 30m", its bar over its name.
fn column(
    day: &Day,
    focus: &FocusHandle,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let at = day.at;
    let height = bar_height(day.minutes);
    let delay = 30 * u16::try_from(at).unwrap_or(0);
    let colour = if day.hovered {
        page.mu2
    } else if day.today {
        page.acc
    } else {
        page.bar
    };
    let said = if day.minutes == 0 {
        format!("{}, nothing logged", day.name)
    } else {
        format!("{}, {}", day.name, logged_text(day.minutes))
    };
    div()
        .id(("hours-day", at))
        .debug_selector(move || format!("hours-day-{at}"))
        // The design's `button` has no action, so it reads as a picture that takes focus.
        .role(Role::Image)
        .aria_label(said)
        .track_focus(focus)
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .rounded(px(8.))
        .flex()
        .flex_col()
        .justify_end()
        .gap(px(7.))
        .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
            if let Some(home) = this.home_mut() {
                home.hover_day = if *inside {
                    Some(at)
                } else {
                    home.hover_day.filter(|day| *day != at)
                };
            }
            cx.notify();
        }))
        .child(
            div()
                .flex_none()
                .w_full()
                .rounded_t(px(6.))
                .rounded_b(px(3.))
                .bg(colour)
                .with_animation(
                    ("hours-bar", at),
                    Animation::new(Duration::from_millis(u64::from(delay) + 500))
                        .with_easing(motion::delayed(delay, 500)),
                    move |bar, t| bar.h(px(height * t)),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .justify_center()
                .text_size(px(12.))
                .line_height(px(14.))
                .text_color(if day.today || day.picked {
                    page.tx
                } else {
                    page.mu
                })
                .font_weight(if day.today {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .child(day.name),
        )
}
