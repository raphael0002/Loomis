//! Home's team trend: tasks finished, hours logged and money spent, week by week
//! (`Dashboard.dc.html:140-160`), and the same weeks for the strip and the projects.
use client::{Connection, Insights, InsightsOf, insights::tasks_text};
use domain::{Currency, Day, Money, ProjectId, axis_top, grouped, weekly_gains, weekly_totals};
use gpui_kit::{AnyElement, Div, FocusHandle, Role, Stateful, Window, div, prelude::*};

use super::{
    super::{Workspace, planning::date_text},
    card, subtitle, title,
};
use crate::{
    components::{
        charts::area::{Area, Line, Look, Step, grid},
        segmented::{self, Size},
    },
    scale::px,
    theme::Palette,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

pub(super) const WEEKS: u16 = 8;
const SHOWN: usize = WEEKS as usize;

/// What the chart shows.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Measure {
    #[default]
    Tasks,
    Hours,
    Money,
}

impl Measure {
    const ALL: [Self; 3] = [Self::Tasks, Self::Hours, Self::Money];

    /// The tab's name, its selector, and the chart's title.
    const fn names(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Tasks => ("Tasks", "home-trend-tasks", "Tasks finished"),
            Self::Hours => ("Hours", "home-trend-hours", "Hours logged"),
            Self::Money => ("Money", "home-trend-money", "Money spent"),
        }
    }
}

/// Money spent across the projects that report it, for finance members.
pub(super) struct Spent {
    currency: Currency,
    projects: usize,
    /// The running total at the end of each week, in minor units.
    pub(super) weekly: Vec<i64>,
}

/// The whole team's last eight weeks, oldest first.
pub(super) struct Team {
    /// Today, as the report counts it.
    today: Day,
    pub(super) tasks: Vec<u32>,
    /// The same week eight weeks before, where the server still tells it.
    before: Vec<Option<u32>>,
    /// Minutes.
    hours: Vec<i64>,
    pub(super) money: Option<Spent>,
}

/// Where the team's report stands.
pub(super) enum Trend {
    Loading,
    Offline,
    /// The server tells this person none.
    Hidden,
    Ready(Team),
}

impl Trend {
    pub(super) const fn team(&self) -> Option<&Team> {
        match self {
            Self::Ready(team) => Some(team),
            _ => None,
        }
    }
}

/// The last eight of the weeks a report counts.
fn recent(throughput: &[u32]) -> Vec<u32> {
    throughput[throughput.len().saturating_sub(SHOWN)..].to_vec()
}

/// The eight weeks before those, as far back as the report goes.
fn earlier(throughput: &[u32]) -> Vec<Option<u32>> {
    let older = &throughput[..throughput.len().saturating_sub(SHOWN)];
    (0..SHOWN)
        .map(|at| older.len().checked_sub(SHOWN - at).map(|at| older[at]))
        .collect()
}

/// Tasks finished in `project` in each of the last eight weeks, once its report is in.
pub(super) fn finished(model: &client::Model, project: ProjectId) -> Option<Vec<u32>> {
    match model.insights(InsightsOf::Project(project)) {
        Insights::Ready(report) => Some(recent(&report.throughput)),
        _ => None,
    }
}

/// Every project's cost added up week by week.
fn spent(model: &client::Model, today: Day) -> Option<Spent> {
    let currency = model.currency().filter(|_| model.finance())?;
    let totals: Vec<Vec<i64>> = model
        .projects()
        .filter(|project| !project.archived)
        .filter_map(|project| {
            let Insights::Ready(report) = model.insights(InsightsOf::Project(project.id)) else {
                return None;
            };
            let money = report.money.as_ref()?;
            (money.currency.parse() == Ok(currency))
                .then(|| weekly_totals(&money.cost.daily, today, WEEKS))
        })
        .collect();
    let add = |at: usize| totals.iter().filter_map(|weeks| weeks.get(at)).sum();
    (!totals.is_empty()).then(|| Spent {
        currency,
        projects: totals.len(),
        weekly: (0..SHOWN).map(add).collect(),
    })
}

impl Workspace {
    /// The team's weeks, from the report over every project.
    pub(super) fn team_trend(&self) -> Trend {
        let model = self.engine.model();
        let online = self.engine.watch().borrow().connection == Connection::Online;
        match model.insights(InsightsOf::Workspace) {
            Insights::Ready(report) => Trend::Ready(Team {
                today: report.today,
                tasks: recent(&report.throughput),
                before: earlier(&report.throughput),
                hours: weekly_gains(&report.hours.daily, report.today, WEEKS),
                money: spent(&model, report.today),
            }),
            Insights::Hidden => Trend::Hidden,
            Insights::Loading if online => Trend::Loading,
            Insights::Loading => Trend::Offline,
        }
    }
}

fn whole(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

/// `n` of an axis that ends at `top`.
fn share(n: u64, top: u64) -> f32 {
    let signed = |n| i64::try_from(n).unwrap_or(i64::MAX);
    ui::share(signed(n), signed(top))
}

/// The axis and the lines of `measure`.
fn drawn(team: &Team, measure: Measure, p: &Palette) -> (Vec<(f32, String)>, Vec<Line>) {
    let page = tokens::page(p.mode);
    let name = measure.names().2;
    let line = |ink, points| Line {
        name: name.into(),
        ink,
        points,
        quiet: false,
    };
    match (measure, &team.money) {
        (Measure::Money, Some(spent)) => {
            let money = |n: u64| Money::new(i64::try_from(n).unwrap_or(i64::MAX), spent.currency);
            let top = axis_top(whole(spent.weekly.iter().copied().max().unwrap_or(0)));
            let points = spent.weekly.iter().map(|n| whole(*n));
            let points = points.map(|n| Some((share(n, top), money(n).short())));
            (
                grid(top, |n| money(n).brief()),
                vec![line(tokens::money_series(p.mode), points.collect())],
            )
        }
        (Measure::Hours, _) => {
            let hours: Vec<u64> = team.hours.iter().map(|m| (whole(*m) + 30) / 60).collect();
            let top = axis_top(hours.iter().copied().max().unwrap_or(0));
            let text = |n| format!("{} h", grouped(n));
            let points = hours.iter().map(|n| Some((share(*n, top), text(*n))));
            (grid(top, text), vec![line(page.acc, points.collect())])
        }
        _ => {
            let known = team.before.iter().flatten().chain(&team.tasks);
            let top = axis_top(known.copied().max().unwrap_or(0).into());
            let point = |n: u32| (share(n.into(), top), tasks_text(n));
            let now = team.tasks.iter().map(|n| Some(point(*n))).collect();
            let mut lines = vec![line(page.acc, now)];
            if team.before.iter().flatten().count() > 1 {
                lines.push(Line {
                    name: "8 weeks before".into(),
                    ink: page.mu2,
                    points: team.before.iter().map(|n| n.map(point)).collect(),
                    quiet: true,
                });
            }
            (grid(top, grouped), lines)
        }
    }
}

fn chart(team: &Team, measure: Measure, thin: bool, p: &Palette) -> Area {
    let (_, id, name) = measure.names();
    let (grid, lines) = drawn(team, measure, p);
    let week = |at: i32| team.today.plus(1 - 7 * (i32::from(WEEKS) - at));
    Area {
        id: "home-trend",
        label: format!("{name}, week by week"),
        play: id.to_owned(),
        plot: 178.,
        look: Look::Filled(42.),
        grid,
        steps: (0..i32::from(WEEKS))
            .map(|at| Step {
                short: date_text(week(at), team.today),
                long: date_text(week(at), team.today),
            })
            .collect(),
        lines,
        over: None,
        thin,
    }
}

/// A sentence in the chart's place.
fn note(text: &'static str, page: &PageColors) -> AnyElement {
    div()
        .id("home-trend-note")
        .role(Role::Label)
        .aria_label(text)
        .h(px(216.))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.))
        .text_color(page.mu)
        .child(text)
        .into_any_element()
}

/// The card: the measure's name, the tabs, and its weeks. Money is a tab for finance members.
pub(super) fn render(
    trend: &Trend,
    (measure, tabs): (Measure, &[FocusHandle; 3]),
    thin: bool,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let money = trend.team().and_then(|team| team.money.as_ref());
    let measure = if money.is_none() && measure == Measure::Money {
        Measure::Tasks
    } else {
        measure
    };
    let body = match trend {
        Trend::Hidden => note("The team's weeks are for members.", &page),
        Trend::Loading => note("Working out the team's weeks\u{2026}", &page),
        Trend::Offline => note("The team's weeks come back when you are online.", &page),
        Trend::Ready(team) => chart(team, measure, thin, p)
            .render(&page, window, cx)
            .into_any_element(),
    };
    let sub = match (measure, trend.team()) {
        (Measure::Tasks, Some(team)) if team.before.iter().flatten().count() > 1 => {
            "The dashed line is the 8 weeks before".to_owned()
        }
        (Measure::Money, _) => match money.map_or(0, |spent| spent.projects) {
            1 => "Running total of 1 project".to_owned(),
            n => format!("Running total across {n} projects"),
        },
        _ => "The whole team, week by week".to_owned(),
    };
    let shown = Measure::ALL.iter().zip(tabs);
    let shown = shown.filter(|(each, _)| **each != Measure::Money || money.is_some());
    let tabs = segmented::track("home-trend-tabs", "Measure", Size::Large, p.mode).children(
        shown.map(|(each, focus)| {
            let (each, (name, id, _)) = (*each, each.names());
            segmented::tab(id.into(), name, each == measure, focus, Size::Large, p.mode)
                .h(px(28.))
                .px(px(12.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(home) = this.home_mut() {
                        home.measure = each;
                    }
                    cx.notify();
                }))
                .child(name)
        }),
    );
    let name = measure.names().2;
    card("home-trend-card", name, &page)
        .h_full()
        .pt(px(13.))
        .px(px(16.))
        .pb(px(14.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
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
                        .child(title(name, &page))
                        .child(subtitle(sub, &page)),
                )
                .child(tabs),
        )
        .child(body)
}
