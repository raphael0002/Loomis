//! A project's Insights, worked out by the server for one viewer: money parts only for finance
//! members who see money in the project, hours by member only for its managers.
use domain::{Day, UserId};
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
