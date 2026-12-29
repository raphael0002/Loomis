//! How work moves through a project or all of them, and the reports to share.
use client::{
    Insights, InsightsOf,
    insights::{
        Kind, Measure, Metric, Of, Stage, WEEKS, days_text, findings, measures, people, split,
        stages, tenths_text, week_starts, weekly_rows,
    },
    report::{csv, hours, insights_csv, profit_lines, project_profit, spend, time_csv},
};
use domain::{
    Action, Currency, Day, Money, ProjectId, WIP_LIMIT, burn_rate, days_tenths, lasts_until,
    nearest_percent, percentile, plan_at, weekly_flow, weekly_totals,
};
use protocol::{ProjectRow, Report, Series};

use super::{
    View,
    money::{hours_text, lasts},
    project_ref,
};
use crate::message::{
    Busy, Figures, Finding, FindingKind, Finish, InsightsData, LongStay, ProjectGain, ReportOf,
    SharedReport, Spending, TimePart, Trend, TrendKind, WorkStage,
};

/// How many of a stage's longest tasks are listed.
const LISTED: usize = 3;
const NOT_YET: &str = "The figures are still on their way.";

/// A page shows four weeks or all eight.
fn shown_weeks(weeks: u16) -> u16 {
    if weeks == WEEKS / 2 { weeks } else { WEEKS }
}

fn scope(project: Option<ProjectId>) -> InsightsOf {
    project.map_or(InsightsOf::Workspace, InsightsOf::Project)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl View<'_> {
    pub(super) fn insights(&self, project: Option<ProjectId>, weeks: u16) -> Option<InsightsData> {
        let row = match project {
            Some(id) => Some(self.model.project(id)?),
            None => None,
        };
        let weeks = shown_weeks(weeks);
        let mut projects: Vec<_> = self.live().into_iter().map(project_ref).collect();
        projects.sort_by_cached_key(|project| project.name.to_lowercase());
        let data = InsightsData {
            today: self.today,
            project: row.map(project_ref),
            projects,
            state: Figures::Loading,
            weeks: Vec::new(),
            trends: Vec::new(),
            burns: Vec::new(),
            findings: Vec::new(),
            working: None,
            waiting: None,
            stays: Vec::new(),
            finish: None,
            flow: Vec::new(),
            limit: count(WIP_LIMIT),
            people: Vec::new(),
            logged: String::new(),
            parts: None,
            gains: Vec::new(),
        };
        Some(match self.model.insights(scope(project)) {
            Insights::Loading => data,
            Insights::Hidden => InsightsData {
                state: Figures::Hidden,
                ..data
            },
            Insights::Ready(report) => self.figures(data, row, report, weeks),
        })
    }

    fn figures(
        &self,
        data: InsightsData,
        row: Option<&ProjectRow>,
        report: &Report,
        weeks: u16,
    ) -> InsightsData {
        let project = row.map(|row| row.id);
        let past = usize::from(WEEKS - weeks);
        let starts = week_starts(report.today).split_off(past);
        let all = measures(report, weeks);
        let stages = stages(report, self.model);
        let manages = project.is_some_and(|id| self.may(id, None, Action::ManageProject));
        let time = split(project, manages, report, self.model);
        let flow: Vec<_> = report
            .flow
            .iter()
            .map(|day| (day.day, day.counts))
            .collect();
        InsightsData {
            today: report.today,
            state: Figures::Ready,
            burns: self.burns(row, report, &starts),
            findings: findings(project, stages.working, &all, self.model)
                .into_iter()
                .map(|finding| self.finding(finding))
                .collect(),
            trends: all.iter().map(|measure| trend(measure, past)).collect(),
            working: stages.working,
            waiting: stages.waiting.map(|hours| days_text(days_tenths(hours))),
            stays: stays(&stages),
            finish: finish(report, starts.first().copied()),
            flow: project.map_or_else(Vec::new, |_| {
                weekly_flow(&flow, &report.throughput, report.today, weeks)
            }),
            people: people(project, self.model)
                .into_iter()
                .filter_map(|busy| {
                    Some(Busy {
                        person: self.person(busy.user)?,
                        here: count(busy.here),
                        total: count(busy.total),
                        full: busy.total >= WIP_LIMIT,
                    })
                })
                .collect(),
            logged: hours(time.total),
            parts: time.parts.map(|parts| {
                let of = |part| self.time_part(part, time.total);
                parts.into_iter().map(of).collect()
            }),
            gains: self.gains(project),
            weeks: starts,
            ..data
        }
    }

    fn finding(&self, finding: client::insights::Finding) -> Finding {
        let (kind, over) = match finding.kind {
            Kind::SlowReviews => (FindingKind::SlowReviews, None),
            Kind::OverBudget(id) => (FindingKind::OverBudget, self.model.project(id)),
            Kind::MoreFinished => (FindingKind::MoreFinished, None),
            Kind::FewerFinished => (FindingKind::FewerFinished, None),
        };
        Finding {
            kind,
            title: finding.title,
            text: finding.text,
            project: over
                .filter(|row| self.opens_budget(row.id))
                .map(project_ref),
        }
    }

    fn time_part(&self, part: client::insights::Part, total: i64) -> TimePart {
        let (person, project) = match part.of {
            Of::Person(user) => (self.person(user), None),
            Of::Project(id) => (None, self.model.project(id).map(project_ref)),
            Of::Rest => (None, None),
        };
        TimePart {
            name: part.name,
            person,
            project,
            shown: hours(part.minutes),
            percent: nearest_percent(part.minutes, total),
        }
    }

    /// The hours, and the cost for those who may see money.
    fn burns(&self, row: Option<&ProjectRow>, report: &Report, starts: &[Day]) -> Vec<Spending> {
        let money = report.money.as_ref().zip(self.currency());
        let money = money.filter(|(money, currency)| money.currency.parse() == Ok(*currency));
        let hours = self.spending(row, (&report.hours, None), report.today, starts);
        let cost = money.and_then(|(money, currency)| {
            self.spending(row, (&money.cost, Some(currency)), report.today, starts)
        });
        hours.into_iter().chain(cost).collect()
    }

    /// `None` before any time.
    fn spending(
        &self,
        row: Option<&ProjectRow>,
        (series, currency): (&Series, Option<Currency>),
        today: Day,
        starts: &[Day],
    ) -> Option<Spending> {
        let first = series.daily.first()?.0;
        let text = |amount| match currency {
            Some(currency) => Money::new(amount, currency).short(),
            None => hours_text(amount),
        };
        let weeks = u16::try_from(starts.len()).unwrap_or(WEEKS);
        let values = weekly_totals(&series.daily, today, weeks);
        let budget = series.budget.filter(|_| self.model.budgets());
        let target = row.and_then(|row| row.target);
        let plan = budget.zip(target).map(|(budget, target)| {
            let start = row.and_then(|row| row.start).unwrap_or(first).min(target);
            move |day| plan_at(budget, start, target, day)
        });
        let pace = burn_rate(&series.daily, today);
        let used = values.last().copied().unwrap_or(0);
        Some(Spending {
            money: currency.is_some(),
            shown: values.iter().map(|value| text(*value)).collect(),
            plan: plan.map_or_else(Vec::new, |plan| {
                starts.iter().map(|day| plan(day.plus(6))).collect()
            }),
            planned: plan.map(|plan| text(plan(today))),
            values,
            budget: budget.map(text),
            target,
            pace: text(pace),
            lasts: budget.map(|budget| lasts(lasts_until(budget, used, pace, today))),
        })
    }

    /// What each priced project brings, or the asked one: for those who may see money.
    fn gains(&self, only: Option<ProjectId>) -> Vec<ProjectGain> {
        let Some(currency) = self.currency() else {
            return Vec::new();
        };
        let live = self.live().into_iter();
        live.filter(|row| only.is_none_or(|only| only == row.id))
            .filter_map(|row| {
                let (profit, end) = project_profit(self.model, row.id, currency)?;
                Some(ProjectGain {
                    project: project_ref(row),
                    profit: profit.profit().short(),
                    loss: profit.profit().minor() < 0,
                    margin: profit.margin_percent(),
                    revenue: profit.revenue.short(),
                    cost: profit.total_cost().short(),
                    ending: end.cost.short(),
                })
            })
            .collect()
    }

    /// The file for a spreadsheet that `of` asks for, or why there is none.
    pub(crate) fn shared(&self, of: ReportOf) -> Result<SharedReport, String> {
        let (name, text) = match of {
            ReportOf::Time => {
                let currency = self.currency();
                let rows: Vec<_> = self
                    .live()
                    .into_iter()
                    .map(|row| {
                        let spend = spend(self.model, row.id, currency);
                        (row.name.clone(), spend.minutes, spend.budget_percent())
                    })
                    .collect();
                if rows.is_empty() {
                    return Err("There is no project to report on yet.".into());
                }
                (format!("loomis-time-{}", self.today), time_csv(&rows))
            }
            ReportOf::Profit => {
                if self.currency().is_none() {
                    return Err(crate::writes::NOT_ALLOWED.into());
                }
                let lines = profit_lines(self.model).filter(|(lines, _)| !lines.is_empty());
                let (lines, currency) =
                    lines.ok_or("No project has time or money to report yet.")?;
                let name = format!("loomis-profitability-{}", self.today);
                (name, csv(&lines, currency))
            }
            ReportOf::Insights { project, weeks } => {
                let Insights::Ready(report) = self.model.insights(scope(project)) else {
                    return Err(NOT_YET.into());
                };
                let row = project.and_then(|id| self.model.project(id));
                let key = row.map_or_else(|| "all".to_owned(), |row| row.key.to_lowercase());
                let weeks = shown_weeks(weeks);
                let text = insights_csv(&weekly_rows(report, weeks));
                (format!("insights-{key}-{weeks}-weeks"), text)
            }
        };
        Ok(SharedReport {
            name: format!("{name}.csv"),
            text,
        })
    }
}

fn trend(measure: &Measure, past: usize) -> Trend {
    let weekly = &measure.weekly[past..];
    let (change, good) = match &measure.change {
        Some((change, good)) => (Some(change.clone()), *good),
        None => (None, true),
    };
    Trend {
        kind: match measure.metric {
            Metric::Finished => TrendKind::Finished,
            Metric::TimeToFinish => TrendKind::TimeToFinish,
            Metric::InProgress => TrendKind::InProgress,
        },
        value: measure.value.clone(),
        change,
        good,
        values: weekly.iter().map(|value| value.map(i64::from)).collect(),
        shown: weekly
            .iter()
            .map(|value| measure.metric.value_text(*value))
            .collect(),
        usual: measure
            .reference
            .map(|(name, tenths)| format!("{name} {}", tenths_text(tenths))),
    }
}

/// The longest few of every stage.
fn stays(stages: &client::insights::Stages) -> Vec<LongStay> {
    let every = [
        (Stage::Doing, WorkStage::Doing),
        (Stage::Review, WorkStage::Review),
        (Stage::Waiting, WorkStage::Waiting),
    ];
    let listed = every.into_iter().flat_map(|(of, stage)| {
        let of = stages.stays.iter().filter(move |(at, _)| *at == of);
        of.take(LISTED).map(move |(_, stay)| LongStay {
            stage,
            task: stay.issue,
            key: stay.key.clone(),
            title: stay.title.clone(),
            time: days_text(days_tenths(
                u32::try_from(stay.minutes / 60).unwrap_or(u32::MAX),
            )),
        })
    });
    listed.collect()
}

/// How long the tasks took that were finished from `since` on.
fn finish(report: &Report, since: Option<Day>) -> Option<Finish> {
    let since = since?;
    let hours: Vec<u32> = report
        .cycle
        .iter()
        .filter(|task| (since..=report.today).contains(&task.completed))
        .map(|task| task.hours)
        .collect();
    let within = |percent| percentile(&hours, percent).map(|hours| days_text(days_tenths(hours)));
    Some(Finish {
        half: within(50)?,
        most: within(85)?,
        count: count(hours.len()),
    })
}
