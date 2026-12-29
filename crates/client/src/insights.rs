//! What the Insights of both apps say, worked out from a report: the weekly measures, what is worth
//! a look, where tasks spend their time, who has how much in progress and where the time went.
use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashSet},
};

use domain::{
    Day, IssueId, Money, ProjectId, REVIEW_STATE, StageTime, StatusCategory, UserId, change,
    days_tenths, median_between, review_is_slowest, stage_shares, stands_out, weekly_medians,
    weekly_samples,
};
use protocol::Report;

use crate::{
    Model,
    report::{hours, spend},
};

/// The weeks every measure keeps, whatever the period shows (`Insights.dc.html:282`).
pub const WEEKS: u16 = 8;
/// The recent half of the weeks, compared with the half before it.
const HALF: usize = WEEKS as usize / 2;
/// The last week's place.
const LAST: usize = WEEKS as usize - 1;

/// A change as the tile says it, with whether it is good news: `words` name a rise and a fall,
/// `rise_good` says which is good. No change reads as such, and is fine.
fn trend(
    before: u32,
    now: u32,
    (rise, fall): (&str, &str),
    rise_good: bool,
) -> Option<(String, bool)> {
    change(before.into(), now.into()).map(|c| {
        if c.percent == 0 {
            ("No change".to_owned(), true)
        } else if c.up {
            (rise.replace("{}", &c.percent.to_string()), rise_good)
        } else {
            (fall.replace("{}", &c.percent.to_string()), !rise_good)
        }
    })
}

/// The measure a tile picks for the weekly chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    Finished,
    TimeToFinish,
    InProgress,
}

impl Metric {
    pub fn name(self) -> &'static str {
        match self {
            Self::Finished => "Tasks finished",
            Self::TimeToFinish => "Time to finish",
            Self::InProgress => "Work in progress",
        }
    }

    /// The weekly chart's title and what it counts (`Insights.dc.html:199`).
    pub fn chart(self) -> (&'static str, &'static str) {
        match self {
            Self::Finished => (
                "Tasks finished each week",
                "Tasks that reached Done that week",
            ),
            Self::TimeToFinish => (
                "Days from start to done",
                "Middle value of the tasks finished that week",
            ),
            Self::InProgress => (
                "Tasks open at the same time",
                "Counted at the end of each week",
            ),
        }
    }

    /// A weekly value, in tenths, as the chart says it.
    pub fn value_text(self, tenths: Option<u32>) -> String {
        let Some(tenths) = tenths else {
            return "None".to_owned();
        };
        match self {
            Self::TimeToFinish => days_text(tenths),
            Self::Finished | Self::InProgress => tasks_text(tenths / 10),
        }
    }
}

/// Tenths as "1.5" or "2".
pub fn tenths_text(tenths: u32) -> String {
    if tenths.is_multiple_of(10) {
        (tenths / 10).to_string()
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

pub fn tasks_text(n: u32) -> String {
    if n == 1 {
        "1 task".to_owned()
    } else {
        format!("{n} tasks")
    }
}

pub fn days_text(tenths: u32) -> String {
    if tenths == 10 {
        "1 day".to_owned()
    } else {
        format!("{} days", tenths_text(tenths))
    }
}

/// One measure: its tile and its eight weeks.
pub struct Measure {
    pub metric: Metric,
    pub value: String,
    /// The change against the weeks before, and whether it is good news.
    pub change: Option<(String, bool)>,
    /// Eight weeks, oldest first, in tenths.
    pub weekly: Vec<Option<u32>>,
    /// Over the shown weeks: the dashed line's name and its tenths.
    pub reference: Option<(&'static str, u32)>,
    /// The mean week of the last four and of the four before, in tenths, where weeks add up.
    halves: Option<(u32, u32)>,
}

/// The first day of each of the eight weeks, the last ending `today`.
pub fn week_starts(today: Day) -> Vec<Day> {
    (0..i32::from(WEEKS))
        .map(|w| today.plus(1 - 7 * (i32::from(WEEKS) - w)))
        .collect()
}

/// Tasks finished each week, in tenths, eight weeks ending today.
fn finished(report: &Report, weeks: u16) -> Measure {
    let recent = &report.throughput[report.throughput.len().saturating_sub(usize::from(WEEKS))..];
    let mut weekly: Vec<Option<u32>> = vec![Some(0); usize::from(WEEKS) - recent.len()];
    weekly.extend(recent.iter().map(|n| Some(n * 10)));
    let sum = |range: std::ops::Range<usize>| -> u32 { weekly[range].iter().flatten().sum() };
    let (before, now) = (sum(0..HALF), sum(HALF..LAST + 1));
    let shown_mean = sum(usize::from(WEEKS - weeks)..LAST + 1) / u32::from(weeks.max(1));
    Measure {
        metric: Metric::Finished,
        value: format!("{} a week", tenths_text(now / u32::from(WEEKS / 2))),
        change: trend(before, now, ("Up {}%", "Down {}%"), true),
        weekly,
        reference: Some(("Average", shown_mean)),
        halves: Some((now / u32::from(WEEKS / 2), before / u32::from(WEEKS / 2))),
    }
}

/// The middle time to finish each week, in tenths of a day; the halves and the shown span take
/// the middle of their own tasks, never an average of weekly medians.
fn time_to_finish(report: &Report, weeks: u16) -> Measure {
    let today = report.today;
    let points: Vec<(Day, u32)> = report
        .cycle
        .iter()
        .map(|p| (p.completed, p.hours))
        .collect();
    let weekly: Vec<Option<u32>> = weekly_medians(&points, today, WEEKS)
        .into_iter()
        .map(|h| h.map(days_tenths))
        .collect();
    let span = |from: Day, to: Day| median_between(&points, from, to);
    let half_days = 7 * i32::from(WEEKS / 2);
    let split = today.plus(1 - half_days);
    Measure {
        metric: Metric::TimeToFinish,
        value: weekly[LAST].map_or_else(|| "None yet".to_owned(), days_text),
        change: span(split.plus(-half_days), split.plus(-1))
            .zip(span(split, today))
            .and_then(|(before, now)| trend(before, now, ("{}% slower", "{}% faster"), false)),
        weekly,
        reference: span(today.plus(1 - 7 * i32::from(weeks)), today)
            .map(|h| ("Median", days_tenths(h))),
        halves: None,
    }
}

/// Tasks in progress at the end of each week, in tenths.
fn in_progress(report: &Report, weeks: u16) -> Measure {
    let started: Vec<(Day, u32)> = report.flow.iter().map(|d| (d.day, d.counts[2])).collect();
    let weekly: Vec<Option<u32>> = weekly_samples(&started, report.today, WEEKS)
        .into_iter()
        .map(|n| n.map(|n| n * 10))
        .collect();
    let count = |at: usize| weekly[at].map_or(0, |n| n / 10);
    let (now, before) = (count(LAST), count(LAST - 1));
    let shown: Vec<u32> = weekly[usize::from(WEEKS - weeks)..]
        .iter()
        .flatten()
        .copied()
        .collect();
    let mean = u32::try_from(shown.len())
        .ok()
        .filter(|n| *n > 0)
        .map(|n| shown.iter().sum::<u32>() / n);
    Measure {
        metric: Metric::InProgress,
        value: tasks_text(now),
        change: Some(match now.cmp(&before) {
            Ordering::Equal => ("Same as last week".to_owned(), true),
            Ordering::Less => (format!("{} fewer", before - now), true),
            Ordering::Greater => (format!("{} more", now - before), false),
        }),
        weekly,
        reference: mean.map(|m| ("Average", m)),
        halves: None,
    }
}

/// The three measures from the report, over the shown `weeks` (`Insights.dc.html:282-284`).
pub fn measures(report: &Report, weeks: u16) -> Vec<Measure> {
    vec![
        finished(report, weeks),
        time_to_finish(report, weeks),
        in_progress(report, weeks),
    ]
}

/// The shown weeks of every measure as CSV rows.
pub fn weekly_rows(report: &Report, weeks: u16) -> Vec<[String; 4]> {
    let all = measures(report, weeks);
    let starts = week_starts(report.today);
    (usize::from(WEEKS - weeks)..usize::from(WEEKS))
        .map(|w| {
            let cell = |m: &Measure| m.weekly[w].map_or_else(String::new, tenths_text);
            [
                starts[w].to_string(),
                cell(&all[0]),
                cell(&all[1]),
                cell(&all[2]),
            ]
        })
        .collect()
}

/// The stages a task goes through before it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Doing,
    Review,
    Waiting,
}

/// An open task and how long it has been at its stage.
pub struct Stay {
    pub issue: IssueId,
    pub key: String,
    pub title: String,
    pub minutes: u64,
}

/// Where the project's tasks spent their time.
pub struct Stages {
    /// Percent of the time from start to done spent in progress; the rest was in review.
    pub working: Option<u32>,
    /// Hours a task waits before work starts.
    pub waiting: Option<u32>,
    /// The open tasks longest at their stage, the longest first.
    pub stays: Vec<(Stage, Stay)>,
    /// The server names such tasks: one of an older version does not.
    pub named: bool,
}

pub fn stages(report: &Report, model: &Model) -> Stages {
    let spent: Vec<_> = report
        .status_time
        .iter()
        .filter_map(|spent| {
            let state = model.states().find(|state| state.id == spent.state)?;
            Some(StageTime {
                project: state.project,
                category: state.category,
                review: state.name == REVIEW_STATE,
                minutes: spent.minutes,
                issues: spent.issues,
            })
        })
        .collect();
    let (working, waiting) = stage_shares(&spent);
    let mut stays: Vec<_> = report
        .status_time
        .iter()
        .filter_map(|spent| {
            let status = model.states().find(|row| row.id == spent.state)?;
            let stage = if status.category != StatusCategory::InProgress {
                Stage::Waiting
            } else if status.name == REVIEW_STATE {
                Stage::Review
            } else {
                Stage::Doing
            };
            Some((stage, status.id, &spent.longest))
        })
        .flat_map(|(stage, state, longest)| {
            longest.iter().filter_map(move |(issue, minutes)| {
                // The task may have moved on since the report.
                let row = model
                    .issue(*issue)
                    .filter(|row| row.state == state && !row.archived)?;
                let project = model.project(row.project)?;
                let stay = Stay {
                    issue: *issue,
                    key: format!("{}-{}", project.key, row.number),
                    title: row.title.clone(),
                    minutes: *minutes,
                };
                Some((stage, stay))
            })
        })
        .collect();
    stays.sort_by(|(_, a), (_, b)| b.minutes.cmp(&a.minutes).then_with(|| a.key.cmp(&b.key)));
    Stages {
        working,
        waiting,
        stays,
        named: report.status_time.iter().any(|s| !s.longest.is_empty()),
    }
}

/// A person with work in progress.
pub struct Person {
    pub user: UserId,
    pub name: String,
    /// In the asked project, or in every one.
    pub here: usize,
    /// In every project this viewer reads.
    pub total: usize,
}

/// Everyone with work in progress in `project`, or in any, the busiest first.
pub fn people(project: Option<ProjectId>, model: &Model) -> Vec<Person> {
    let doing: HashSet<_> = model
        .states()
        .filter(|state| state.category == StatusCategory::InProgress)
        .map(|state| state.id)
        .collect();
    let mut counts: BTreeMap<UserId, (usize, usize)> = BTreeMap::new();
    for issue in model.issues() {
        if let Some(user) = issue.assignee
            && !issue.archived
            && doing.contains(&issue.state)
            && model.project(issue.project).is_some_and(|p| !p.archived)
        {
            let (here, total) = counts.entry(user).or_default();
            *here += usize::from(project.is_none_or(|only| only == issue.project));
            *total += 1;
        }
    }
    let mut people: Vec<_> = counts
        .into_iter()
        .filter(|(_, (here, _))| *here > 0)
        .map(|(user, (here, total))| Person {
            user,
            name: model
                .member(user)
                .map_or_else(|| "Former member".to_owned(), |m| m.name.clone()),
            here,
            total,
        })
        .collect();
    people.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.name.cmp(&b.name)));
    people
}

/// Something worth a look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    SlowReviews,
    OverBudget(ProjectId),
    MoreFinished,
    FewerFinished,
}

pub struct Finding {
    pub kind: Kind,
    pub title: String,
    pub text: String,
}

/// A project past its budget, worst first.
fn over_budget(project: Option<ProjectId>, model: &Model) -> Vec<Finding> {
    if !model.budgets() {
        return Vec::new();
    }
    let currency = model.currency().filter(|_| model.finance());
    let mut over: Vec<(u32, Finding)> = model
        .projects()
        .filter(|row| !row.archived && project.is_none_or(|only| only == row.id))
        .filter_map(|row| {
            let spend = spend(model, row.id, currency);
            let percent = spend.budget_percent().filter(|percent| *percent > 100)?;
            let (used, of) = match (currency, spend.money_budget) {
                (Some(currency), Some(budget)) if budget > 0 => (
                    Money::new(spend.cost, currency).short(),
                    Money::new(budget, currency).short(),
                ),
                _ => (hours(spend.minutes), hours(spend.hours_budget.unwrap_or(0))),
            };
            let finding = Finding {
                title: format!("{} is over budget", row.name),
                text: format!("It has used {used} of {of}."),
                kind: Kind::OverBudget(row.id),
            };
            Some((percent, finding))
        })
        .collect();
    over.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
    over.into_iter().map(|(_, finding)| finding).collect()
}

/// Everything that stands out, the slowest step first.
pub fn findings(
    project: Option<ProjectId>,
    working: Option<u32>,
    measures: &[Measure],
    model: &Model,
) -> Vec<Finding> {
    let review = working
        .filter(|working| review_is_slowest(*working))
        .map(|working| Finding {
            title: "Reviews are the slowest step".to_owned(),
            text: format!(
                "{}% of the time from start to done goes to waiting for a review.",
                100 - working
            ),
            kind: Kind::SlowReviews,
        });
    let finished = measures.iter().find(|m| m.metric == Metric::Finished);
    let pace = finished.and_then(|m| {
        let (now, before) = m.halves?;
        let change = domain::change(before.into(), now.into()).filter(|c| stands_out(*c))?;
        let (title, from, kind) = if change.up {
            ("The team is finishing more", "up from", Kind::MoreFinished)
        } else {
            (
                "The team is finishing less",
                "down from",
                Kind::FewerFinished,
            )
        };
        Some(Finding {
            title: title.to_owned(),
            text: format!(
                "{} tasks a week over the last month, {from} {}.",
                tenths_text(now),
                tenths_text(before)
            ),
            kind,
        })
    });
    let over = over_budget(project, model);
    review.into_iter().chain(over).chain(pace).collect()
}

/// The most parts a split names; the smallest share the last one.
const PARTS: usize = 5;

/// Logged minutes by project, or by person in one project; `None` for whoever may not see its
/// people.
pub struct Split {
    pub total: i64,
    pub parts: Option<Vec<Part>>,
}

pub struct Part {
    pub name: String,
    pub of: Of,
    pub minutes: i64,
}

/// Whose time a part is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Of {
    Project(ProjectId),
    Person(UserId),
    /// Everyone and everything smaller.
    Rest,
}

pub fn split(project: Option<ProjectId>, people: bool, report: &Report, model: &Model) -> Split {
    let whole = |minutes: u64| i64::try_from(minutes).unwrap_or(i64::MAX);
    let parts: Option<Vec<_>> = match project {
        None => Some(
            model
                .projects()
                .filter(|row| !row.archived)
                .map(|row| Part {
                    name: row.name.clone(),
                    of: Of::Project(row.id),
                    minutes: whole(model.logged_minutes(row.id)),
                })
                .collect(),
        ),
        Some(_) => report.by_member.as_ref().filter(|_| people).map(|members| {
            members
                .iter()
                .map(|(user, minutes)| Part {
                    name: model
                        .member(*user)
                        .map_or_else(|| "Someone".to_owned(), |member| member.name.clone()),
                    of: Of::Person(*user),
                    minutes: whole(*minutes),
                })
                .collect()
        }),
    };
    let total = match project {
        Some(project) => whole(model.logged_minutes(project)),
        None => parts.iter().flatten().map(|part| part.minutes).sum(),
    };
    let parts = parts.map(|mut parts| {
        parts.retain(|part| part.minutes > 0);
        parts.sort_by(|a, b| b.minutes.cmp(&a.minutes).then_with(|| a.name.cmp(&b.name)));
        if parts.len() > PARTS {
            let rest = parts.split_off(PARTS - 1);
            parts.push(Part {
                name: format!("{} others", rest.len()),
                of: Of::Rest,
                minutes: rest.iter().map(|part| part.minutes).sum(),
            });
        }
        parts
    });
    Split { total, parts }
}
