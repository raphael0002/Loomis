//! The cards charts stand in, and how they share a row.
use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, div, prelude::*,
    relative,
};

use crate::{
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::{
        self, Button,
        tokens::{self, PageColors},
    },
};

/// Cards side by side, each `grow` of the width and as tall as the tallest; one under the other
/// on a page of 900 px or less.
pub(crate) fn row<const N: usize>(grow: [f32; N], width: f32, cells: [AnyElement; N]) -> Div {
    let wide = width > 900.;
    let cells = grow.into_iter().zip(cells).map(|(grow, cell)| {
        div()
            .min_w_0()
            .when(wide, |cell| cell.flex_grow(grow).flex_basis(relative(0.)))
            .grid()
            .grid_cols(1)
            .child(cell)
    });
    div()
        .flex()
        .gap(px(16.))
        .when(!wide, Styled::flex_col)
        .children(cells.collect::<Vec<_>>())
}

/// A chart's card.
pub(crate) fn card(
    id: &'static str,
    label: impl Into<SharedString>,
    page: &PageColors,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Group)
        .aria_label(label)
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .pt(px(13.))
        .px(px(16.))
        .pb(px(14.))
        .flex()
        .flex_col()
        .gap(px(14.))
}

/// A chart's title and what it counts, and at the right what its pointer or latest week says.
pub(crate) fn card_head(
    (title, sub): (&'static str, impl Into<SharedString>),
    right: Div,
    page: &PageColors,
) -> Div {
    div()
        .min_h(px(30.))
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
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child(sub.into()),
                ),
        )
        .child(right)
}

/// The title of a card that needs no more said.
pub(crate) fn title(text: &'static str, page: &PageColors) -> Div {
    div()
        .min_h(px(30.))
        .flex()
        .items_center()
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .child(text)
}

/// The button of a toolbar that hides a page's charts, or shows them again.
pub(crate) fn toggle(id: &'static str, on: bool, focus: &FocusHandle, p: &Palette) -> Button {
    let page = tokens::page(p.mode);
    let name = if on { "Hide charts" } else { "Show charts" };
    ui::outlined(id, name, focus, p)
        .size(px(36.))
        .p_0()
        .justify_center()
        .rounded(px(10.))
        .border_color(page.b2)
        .when(on, |button| button.bg(page.hov))
        .child(ui::icon(
            Icon::Trend,
            15.,
            if on { page.tx } else { page.mu },
        ))
}

/// A line where a card has nothing to list.
pub(crate) fn none(id: &'static str, text: &'static str, page: &PageColors) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(text)
        .text_size(px(13.))
        .line_height(px(34.))
        .text_color(page.mu)
        .child(text)
}
