//! A project's sprints and its backlog.
use std::collections::HashMap;

use client::{Insights, InsightsOf};
use domain::{
    Action, BacklogOrder, CycleId, CyclePhase, Day, ProjectId, REVIEW_STATE, SprintPoints,
    StatusCategory, UserId, behind_tenths, held_days, ideal_tenths, in_backlog, next_sprint_start,
    over_capacity, phase, plan_target, rounded_percent, sprint_day, unfinished, velocity_tenths,
};
use protocol::{CycleDay, CycleRow, IssueRow};

use super::{View, project_ref};
use crate::message::{
    Burn, BurnDay, Load, PastSprint, Sprint, SprintsData, WaitingOrder, WaitingTask, Work,
};

/// How long a new sprint is.
const SPRINT_DAYS: i32 = 14;

/// What a sprint holds, or what one person has of it.
#[derive(Default)]
struct Sums {
    points: SprintPoints,
    /// The same with every task counted as one.
    counts: SprintPoints,
    unfinished: u32,
}

impl Sums {
    /// Points, or tasks while none has an estimate.
    const fn in_points(&self) -> bool {
        self.points.committed > 0 || self.points.tasks == 0
    }

    fn work(&self, points: bool) -> Work {
        let of = if points { &self.points } else { &self.counts };
        Work {
            points,
            done: of.done,
            review: of.review,
            doing: of.doing,
            all: of.committed,
            percent: rounded_percent(of.done, of.committed),
            tasks: self.points.tasks,
            unfinished: self.unfinished,
        }
    }
}

impl View<'_> {
    pub(super) fn sprints(&self, id: ProjectId, order: WaitingOrder) -> Option<SprintsData> {
        let row = self.model.project(id)?;
        let cycles = self.model.cycles(id).into_iter();
        let (ended, open): (Vec<_>, Vec<_>) =
            cycles.partition(|cycle| self.phase(cycle) == CyclePhase::Ended);
        let mut inside: HashMap<CycleId, Vec<&IssueRow>> = HashMap::new();
        for issue in self.issues(id) {
            // Canceled work is no part of a sprint.
            if let Some(cycle) = issue.cycle
                && self.category(issue) != Some(StatusCategory::Canceled)
            {
                inside.entry(cycle).or_default().push(issue);
            }
        }
        let mut of = |cycle: &CycleRow| inside.remove(&cycle.id).unwrap_or_default();
        let mut past: Vec<_> = ended
            .iter()
            .map(|cycle| self.past_sprint(cycle, &of(cycle)))
            .collect();
        // A sprint without estimates says nothing about points.
        let measured = past.iter().filter(|sprint| sprint.work.points);
        let done: Vec<_> = measured.map(|sprint| sprint.work.done).collect();
        let usual = velocity_tenths(&done).map(|tenths| (tenths + 5) / 10);
        past.reverse();
        let (starts, ends) = self.next_sprint(id);
        Some(SprintsData {
            today: self.today,
            project: project_ref(row),
            backlog: self.backlog(id, &open, order.into()),
            target: plan_target(&open, |cycle| self.phase(cycle)).map(|cycle| cycle.id),
            open: open
                .iter()
                .map(|cycle| self.sprint(cycle, of(cycle), usual))
                .collect(),
            past,
            usual,
            starts,
            ends,
            can_manage: self.may(id, None, Action::ManageProject),
        })
    }

    pub(crate) fn phase(&self, cycle: &CycleRow) -> CyclePhase {
        phase(cycle.starts, cycle.ends, cycle.completed, self.today)
    }

    /// The days a new sprint gets: two weeks from the first free one.
    pub(crate) fn next_sprint(&self, project: ProjectId) -> (Day, Day) {
        let cycles = self.model.cycles(project).into_iter();
        let held = cycles.filter_map(|one| held_days(one.starts, one.ends, one.completed));
        let starts = next_sprint_start(held.map(|(_, last)| last).max(), self.today);
        (starts, starts.plus(SPRINT_DAYS - 1))
    }

    fn sprint(&self, cycle: &CycleRow, mut issues: Vec<&IssueRow>, usual: Option<u32>) -> Sprint {
        let sums = self.sums(&issues);
        let points = sums.in_points();
        let running = self.phase(cycle) == CyclePhase::Current;
        let board = self.board(cycle.project);
        issues.sort_by_key(|issue| {
            let at = board.iter().position(|state| state.id == issue.state);
            (self.finished(issue), at, &issue.sort_key, issue.number)
        });
        let mut people: Vec<_> = issues.iter().filter_map(|issue| issue.assignee).collect();
        people.sort_unstable();
        people.dedup();
        let (day, length) = sprint_day(cycle.starts, cycle.ends, self.today);
        Sprint {
            id: cycle.id,
            name: sprint_name(cycle),
            numbered: numbered(cycle),
            named: !cycle.name.is_empty(),
            goal: cycle.goal.clone(),
            starts: cycle.starts,
            ends: cycle.ends,
            running,
            day,
            length,
            over: usual.and_then(|usual| over_capacity(sums.points.committed, usual)),
            load: people
                .into_iter()
                .filter_map(|user| self.load(user, &issues, points))
                .collect(),
            tasks: issues.iter().filter_map(|row| self.task(row)).collect(),
            burn: running.then(|| self.burn(cycle, points)).flatten(),
            work: sums.work(points),
        }
    }

    fn load(&self, user: UserId, issues: &[&IssueRow], points: bool) -> Option<Load> {
        let theirs: Vec<_> = issues
            .iter()
            .copied()
            .filter(|issue| issue.assignee == Some(user))
            .collect();
        Some(Load {
            person: self.person(user)?,
            work: self.sums(&theirs).work(points),
        })
    }

    fn past_sprint(&self, cycle: &CycleRow, issues: &[&IssueRow]) -> PastSprint {
        let sums = self.sums(issues);
        PastSprint {
            id: cycle.id,
            name: sprint_name(cycle),
            starts: cycle.starts,
            ends: cycle.ends,
            work: sums.work(sums.in_points()),
        }
    }

    fn sums(&self, issues: &[&IssueRow]) -> Sums {
        let mut sums = Sums::default();
        for issue in issues {
            let state = self.states.get(&issue.state);
            let category = state.map_or(StatusCategory::Todo, |state| state.category);
            let review = category == StatusCategory::InProgress
                && state.is_some_and(|state| state.name == REVIEW_STATE);
            sums.points.add(category, review, issue.estimate);
            sums.counts.add(category, review, Some(1));
            sums.unfinished += u32::from(unfinished(category));
        }
        sums
    }

    /// What is in none of the `open` sprints. Sub-tasks stay with their parents.
    fn backlog(&self, id: ProjectId, open: &[&CycleRow], order: BacklogOrder) -> Vec<WaitingTask> {
        let planned = |issue: &IssueRow| open.iter().any(|cycle| issue.cycle == Some(cycle.id));
        let mut waiting: Vec<_> = self
            .issues(id)
            .filter(|issue| {
                let category = self.category(issue).unwrap_or(StatusCategory::Todo);
                in_backlog(category, issue.parent.is_none(), planned(issue))
            })
            .collect();
        waiting.sort_by_cached_key(|issue| {
            let rank = order.rank(issue.priority, issue.estimate, issue.number);
            (rank, issue.sort_key.clone(), issue.number)
        });
        let one = |issue: &IssueRow| {
            Some(WaitingTask {
                task: self.task(issue)?,
                kind: issue.issue_type,
            })
        };
        waiting.into_iter().filter_map(one).collect()
    }

    fn burn(&self, cycle: &CycleRow, points: bool) -> Option<Burn> {
        let Insights::Ready(report) = self.model.insights(InsightsOf::Project(cycle.project))
        else {
            return None;
        };
        let shown = report.cycles.as_ref()?.shown.as_ref()?;
        if shown.id != cycle.id {
            return None;
        }
        let figures = |day: &CycleDay| {
            let (scope, done) = if points {
                (day.scope_points, day.done_points)
            } else {
                (day.scope_issues, day.done_issues)
            };
            (scope, scope.saturating_sub(done))
        };
        let (first, _) = shown.days.first().map(figures)?;
        let (now, left) = shown.days.last().map(figures)?;
        let (starts, ends) = (shown.starts, shown.ends);
        Some(Burn {
            first,
            now,
            ideal_tenths: ideal_tenths(first, starts, ends, self.today),
            behind_tenths: behind_tenths(first, left, starts, ends, self.today),
            days: shown
                .days
                .iter()
                .map(|day| BurnDay {
                    day: day.day,
                    left: figures(day).1,
                })
                .collect(),
        })
    }
}

/// Its own name, else the one from its number.
pub(crate) fn sprint_name(cycle: &CycleRow) -> String {
    if cycle.name.is_empty() {
        numbered(cycle)
    } else {
        cycle.name.clone()
    }
}

/// "Sprint 14", or "Sprint …" until the server numbers it.
fn numbered(cycle: &CycleRow) -> String {
    match cycle.number {
        0 => "Sprint …".to_owned(),
        number => format!("Sprint {number}"),
    }
}
