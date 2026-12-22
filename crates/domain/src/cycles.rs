//! Cycles: optional time boxes in a project. Their dates must not overlap, and the burndown,
//! burnup and velocity formulas (PLAN metrics) live here.
use crate::{Day, DomainError, StatusCategory, plan_at};

/// The longest cycle, in days from its first to its last day inclusive.
pub const CYCLE_DAYS_MAX: i32 = 56;

/// A cycle runs from `starts` to `ends`, both included: at least one day and at most
/// `CYCLE_DAYS_MAX`.
pub fn cycle_dates(starts: Day, ends: Day) -> Result<(), DomainError> {
    if (0..CYCLE_DAYS_MAX).contains(&(ends.days() - starts.days())) {
        Ok(())
    } else {
        Err(DomainError::InvalidDate)
    }
}

/// True when the two cycles, each from its first to its last day, share a day.
pub fn overlaps(a: (Day, Day), b: (Day, Day)) -> bool {
    a.0 <= b.1 && b.0 <= a.1
}

/// Where a cycle stands on `today`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CyclePhase {
    Upcoming,
    Current,
    Ended,
}

pub fn phase(starts: Day, ends: Day, today: Day) -> CyclePhase {
    if today < starts {
        CyclePhase::Upcoming
    } else if today > ends {
        CyclePhase::Ended
    } else {
        CyclePhase::Current
    }
}

/// The ideal burndown: `scope` on the first day, falling straight to 0 on the last.
pub fn ideal_remaining(scope: i64, starts: Day, ends: Day, day: Day) -> i64 {
    scope - plan_at(scope, starts, ends, day)
}

/// Velocity: mean points completed per cycle over the last 3 of `done` (oldest first), in
/// tenths rounded down; `None` before any cycle has ended.
pub fn velocity_tenths(done: &[u32]) -> Option<u32> {
    let last = done.get(done.len().saturating_sub(3)..)?;
    if last.is_empty() {
        return None;
    }
    let total: u64 = last.iter().map(|points| u64::from(*points)).sum();
    let cycles = u64::try_from(last.len()).ok()?;
    u32::try_from(total * 10 / cycles).ok()
}

/// A sprint's points by where its issues stand (`Sprints.dc.html` stats and team load). Canceled
/// issues count for nothing, so dropping scope never looks like progress or like work left.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SprintPoints {
    pub tasks: u32,
    pub committed: u32,
    pub done: u32,
    pub review_tasks: u32,
    pub review: u32,
}

impl SprintPoints {
    /// Counts one issue: its status category, whether that status is the review one, and its
    /// estimate (none counts as a task of 0 points).
    pub fn add(&mut self, category: StatusCategory, review: bool, estimate: Option<u16>) {
        if category == StatusCategory::Canceled {
            return;
        }
        let points = u32::from(estimate.unwrap_or(0));
        self.tasks += 1;
        self.committed += points;
        if category == StatusCategory::Done {
            self.done += points;
        } else if review {
            self.review_tasks += 1;
            self.review += points;
        }
    }
}

/// `part` of `whole` as a whole percent, rounded to nearest, at most 100; 0 when `whole` is 0.
pub fn rounded_percent(part: u32, whole: u32) -> u8 {
    if whole == 0 {
        return 0;
    }
    let percent = (u64::from(part.min(whole)) * 200 + u64::from(whole)) / (u64::from(whole) * 2);
    u8::try_from(percent).unwrap_or(100)
}

/// Which day of the sprint `today` is, from 1 on its first day (0 before it starts, its length
/// after it ends), and its length in days.
pub fn sprint_day(starts: Day, ends: Day, today: Day) -> (i32, i32) {
    let length = ends.days() - starts.days() + 1;
    (
        (today.days() - starts.days() + 1).min(length).max(0),
        length,
    )
}

#[cfg(test)]
mod tests;
