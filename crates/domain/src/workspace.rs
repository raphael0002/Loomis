//! A workspace's own settings: its name and who it lets in, for how long.
use crate::{DomainError, member::one_line};

pub const WORKSPACE_NAME_MAX: usize = 100;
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

#[cfg(test)]
mod tests;
