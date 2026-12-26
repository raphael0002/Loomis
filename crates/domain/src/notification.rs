//! Who hears about what: the Inbox's rules.
use crate::{Online, UserId};

/// Most notifications a client keeps; older ones stay on the server.
pub const INBOX_MAX: usize = 500;
/// Most notifications one write marks read or unread.
pub const READ_BATCH_MAX: usize = 500;
/// Older than this, a notification only waits in the Inbox: no toast after a night offline.
pub const TOAST_WINDOW_MS: i64 = 5 * 60 * 1000;

/// Whether a closed phone rings for its person: not while they are active on another device.
pub const fn rings_phone(online: Online) -> bool {
    !matches!(online, Online::Active)
}

/// Whom an assignment notifies: the new assignee, unless nothing changed or they assigned
/// themselves.
pub fn notified_assignee(
    actor: UserId,
    before: Option<UserId>,
    after: Option<UserId>,
) -> Option<UserId> {
    after.filter(|&user| before != Some(user) && user != actor)
}

/// Whether a notification created at `created_ms` is fresh enough for a toast at `now_ms`. A
/// clock running behind the server's makes new ones look from the future; they still count.
pub fn toast_worthy(created_ms: i64, now_ms: i64) -> bool {
    now_ms.saturating_sub(created_ms) <= TOAST_WINDOW_MS
}

#[cfg(test)]
mod tests;
