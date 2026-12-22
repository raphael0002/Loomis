//! The Dashboard's pieces for Home (`design/v3/source/Dashboard.dc.html`): the header and the
//! "This week" strip. `mine.rs` owns the screen; these only draw.
use crate::scale::px;
use domain::{HomeCounts, WEEK_TARGET_MINUTES, WeekHours, duration_text};
use gpui_kit::{Div, FocusHandle, FontWeight, Rgba, Role, Stateful, div, prelude::*};

use super::{CreateIssue, OpenTimeline};
use crate::{icons::Icon, theme, ui, ui::tokens};

/// Budget used across projects, as the strip's third cell shows it.
pub(super) struct BudgetUsed {
    /// "$45,510", or hours when the money stays hidden.
    pub(super) spent: String,
    pub(super) percent: u32,
    /// "$78,000".
    pub(super) of: String,
    pub(super) share: f32,
}

/// What the strip counts.
pub(super) struct Week {
    pub(super) hours: WeekHours,
    pub(super) counts: HomeCounts,
    /// Projects my open issues sit in.
    pub(super) projects: usize,
    pub(super) budget: Option<BudgetUsed>,
}

/// "Good afternoon, Asha": the first name only (`Dashboard.dc.html:41`).
pub(super) fn first_name(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or_default()
}

/// The date, the greeting, Timeline and New task, bottom-aligned (`Dashboard.dc.html:38-45`).
pub(super) fn header(
    hello: String,
    date: String,
    timeline: &FocusHandle,
    new_task: &FocusHandle,
    p: &theme::Palette,
) -> Div {
    let page = tokens::page(p.mode);
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap(px(16.))
        .child(
            div()
                .flex_1()
                .min_w(px(260.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().text_size(px(13.)).text_color(page.mu).child(date))
                .child(
                    div()
                        .id("mine-title")
                        .role(Role::Heading)
                        .aria_label(hello.clone())
                        .text_size(px(26.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child(hello),
                ),
        )
        .child(
            ui::outlined("home-timeline", "Timeline", timeline, p)
                .rounded(px(10.))
                .bg(page.card)
                .border_color(page.b2)
                .px(px(12.))
                .gap(px(7.))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenTimeline), cx))
                .child(ui::icon(Icon::Timeline, 15., page.tx))
                .child("Timeline"),
        )
        .child(
            ui::primary("home-new-issue", "New task", new_task, p)
                .gap(px(7.))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(CreateIssue), cx))
                .child(ui::icon(Icon::Plus, 14., page.onpri))
                .child("New task"),
        )
}

/// One cell: its name with a mono note beside it, the value, then a meter or a footnote
/// (`Dashboard.dc.html:48-62`).
struct Cell {
    name: &'static str,
    value: String,
    side: String,
    tint: Rgba,
    meter: Option<(f32, Rgba)>,
    note: Option<String>,
}

fn cell(cell: Cell, last: bool, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let mut label = vec![cell.name.to_owned(), cell.value.clone(), cell.side.clone()];
    label.extend(cell.note.clone());
    div()
        .id(cell.name)
        .role(Role::Group)
        .aria_label(label.join(", "))
        .flex_1()
        .min_w(px(200.))
        .px(px(18.))
        .py(px(14.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .when(!last, |cell| cell.border_r_1().border_color(page.b1))
        .child(
            div()
                .flex()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(div().flex_1().child(cell.name))
                .child(
                    div()
                        .font_family(theme::MONO)
                        .font_features(theme::tabular())
                        .text_size(px(12.))
                        .text_color(cell.tint)
                        .child(cell.side),
                ),
        )
        .child(
            div()
                .font_family(theme::MONO)
                .font_features(theme::tabular())
                .text_size(px(22.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(cell.value),
        )
        .children(cell.meter.map(|part| ui::meter(&[part], p)))
        .children(
            cell.note
                .map(|note| div().text_size(px(12.)).text_color(page.mu).child(note)),
        )
}

/// Hours, open tasks and, when a budget is set, budget used (`Dashboard.dc.html:47-69`).
pub(super) fn strip(week: Week, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let projects = match week.projects {
        1 => "Across 1 project".to_owned(),
        n => format!("Across {n} projects"),
    };
    let mut cells = vec![
        Cell {
            name: "Hours this week",
            value: duration_text(week.hours.total),
            side: format!("of {}", duration_text(WEEK_TARGET_MINUTES)),
            tint: page.mu,
            meter: Some((
                ui::share(week.hours.total.into(), WEEK_TARGET_MINUTES.into()),
                page.acc,
            )),
            note: None,
        },
        Cell {
            name: "My open tasks",
            value: week.counts.open.to_string(),
            side: format!("{} due soon", week.counts.soon),
            tint: page.warn_fg,
            meter: None,
            note: Some(projects),
        },
    ];
    cells.extend(week.budget.map(|budget| Cell {
        name: "Budget used",
        value: budget.spent,
        side: format!("{}% of {}", budget.percent, budget.of),
        tint: page.mu,
        meter: Some((budget.share, page.tx2)),
        note: None,
    }));
    let last = cells.len() - 1;
    ui::strip("home-week", p)
        .role(Role::Group)
        .aria_label("This week")
        // Clipped boxes may shrink to nothing in the scrolling column; this one keeps its height.
        .flex_none()
        .children(
            cells
                .into_iter()
                .enumerate()
                .map(|(at, c)| cell(c, at == last, p)),
        )
}
