//! Labels, milestones, sub-issues, estimates and attachments: the rules every writer checks.
use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::{Day, DomainError, IssueId};

pub const LABEL_NAME_MAX: usize = 40;
pub const MILESTONE_NAME_MAX: usize = 80;
pub const LABELS_PER_ISSUE_MAX: usize = 20;
/// Story points; anything bigger is a typo or an epic that should be split.
pub const ESTIMATE_MAX: u16 = 1000;
pub const ATTACHMENT_MAX_BYTES: usize = 25 * 1024 * 1024;
pub const ATTACHMENT_NAME_MAX: usize = 200;
/// How long a signed download link works.
pub const ATTACHMENT_LINK_SECS: i64 = 5 * 60;

/// A label name: trimmed, 1–40 characters.
pub fn label_name(raw: &str) -> Result<&str, DomainError> {
    name(raw, LABEL_NAME_MAX)
}

/// A milestone name: trimmed, 1–80 characters.
pub fn milestone_name(raw: &str) -> Result<&str, DomainError> {
    name(raw, MILESTONE_NAME_MAX)
}

/// Longest description of a milestone, in characters.
const MILESTONE_ABOUT_MAX: usize = 280;

/// What a milestone stands for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MilestoneKind {
    /// A point the project should reach.
    #[default]
    Goal,
    /// A version that ships on a day.
    Release,
}

/// A milestone's description: trimmed, on one line, at most 280 characters; empty for none.
pub fn milestone_about(raw: &str) -> Result<String, DomainError> {
    let line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > MILESTONE_ABOUT_MAX {
        return Err(DomainError::NameTooLong);
    }
    Ok(line)
}

/// Where a milestone or release stands, in the order its page lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Reach {
    /// Its day has passed with work left.
    Late,
    Upcoming,
    /// Nobody gave it a day yet.
    Undated,
    /// Everything in it is done, or it went out.
    Reached,
}

/// Where a milestone stands with `done` of `total` tasks finished. A release is reached once it
/// went out, not when its tasks are done; one that is ready still has to ship.
pub fn milestone_reach(
    kind: MilestoneKind,
    (target, released): (Option<Day>, Option<Day>),
    (done, total): (u32, u32),
    today: Day,
) -> Reach {
    let reached = match kind {
        MilestoneKind::Goal => total > 0 && done >= total,
        MilestoneKind::Release => released.is_some(),
    };
    match target {
        _ if reached => Reach::Reached,
        None => Reach::Undated,
        Some(day) if day < today => Reach::Late,
        Some(_) => Reach::Upcoming,
    }
}

/// Longest name of a company day off, in characters.
const DAY_OFF_NAME_MAX: usize = 60;

/// A company day off's name: trimmed, 1–60 characters.
pub fn day_off_name(raw: &str) -> Result<&str, DomainError> {
    name(raw, DAY_OFF_NAME_MAX)
}

/// A working week, Monday first, with at least one working day of 1 to 24 hours.
pub fn check_work_week(week: [bool; 7], day_minutes: u16) -> Result<(), DomainError> {
    if week.contains(&true) && (60..=24 * 60).contains(&day_minutes) {
        Ok(())
    } else {
        Err(DomainError::InvalidWeek)
    }
}

/// Longest template name, in characters.
pub const TEMPLATE_NAME_MAX: usize = 60;

/// A template name: trimmed, 1–60 characters.
pub fn template_name(raw: &str) -> Result<&str, DomainError> {
    name(raw, TEMPLATE_NAME_MAX)
}

/// Longest gap between two occurrences of a recurring issue, in days.
pub const RECURRENCE_EVERY_MAX: u32 = 365;
/// Most issues one recurrence may make in one nightly run.
pub const RECURRENCE_PER_RUN_MAX: u32 = 100;

/// How many occurrences of a recurrence are due by `today` starting at `next`, and the first day
/// after them: at most [`RECURRENCE_PER_RUN_MAX`] in one run, the rest next run.
pub fn recurrence_due(next: Day, today: Day, every: u32) -> (u32, Day) {
    let every = every.clamp(1, RECURRENCE_EVERY_MAX);
    let span = i64::from(today.days()) - i64::from(next.days());
    if span < 0 {
        return (0, next);
    }
    let total = u64::try_from(span / i64::from(every) + 1).unwrap_or(u64::MAX);
    let made = u32::try_from(total.min(u64::from(RECURRENCE_PER_RUN_MAX)))
        .unwrap_or(RECURRENCE_PER_RUN_MAX);
    let step = i32::try_from(i64::from(made) * i64::from(every)).unwrap_or(i32::MAX);
    (made, next.plus(step))
}

pub(crate) fn name(raw: &str, max: usize) -> Result<&str, DomainError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(DomainError::EmptyName);
    }
    if name.chars().count() > max {
        return Err(DomainError::NameTooLong);
    }
    Ok(name)
}

/// `#RRGGBB`.
pub fn label_color(raw: &str) -> Result<&str, DomainError> {
    let hex = raw.strip_prefix('#').ok_or(DomainError::InvalidColor)?;
    if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(raw)
    } else {
        Err(DomainError::InvalidColor)
    }
}

/// An issue's labels: at most 20, each once, in a stable order.
pub fn issue_labels<T: Ord + Copy + std::hash::Hash>(labels: &[T]) -> Result<Vec<T>, DomainError> {
    let mut unique: Vec<T> = labels
        .iter()
        .copied()
        .collect::<HashSet<T>>()
        .into_iter()
        .collect();
    if unique.len() > LABELS_PER_ISSUE_MAX {
        return Err(DomainError::TooManyLabels);
    }
    unique.sort_unstable();
    Ok(unique)
}

pub fn estimate(points: u16) -> Result<u16, DomainError> {
    if points > ESTIMATE_MAX {
        Err(DomainError::EstimateTooLarge)
    } else {
        Ok(points)
    }
}

/// True when making `parent` the parent of `issue` would close a loop: `parent` is `issue` or
/// one of its descendants. `parent_of` gives each issue's current parent.
pub fn creates_cycle(
    issue: IssueId,
    parent: IssueId,
    parent_of: impl Fn(IssueId) -> Option<IssueId>,
) -> bool {
    let mut seen = HashSet::new();
    let mut at = Some(parent);
    while let Some(current) = at {
        // A loop already stored (it never should be) also counts.
        if current == issue || !seen.insert(current) {
            return true;
        }
        at = parent_of(current);
    }
    false
}

/// A file name safe to store and to send back in `Content-Disposition`: no path, no control
/// characters or quotes, at most 200 characters; empty becomes "file".
pub fn attachment_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let clean: String = base
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '"' | ';'))
        .take(ATTACHMENT_NAME_MAX)
        .collect();
    let clean = clean.trim();
    if clean.is_empty() || clean.chars().all(|c| c == '.') {
        "file".to_owned()
    } else {
        clean.to_owned()
    }
}

/// A stored media type: `type/subtype` from the upload, parameters dropped; anything else is
/// `application/octet-stream`.
pub fn attachment_mime(raw: Option<&str>) -> String {
    const FALLBACK: &str = "application/octet-stream";
    let Some(essence) = raw.and_then(|raw| raw.split(';').next()).map(str::trim) else {
        return FALLBACK.to_owned();
    };
    let token = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
    };
    match essence.split_once('/') {
        Some((kind, sub)) if essence.len() <= 100 && token(kind) && token(sub) => {
            essence.to_ascii_lowercase()
        }
        _ => FALLBACK.to_owned(),
    }
}

#[cfg(test)]
mod tests;
