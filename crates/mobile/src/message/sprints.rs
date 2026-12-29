//! The sprints of a project, what waits for one, and how the ended ones went.
use domain::{BacklogOrder, CycleId, Day, IssueType};
use serde::{Deserialize, Serialize};

use super::{Person, ProjectRef, Task};

/// The order the backlog is read in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WaitingOrder {
    /// As people arranged it by hand.
    #[default]
    Yours,
    Priority,
    Smallest,
    Newest,
}

impl From<WaitingOrder> for BacklogOrder {
    fn from(order: WaitingOrder) -> Self {
        match order {
            WaitingOrder::Yours => Self::Manual,
            WaitingOrder::Priority => Self::Priority,
            WaitingOrder::Smallest => Self::Smallest,
            WaitingOrder::Newest => Self::Newest,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SprintsData {
    pub today: Day,
    pub project: ProjectRef,
    /// The running one first, then those to come.
    pub open: Vec<Sprint>,
    /// Newest first.
    pub past: Vec<PastSprint>,
    pub backlog: Vec<WaitingTask>,
    /// The points the team usually finishes in one, once that is known.
    pub usual: Option<u32>,
    /// The one the backlog plans into.
    pub target: Option<CycleId>,
    /// The days a new one would have.
    pub starts: Day,
    pub ends: Day,
    pub can_manage: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sprint {
    pub id: CycleId,
    /// Its own, or the one from its number.
    pub name: String,
    /// The one from its number.
    pub numbered: String,
    pub named: bool,
    pub goal: String,
    pub starts: Day,
    pub ends: Day,
    pub running: bool,
    /// Which day of it today is, from 1.
    pub day: i32,
    pub length: i32,
    pub work: Work,
    /// Points above what the team usually finishes.
    pub over: Option<u32>,
    /// Those still open first.
    pub tasks: Vec<Task>,
    pub load: Vec<Load>,
    /// How it goes day by day; only of the running one, and only once the server said so.
    pub burn: Option<Burn>,
}

/// Work in points, or in tasks while none has an estimate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Work {
    pub points: bool,
    pub done: u32,
    pub review: u32,
    pub doing: u32,
    pub all: u32,
    pub percent: u8,
    pub tasks: u32,
    /// Tasks that completing the sprint moves on.
    pub unfinished: u32,
}

/// One person's part of a sprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Load {
    pub person: Person,
    pub work: Work,
}

/// How the work of a sprint shrinks, against a straight line down to nothing on its last day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Burn {
    /// What was in it on the first known day, and what is in it now.
    pub first: u32,
    pub now: u32,
    /// Tenths of what the line leaves for today, and how far above it the work stands.
    pub ideal_tenths: i64,
    pub behind_tenths: i64,
    pub days: Vec<BurnDay>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BurnDay {
    pub day: Day,
    pub left: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastSprint {
    pub id: CycleId,
    pub name: String,
    pub starts: Day,
    pub ends: Day,
    pub work: Work,
}

/// A task that is in no sprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingTask {
    pub task: Task,
    pub kind: IssueType,
}

/// Where the unfinished tasks of a completed sprint go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum SprintTo {
    Sprint { id: CycleId },
    New,
    Backlog,
}
