//! Issue status categories, priority, type and the default workflow.
use serde::{Deserialize, Serialize};

use crate::{Day, DomainError};

/// Fixed categories every project status maps to, in workflow order (PLAN principle 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum StatusCategory {
    Backlog,
    Todo,
    InProgress,
    Done,
    Canceled,
}

/// What entering a category does to one lifecycle timestamp. Cycle-time metrics read them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stamp {
    Keep,
    SetIfEmpty,
    Clear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lifecycle {
    pub started: Stamp,
    pub completed: Stamp,
    pub canceled: Stamp,
}

impl StatusCategory {
    /// Started is the first time work began and survives reopening; completed and canceled hold
    /// while the issue stays in that category, so reordering a column keeps them. Finishing
    /// unstarted work counts it as started then.
    pub const fn lifecycle(self) -> Lifecycle {
        use Stamp::{Clear, Keep, SetIfEmpty};
        let (started, completed, canceled) = match self {
            Self::Backlog | Self::Todo => (Keep, Clear, Clear),
            Self::InProgress => (SetIfEmpty, Clear, Clear),
            Self::Done => (SetIfEmpty, SetIfEmpty, Clear),
            Self::Canceled => (Keep, Clear, SetIfEmpty),
        };
        Lifecycle {
            started,
            completed,
            canceled,
        }
    }
}

/// Stored as 0–4. `None` sorts last in lists, so there is deliberately no `Ord`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Priority {
    None,
    Urgent,
    High,
    Medium,
    Low,
}

impl Priority {
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Urgent => 1,
            Self::High => 2,
            Self::Medium => 3,
            Self::Low => 4,
        }
    }
}

/// How strongly a task asks to be looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Urgency {
    pub level: Priority,
    /// It asks now, not only one day.
    pub pressing: bool,
}

/// What `priority` and the day a task is due ask for on `today`. The higher the priority, the
/// earlier it presses: urgent always, high from two days before, medium on the day itself.
/// Low never does, and closed tasks and those without a priority ask for nothing.
pub fn urgency(priority: Priority, closed: bool, due: Option<Day>, today: Day) -> Option<Urgency> {
    if closed {
        return None;
    }
    let within = |days| due.is_some_and(|due| due <= today.plus(days));
    let pressing = match priority {
        Priority::None => return None,
        Priority::Urgent => true,
        Priority::High => within(2),
        Priority::Medium => within(0),
        Priority::Low => false,
    };
    Some(Urgency {
        level: priority,
        pressing,
    })
}

impl TryFrom<u8> for Priority {
    type Error = DomainError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::None),
            1 => Ok(Self::Urgent),
            2 => Ok(Self::High),
            3 => Ok(Self::Medium),
            4 => Ok(Self::Low),
            _ => Err(DomainError::InvalidPriority),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IssueType {
    Task,
    Bug,
    Feature,
    Improvement,
}

/// A status every new project starts with. Names are renamable per project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultState {
    pub name: &'static str,
    pub category: StatusCategory,
}

/// The In progress state the board shows as its own "In review" column, and reviews move to.
pub const REVIEW_STATE: &str = "In review";

pub const DEFAULT_STATES: [DefaultState; 6] = [
    DefaultState {
        name: "Backlog",
        category: StatusCategory::Backlog,
    },
    DefaultState {
        name: "Todo",
        category: StatusCategory::Todo,
    },
    DefaultState {
        name: "In progress",
        category: StatusCategory::InProgress,
    },
    DefaultState {
        name: REVIEW_STATE,
        category: StatusCategory::InProgress,
    },
    DefaultState {
        name: "Done",
        category: StatusCategory::Done,
    },
    DefaultState {
        name: "Canceled",
        category: StatusCategory::Canceled,
    },
];

/// Longest issue title, in characters; the database checks the same limit.
pub const TITLE_MAX: usize = 500;
/// The longest description of a task, or of a template for one, in characters.
pub const DESCRIPTION_MAX: usize = 200_000;

/// `raw` without surrounding space, if it can be an issue title.
pub fn issue_title(raw: &str) -> Result<&str, DomainError> {
    let title = raw.trim();
    if title.is_empty() {
        Err(DomainError::EmptyTitle)
    } else if title.chars().count() > TITLE_MAX {
        Err(DomainError::TitleTooLong)
    } else {
        Ok(title)
    }
}

/// Where a new issue starts: the project's first to-do status, else its first. `states` are the
/// project's, in board order.
pub fn start_state<Id: Copy>(states: &[(Id, StatusCategory)]) -> Option<Id> {
    states
        .iter()
        .find(|(_, category)| *category == StatusCategory::Todo)
        .or(states.first())
        .map(|(id, _)| *id)
}

/// Where Mark done or Reopen moves an issue (`Main.dc.html:470`). `states` are its project's, in
/// board order. A done issue reopens into the first in-progress status, else the first to-do one;
/// any other goes to the first done status. `None` when there is nowhere to go.
pub fn done_toggle<Id: Copy + PartialEq>(
    states: &[(Id, StatusCategory)],
    current: Id,
) -> Option<Id> {
    let first = |category| {
        states
            .iter()
            .find(|(_, of)| *of == category)
            .map(|(id, _)| *id)
    };
    let done = states
        .iter()
        .any(|(id, category)| *id == current && *category == StatusCategory::Done);
    if done {
        first(StatusCategory::InProgress).or_else(|| first(StatusCategory::Todo))
    } else {
        first(StatusCategory::Done)
    }
}

/// What the list's bulk bar does to the picked issues (`Main.dc.html:150-151`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkMove {
    /// Mark done: the first done status.
    Done,
    /// Move to In review: the in-progress status named [`REVIEW_STATE`].
    Review,
}

/// Where a bulk move puts issues: the first done status, or the in-progress status named
/// [`REVIEW_STATE`]. `states` are the project's, in board order, with their names. `None` when the
/// project has no such status.
pub fn bulk_target<Id: Copy>(states: &[(Id, StatusCategory, &str)], to: BulkMove) -> Option<Id> {
    states
        .iter()
        .find(|(_, category, name)| match to {
            BulkMove::Done => *category == StatusCategory::Done,
            BulkMove::Review => *category == StatusCategory::InProgress && *name == REVIEW_STATE,
        })
        .map(|(id, ..)| *id)
}

#[cfg(test)]
mod tests;
