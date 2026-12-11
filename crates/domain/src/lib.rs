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
pub use issue::{DEFAULT_STATES, DefaultState, IssueType, Priority, StatusCategory};
pub use money::{Currency, Money};
pub use permission::{Action, Actor, Target, can};
pub use project::Visibility;
pub use role::{MembershipStatus, ProjectRole, WorkspaceRole};
pub use sort_key::SortKey;
