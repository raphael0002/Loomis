//! Cycles: optional time boxes in a project. Their dates must not overlap, and the burndown,
//! burnup and velocity formulas (PLAN metrics) live here.
use crate::{Day, DomainError, Priority, StatusCategory, plan_at, week_start};

/// The longest cycle, in days from its first to its last day inclusive.
pub const CYCLE_DAYS_MAX: i32 = 56;
/// Longest cycle name, in characters.
pub const CYCLE_NAME_MAX: usize = 60;
/// Longest cycle goal, in characters.
pub const CYCLE_GOAL_MAX: usize = 200;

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

/// A cycle name: trimmed, up to `CYCLE_NAME_MAX`; an empty one leaves it named by its number.
pub fn cycle_name(raw: &str) -> Result<&str, DomainError> {
    short(raw, CYCLE_NAME_MAX)
}

/// A cycle goal: trimmed, up to `CYCLE_GOAL_MAX`; an empty one is none.
pub fn cycle_goal(raw: &str) -> Result<&str, DomainError> {
    short(raw, CYCLE_GOAL_MAX)
}

fn short(raw: &str, max: usize) -> Result<&str, DomainError> {
    let text = raw.trim();
    if text.chars().count() > max {
        Err(DomainError::NameTooLong)
    } else {
        Ok(text)
    }
}

/// The days a cycle keeps from others. One completed before its last day gives back the rest,
/// from the day it was completed; `None` when that was its first day.
pub fn held_days(starts: Day, ends: Day, completed: Option<Day>) -> Option<(Day, Day)> {
    let last = completed.map_or(ends, |day| ends.min(day.plus(-1)));
    (starts <= last).then_some((starts, last))
}

/// The first day of a sprint planned on `today`: the day after `last`, the last one that another
/// sprint holds, or next Monday when nothing runs or is to come.
pub fn next_sprint_start(last: Option<Day>, today: Day) -> Day {
    last.map(|last| last.plus(1))
        .filter(|next| *next > today)
        .unwrap_or_else(|| week_start(today).plus(7))
}

/// Whether a cycle can be completed on `today`: it has started, and nobody completed it yet.
pub fn can_complete(starts: Day, completed: Option<Day>, today: Day) -> bool {
    completed.is_none() && starts <= today
}

/// Whether completing a cycle moves an issue of `category` on: it is neither done nor canceled.
pub const fn unfinished(category: StatusCategory) -> bool {
    !matches!(category, StatusCategory::Done | StatusCategory::Canceled)
}

/// Where a cycle stands on `today`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CyclePhase {
    Upcoming,
    Current,
    Ended,
}

/// The first day of the cycle that runs on `today`: of those that have begun and nobody completed,
/// given with their first days, the oldest. It runs past its last day, until someone completes it.
pub fn running_since(
    cycles: impl IntoIterator<Item = (Day, Option<Day>)>,
    today: Day,
) -> Option<Day> {
    let open = cycles.into_iter().filter(|(_, done)| done.is_none());
    open.map(|(starts, _)| starts)
        .filter(|starts| *starts <= today)
        .min()
}

/// Where a cycle stands beside the one that is `running` since a day. Cycles share no day, so its
/// first one tells which that is.
pub fn phase(starts: Day, completed: Option<Day>, running: Option<Day>) -> CyclePhase {
    if completed.is_some() {
        CyclePhase::Ended
    } else if running == Some(starts) {
        CyclePhase::Current
    } else {
        CyclePhase::Upcoming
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

/// How many sprints `points` take at `pace` a sprint, the last one counted whole. `None` without
/// a pace.
pub fn sprints_left(points: u32, pace: u32) -> Option<u32> {
    (pace > 0).then(|| points.div_ceil(pace))
}

/// The ideal burndown on `day` in tenths of a point, rounded to nearest: `scope` on the first
/// day falling straight to 0 on the last.
pub fn ideal_tenths(scope: u32, starts: Day, ends: Day, day: Day) -> i64 {
    let (span, gone) = elapsed(starts, ends, day);
    if span == 0 {
        return 0;
    }
    rounded_div(i64::from(scope) * 10 * (span - gone), span)
}

/// How far `left` points stand above the ideal line on `day`, in tenths rounded to nearest;
/// negative when ahead of it.
pub fn behind_tenths(scope: u32, left: u32, starts: Day, ends: Day, day: Day) -> i64 {
    let (span, gone) = elapsed(starts, ends, day);
    if span == 0 {
        return i64::from(left) * 10;
    }
    rounded_div(
        (i64::from(left) * span - i64::from(scope) * (span - gone)) * 10,
        span,
    )
}

/// A sprint's span in days from its first to its last, and how many of them have gone by
/// `day`, at most all.
fn elapsed(starts: Day, ends: Day, day: Day) -> (i64, i64) {
    let span = i64::from((ends.days() - starts.days()).max(0));
    (span, i64::from(day.days() - starts.days()).clamp(0, span))
}

/// `n / d` rounded half away from zero; `d` is positive.
const fn rounded_div(n: i64, d: i64) -> i64 {
    if n >= 0 {
        (n * 2 + d) / (d * 2)
    } else {
        -((-n * 2 + d) / (d * 2))
    }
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
    /// In progress and not in review.
    pub doing: u32,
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
        } else if category == StatusCategory::InProgress {
            self.doing += points;
        }
    }

    /// The points nobody has started.
    pub const fn to_do(&self) -> u32 {
        self.committed - self.done - self.review - self.doing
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

/// How many points `planned` stands above `capacity`, when it does.
pub fn over_capacity(planned: u32, capacity: u32) -> Option<u32> {
    planned.checked_sub(capacity).filter(|over| *over > 0)
}

/// Whether an issue waits in the backlog: top level, still open, and not `planned` into a running or
/// coming sprint. Sub-issues stay with their parents.
pub const fn in_backlog(category: StatusCategory, top_level: bool, planned: bool) -> bool {
    top_level && !planned && unfinished(category)
}

/// The sprint the backlog plans into: the first still to come, else the running one.
pub fn plan_target<T>(cycles: &[T], phase_of: impl Fn(&T) -> CyclePhase) -> Option<&T> {
    cycles
        .iter()
        .find(|cycle| phase_of(cycle) == CyclePhase::Upcoming)
        .or_else(|| {
            cycles
                .iter()
                .find(|cycle| phase_of(cycle) == CyclePhase::Current)
        })
}

/// Where an issue of `priority` stands in the backlog, which is ordered by priority: urgent
/// first, none last.
pub const fn backlog_rank(priority: Priority) -> u8 {
    match priority {
        Priority::Urgent => 0,
        Priority::High => 1,
        Priority::Medium => 2,
        Priority::Low => 3,
        Priority::None => 4,
    }
}

/// The orders a backlog can be read in; the lowest rank comes first, and equal ones stay in the
/// order people put them in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BacklogOrder {
    /// As people arranged it by hand.
    Manual,
    Priority,
    /// Fewest points first; work nobody estimated comes last.
    Smallest,
    Newest,
}

impl BacklogOrder {
    pub fn rank(self, priority: Priority, points: Option<u16>, number: u32) -> u32 {
        match self {
            Self::Manual => 0,
            Self::Priority => u32::from(backlog_rank(priority)),
            Self::Smallest => points.map_or(u32::MAX, u32::from),
            // A task the server has not numbered yet (0) is the newest of all.
            Self::Newest if number == 0 => 0,
            Self::Newest => u32::MAX - number,
        }
    }
}

/// What a backlog and the sprint it plans into hold, item by item and in points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BacklogHealth {
    pub waiting: u32,
    pub waiting_points: u32,
    pub planned: u32,
    pub planned_points: u32,
    /// High and urgent items, planned or not.
    pub high: u32,
    pub unowned: u32,
}

impl BacklogHealth {
    pub fn add(&mut self, priority: Priority, points: Option<u16>, owned: bool, planned: bool) {
        let points = u32::from(points.unwrap_or(0));
        if planned {
            self.planned += 1;
            self.planned_points += points;
        } else {
            self.waiting += 1;
            self.waiting_points += points;
        }
        self.high += u32::from(matches!(priority, Priority::Urgent | Priority::High));
        self.unowned += u32::from(!owned);
    }

    pub const fn items(&self) -> u32 {
        self.waiting + self.planned
    }
}

#[cfg(test)]
mod tests;
