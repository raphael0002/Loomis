//! Comments: what a body may be, who edits or deletes one, the reaction set, and @mentions.
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::{Actor, DomainError, MembershipStatus, UserId, can_run_workspace};

/// Longest comment body, in characters.
pub const COMMENT_MAX: usize = 10_000;

/// `raw` without surrounding space, if it can be a comment.
pub fn comment_body(raw: &str) -> Result<&str, DomainError> {
    let body = raw.trim();
    if body.is_empty() {
        Err(DomainError::EmptyComment)
    } else if body.chars().count() > COMMENT_MAX {
        Err(DomainError::CommentTooLong)
    } else {
        Ok(body)
    }
}

/// Only the author changes what a comment says.
pub fn can_edit_comment(actor: &Actor, author: UserId) -> bool {
    actor.status == MembershipStatus::Active && actor.user == author
}

/// The author, or an admin keeping the workspace tidy.
pub fn can_delete_comment(actor: &Actor, author: UserId) -> bool {
    actor.status == MembershipStatus::Active && (actor.user == author || can_run_workspace(actor))
}

/// Bringing a deleted comment back: whoever deleted it, if they are known, or an admin.
pub fn can_restore_comment(actor: &Actor, author: UserId, deleter: Option<UserId>) -> bool {
    can_delete_comment(actor, author) && (deleter == Some(actor.user) || can_run_workspace(actor))
}

/// The fixed reaction set: small rows, and every emoji is one the app's fonts draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Reaction {
    ThumbsUp,
    Heart,
    Party,
    Laugh,
    Eyes,
    Thanks,
}

/// Picker order.
pub const REACTIONS: [Reaction; 6] = [
    Reaction::ThumbsUp,
    Reaction::Heart,
    Reaction::Party,
    Reaction::Laugh,
    Reaction::Eyes,
    Reaction::Thanks,
];

impl Reaction {
    pub const fn emoji(self) -> &'static str {
        match self {
            Self::ThumbsUp => "👍",
            Self::Heart => "❤️",
            Self::Party => "🎉",
            Self::Laugh => "😄",
            Self::Eyes => "👀",
            Self::Thanks => "🙏",
        }
    }

    /// What a screen reader says.
    pub const fn label(self) -> &'static str {
        match self {
            Self::ThumbsUp => "Thumbs up",
            Self::Heart => "Heart",
            Self::Party => "Party",
            Self::Laugh => "Laugh",
            Self::Eyes => "Eyes",
            Self::Thanks => "Thanks",
        }
    }
}

/// Most people one comment notifies; later handles are plain text, so a comment cannot page the
/// whole workspace.
pub const MENTIONS_MAX: usize = 20;

/// The first [`MENTIONS_MAX`] `@handle`s in `body`, lowercased, each once, in order. A handle
/// follows the start or a character that is not part of a word, so `dana@example.com` mentions
/// nobody; it is the email name members sign in with: ASCII letters, digits, `.`, `_` and `-`,
/// without trailing dots. ASCII only, so it lowercases the same here and in `PostgreSQL`.
pub fn mention_handles(body: &str) -> Vec<String> {
    let mut handles: Vec<String> = Vec::new();
    let mut previous = None;
    for (at, c) in body.char_indices() {
        let starts = c == '@' && !previous.is_some_and(word_char);
        previous = Some(c);
        if !starts {
            continue;
        }
        let rest = &body[at + 1..];
        let end = rest.find(|c: char| !handle_char(c)).unwrap_or(rest.len());
        // `@josé` is nobody's handle, and `jos` would be someone else's.
        if rest[end..].starts_with(char::is_alphanumeric) {
            continue;
        }
        let handle = rest[..end].trim_end_matches('.').to_ascii_lowercase();
        if !handle.is_empty() && !handles.contains(&handle) {
            handles.push(handle);
            if handles.len() == MENTIONS_MAX {
                break;
            }
        }
    }
    handles
}

/// The handle being written at `cursor`, a byte offset in `body`: where it stands, from its `@` to
/// its end, and what is written before the cursor, lowercased.
pub fn mention_at(body: &str, cursor: usize) -> Option<(Range<usize>, String)> {
    let (written, rest) = body.split_at_checked(cursor)?;
    let at = written.rfind('@')?;
    let handle = &written[at + 1..];
    if !handle.chars().all(handle_char) || written[..at].chars().next_back().is_some_and(word_char)
    {
        return None;
    }
    let left = rest.find(|c| !handle_char(c)).unwrap_or(rest.len());
    // Dots at the end belong to the sentence.
    let left = rest[..left].trim_end_matches('.').len();
    Some((at..cursor + left, handle.to_ascii_lowercase()))
}

/// The handle that mentions the member with `email`; `None` when no `@handle` can.
pub fn mention_handle(email: &str) -> Option<String> {
    let handle = email.split_once('@')?.0.to_ascii_lowercase();
    (mention_handles(&format!("@{handle}")) == [handle.as_str()]).then_some(handle)
}

fn handle_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests;
