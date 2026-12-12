//! Cycles: optional time boxes in a project. Their dates must not overlap, and the burndown,
//! burnup and velocity formulas (PLAN metrics) live here.
use crate::{Day, DomainError, plan_at};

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

#[cfg(test)]
mod tests;
