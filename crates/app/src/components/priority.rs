//! Priority, drawn two ways as in the design: signal bars on board cards (`Main.dc.html:122`)
//! and a coloured flag in lists and the sheet (`Main.dc.html:188`). The design knows high,
//! medium and low; Urgent draws as high in `bad`, and No priority draws nothing.
use crate::scale::px;
use domain::Priority;
use gpui_kit::{Div, ElementId, Rgba, Role, Stateful, div, prelude::*, svg};

use crate::{icons::Icon, theme::Mode, ui::tokens};

fn label(priority: Priority) -> Option<&'static str> {
    Some(match priority {
        Priority::None => return None,
        Priority::Urgent => "Urgent priority",
        Priority::High => "High priority",
        Priority::Medium => "Medium priority",
        Priority::Low => "Low priority",
    })
}

/// The three bars' colours, shortest first: the first is always `tx2`, the others `tx2` up to
/// the level and `b4` above it (`Main.dc.html:387`).
pub(crate) fn bar_colours(priority: Priority, mode: Mode) -> Option<[Rgba; 3]> {
    let t = tokens::page(mode);
    let level = match priority {
        Priority::None => return None,
        Priority::Urgent => return Some([t.bad; 3]),
        Priority::High => 3,
        Priority::Medium => 2,
        Priority::Low => 1,
    };
    Some([1, 2, 3].map(|bar| if bar <= level { t.tx2 } else { t.b4 }))
}

/// Signal bars: 3 px wide, 4, 7 and 10 px tall, 1.5 px apart, bottoms aligned.
pub(crate) fn bars(
    id: impl Into<ElementId>,
    priority: Priority,
    mode: Mode,
) -> Option<Stateful<Div>> {
    let (label, colours) = (label(priority)?, bar_colours(priority, mode)?);
    Some(
        div()
            .id(id)
            .role(Role::Image)
            .aria_label(label)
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

/// The flag's colour (`PRC`); Urgent takes `bad`.
pub(crate) fn flag_colour(priority: Priority, mode: Mode) -> Option<Rgba> {
    Some(match priority {
        Priority::None => return None,
        Priority::Urgent => tokens::page(mode).bad,
        Priority::High => tokens::PRIORITY_HIGH,
        Priority::Medium => tokens::PRIORITY_MED,
        Priority::Low => tokens::PRIORITY_LOW,
    })
}

/// The flag, `size` px (14 in the list and sheet, 13 in the Backlog).
pub(crate) fn flag(
    id: impl Into<ElementId>,
    priority: Priority,
    size: f32,
    mode: Mode,
) -> Option<Stateful<Div>> {
    let (label, colour) = (label(priority)?, flag_colour(priority, mode)?);
    Some(
        div()
            .id(id)
            .role(Role::Image)
            .aria_label(label)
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
