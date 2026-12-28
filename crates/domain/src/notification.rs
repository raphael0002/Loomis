//! Who hears about what: the Inbox's rules.
use crate::UserId;

/// Most notifications a client keeps; older ones stay on the server.
pub const INBOX_MAX: usize = 500;
/// Most notifications one write marks read or unread.
pub const READ_BATCH_MAX: usize = 500;
/// Older than this, a notification only waits in the Inbox: no toast after a night offline.
pub const TOAST_WINDOW_MS: i64 = 5 * 60 * 1000;

/// How long a notice waits to be read before an email tells of it.
pub const MAIL_AFTER_MINUTES: i32 = 3;
/// Most notices one email shows; it counts the rest.
pub const MAIL_SHOWS_MAX: usize = 10;
/// Longest piece of a comment or message an email shows, in characters.
pub const MAIL_EXCERPT_MAX: usize = 240;

/// What a person can turn email off for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MailGroup {
    Tasks,
    Chat,
    GitHub,
    Timesheets,
}

/// Who of `people` hears of something: each once, but not who did it, nor those `told` another
/// way.
pub fn hearers(
    people: impl IntoIterator<Item = UserId>,
    actor: Option<UserId>,
    told: &[UserId],
) -> Vec<UserId> {
    let mut hears: Vec<UserId> = (people.into_iter())
        .filter(|user| Some(*user) != actor && !told.contains(user))
        .collect();
    hears.sort_unstable();
    hears.dedup();
    hears
}

/// Who hears of a week handed in: its person's lead when they may decide it, else everyone who may.
pub fn week_hearers(lead: Option<UserId>, deciders: Vec<UserId>) -> Vec<UserId> {
    match lead.filter(|lead| deciders.contains(lead)) {
        Some(lead) => vec![lead],
        None => deciders,
    }
}

/// `text` without what its author hid between two pairs of bars.
fn without_hidden(text: &str) -> String {
    let mut parts = text.split("||");
    let mut shown = parts.next().unwrap_or_default().to_owned();
    while let Some(part) = parts.next() {
        match parts.next() {
            Some(after) => shown.extend(["Hidden text", after]),
            None => shown.extend(["||", part]),
        }
    }
    shown
}

/// The start of a comment or message as an email shows it: one line without its Markdown marks
/// and hidden parts, cut at a word.
pub fn excerpt(text: &str) -> String {
    let bare = (without_hidden(text).lines())
        .map(|line| line.trim_start().trim_start_matches(['#', '>']))
        .collect::<Vec<_>>()
        .join(" ")
        .replace("**", "")
        .replace('`', "");
    let line = bare.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MAIL_EXCERPT_MAX {
        return line;
    }
    let cut: String = line.chars().take(MAIL_EXCERPT_MAX).collect();
    let end = cut.rfind(' ').unwrap_or(cut.len());
    format!("{}…", &cut[..end])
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
