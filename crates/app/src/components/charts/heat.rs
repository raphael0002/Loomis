//! A square for each day, a column for each week, darker the more there was (`GitHub.dc.html:145`).
use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt, App, Div, ElementId, Rgba, Role, SharedString, Stateful, Window, div,
    prelude::*, transparent_black,
};

use super::{Walk, walk_keys};

use crate::{motion, scale::px, ui::tokens::PageColors};

const DAYS: usize = 7;

pub(crate) struct Heat {
    pub(crate) id: &'static str,
    pub(crate) label: String,
    /// Whole weeks from a Monday: how dark each day is, 0 to 4, and how it reads. `None` for a
    /// day still to come.
    pub(crate) days: Vec<Option<(usize, String)>>,
    /// None, few, some, many, most.
    pub(crate) inks: [Rgba; 5],
}

impl Heat {
    /// The map, and what the day read says: the page shows it over the map.
    pub(crate) fn render(
        self,
        page: &PageColors,
        window: &mut Window,
        cx: &mut App,
    ) -> (Stateful<Div>, Option<String>) {
        let known = self.days.iter().rposition(Option::is_some).unwrap_or(0);
        let walk = Walk::of((ElementId::from(self.id), "walk"), window, cx);
        let shown = walk.read(cx).shown(known, window);
        let said = shown
            .and_then(|at| self.days.get(at)?.as_ref())
            .map(|(_, text)| text.clone());
        let label = match &said {
            Some(said) => format!("{}. {said}", self.label),
            None => self.label.clone(),
        };
        let weeks = self.days.chunks(DAYS).enumerate().map(|(week, days)| {
            let days = days.iter().enumerate().map(|(day, kept)| {
                let at = week * DAYS + day;
                let on = walk.clone();
                let ink = kept
                    .as_ref()
                    .and_then(|(level, _)| self.inks.get(*level).copied());
                div()
                    .id((
                        ElementId::from(self.id),
                        SharedString::from(format!("day-{at}")),
                    ))
                    .debug_selector({
                        let id = self.id;
                        move || format!("{id}-day-{at}")
                    })
                    .flex_1()
                    .min_h(px(18.))
                    .rounded(px(5.))
                    .border_1()
                    .map(|square| match ink {
                        Some(ink) if shown == Some(at) => square.bg(ink).border_color(page.tx2),
                        Some(ink) => square.bg(ink).border_color(transparent_black()),
                        None => square.border_color(transparent_black()),
                    })
                    .when(kept.is_some(), |square| {
                        square.on_hover(move |over, _, cx| {
                            on.update(cx, |walk, cx| walk.point(at, *over, cx));
                        })
                    })
            });
            let delay = 22 * u16::try_from(week).unwrap_or(0);
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(days.collect::<Vec<_>>())
                .with_animation(
                    SharedString::from(format!("{}-week-{week}", self.id)),
                    Animation::new(Duration::from_millis(u64::from(delay) + 300))
                        .with_easing(motion::delayed(delay, 300)),
                    Styled::opacity,
                )
        });
        let map = div()
            .id(self.id)
            .debug_selector({
                let id = self.id;
                move || id.to_owned()
            })
            .role(Role::Image)
            .aria_label(label)
            .flex_1()
            .flex()
            .gap(px(4.))
            .children(weeks.collect::<Vec<_>>());
        (walk_keys(map, &walk, (known, DAYS), cx), said)
    }
}

/// "Fewer" to "More", in the map's colours.
pub(crate) fn scale(inks: &[Rgba; 5], page: &PageColors) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(5.))
        .text_size(px(12.))
        .text_color(page.mu)
        .child("Fewer")
        .children(
            inks.iter()
                .map(|ink| div().size(px(12.)).rounded(px(4.)).bg(*ink)),
        )
        .child("More")
}
