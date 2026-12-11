//! Loomis domain: entities, business rules, permissions and metric formulas. No I/O.
#![deny(clippy::float_arithmetic)]

mod error;
mod id;
mod issue;
mod money;
mod permission;
mod project;
mod role;
mod sort_key;

pub use error::DomainError;
pub use id::{IssueId, ProjectId, UserId, WorkflowStateId, WorkspaceId};
pub use issue::{
    DEFAULT_STATES, DefaultState, IssueType, Lifecycle, Priority, Stamp, StatusCategory, TITLE_MAX,
    issue_title,
};
pub use money::{Currency, Money};
pub use permission::{
    Action, Actor, MEMBERS_CREATE_PROJECTS_BY_DEFAULT, Target, can, can_create_project,
    can_view_members,
};
pub use project::{Visibility, suggest_key, valid_key};
pub use role::{MembershipStatus, ProjectRole, WorkspaceRole};
pub use sort_key::SortKey;
