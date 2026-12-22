//! Time in status: where open work waited over the last 90 days, per state in workflow order,
//! each with a bar for its mean wait per issue and a sentence naming the longest.
use crate::scale::px;
use domain::StatusCategory;
use gpui_kit::{AnyElement, FontWeight, Role, SharedString, div, prelude::*, relative};
use protocol::Report;

use super::burn::frac;
use crate::theme;

fn minutes(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// One state's row.
pub(super) struct Wait {
    name: String,
    category: StatusCategory,
    /// "3 issues, 2d 4h on average", what the row shows beside its bar.
    figures: String,
    /// Its mean wait against the longest one, 0 to 1.
    share: f32,
}

/// The rows and the sentence a reader hears first.
pub(super) struct Waits {
    rows: Vec<Wait>,
    summary: String,
}

/// "under a minute", "45m", "3h 20m" or "2d 4h".
fn wait_text(minutes: u64) -> String {
    let (days, hours, mins) = (minutes / 1_440, minutes % 1_440 / 60, minutes % 60);
    match (days, hours, mins) {
        (0, 0, 0) => "under a minute".to_owned(),
        (0, 0, m) => format!("{m}m"),
        (0, h, 0) => format!("{h}h"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, 0, _) => format!("{d}d"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

pub(super) fn waits(report: &Report, model: &client::Model) -> Waits {
    let found: Vec<(String, StatusCategory, u64, u32)> = report
        .status_time
        .iter()
        .filter_map(|spent| {
            let state = model.states().find(|state| state.id == spent.state)?;
            let mean = spent.minutes / u64::from(spent.issues.max(1));
            Some((state.name.clone(), state.category, mean, spent.issues))
        })
        .collect();
    let longest = found.iter().max_by_key(|(_, _, mean, _)| *mean);
    let summary = longest.map_or_else(
        || "Time in status: no open issues yet.".to_owned(),
        |(name, _, mean, _)| {
            format!(
                "Issues wait longest in {name}: {} on average.",
                wait_text(*mean)
            )
        },
    );
    let most = longest.map_or(0, |(_, _, mean, _)| *mean).max(1);
    let rows = found
        .iter()
        .map(|(name, category, mean, issues)| {
            let noun = if *issues == 1 { "issue" } else { "issues" };
            Wait {
                name: name.clone(),
                category: *category,
                figures: format!("{issues} {noun}, {} on average", wait_text(*mean)),
                share: frac(minutes(*mean), minutes(most)),
            }
        })
        .collect();
    Waits { rows, summary }
}

pub(super) fn element(waits: Waits, p: &theme::Palette) -> AnyElement {
    let rows = waits.rows.into_iter().enumerate().map(|(n, wait)| {
        let label = SharedString::from(format!("{}: {}", wait.name, wait.figures));
        div()
            .id(("wait", n))
            .role(Role::ListItem)
            .aria_label(label)
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .w(px(120.))
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(wait.name),
            )
            .child(
                div().flex_1().h(px(6.)).rounded(px(3.)).bg(p.raised).child(
                    div()
                        .h_full()
                        .w(relative(wait.share.max(0.02)))
                        .rounded(px(3.))
                        .bg(p.status(wait.category)),
                ),
            )
            .child(
                div()
                    .w(px(200.))
                    .text_color(p.text_muted)
                    .font_features(theme::tabular())
                    .child(wait.figures),
            )
    });
    div()
        .p_3()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_color(p.text_muted).child("Time in status"))
        .child(
            div()
                .id("time-in-status")
                .role(Role::List)
                .aria_label("Time in status")
                .flex()
                .flex_col()
                .gap_1p5()
                .children(rows),
        )
        .child(
            div()
                .id("time-in-status-summary")
                .role(Role::Label)
                .aria_label(waits.summary.clone())
                .text_size(px(12.))
                .text_color(p.text_faint)
                .child(waits.summary),
        )
        .into_any_element()
}
