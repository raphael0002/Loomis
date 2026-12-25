//! A project's Insights, worked out by the server for one viewer: money parts only for finance
//! members who see money in the project, hours by member only for its managers.
use domain::{CycleId, Day, IssueId, UserId, WorkflowStateId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// The server's day the report was made on.
    pub today: Day,
    /// Minutes logged to date, by day with time.
    pub hours: Series,
    /// Issues not done or canceled, done, and in a started status now.
    pub open: u32,
    pub done: u32,
    pub in_progress: u32,
    /// Completions per week, oldest first, the last week ending today.
    pub throughput: Vec<u32>,
    /// Issues completed in the last 90 days.
    pub cycle: Vec<CyclePoint>,
    pub cycle_median: Option<u32>,
    pub cycle_p85: Option<u32>,
    /// Hours from creation to completion, median.
    pub lead_median: Option<u32>,
    /// Issues per status category by day: backlog, todo, in progress, done, canceled.
    pub flow: Vec<FlowDay>,
    /// Minutes per member, most first; project managers only.
    #[serde(default)]
    pub by_member: Option<Vec<(UserId, u64)>>,
    /// Finance members who see money in the project only.
    #[serde(default)]
    pub money: Option<MoneyReport>,
    /// Projects with cycles only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycles: Option<CycleReport>,
    /// Time open issues spent in each status over the last 90 days, in workflow order; done and
    /// canceled states are left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub status_time: Vec<StatusTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusTime {
    pub state: WorkflowStateId,
    /// Summed over the issues.
    pub minutes: u64,
    /// How many issues spent time in it.
    pub issues: u32,
    /// The few issues in it now that have been there longest, with the minutes so far.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub longest: Vec<(IssueId, u64)>,
}

/// Cycles as time boxes (sprints); not the cycle time of `cycle_median`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CycleReport {
    /// The current cycle, else the one that ended last; `None` while all are upcoming.
    pub shown: Option<CycleProgress>,
    /// What the last ended cycles finished, oldest first.
    pub ended: Vec<CycleDone>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CycleProgress {
    pub id: CycleId,
    pub number: u32,
    pub starts: Day,
    pub ends: Day,
    /// Known days, oldest first: nightly snapshots, then today's live figures.
    pub days: Vec<CycleDay>,
}

/// A cycle's scope and what of it is done, in points and in issues. Canceled issues are out of
/// scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CycleDay {
    pub day: Day,
    pub scope_points: u32,
    pub done_points: u32,
    pub scope_issues: u32,
    pub done_issues: u32,
}

/// Issues in an ended cycle completed by its last day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CycleDone {
    pub number: u32,
    pub points: u32,
    pub issues: u32,
}

/// Running totals by day, and the budget they burn, in the same unit.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Series {
    pub daily: Vec<(Day, i64)>,
    pub budget: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CyclePoint {
    pub number: u32,
    pub completed: Day,
    pub hours: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowDay {
    pub day: Day,
    /// Issues per status category, in `StatusCategory` order: backlog, to do, in progress,
    /// done, canceled.
    pub counts: [u32; 5],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoneyReport {
    pub currency: String,
    /// Labor cost to date by day, in minor units.
    pub cost: Series,
    /// Cost of the last 28 days ÷ 4.
    pub burn_rate: i64,
}
