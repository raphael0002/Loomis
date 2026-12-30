//! Priority, drawn as signal bars on cards and rows (`Main.dc.html:122`), as a flag in lists and
//! the sheet (`Main.dc.html:188`), and down the edge of a task that asks to be looked at. Each
//! level has one colour everywhere; No priority draws nothing.
use crate::scale::px;
use domain::{Priority, Urgency};
use gpui_kit::{
    AnimationExt as _, Div, ElementId, FontWeight, Rgba, Role, SpringAnimation, Stateful, div,
    linear_color_stop, linear_gradient, prelude::*, svg,
};

use crate::{icons::Icon, motion, theme::Mode, ui::tokens};

/// Its name, and the colours of its marks and of its words.
fn look(priority: Priority, mode: Mode) -> Option<(&'static str, Rgba, Rgba)> {
    let [urgent, high, medium, low] = tokens::priorities(mode);
    let (name, (mark, words)) = match priority {
        Priority::None => return None,
        Priority::Urgent => ("Urgent", urgent),
        Priority::High => ("High", high),
        Priority::Medium => ("Medium", medium),
        Priority::Low => ("Low", low),
    };
    Some((name, mark, words))
}

/// The three bars' colours, shortest first: the priority's up to its level, `b4` above it.
pub(crate) fn bar_colours(priority: Priority, mode: Mode) -> Option<[Rgba; 3]> {
    let (_, mark, _) = look(priority, mode)?;
    let level = match priority {
        Priority::Low => 1,
        Priority::Medium => 2,
        _ => 3,
    };
    let off = tokens::page(mode).b4;
    Some([1, 2, 3].map(|bar| if bar <= level { mark } else { off }))
}

/// Signal bars: 3 px wide, 4, 7 and 10 px tall, 1.5 px apart, bottoms aligned.
pub(crate) fn bars(
    id: impl Into<ElementId>,
    priority: Priority,
    mode: Mode,
) -> Option<Stateful<Div>> {
    let ((name, ..), colours) = (look(priority, mode)?, bar_colours(priority, mode)?);
    Some(
        div()
            .id(id)
            .role(Role::Image)
            .aria_label(format!("{name} priority"))
            .flex_none()
            .flex()
            .items_end()
            .gap(px(1.5))
            .h(px(10.))
            .children(
                colours
                    .into_iter()
                    .zip([4., 7., 10.])
                    .map(|(colour, height)| {
                        div().w(px(3.)).h(px(height)).rounded(px(1.)).bg(colour)
                    }),
            ),
    )
}

/// The bars of a card, with the priority's name beside them while the task presses.
pub(crate) fn tag(
    id: impl Into<ElementId>,
    priority: Priority,
    urgency: Option<Urgency>,
    mode: Mode,
) -> Option<Div> {
    let ((name, mark, words), bars) = (look(priority, mode)?, bars(id, priority, mode)?);
    let pressing = urgency.is_some_and(|urgency| urgency.pressing);
    let tag = div().flex_none().flex().items_center().child(bars);
    Some(tag.when(pressing, |tag| {
        tag.h(px(18.))
            .px(px(7.))
            .gap(px(5.))
            .rounded_full()
            .bg(mark.opacity(0.12))
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(words)
            .child(name)
    }))
}

/// The frame of a card whose task presses, at rest and under the pointer.
pub(crate) fn frame(urgency: Option<Urgency>, mode: Mode) -> Option<(Rgba, Rgba)> {
    let urgency = urgency.filter(|urgency| urgency.pressing)?;
    let (_, mark, _) = look(urgency.level, mode)?;
    Some((mark.opacity(0.45), mark.opacity(0.8)))
}

/// The bar down a row's left edge in its priority's colour, and the `wash` from there.
pub(crate) fn edge(id: impl Into<ElementId>, urgency: Option<Urgency>, mode: Mode) -> Option<Div> {
    let (_, mark, _) = look(urgency?.level, mode)?;
    let bar = div()
        .debug_selector(|| "priority-bar".to_owned())
        .absolute()
        .left_0()
        .top(px(9.))
        .bottom(px(9.))
        .w(px(3.))
        .rounded_r(px(3.))
        .bg(mark);
    Some(wash(id, urgency, 0., mode)?.child(bar))
}

/// While a task presses, a wash of its priority's colour runs in from the left, and comes and goes
/// softly as that changes. It lies under what the row or card shows, whose corners are `round`.
pub(crate) fn wash(
    id: impl Into<ElementId>,
    urgency: Option<Urgency>,
    round: f32,
    mode: Mode,
) -> Option<Div> {
    let Urgency { level, pressing } = urgency?;
    let (name, mark, _) = look(level, mode)?;
    let target = if pressing { 1. } else { 0. };
    let spring = SpringAnimation::new(motion::EXPAND_SPRING)
        .to(target)
        .from(target)
        .with_epsilon(0.01);
    let wash =
        div()
            .absolute()
            .inset_0()
            .rounded(px(round))
            .with_spring(id, spring, move |wash, t| {
                let from = linear_color_stop(mark.opacity(0.11 * t.clamp(0., 1.)), 0.);
                wash.bg(linear_gradient(
                    90.,
                    from,
                    linear_color_stop(mark.opacity(0.), 0.6),
                ))
            });
    let state = if pressing { "pressing" } else { "calm" };
    Some(
        div()
            .debug_selector(move || format!("edge-{name}-{state}"))
            .absolute()
            .inset_0()
            .child(wash),
    )
}

/// The flag, `size` px (14 in the list and sheet, 13 in the Backlog).
pub(crate) fn flag(
    id: impl Into<ElementId>,
    priority: Priority,
    size: f32,
    mode: Mode,
) -> Option<Stateful<Div>> {
    let (name, colour, _) = look(priority, mode)?;
    Some(
        div()
            .id(id)
            .role(Role::Image)
            .aria_label(format!("{name} priority"))
            .flex_none()
            .child(
                svg()
                    .path(Icon::PriorityFlag.path())
                    .size(px(size))
                    .text_color(colour),
            ),
    )
}

#[cfg(test)]
mod tests;
