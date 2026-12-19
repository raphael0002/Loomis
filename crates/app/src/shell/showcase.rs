//! The sign-in screen's right half: a still of the app's cards over what Loomis does.

use crate::scale::px;
use gpui_kit::{Div, FontWeight, Rgba, div, prelude::*};

use crate::{icons::Icon, theme, ui};

/// Where this computer keeps the sign-in; only Windows has a store yet.
const VAULT: Option<&str> = if cfg!(windows) {
    Some("Tokens are stored in Windows Credential Manager.")
} else {
    None
};

pub(super) fn panel(p: &theme::Palette) -> Div {
    div()
        .flex_1()
        .m(px(12.))
        .rounded(px(16.))
        .border_1()
        .border_color(p.border)
        .bg(p.well)
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .px(px(28.))
                .pt(px(28.))
                .flex()
                .gap(px(16.))
                .opacity(0.9)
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
        .child(
            div()
                .flex_none()
                .px(px(40.))
                .pt(px(28.))
                .pb(px(36.))
                .flex()
                .flex_col()
                .child(
                    div()
                        .font_family(theme::MONO)
                        .text_size(px(12.))
                        .text_color(p.accent_text)
                        .child("Loomis workspace"),
                )
                .child(
                    div()
                        .mt(px(12.))
                        .text_size(px(28.))
                        .line_height(px(36.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Plan the work, track the time, know the cost."),
                )
                .child(
                    div()
                        .mt(px(12.))
                        .text_size(px(13.5))
                        .line_height(px(21.))
                        .text_color(p.text_muted)
                        .child(
                            "Boards, timelines, time tracking and budgets in one fast desktop \
                             app, with GitHub built in.",
                        ),
                )
                .children(VAULT.map(|vault| {
                    div()
                        .mt(px(20.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(12.))
                        .text_color(p.text_faint)
                        .child(ui::icon(Icon::Lock, 13., p.text_faint))
                        .child(vault)
                })),
        )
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
        .child(ui::meter(&[(0.68, p.accent)], None, p))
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
