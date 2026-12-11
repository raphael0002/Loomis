//! Issue status categories, priority, type and the default workflow.
use serde::{Deserialize, Serialize};

use crate::DomainError;

/// Fixed categories every project status maps to, in workflow order (PLAN principle 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum StatusCategory {
    Backlog,
    Todo,
    InProgress,
    Done,
    Canceled,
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
        name: "In review",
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

#[cfg(test)]
mod tests;
