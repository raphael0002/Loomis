//! The sign-in screen's right half: a still of the app's cards over what Loomis does.

use crate::scale::px;
use gpui_kit::{
    Div, FontWeight, Rgba, div, linear_color_stop, linear_gradient, prelude::*, relative,
};

use crate::{
    icons::Icon,
    theme,
    ui::{self, tokens},
};

/// Where this computer keeps the sign-in; only Windows has a store yet.
const VAULT: Option<&str> = if cfg!(windows) {
    Some("Tokens are stored in Windows Credential Manager.")
} else {
    None
};

/// `flex: 1 1 440px; max-width: 660px; min-height: 640px` (`SignIn.dc.html:139`). The design's
/// tilted windows need a 3D transform GPUI does not have, so the cards lie flat.
pub(super) fn panel(p: &theme::Palette) -> Div {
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
        .max_w(px(660.))
        .min_h(px(640.))
        .mt(px(16.))
        .mr(px(16.))
        .mb(px(16.))
        .rounded(px(18.))
        .border_1()
        .border_color(page.b1)
        .bg(fill)
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .inset_0()
                .px(px(28.))
                .pt(px(28.))
                .flex()
                .gap(px(16.))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(project_card(p))
                        .child(inbox_card(p)),
                )
                .child(
                    div()
                        .flex_1()
                        .pt(px(40.))
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .child(board_card(p))
                        .child(reports_card(p)),
                ),
        )
        .child(foot(fill, &page))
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
            linear_color_stop(fill, 0.58),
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
                .text_size(px(27.))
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

fn card(title: &'static str, p: &theme::Palette) -> Div {
    div()
        .flex_none()
        .rounded(px(12.))
        .border_1()
        .border_color(p.card_border)
        .bg(p.card)
        .p(px(14.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .text_size(px(11.5))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
}

fn small(text: &'static str, color: Rgba) -> Div {
    div().text_size(px(10.5)).text_color(color).child(text)
}

fn project_card(p: &theme::Palette) -> Div {
    let figure = |name: &'static str, value: &'static str| {
        div()
            .flex_1()
            .rounded(px(8.))
            .border_1()
            .border_color(p.card_border)
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(small(name, p.text_muted))
            .child(
                div()
                    .font_family(theme::MONO)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(value),
            )
    };
    card("Website relaunch", p)
        .child(
            div()
                .flex()
                .gap(px(8.))
                .child(figure("Progress", "68%"))
                .child(figure("Logged", "126 h"))
                .child(figure("Budget", "$18,420")),
        )
        .child(ui::meter(&[(0.68, p.accent)], p))
}

fn inbox_card(p: &theme::Palette) -> Div {
    let row = |name: &'static str, text: &'static str, color: Rgba| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().size(px(7.)).rounded_full().bg(color))
            .child(div().font_weight(FontWeight::MEDIUM).child(name))
            .child(small(text, p.text_muted))
    };
    card("Inbox", p)
        .child(row("Roman", "assigned you WEB-182", p.accent))
        .child(row("Dev", "commented on WEB-190", theme::LIVE))
        .child(row("Budget", "Website is at 80%", p.warn))
}

fn board_card(p: &theme::Palette) -> Div {
    let issue = |key: &'static str, title: &'static str| {
        div()
            .rounded(px(8.))
            .border_1()
            .border_color(p.card_border)
            .px(px(10.))
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(small(key, p.text_faint).font_family(theme::MONO))
            .child(div().child(title))
    };
    card("In progress", p)
        .child(issue("WEB-187", "Timeline zoom"))
        .child(issue("WEB-190", "Drag and drop"))
        .child(issue("WEB-192", "Google sign-in"))
}

fn reports_card(p: &theme::Palette) -> Div {
    let bars = [0.45_f32, 0.7, 0.55, 0.9, 0.62, 0.8];
    card("Reports", p)
        .child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .child(small("Hours logged", p.text_muted))
                .child(
                    div()
                        .font_family(theme::MONO)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("1,046 h"),
                ),
        )
        .child(
            div()
                .h(px(56.))
                .flex()
                .items_end()
                .gap(px(6.))
                .children(bars.into_iter().map(|share| {
                    div()
                        .flex_1()
                        .h(px(56. * share))
                        .rounded_t(px(3.))
                        .bg(p.accent)
                        .opacity(0.35 + share * 0.6)
                })),
        )
}
