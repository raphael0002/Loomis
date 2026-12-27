//! How projects stand against their plan and budget: a project's figures, its Timeline, Reports.
use client::{Insights, InsightsOf};
use domain::{
    Action, Currency, Day, Money, ProjectId, Span, Spend, StatusCategory, Used, bar_percent,
    burn_rate, duration_text, first_overrun, grouped, lasts_until, next_milestone, weekly_gains,
    weekly_totals,
};
use protocol::{BudgetKind, IssueRow, MilestoneRow, ProjectRow};

use super::{View, project_ref};
use crate::message::{
    Bar, Lasts, Measure, MeasureKind, Milestone, ReportsData, Risk, Standing, TimelineData,
};

/// Weeks a measure shows.
const WEEKS: u16 = 8;
/// Days a finished task stays on the Timeline.
const DONE_DAYS: i32 = 14;

impl View<'_> {
    /// The workspace's currency, for people who may see money.
    fn currency(&self) -> Option<Currency> {
        self.model.currency().filter(|_| self.model.finance())
    }

    /// What went of a project's budget, with the currency of a money one; `None` without a budget
    /// this person may see.
    pub(super) fn used(&self, row: &ProjectRow) -> Option<(Used, Option<Currency>)> {
        if !self.model.budgets() {
            return None;
        }
        let currency = self.currency();
        let amount = |kind| self.model.budget(row.id, kind).map(|budget| budget.amount);
        let logged = self.all_issues(row.id).iter();
        let spend = Spend {
            minutes: logged.map(|issue| i64::from(issue.logged_minutes)).sum(),
            hours_budget: amount(BudgetKind::Hours),
            cost: currency
                .and(self.model.project_cost(row.id))
                .map_or(0, |cost| cost.cost_minor),
            money_budget: currency.and(amount(BudgetKind::Money)),
        };
        let used = spend.used()?;
        Some((used, currency.filter(|_| used.money)))
    }

    fn lasts(&self, project: ProjectId, used: Used) -> Option<Lasts> {
        let pace = match self.model.insights(InsightsOf::Project(project)) {
            Insights::Ready(report) => {
                let daily = if used.money {
                    report.money.as_ref().map(|money| &money.cost.daily)
                } else {
                    Some(&report.hours.daily)
                };
                daily.map(|daily| (burn_rate(daily, report.today), report.today))
            }
            Insights::Loading | Insights::Hidden => None,
        };
        // A budget that is gone is gone at any pace.
        let pace = pace.or_else(|| (used.spent >= used.budget).then_some((0, self.today)));
        let (weekly, today) = pace?;
        Some(match lasts_until(used.budget, used.spent, weekly, today) {
            domain::Lasts::UsedUp => Lasts::UsedUp,
            domain::Lasts::Until(day) => Lasts::Until { day },
            domain::Lasts::Open => Lasts::Open,
        })
    }

    pub(super) fn standing(&self, row: &ProjectRow) -> Standing {
        let (progress, health) = self.state_of_play(row);
        let used = self.used(row);
        let milestones = self.model.milestones(row.id);
        let days: Vec<_> = milestones.iter().map(|row| row.target).collect();
        let next = next_milestone(&days, self.today).and_then(|at| milestones.get(at));
        Standing {
            project: project_ref(row),
            health,
            used: used.map(|(used, _)| used.percent()),
            budget: used.map(|(used, currency)| {
                let text = |amount: i64| match currency {
                    Some(currency) => Money::new(amount, currency).short(),
                    None => duration_text(u32::try_from(amount).unwrap_or(u32::MAX)),
                };
                format!("{} of {}", text(used.spent), text(used.budget))
            }),
            lasts: used.and_then(|(used, _)| self.lasts(row.id, used)),
            next: next.and_then(|row| milestone(row)),
            progress,
            target: row.target,
        }
    }

    fn milestones(&self, project: ProjectId) -> Vec<Milestone> {
        let rows = self.model.milestones(project).into_iter();
        let mut milestones: Vec<_> = rows.filter_map(milestone).collect();
        milestones.sort_by_key(|milestone| milestone.day);
        milestones
    }

    /// The first milestone of a project that unfinished work in it runs past.
    pub(super) fn risk(&self, project: ProjectId) -> Option<Risk> {
        let mut milestones = self.milestones(project);
        let days: Vec<_> = milestones.iter().map(|row| (row.id, row.day)).collect();
        let tasks: Vec<_> = self
            .issues(project)
            .filter(|issue| !self.finished(issue))
            .filter_map(|issue| {
                let span = Span::planned(issue.start, issue.due)?;
                Some((issue.id, issue.milestone?, span.end))
            })
            .collect();
        let over = first_overrun(&days, &tasks)?;
        let at = days.iter().position(|(id, _)| *id == over.milestone)?;
        Some(Risk {
            milestone: milestones.swap_remove(at),
            task: over.task,
            title: self.model.issue(over.task)?.title.clone(),
            ends: over.ends,
            count: over.count,
        })
    }

    pub(super) fn timeline(&self, id: ProjectId) -> Option<TimelineData> {
        let row = self.model.project(id)?;
        let mut bars: Vec<_> = self
            .issues(id)
            .filter_map(|issue| self.bar(issue))
            .collect();
        bars.sort_by_key(|bar| (bar.start, bar.end, bar.task.id));
        Some(TimelineData {
            today: self.today,
            project: project_ref(row),
            bars,
            milestones: self.milestones(id),
            risk: self.risk(id),
            can_plan: self.may(id, None, Action::PlanTimeline),
        })
    }

    /// `None` for a task without dates, one called off, and one finished a while ago.
    fn bar(&self, issue: &IssueRow) -> Option<Bar> {
        let Span { start, end } = Span::planned(issue.start, issue.due)?;
        let done = match self.category(issue)? {
            StatusCategory::Canceled => return None,
            category => category == StatusCategory::Done,
        };
        if done && end < self.today.plus(-DONE_DAYS) {
            return None;
        }
        let task = self.task(issue)?;
        Some(Bar {
            start,
            end,
            percent: bar_percent(done, task.subtasks.percent),
            task,
        })
    }

    pub(super) fn reports(&self) -> ReportsData {
        let report = match self.model.insights(InsightsOf::Workspace) {
            Insights::Ready(report) => Some(report),
            Insights::Loading | Insights::Hidden => None,
        };
        let today = report.map_or(self.today, |report| report.today);
        let live = self.live();
        let measures = report.map_or_else(Vec::new, |report| {
            let shown = usize::from(WEEKS);
            let done = &report.throughput;
            let done = &done[done.len().saturating_sub(shown)..];
            let mut finished = vec![0; shown - done.len()];
            finished.extend(done.iter().map(|&count| i64::from(count)));
            let count = |count: i64| grouped(count.unsigned_abs());
            let hours = |minutes: i64| format!("{}h", grouped((minutes.unsigned_abs() + 30) / 60));
            let logged = weekly_gains(&report.hours.daily, today, WEEKS);
            let mut measures = vec![
                measure(MeasureKind::Finished, finished, count),
                measure(MeasureKind::Hours, logged, hours),
            ];
            measures.extend(self.spent(&live, today));
            measures
        });
        ReportsData {
            today: self.today,
            approvals: self.sent_weeks(),
            can_approve: self.approves(),
            weeks: (0..i32::from(WEEKS))
                .rev()
                .map(|back| today.plus(-7 * back - 6))
                .collect(),
            measures,
            projects: live.into_iter().map(|row| self.standing(row)).collect(),
        }
    }

    /// Every open project's cost added up week by week; without values until all of them are here,
    /// so the figure never grows while it loads. `None` for those who may not see money.
    fn spent(&self, live: &[&ProjectRow], today: Day) -> Option<Measure> {
        let currency = self.currency()?;
        let mut sums = vec![0_i64; WEEKS.into()];
        for project in live {
            let report = match self.model.insights(InsightsOf::Project(project.id)) {
                Insights::Ready(report) => report,
                Insights::Hidden => continue,
                Insights::Loading => {
                    return Some(measure(MeasureKind::Spent, Vec::new(), |_| String::new()));
                }
            };
            let money = report.money.as_ref();
            let Some(money) = money.filter(|money| money.currency.parse() == Ok(currency)) else {
                continue;
            };
            for (sum, cost) in sums
                .iter_mut()
                .zip(weekly_totals(&money.cost.daily, today, WEEKS))
            {
                *sum = sum.saturating_add(cost);
            }
        }
        let shown = |minor: i64| Money::new(minor, currency).compact();
        Some(measure(MeasureKind::Spent, sums, shown))
    }
}

fn measure(kind: MeasureKind, values: Vec<i64>, shown: impl Fn(i64) -> String) -> Measure {
    Measure {
        kind,
        shown: values.iter().map(|value| shown(*value)).collect(),
        values,
    }
}

fn milestone(row: &MilestoneRow) -> Option<Milestone> {
    Some(Milestone {
        id: row.id,
        name: row.name.clone(),
        day: row.target?,
    })
}
