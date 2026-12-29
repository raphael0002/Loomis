//! A bar for each day, stacked by project (`stk`, `Dashboard.dc.html:162-165, 297`).
use crate::ui::Clickable as _;
use std::{rc::Rc, time::Duration};

use gpui_kit::{
    Animation, AnimationExt, App, Div, ElementId, FontWeight, Rgba, Role, SharedString, Stateful,
    Toggled, Window, div, prelude::*, relative,
};

use super::{Spot, dashes, stop, swatch, tip, tip_row};
use crate::{motion, scale::px, theme, ui::tokens::PageColors};

/// The room for a day's name under the bars.
const NAMES: f32 = 26.;

/// One project's piece of a bar.
pub(crate) struct Part {
    pub(crate) name: SharedString,
    pub(crate) ink: Rgba,
    /// Of the plot's height.
    pub(crate) share: f32,
    pub(crate) text: String,
}

pub(crate) struct Bar {
    pub(crate) short: SharedString,
    pub(crate) long: String,
    pub(crate) today: bool,
    pub(crate) total: String,
    /// From the bottom up, without the empty ones.
    pub(crate) parts: Vec<Part>,
}

pub(crate) struct Stacked {
    pub(crate) id: &'static str,
    pub(crate) label: String,
    /// What is drawn; the bars grow again when it changes.
    pub(crate) play: String,
    pub(crate) bars: Vec<Bar>,
    /// The bars' height.
    pub(crate) plot: f32,
    /// A dashed line to reach, and its name.
    pub(crate) goal: Option<(f32, &'static str)>,
    /// What a day without parts is read as.
    pub(crate) none: &'static str,
    /// Whether only every second day has its name under it.
    pub(crate) sparse: bool,
    pub(crate) pick: Option<Pick>,
}

/// What a press on the bar at an index does.
type Press = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Bars that are pressed: the one that is on, and what a press on one does.
pub(crate) struct Pick {
    pub(crate) on: Option<usize>,
    pub(crate) go: Press,
}

impl Stacked {
    pub(crate) fn render(
        self,
        page: &PageColors,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let spot = Spot::of(
            (ElementId::from(self.id), "spot"),
            self.bars.len(),
            window,
            cx,
        );
        let shown = spot.read(cx).shown(window);
        let plot = self.plot;
        let goal = self.goal.map(|(goal, name)| {
            let line = div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(NAMES + plot * goal - 1.))
                .h(px(1.))
                .child(dashes(page.mu2, 1.));
            let name = div()
                .absolute()
                .right_0()
                .bottom(px(NAMES + 3. + plot * goal))
                .pl(px(6.))
                .bg(page.card)
                .text_size(px(11.5))
                .line_height(px(14.))
                .text_color(page.mu)
                .child(name);
            [line, name]
        });
        let on = self.pick.as_ref().and_then(|pick| pick.on);
        let columns: Vec<_> = self
            .bars
            .iter()
            .enumerate()
            .map(|(at, bar)| {
                let column = div()
                    .id((
                        ElementId::from(self.id),
                        SharedString::from(format!("bar-{at}")),
                    ))
                    .debug_selector({
                        let id = self.id;
                        move || format!("{id}-bar-{at}")
                    })
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .rounded(px(10.))
                    .flex()
                    .flex_col()
                    .justify_end()
                    .gap(px(8.))
                    .child(self.bar(at, bar, shown == Some(at), page))
                    .child(self.day_name(at, bar, shown == Some(at) || on == Some(at), page));
                let column = stop(column, at, said(bar, self.none), &spot, cx);
                let Some(pick) = &self.pick else {
                    return column;
                };
                let go = Rc::clone(&pick.go);
                column
                    .role(Role::Button)
                    .aria_toggled(Toggled::from(on == Some(at)))
                    .clickable()
                    .on_click(move |_, window, cx| go(at, window, cx))
            })
            .collect();
        let tip = shown
            .and_then(|at| Some((at, self.bars.get(at)?)))
            .filter(|(_, bar)| !bar.parts.is_empty())
            .map(|(at, bar)| beside(at, self.bars.len(), bar, page));
        div()
            .id(self.id)
            .debug_selector({
                let id = self.id;
                move || id.to_owned()
            })
            .role(Role::Group)
            .aria_label(self.label.clone())
            .relative()
            .flex_none()
            .w_full()
            .h(px(plot + 40.))
            .child(div().size_full().flex().gap(px(8.)).children(columns))
            .children(goal.into_iter().flatten())
            .children(tip)
    }

    fn bar(&self, at: usize, bar: &Bar, shown: bool, page: &PageColors) -> Div {
        let total: f32 = bar.parts.iter().map(|part| part.share).sum();
        let last = bar.parts.len().saturating_sub(1);
        // Clipping is square in GPUI, so the end pieces carry the bar's round corners.
        let parts = bar.parts.iter().enumerate().map(|(at, part)| {
            div()
                .w_full()
                .min_h_0()
                .flex_grow(part.share)
                .flex_shrink(1.)
                .flex_basis(px(0.))
                .bg(part.ink)
                .when(at == 0, |part| part.rounded_b(px(9.)))
                .when(at == last, |part| part.rounded_t(px(9.)))
        });
        let height = if total > 0. {
            total.clamp(0.03, 1.)
        } else {
            0.
        };
        let delay = 35 * u16::try_from(at).unwrap_or(0);
        let on = self.pick.as_ref().and_then(|pick| pick.on);
        let stack = div()
            .when(on.is_some_and(|on| on != at), |stack| stack.opacity(0.35))
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .flex()
            .flex_col_reverse()
            .gap(px(2.))
            .children(parts.collect::<Vec<_>>())
            .with_animation(
                SharedString::from(format!("{}-grow-{at}-{}", self.id, self.play)),
                Animation::new(Duration::from_millis(u64::from(delay) + 500))
                    .with_easing(motion::delayed(delay, 500)),
                move |stack, t| stack.h(relative(height * t)),
            );
        div()
            .relative()
            .flex_none()
            .h(px(self.plot))
            .rounded(px(9.))
            .bg(if on == Some(at) {
                page.info_bg
            } else if shown {
                page.hov
            } else {
                page.soft
            })
            .child(stack)
    }

    fn day_name(&self, at: usize, bar: &Bar, shown: bool, page: &PageColors) -> Div {
        let named = !self.sparse || at.is_multiple_of(2);
        div()
            .flex_none()
            .h(px(18.))
            .flex()
            .justify_center()
            .whitespace_nowrap()
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(if bar.today || shown { page.tx } else { page.mu })
            .font_weight(if bar.today {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .children(named.then(|| bar.short.clone()))
    }
}

/// "Monday, Dec 7, 7h 45m: Website relaunch 5h, Mobile app 2h 45m".
fn said(bar: &Bar, none: &str) -> String {
    if bar.parts.is_empty() {
        return format!("{}, {none}", bar.long);
    }
    let parts: Vec<String> = bar
        .parts
        .iter()
        .map(|part| format!("{} {}", part.name, part.text))
        .collect();
    format!("{}, {}: {}", bar.long, bar.total, parts.join(", "))
}

/// The day's projects, at the bar's right in the first half and at its left after.
fn beside(at: usize, count: usize, bar: &Bar, page: &PageColors) -> Div {
    let title = div()
        .flex()
        .gap(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(div().flex_1().child(bar.long.clone()))
        .child(
            div()
                .font_features(theme::tabular())
                .child(bar.total.clone()),
        );
    let rows = bar.parts.iter().rev();
    let body = tip(150., page).child(title).children(rows.map(|part| {
        tip_row(
            part.name.clone(),
            part.text.clone(),
            (swatch(8., part.ink), page.tx),
            page,
        )
    }));
    let edge = |at: usize| super::across(at, count + 1);
    let place = div().absolute().bottom(px(44.));
    if at * 2 + 1 >= count {
        place.right(relative(1. - edge(at))).mr(px(4.)).child(body)
    } else {
        place.left(relative(edge(at + 1))).ml(px(4.)).child(body)
    }
}
