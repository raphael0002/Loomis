//! A workspace's own settings: its name and who it lets in, for how long; and who may make one.
mod entry;
mod look;

use crate::{DomainError, WorkspaceRole, member::one_line};

pub use entry::{
    Closed, EMAIL_DOMAINS_MAX, EntryRules, SESSION_DAYS, SignIn, address_opens,
    can_reset_second_step, closed_to, email_domains, valid_session_days,
};
pub use look::{Look, WORKSPACE_COLOURS, WORKSPACE_LOOKS, usual_look, workspace_look};

pub const WORKSPACE_NAME_MAX: usize = 100;
/// The most workspaces one person owns.
pub const WORKSPACES_OWNED_MAX: usize = 10;
/// Longest slug made from a name; the schema's 40 leave room for a tag that makes it unique.
const SLUG_MAX: usize = 32;
/// The days without use a workspace may end sign-ins after.
pub const IDLE_DAYS: [u16; 3] = [1, 7, 30];

/// A workspace's name: trimmed, 1 to 100 characters on one line.
pub fn workspace_name(raw: &str) -> Result<&str, DomainError> {
    one_line(raw, WORKSPACE_NAME_MAX)
}

/// Whether sign-ins may end after `days` without use; `None` is never.
pub fn valid_idle_days(days: Option<u16>) -> bool {
    days.is_none_or(|days| IDLE_DAYS.contains(&days))
}

/// Whether someone signed in with `used` may open a workspace that allows `methods`. `None` is a
/// sign-in from before its method was kept.
pub fn opens_with<M: PartialEq>(methods: &[M], used: Option<&M>) -> bool {
    used.is_none_or(|used| methods.contains(used))
}

/// Whether someone signed in with `used` may leave only `methods` on: at least one, and theirs,
/// so nobody locks themself out.
pub fn can_keep_only<M: PartialEq>(methods: &[M], used: Option<&M>) -> bool {
    !methods.is_empty() && opens_with(methods, used)
}

/// Whether someone with these roles in their workspaces may make another: guests only visit.
pub fn can_create_workspace(roles: &[WorkspaceRole]) -> bool {
    let owned = (roles.iter())
        .filter(|&&role| role == WorkspaceRole::Owner)
        .count();
    owned < WORKSPACES_OWNED_MAX && roles.iter().any(|&role| role != WorkspaceRole::Guest)
}

/// A short name for addresses, from a workspace's name: lowercase ASCII letters and digits, with
/// one dash for whatever is between them.
pub fn workspace_slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if slug.len() == SLUG_MAX {
            break;
        }
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    // One character is too short; a name in another script may leave none.
    if slug.len() < 2 { "workspace" } else { slug }.to_owned()
}

#[cfg(test)]
mod tests;
