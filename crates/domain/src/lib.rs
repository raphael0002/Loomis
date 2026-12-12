//! Loomis domain: entities, business rules, permissions and metric formulas. No I/O.
#![deny(clippy::float_arithmetic)]

mod comment;
mod error;
mod id;
mod issue;
mod member;
mod money;
mod notification;
mod permission;
mod project;
mod role;
mod sort_key;
mod view;

pub use comment::{
    COMMENT_MAX, MENTIONS_MAX, REACTIONS, Reaction, can_delete_comment, can_edit_comment,
    comment_body, mention_handles,
};
pub use error::DomainError;
pub use id::{
    CommentId, IssueId, NotificationId, ProjectId, UserId, ViewId, WorkflowStateId, WorkspaceId,
};
pub use issue::{
    DEFAULT_STATES, DefaultState, IssueType, Lifecycle, Priority, Stamp, StatusCategory, TITLE_MAX,
    issue_title,
};
pub use member::{NAME_MAX, invite_email, invitee_name};
pub use money::{Currency, Money};
pub use notification::{
    INBOX_MAX, READ_BATCH_MAX, TOAST_WINDOW_MS, notified_assignee, toast_worthy,
};
pub use permission::{
    Action, Actor, MEMBERS_CREATE_PROJECTS_BY_DEFAULT, Target, can, can_create_project, can_invite,
    can_manage_member, can_set_project_role, can_view_emails, can_view_members, project_role_for,
};
pub use project::{Visibility, suggest_key, valid_key};
pub use role::{MembershipStatus, ProjectRole, WorkspaceRole};
pub use sort_key::SortKey;
pub use view::{
    FILTER_MAX, Facets, Filter, Grouping, Layout, Order, Ranked, VIEW_NAME_MAX, VIEWS_MAX,
    priority_rank, view_name,
};
