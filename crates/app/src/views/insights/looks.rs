//! What on Insights is worth a look (`Insights.dc.html:145-149`).
use crate::ui::Clickable as _;
use std::collections::HashSet;

use client::insights::{Finding, Kind};
use domain::ProjectId;
use gpui_kit::{
    Div, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*, relative,
    transparent_black,
};

use super::super::Workspace;
use crate::{
    components::charts::card::{card, title},
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// The findings put away: the project picked then, and the title.
pub(super) type Dismissed = HashSet<(Option<ProjectId>, String)>;

/// Where a finding leads.
#[derive(Clone, Copy)]
enum To {
    PullRequests,
    /// The report of one project, or of all of them.
    Report(Option<ProjectId>),
    Sprint,
}

impl To {
    /// Where finding `kind` leads from the page of `project`, or of all of them.
    fn of(kind: Kind, project: Option<ProjectId>) -> Self {
        match (kind, project) {
            (Kind::OverBudget(over), _) => Self::Report(Some(over)),
            (_, None) => Self::Report(None),
            (Kind::SlowReviews, Some(_)) => Self::PullRequests,
            (Kind::MoreFinished | Kind::FewerFinished, Some(_)) => Self::Sprint,
        }
    }
}

impl To {
    const fn text(self) -> &'static str {
        match self {
            Self::PullRequests => "Open pull requests",
            Self::Report(Some(_)) => "Open the report",
            Self::Report(None) => "Open the reports",
            Self::Sprint => "See this sprint",
        }
    }
}

impl Workspace {
    fn follow_finding(&mut self, to: To, window: &mut Window, cx: &mut Context<Self>) {
        // The pages of one project show the one picked in the sidebar.
        let project = self.insights.as_ref().and_then(|screen| screen.project);
        if project.is_some() && self.selected != project {
            self.selected = project;
            self.reset_view();
        }
        match to {
            To::PullRequests => self.open_github(window, cx),
            To::Report(project) => {
                self.open_reports(window, cx);
                if let Some(project) = project {
                    self.toggle_report(project, cx);
                }
            }
            To::Sprint => self.open_sprints(window, cx),
        }
    }

    fn dismiss_finding(&mut self, title: String, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.insights {
            screen.dismissed.insert((screen.project, title));
            cx.notify();
        }
    }
}

/// The cross of finding `title`; it shows on its row's hover and on keyboard focus.
fn dismiss_button(
    at: usize,
    title: String,
    group: SharedString,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let hov = page.hov;
    div()
        .id(("insights-finding-dismiss", at))
        .debug_selector(move || format!("insights-finding-dismiss-{at}"))
        .role(Role::Button)
        .aria_label(format!("Dismiss, {title}"))
        .tab_index(0)
        .absolute()
        .right(px(8.))
        .top(px(9.))
        .size(px(26.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .clickable()
        .opacity(0.)
        .group_hover(group, |button| button.opacity(1.))
        .focus_visible(|button| button.opacity(1.).border_color(tokens::FOCUS_RING))
        .hover(move |button| button.bg(hov))
        .on_click(cx.listener(move |this, _, _, cx| this.dismiss_finding(title.clone(), cx)))
        .child(ui::icon(Icon::X, 14., page.mu))
}

/// One finding: what it is, what it says, the way on, and a cross that puts it away.
fn finding_row(
    at: usize,
    (finding, project): (Finding, Option<ProjectId>),
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (icon, fill, ink) = match finding.kind {
        Kind::SlowReviews => (Icon::Warning, page.warn_bg, page.warn_fg),
        Kind::OverBudget(_) => (Icon::Dollar, page.bad_bg, page.bad_fg),
        Kind::MoreFinished => (Icon::TrendUp, page.ok_bg, page.ok_fg),
        Kind::FewerFinished => (Icon::TrendDown, page.warn_bg, page.warn_fg),
    };
    let to = To::of(finding.kind, project);
    let group = SharedString::from(format!("insights-finding-{at}"));
    let way_on = div()
        .id(("insights-finding-open", at))
        .debug_selector(move || format!("insights-finding-open-{at}"))
        .role(Role::Link)
        .aria_label(format!("{}, {}", to.text(), finding.title))
        .tab_index(0)
        .self_start()
        .mt(px(3.))
        .rounded(px(5.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|link| link.border_color(tokens::FOCUS_RING))
        .flex()
        .items_center()
        .gap(px(5.))
        .clickable()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.info_fg)
        .on_click(cx.listener(move |this, _, window, cx| this.follow_finding(to, window, cx)))
        .child(to.text())
        .child(ui::icon(Icon::ArrowRight, 12., page.info_fg));
    let dismiss = dismiss_button(at, finding.title.clone(), group.clone(), page, cx);
    let row_hov = page.row_hov_card;
    div()
        .id(("insights-finding", at))
        .group(group)
        .role(Role::ListItem)
        .aria_label(format!("{}. {}", finding.title, finding.text))
        .relative()
        .flex()
        .gap(px(12.))
        .pt(px(13.))
        .pr(px(14.))
        .pb(px(13.))
        .pl(px(16.))
        .border_t_1()
        .border_color(page.line)
        .hover(move |row| row.bg(row_hov))
        .child(
            div()
                .flex_none()
                .size(px(30.))
                .rounded(px(9.))
                .bg(fill)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(icon, 15., ink)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .pr(px(26.))
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(page.tx)
                        .child(finding.title),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(relative(1.5))
                        .text_color(page.mu)
                        .child(finding.text),
                )
                .child(way_on),
        )
        .child(dismiss)
}

/// Worth a look: the findings nobody put away, or that nothing stands out.
pub(super) fn looks_card(
    findings: Vec<Finding>,
    (project, dismissed): (Option<ProjectId>, &Dismissed),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let shown = findings
        .into_iter()
        .filter(|finding| !dismissed.contains(&(project, finding.title.clone())));
    let rows: Vec<_> = shown
        .enumerate()
        .map(|(at, finding)| finding_row(at, (finding, project), &page, cx))
        .collect();
    let count = rows.len();
    let head = div().pt(px(13.)).px(px(16.)).pb(px(12.)).child(
        title("Worth a look", &page)
            .gap(px(5.))
            .children((count > 0).then(|| {
                div()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(page.mu)
                    .child(count.to_string())
            })),
    );
    let shell = card("insights-looks", "Worth a look", &page)
        .h_full()
        .p_0()
        .gap_0()
        .child(head);
    if rows.is_empty() {
        let sub = "Findings appear here as the figures change.";
        return shell.child(
            div()
                .id("insights-looks-empty")
                .role(Role::Label)
                .aria_label(format!("Nothing stands out. {sub}"))
                .py(px(44.))
                .px(px(20.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .text_center()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(page.tx)
                        .child("Nothing stands out"),
                )
                .child(div().text_size(px(13.)).text_color(page.mu).child(sub)),
        );
    }
    shell.child(
        div()
            .id("insights-findings")
            .role(Role::List)
            .children(rows),
    )
}
