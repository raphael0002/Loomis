//! What waits for what in a project's plan, and when.
use domain::{Day, LinkRule};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::ProjectRef;

/// Calls about the plan, told apart by the same tag. An id is that of a task or of a milestone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all_fields = "camelCase")]
pub enum Schedule {
    /// Has `after` wait for `before`, or changes how it does. `gap` is in working days, and below
    /// zero they overlap. Replies with how many others that moved.
    LinkPlan {
        before: Uuid,
        after: Uuid,
        #[serde(default)]
        rule: LinkRule,
        #[serde(default)]
        gap: i16,
    },
    UnlinkPlan {
        before: Uuid,
        after: Uuid,
    },
    /// Linked changes never move locked dates.
    LockPlan {
        id: Uuid,
        locked: bool,
    },
    /// Moves a task or milestone with what is linked after it. Replies with how many others that
    /// moved.
    MovePlan {
        id: Uuid,
        start: Day,
        end: Day,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleData {
    pub today: Day,
    pub project: ProjectRef,
    /// What has dates, and what is linked.
    pub items: Vec<PlanLine>,
    pub links: Vec<PlanLink>,
    pub can_plan: bool,
    /// The longest wait and the longest overlap of a link, in working days.
    pub gap_max: i16,
    pub overlap_max: i16,
}

/// One task or milestone of the plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanLine {
    pub id: Uuid,
    /// `None` for a milestone.
    pub key: Option<String>,
    pub name: String,
    pub dates: Option<Dates>,
    pub locked: bool,
    /// The first dates it was given, once those are not its dates any more.
    pub first: Option<Dates>,
    /// How many working days later than first planned it ends; below zero it is sooner.
    pub late: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dates {
    pub start: Day,
    pub end: Day,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanLink {
    pub before: Uuid,
    pub after: Uuid,
    pub rule: LinkRule,
    pub gap: i16,
    /// Where `after` has to go to keep a link that its dates break.
    pub fix: Option<Dates>,
}
