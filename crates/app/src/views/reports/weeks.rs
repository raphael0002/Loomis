//! Budget used, hours or cost of every project, week by week as running totals
//! (`Reports.dc.html:118-131`).
use crate::ui::Clickable as _;
use domain::{Currency, Day, Money, axis_top, grouped, nearest_percent};
use gpui_kit::{AnyElement, Context, Div, Role, Stateful, Window, div, prelude::*};

use super::{
    super::{Workspace, planning::date_text},
    Line, Measure, Report, Screen, WEEKS, card, card_head, ink,
};
use crate::{
    components::charts::area::{self, Area, Look, Step, grid},
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
};

/// The axis of Budget used ends here while no project is further over its budget.
const PERCENT_TOP: u64 = 120;

impl Measure {
    /// The card's title.
    const fn title(self) -> &'static str {
        match self {
            Self::Used => "Budget used by project",
            Self::Hours => "Hours by project",
            Self::Cost => "Cost by project",
        }
    }
}

/// A project's running total at the end of each of the last eight weeks, in the unit of
/// `measure`: percent, minutes or minor units.
pub(super) fn values(line: &Line, measure: Measure) -> Option<Vec<i64>> {
    let weekly = line.weekly.as_ref()?;
    match measure {
        Measure::Hours => Some(weekly.minutes.clone()),
        Measure::Cost => weekly.cost.clone(),
        Measure::Used => {
            let budget = line.budget?;
            let spent = if budget.money {
                weekly.cost.as_ref()?
            } else {
                &weekly.minutes
            };
            let percent = |spent: &i64| nearest_percent(*spent, budget.amount).into();
            Some(spent.iter().map(percent).collect())
        }
    }
}

/// An amount of `measure` in words.
fn said(amount: i64, measure: Measure, currency: Option<Currency>) -> String {
    match (measure, currency) {
        (Measure::Cost, Some(currency)) => Money::new(amount, currency).short(),
        (Measure::Used, _) => format!("{amount}%"),
        _ => super::hours(amount),
    }
}

/// The axis: where it ends and its steps in words.
fn axis(most: i64, measure: Measure, currency: Option<Currency>) -> (i64, Vec<(f32, String)>) {
    let whole = |n: i64| u64::try_from(n).unwrap_or(0);
    let signed = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    match (measure, currency) {
        (Measure::Used, _) => {
            let top = if whole(most) <= PERCENT_TOP {
                PERCENT_TOP
            } else {
                axis_top(whole(most))
            };
            (signed(top), grid(top, |n| format!("{n}%")))
        }
        (Measure::Cost, _) => amount_axis(most, currency),
        (Measure::Hours, _) => amount_axis(most, None),
    }
}

/// The same for money in `currency`, or for minutes without one.
pub(in crate::views) fn amount_axis(
    most: i64,
    currency: Option<Currency>,
) -> (i64, Vec<(f32, String)>) {
    let whole = |n: i64| u64::try_from(n).unwrap_or(0);
    let signed = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    if let Some(currency) = currency {
        let top = axis_top(whole(most));
        let text = |n| Money::new(signed(n), currency).brief();
        (signed(top), grid(top, text))
    } else {
        let top = axis_top(whole(most).div_ceil(60));
        let text = |n| format!("{} h", grouped(n));
        (signed(top.saturating_mul(60)), grid(top, text))
    }
}

/// A project's chip: a press hides its line or brings it back, the pointer brings it forward.
fn chip(
    at: usize,
    line: &Line,
    (hidden, value): (bool, String),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let project = line.project;
    let state = if hidden { "hidden" } else { "shown" };
    let colour = ink(line, p);
    div()
        .id(("reports-chip", at))
        .debug_selector(move || format!("reports-chip-{at}"))
        .role(Role::Button)
        .aria_label(format!("{}, {value}, {state}", line.name))
        .aria_selected(!hidden)
        .tab_index(0)
        .h(px(30.))
        .px(px(11.))
        .rounded_full()
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .hover(move |chip| chip.bg(page.hov))
        .focus_visible(|chip| chip.border_color(tokens::FOCUS_RING))
        .flex()
        .items_center()
        .gap(px(7.))
        .clickable()
        .whitespace_nowrap()
        .text_size(px(12.5))
        .text_color(if hidden { page.mu } else { page.tx })
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(screen) = &mut this.reports {
                if !screen.hidden.remove(&project) {
                    screen.hidden.insert(project);
                }
                screen.over = None;
                cx.notify();
            }
        }))
        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
            if let Some(screen) = &mut this.reports {
                screen.over = if *over && !hidden {
                    Some(project)
                } else {
                    screen.over.filter(|was| *was != project)
                };
                cx.notify();
            }
        }))
        .child(div().flex_none().size(px(8.)).rounded_full().bg(if hidden {
            colour.opacity(0.25)
        } else {
            colour
        }))
        .child(line.name.clone())
        .child(div().text_color(page.mu).child(value))
}

/// A sentence in the chart's place.
fn note(text: &'static str, page: &tokens::PageColors) -> AnyElement {
    div()
        .id("reports-weeks-note")
        .role(Role::Label)
        .aria_label(text)
        .h(px(260.))
        .flex()
        .items_center()
        .justify_center()
        .text_center()
        .text_size(px(13.))
        .text_color(page.mu)
        .child(text)
        .into_any_element()
}

/// The first day of the week `ago` weeks before the one ending `today`.
fn week(today: Day, ago: usize) -> Day {
    today.plus(-6 - 7 * i32::try_from(ago).unwrap_or(0))
}

/// The card.
pub(super) fn render(
    report: &Report,
    screen: &Screen,
    thin: bool,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (measure, currency, today) = (screen.measure, report.currency, report.today);
    let shown = usize::from(screen.weeks);
    let from = usize::from(WEEKS).saturating_sub(shown);
    let known: Vec<(&Line, Vec<i64>)> = report
        .lines
        .iter()
        .filter_map(|line| Some((line, values(line, measure)?.split_off(from))))
        .collect();
    let chips: Vec<_> = known
        .iter()
        .enumerate()
        .map(|(at, (line, weeks))| {
            let value = said(weeks.last().copied().unwrap_or(0), measure, currency);
            let hidden = screen.hidden.contains(&line.project);
            chip(at, line, (hidden, value), p, cx)
        })
        .collect();
    let drawn: Vec<_> = known
        .iter()
        .filter(|(line, _)| !screen.hidden.contains(&line.project))
        .collect();
    let most = known.iter().flat_map(|(_, weeks)| weeks).copied().max();
    let (top, grid) = axis(most.unwrap_or(0), measure, currency);
    let body = if known.is_empty() {
        note(
            report
                .missing
                .unwrap_or("Set a budget in Time & budget to follow it here."),
            &page,
        )
    } else {
        let lines = drawn.iter().map(|(line, weeks)| area::Line {
            name: line.name.clone().into(),
            ink: ink(line, p),
            points: weeks
                .iter()
                .map(|n| Some((ui::share(*n, top), said(*n, measure, currency))))
                .collect(),
            quiet: false,
        });
        Area {
            id: "reports-weeks",
            label: format!("{}, running total, week by week", measure.title()),
            play: format!("{}-{shown}", measure.title()),
            plot: 260.,
            look: Look::Lines((measure == Measure::Used).then(|| ui::share(100, top))),
            grid,
            steps: (0..shown)
                .rev()
                .map(|ago| {
                    let day = date_text(week(today, ago), today);
                    Step {
                        long: format!("Week of {day}"),
                        short: day,
                    }
                })
                .collect(),
            lines: lines.collect(),
            over: drawn
                .iter()
                .position(|(line, _)| Some(line.project) == screen.over),
            thin,
        }
        .render(&page, window, cx)
        .into_any_element()
    };
    card("reports-weeks-card", measure.title(), &page)
        .pt(px(13.))
        .px(px(16.))
        .pb(px(14.))
        .gap(px(14.))
        .font_features(theme::tabular())
        .child(card_head(
            measure.title(),
            Some("Running total, week by week"),
            &page,
        ))
        .when(!chips.is_empty(), |card| {
            card.child(div().flex().flex_wrap().gap(px(6.)).children(chips))
        })
        .child(body)
}
