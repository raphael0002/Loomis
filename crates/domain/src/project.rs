//! Project attributes used by rules.

use std::collections::HashSet;

use crate::{Day, DomainError, IssueId, StatusCategory, planning::name, progress_step};

/// Public projects are readable by every workspace member; private ones only by project members.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Visibility {
    Public,
    Private,
}

const KEY_LEN: std::ops::RangeInclusive<usize> = 2..=10;

/// A project key prefixes issue ids ("WEB-12"): 2 to 10 capitals or digits, starting with a
/// capital.
pub fn valid_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    KEY_LEN.contains(&bytes.len())
        && bytes[0].is_ascii_uppercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// A key to prefill from a project name: initials of several words, else the first three
/// characters. `None` when the name has no Latin letter to start with.
pub fn suggest_key(name: &str) -> Option<String> {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let mut key: String = match words.as_slice() {
        [] => return None,
        [word] => word.chars().take(3).collect(),
        words => words.iter().filter_map(|w| w.chars().next()).collect(),
    };
    key.make_ascii_uppercase();
    key.truncate(*KEY_LEN.end());
    if key.len() == 1 {
        key = key.repeat(2);
    }
    valid_key(&key).then_some(key)
}

/// Longest project name, in characters.
pub const PROJECT_NAME_MAX: usize = 100;

/// A project name: trimmed, 1 to 100 characters.
pub fn project_name(raw: &str) -> Result<&str, DomainError> {
    name(raw, PROJECT_NAME_MAX)
}

/// How a project is doing against its dates (UX-06 D8), or as a person set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Health {
    OnTrack,
    AtRisk,
    OffTrack,
}

/// Behind by at most this many percentage points of the schedule is still on track.
const SLACK_POINTS: i64 = 10;

/// Health from the project's dates and its leaf issues: an issue with sub-issues counts through
/// them, so `done` of `leaves` is the finest-grained share of work done. Past the end with open
/// work is off track; otherwise on track while the done share is at most `SLACK_POINTS` behind
/// the share of days gone, at risk when further behind. No dates, no days between them, or no
/// work: no health.
pub fn health(
    start: Option<Day>,
    target: Option<Day>,
    today: Day,
    done: u32,
    leaves: u32,
) -> Option<Health> {
    let (start, target) = (start?, target?);
    let span = i64::from(target.days()) - i64::from(start.days());
    if span <= 0 || leaves == 0 {
        return None;
    }
    let done = done.min(leaves);
    if done == leaves {
        return Some(Health::OnTrack);
    }
    if today.days() > target.days() {
        return Some(Health::OffTrack);
    }
    let gone = (i64::from(today.days()) - i64::from(start.days())).clamp(0, span);
    // Cross-multiplied, so no rounding: done/leaves + slack/100 >= gone/span.
    let ahead = (i64::from(done) * 100 + SLACK_POINTS * i64::from(leaves)) * span;
    let needed = gone * 100 * i64::from(leaves);
    Some(if ahead >= needed {
        Health::OnTrack
    } else {
        Health::AtRisk
    })
}

/// The health a project shows: the one a person `set`, else the one worked out from its dates.
pub fn shown_health(set: Option<Health>, worked_out: Option<Health>) -> Option<Health> {
    set.or(worked_out)
}

/// Done and counted leaf issues: work with no sub-issues of its own, so a parent counts
/// through its sub-issues. Canceled work does not count (`progress_step`).
pub fn leaf_progress(issues: &[(IssueId, Option<IssueId>, StatusCategory)]) -> (u32, u32) {
    let parents: HashSet<IssueId> = issues.iter().filter_map(|(_, parent, _)| *parent).collect();
    issues
        .iter()
        .filter(|(id, _, _)| !parents.contains(id))
        .map(|(_, _, category)| progress_step(*category))
        .fold((0, 0), |(done, total), (d, t)| (done + d, total + t))
}

#[cfg(test)]
mod tests;
