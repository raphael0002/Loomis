//! The sign-in screen's right half: the film of the app at work over what Loomis does.

use crate::scale::px;
use gpui_kit::{
    Div, FontWeight, Rgba, div, linear_color_stop, linear_gradient, prelude::*, relative,
};

use super::film;
use crate::{
    icons::Icon,
    theme,
    ui::{self, tokens},
};

/// Where this computer keeps the sign-in.
const VAULT: Option<&str> = if cfg!(windows) {
    Some("Tokens are stored in Windows Credential Manager.")
} else if cfg!(target_os = "macos") {
    Some("Tokens are stored in the macOS Keychain.")
} else {
    None
};

/// `flex: 1 1 440px; max-width: 660px; min-height: 640px` (`SignIn.dc.html:139`), with the film
/// at second `at`. Under the form, in a narrow window, it takes the whole width.
pub(super) fn panel(p: &theme::Palette, at: f32, beside: bool) -> Div {
    let page = tokens::page(p.mode);
    let fill = match p.mode {
        theme::Mode::Light => p.well,
        theme::Mode::Dark => page.thead,
    };
    div()
        .debug_selector(|| "showcase".to_owned())
        .relative()
        .flex_grow(1.)
        .flex_shrink(1.)
        .flex_basis(px(440.))
        .min_h(px(640.))
        .m(px(16.))
        .when(beside, |panel| panel.max_w(px(660.)).ml_0())
        .rounded(px(18.))
        .border_1()
        .border_color(page.b1)
        .bg(fill)
        .overflow_hidden()
        .child(film::wall(at, &page, fill))
        .child(foot(fill, &page))
        // Inside the panel's 1 px edge.
        .child(film::corners(17., page.bg))
}

/// What Loomis does, over a fade to the panel's fill (`SignIn.dc.html:264-268`).
fn foot(fill: Rgba, page: &tokens::PageColors) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .pt(px(140.))
        .px(px(40.))
        .pb(px(34.))
        .bg(linear_gradient(
            180.,
            linear_color_stop(fill.opacity(0.), 0.),
            // 0.58 in the design, whose wall holds still: here words pass behind the line under it.
            linear_color_stop(fill, 0.4),
        ))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .font_family(theme::MONO)
                .text_size(px(12.))
                .line_height(relative(1.3))
                .text_color(page.acc_tx)
                .child("Loomis workspace"),
        )
        .child(
            div()
                // 28 px in the design, whose letters sit closer: GPUI has no letter-spacing, and
                // at 28 the line breaks.
                .text_size(px(26.))
                .line_height(relative(1.2))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Plan the work, track the time, know the cost."),
        )
        .child(
            div()
                .line_height(relative(1.55))
                .text_color(page.tx3)
                .child(
                    "Boards, timelines, time tracking and budgets in one fast desktop app, with \
                     GitHub built in.",
                ),
        )
        .children(VAULT.map(|vault| {
            div()
                .mt(px(4.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .line_height(relative(1.3))
                .text_color(page.mu2)
                .child(ui::icon(Icon::Vault, 14., page.mu2))
                .child(vault)
        }))
}
