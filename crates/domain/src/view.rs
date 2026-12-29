//! Saved views: which issues a list or board shows, how they group and in what order.
use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use crate::{
    DomainError, IssueId, IssueType, MilestoneId, Priority, SortKey, UserId, WorkflowStateId,
};

/// Most options one filter facet holds; it also bounds what a client can make the server store.
pub const FILTER_MAX: usize = 200;
/// Longest view name, in characters; the database checks the same limit.
pub const VIEW_NAME_MAX: usize = 80;
/// Live views one owner may keep per project.
pub const VIEWS_MAX: u32 = 100;

/// Which issues show. An empty facet means any; options within a facet are alternatives, and
/// facets combine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    #[serde(default)]
    pub states: Vec<WorkflowStateId>,
    #[serde(default)]
    pub priorities: Vec<Priority>,
    /// `None` stands for "No assignee".
    #[serde(default)]
    pub assignees: Vec<Option<UserId>>,
    #[serde(default)]
    pub types: Vec<IssueType>,
    /// `None` stands for "No milestone"; left out when empty, as released versions do not know it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub milestones: Vec<Option<MilestoneId>>,
    /// `None` stands for "No release".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub releases: Vec<Option<MilestoneId>>,
}

/// What a filter looks at in an issue.
#[derive(Debug, Clone, Copy)]
pub struct Facets {
    pub state: WorkflowStateId,
    pub priority: Priority,
    pub assignee: Option<UserId>,
    pub issue_type: IssueType,
    pub milestone: Option<MilestoneId>,
    pub release: Option<MilestoneId>,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
            && self.priorities.is_empty()
            && self.assignees.is_empty()
            && self.types.is_empty()
            && self.milestones.is_empty()
            && self.releases.is_empty()
    }

    pub fn matches(&self, issue: &Facets) -> bool {
        fn any_of<T: PartialEq>(options: &[T], value: &T) -> bool {
            options.is_empty() || options.contains(value)
        }
        any_of(&self.states, &issue.state)
            && any_of(&self.priorities, &issue.priority)
            && any_of(&self.assignees, &issue.assignee)
            && any_of(&self.types, &issue.issue_type)
            && any_of(&self.milestones, &issue.milestone)
            && any_of(&self.releases, &issue.release)
    }

    pub fn validate(&self) -> Result<(), DomainError> {
        let largest = [
            self.states.len(),
            self.priorities.len(),
            self.assignees.len(),
            self.types.len(),
            self.milestones.len(),
            self.releases.len(),
        ]
        .into_iter()
        .max()
        .unwrap_or_default();
        if largest > FILTER_MAX {
            return Err(DomainError::FilterTooLarge);
        }
        Ok(())
    }
}

/// How a list splits into groups.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Grouping {
    #[default]
    Status,
    Assignee,
    Priority,
    None,
}

/// Order within a group.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Order {
    /// By sort key: the order people drag issues into.
    #[default]
    Manual,
    /// Urgent first, no priority last; ties keep the manual order.
    Priority,
    /// Highest number first; an issue the server has not numbered yet is the newest.
    Newest,
}

/// How a project's issues are laid out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Layout {
    #[default]
    List,
    Board,
}

/// What an order looks at in an issue.
#[derive(Debug, Clone, Copy)]
pub struct Ranked<'a> {
    pub id: IssueId,
    pub sort_key: &'a SortKey,
    pub priority: Priority,
    pub number: u32,
}

/// Urgent 0 … Low 3, no priority 4.
pub const fn priority_rank(priority: Priority) -> u8 {
    match priority {
        Priority::Urgent => 0,
        Priority::High => 1,
        Priority::Medium => 2,
        Priority::Low => 3,
        Priority::None => 4,
    }
}

impl Order {
    pub fn compare(self, a: &Ranked<'_>, b: &Ranked<'_>) -> Ordering {
        // Equal keys (two clients appending at once) fall back to the id, so every window agrees.
        let manual = || (a.sort_key, a.id).cmp(&(b.sort_key, b.id));
        match self {
            Self::Manual => manual(),
            Self::Priority => priority_rank(a.priority)
                .cmp(&priority_rank(b.priority))
                .then_with(manual),
            Self::Newest => {
                let newest = |n: u32| if n == 0 { u32::MAX } else { n };
                newest(b.number)
                    .cmp(&newest(a.number))
                    .then_with(|| b.id.cmp(&a.id))
            }
        }
    }
}

/// A view name: trimmed, 1–80 characters.
pub fn view_name(raw: &str) -> Result<&str, DomainError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(DomainError::EmptyViewName);
    }
    if name.chars().count() > VIEW_NAME_MAX {
        return Err(DomainError::ViewNameTooLong);
    }
    Ok(name)
}

#[cfg(test)]
mod tests;
