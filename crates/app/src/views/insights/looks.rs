//! What on Insights is worth a look (`Insights.dc.html:145-149`).
use crate::ui::Clickable as _;
use std::collections::HashSet;

use domain::{Money, ProjectId, review_is_slowest, stands_out};
use gpui_kit::{
    Div, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*, relative,
    transparent_black,
};

use super::{
    super::{Workspace, reports},
    Measure, Metric,
};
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

/// How a finding reads: something to act on soon, now, or be glad of.
#[derive(Clone, Copy)]
enum Tone {
    Warn,
    Bad,
    Good,
}

/// Where a finding leads.
#[derive(Clone, Copy)]
enum To {
    PullRequests,
    /// The report of one project, or of all of them.
    Report(Option<ProjectId>),
    Sprint,
}

pub(super) struct Finding {
    title: String,
    text: String,
    icon: Icon,
    tone: Tone,
    to: To,
}

/// A project past its budget, worst first.
fn over_budget(project: Option<ProjectId>, model: &client::Model) -> Vec<Finding> {
    if !model.budgets() {
        return Vec::new();
    }
    let currency = model.currency().filter(|_| model.finance());
    let mut over: Vec<(u32, Finding)> = model
        .projects()
        .filter(|row| !row.archived && project.is_none_or(|only| only == row.id))
        .filter_map(|row| {
            let spend = reports::spend(model, row.id, currency);
            let percent = spend.budget_percent().filter(|percent| *percent > 100)?;
            let (used, of) = match (currency, spend.money_budget) {
                (Some(currency), Some(budget)) if budget > 0 => (
                    Money::new(spend.cost, currency).short(),
                    Money::new(budget, currency).short(),
                ),
                _ => (
                    reports::hours(spend.minutes),
                    reports::hours(spend.hours_budget.unwrap_or(0)),
                ),
            };
            let finding = Finding {
                title: format!("{} is over budget", row.name),
                text: format!("It has used {used} of {of}."),
                icon: Icon::Dollar,
                tone: Tone::Bad,
                to: To::Report(Some(row.id)),
            };
            Some((percent, finding))
        })
        .collect();
    over.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
    over.into_iter().map(|(_, finding)| finding).collect()
}

/// Everything that stands out, the slowest step first.
pub(super) fn findings(
    project: Option<ProjectId>,
    working: Option<u32>,
    measures: &[Measure],
    model: &client::Model,
) -> Vec<Finding> {
    let review = working
        .filter(|working| review_is_slowest(*working))
        .map(|working| Finding {
            title: "Reviews are the slowest step".to_owned(),
            text: format!(
                "{}% of the time from start to done goes to waiting for a review.",
                100 - working
            ),
            icon: Icon::Warning,
            tone: Tone::Warn,
            to: project.map_or(To::Report(None), |_| To::PullRequests),
        });
    let finished = measures.iter().find(|m| m.metric == Metric::Finished);
    let pace = finished.and_then(|m| {
        let (now, before) = m.halves?;
        let change = domain::change(before.into(), now.into()).filter(|c| stands_out(*c))?;
        let (title, from, icon, tone) = if change.up {
            (
                "The team is finishing more",
                "up from",
                Icon::TrendUp,
                Tone::Good,
            )
        } else {
            (
                "The team is finishing less",
                "down from",
                Icon::TrendDown,
                Tone::Warn,
            )
        };
        Some(Finding {
            title: title.to_owned(),
            text: format!(
                "{} tasks a week over the last month, {from} {}.",
                super::tenths_text(now),
                super::tenths_text(before)
            ),
            icon,
            tone,
            to: project.map_or(To::Report(None), |_| To::Sprint),
        })
    });
    let over = over_budget(project, model);
    review.into_iter().chain(over).chain(pace).collect()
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
    finding: Finding,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (fill, ink) = match finding.tone {
        Tone::Warn => (page.warn_bg, page.warn_fg),
        Tone::Bad => (page.bad_bg, page.bad_fg),
        Tone::Good => (page.ok_bg, page.ok_fg),
    };
    let to = finding.to;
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
                .child(ui::icon(finding.icon, 15., ink)),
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
        .map(|(at, finding)| finding_row(at, finding, &page, cx))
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
