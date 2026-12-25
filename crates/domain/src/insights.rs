//! Insights formulas (PLAN metrics): cycle time, throughput, burn vs plan and burn rate. Pure
//! functions over plain values; the server gathers the rows and calls these.
use std::collections::BTreeMap;

use crate::{
    Day, DomainError, ProjectId, Rate, StatusCategory, Work,
    money::{minute_units, round_units},
};

/// The `p`th percentile (1–100) of `values` by nearest rank; `None` when there are none.
pub fn percentile(values: &[u32], p: u8) -> Option<u32> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let rank = (usize::from(p.clamp(1, 100)) * sorted.len()).div_ceil(100);
    sorted.get(rank.saturating_sub(1)).copied()
}

const HOUR_MS: i64 = 3_600_000;

/// Hours (half up) from the first start to completion, both in ms since 1970; `None` for work
/// never started or not finished. Never negative.
pub fn cycle_hours(started_ms: Option<i64>, completed_ms: Option<i64>) -> Option<u32> {
    let span = completed_ms?.saturating_sub(started_ms?).max(0);
    u32::try_from(span.saturating_add(HOUR_MS / 2) / HOUR_MS).ok()
}

/// Mean completions a week over `throughput`, in tenths, rounded down; 0 with no weeks.
pub fn weekly_mean_tenths(throughput: &[u32]) -> u32 {
    let weeks = u64::try_from(throughput.len()).unwrap_or(u64::MAX).max(1);
    let finished: u64 = throughput.iter().map(|w| u64::from(*w)).sum();
    u32::try_from(finished * 10 / weeks).unwrap_or(u32::MAX)
}

/// Completions per week for the `weeks` weeks ending `today`, oldest first.
pub fn weekly_throughput(done: &[Day], today: Day, weeks: u16) -> Vec<u32> {
    let first = today.plus(1 - 7 * i32::from(weeks));
    let mut counts = vec![0_u32; usize::from(weeks)];
    for day in done.iter().filter(|d| **d >= first && **d <= today) {
        let week = usize::try_from((day.days() - first.days()) / 7).unwrap_or(0);
        if let Some(count) = counts.get_mut(week) {
            *count += 1;
        }
    }
    counts
}

/// How many of `days` fall on each day from `first` to `last`.
pub fn daily_counts(days: &[Day], first: Day, last: Day) -> Vec<u32> {
    let length = usize::try_from(last.days() - first.days() + 1).unwrap_or(0);
    let mut counts = vec![0_u32; length];
    for day in days {
        let at = usize::try_from(day.days() - first.days()).ok();
        if let Some(count) = at.and_then(|at| counts.get_mut(at)) {
            *count += 1;
        }
    }
    counts
}

/// How dark a day with `n` on it is: 0 for none, then a step for every two, up to 4.
pub fn heat_level(n: u32) -> usize {
    usize::try_from(n.div_ceil(2).min(4)).unwrap_or(4)
}

/// The straight plan from 0 at `start` to `budget` at `target`, read at `day`; flat outside.
pub fn plan_at(budget: i64, start: Day, target: Day, day: Day) -> i64 {
    let length = i128::from(target.days() - start.days()).max(0);
    if length == 0 {
        return if day >= start { budget } else { 0 };
    }
    let elapsed = i128::from(day.days() - start.days()).clamp(0, length);
    i64::try_from(i128::from(budget) * elapsed / length).unwrap_or(budget)
}

/// Cost to date by day, for each day with time on `project`: running totals of the priced
/// minutes, each rounded half up once, so the last equals `labor_cost`.
pub fn cumulative_cost(project: ProjectId, entries: &[Work], rates: &[Rate]) -> Vec<(Day, i64)> {
    let mut by_day: BTreeMap<Day, i128> = BTreeMap::new();
    for entry in entries {
        let units = minute_units(project, entry, rates).unwrap_or(0);
        let total = by_day.entry(entry.day).or_default();
        *total = total.saturating_add(units);
    }
    let mut running = 0_i128;
    by_day
        .into_iter()
        .map(|(day, units)| {
            running = running.saturating_add(units);
            (day, round_units(running))
        })
        .collect()
}

/// Cost over the last 28 days to `today`, per week (half up), from running totals by day.
pub fn burn_rate(cumulative: &[(Day, i64)], today: Day) -> i64 {
    let spent =
        i128::from(total_at(cumulative, today)) - i128::from(total_at(cumulative, today.plus(-28)));
    i64::try_from((spent + 2).div_euclid(4)).unwrap_or(0)
}

/// A running total as it stood at the end of `day`.
fn total_at(cumulative: &[(Day, i64)], day: Day) -> i64 {
    cumulative
        .iter()
        .take_while(|(d, _)| *d <= day)
        .last()
        .map_or(0, |(_, total)| *total)
}

/// A running total at the end of each of the `weeks` weeks ending `today`, oldest first.
pub fn weekly_totals(cumulative: &[(Day, i64)], today: Day, weeks: u16) -> Vec<i64> {
    (0..i32::from(weeks))
        .rev()
        .map(|ago| total_at(cumulative, today.plus(-7 * ago)))
        .collect()
}

/// What each of the `weeks` weeks ending `today` added to a running total, oldest first.
pub fn weekly_gains(cumulative: &[(Day, i64)], today: Day, weeks: u16) -> Vec<i64> {
    weekly_totals(cumulative, today, weeks.saturating_add(1))
        .windows(2)
        .map(|pair| pair[1].saturating_sub(pair[0]))
        .collect()
}

/// What the amounts of each of the `weeks` weeks ending `today` add up to, oldest first.
pub fn weekly_sums(amounts: &[(Day, u32)], today: Day, weeks: u16) -> Vec<u32> {
    let mut sums = vec![0_u32; usize::from(weeks)];
    for (day, amount) in amounts {
        if let Some(sum) = week_of(*day, today, weeks).and_then(|week| sums.get_mut(week)) {
            *sum = sum.saturating_add(*amount);
        }
    }
    sums
}

/// How long a budget lasts at the pace of late.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lasts {
    /// Nothing is left of it.
    UsedUp,
    /// The day its last unit goes.
    Until(Day),
    /// Nothing went lately, or so little that the budget outlasts ten years.
    Open,
}

/// The day `spent` reaches `budget` when `weekly` more goes each week from `today` on.
pub fn lasts_until(budget: i64, spent: i64, weekly: i64, today: Day) -> Lasts {
    let left = i128::from(budget) - i128::from(spent);
    if left <= 0 {
        return Lasts::UsedUp;
    }
    if weekly <= 0 {
        return Lasts::Open;
    }
    let weekly = i128::from(weekly);
    let days = (left * 14 + weekly) / (weekly * 2);
    match i32::try_from(days) {
        Ok(days) if days <= 3650 => Lasts::Until(today.plus(days)),
        _ => Lasts::Open,
    }
}

/// The top of a chart's axis: four even, round steps that hold `most` with a little air over it.
pub fn axis_top(most: u64) -> u64 {
    /// The round steps from 1 to 10, in tenths.
    const STEPS: [u128; 10] = [10, 15, 20, 25, 30, 40, 50, 60, 80, 100];
    let room = (u128::from(most.max(1)) * 27).div_ceil(100);
    let mut unit = 1;
    loop {
        let step = STEPS
            .iter()
            .map(|step| step * unit)
            // Half a task is no step.
            .find(|step| step % 10 == 0 && step / 10 >= room);
        if let Some(step) = step {
            return u64::try_from(step / 10 * 4).unwrap_or(u64::MAX);
        }
        unit *= 10;
    }
}

/// A project's start and target dates as typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dates {
    pub start: Option<Day>,
    pub target: Option<Day>,
}

/// `2026-01-05 to 2026-03-31`, `to 2026-03-31`, `2026-01-05 to` or `clear`; `today` and
/// `tomorrow` work for either day. The target never comes before the start.
pub fn parse_dates(text: &str, today: Day) -> Result<Dates, DomainError> {
    let text = text.trim().to_ascii_lowercase();
    if text == "clear" {
        return Ok(Dates {
            start: None,
            target: None,
        });
    }
    let day = |word: &str| match word.trim() {
        "today" => Ok(today),
        "tomorrow" => Ok(today.plus(1)),
        other => other.parse::<Day>().map_err(|_| DomainError::InvalidDate),
    };
    let padded = format!(" {text} ");
    let (start, target) = match padded.split_once(" to ") {
        Some((start, target)) if start.trim().is_empty() => (None, Some(day(target)?)),
        Some((start, target)) if target.trim().is_empty() => (Some(day(start)?), None),
        Some((start, target)) => (Some(day(start)?), Some(day(target)?)),
        None => return Err(DomainError::InvalidDate),
    };
    if start
        .zip(target)
        .is_some_and(|(start, target)| start > target)
    {
        return Err(DomainError::InvalidDate);
    }
    Ok(Dates { start, target })
}

/// Hours as days, in tenths, half up: 70 hours is 29 (2.9 days).
pub fn days_tenths(hours: u32) -> u32 {
    u32::try_from((u64::from(hours) * 10 + 12) / 24).unwrap_or(u32::MAX)
}

/// Which of the `weeks` weeks ending `today` holds `day`, oldest first; `None` outside them.
pub(crate) fn week_of(day: Day, today: Day, weeks: u16) -> Option<usize> {
    let first = today.plus(1 - 7 * i32::from(weeks));
    if day < first || day > today {
        return None;
    }
    usize::try_from((day.days() - first.days()) / 7).ok()
}

/// The median hours of the tasks finished in each of the `weeks` weeks ending `today`, oldest
/// first; `None` for a week with none.
pub fn weekly_medians(points: &[(Day, u32)], today: Day, weeks: u16) -> Vec<Option<u32>> {
    let mut hours = vec![Vec::new(); usize::from(weeks)];
    for (day, h) in points {
        if let Some(bucket) = week_of(*day, today, weeks).and_then(|w| hours.get_mut(w)) {
            bucket.push(*h);
        }
    }
    hours.iter().map(|h| percentile(h, 50)).collect()
}

/// The median hours of the tasks finished from `from` to `to`, both included. A median of a
/// span comes from its tasks, never from averaging weekly medians.
pub fn median_between(points: &[(Day, u32)], from: Day, to: Day) -> Option<u32> {
    let hours: Vec<u32> = points
        .iter()
        .filter(|(day, _)| *day >= from && *day <= to)
        .map(|(_, h)| *h)
        .collect();
    percentile(&hours, 50)
}

/// Each of the `weeks` weeks ending `today`, read at its last day: the latest sample on or
/// before it. `None` before the first sample.
pub fn weekly_samples(samples: &[(Day, u32)], today: Day, weeks: u16) -> Vec<Option<u32>> {
    (0..i32::from(weeks))
        .map(|w| {
            let end = today.plus(-7 * (i32::from(weeks) - 1 - w));
            samples
                .iter()
                .take_while(|(day, _)| *day <= end)
                .last()
                .map(|(_, n)| *n)
        })
        .collect()
}

/// How a figure moved against an earlier one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    /// The difference as a whole percent of the earlier figure, half up.
    pub percent: u32,
    pub up: bool,
}

/// `now` against `before`; `None` when there was nothing before to compare with.
pub fn change(before: u64, now: u64) -> Option<Change> {
    if before == 0 {
        return None;
    }
    let diff = u128::from(now.abs_diff(before));
    let percent = (diff * 200 + u128::from(before)) / (u128::from(before) * 2);
    Some(Change {
        percent: u32::try_from(percent).unwrap_or(u32::MAX),
        up: now > before,
    })
}

/// Tasks not finished yet (backlog, to do or started) at the end of each of the `weeks` weeks
/// ending `today`. `None` before the first count.
pub fn weekly_open(flow: &[(Day, [u32; 5])], today: Day, weeks: u16) -> Vec<Option<u32>> {
    let open: Vec<(Day, u32)> = flow
        .iter()
        .map(|(day, counts)| (*day, counts[..3].iter().sum()))
        .collect();
    weekly_samples(&open, today, weeks)
}

/// Tasks by status for each of the `weeks` weeks ending `today`, each read at its last day:
/// finished since the first of those weeks, in progress or review, and to do (backlog and to
/// do; canceled left out). `flow` holds daily counts in `StatusCategory` order; `throughput`
/// the weekly completions, its last week ending `today`.
pub fn weekly_flow(
    flow: &[(Day, [u32; 5])],
    throughput: &[u32],
    today: Day,
    weeks: u16,
) -> Vec<[u32; 3]> {
    let read = |at: usize| -> Vec<Option<u32>> {
        let samples: Vec<(Day, u32)> = flow.iter().map(|(d, c)| (*d, c[at])).collect();
        weekly_samples(&samples, today, weeks)
    };
    let (backlog, todo, started) = (read(0), read(1), read(2));
    let shown = usize::from(weeks);
    let recent = &throughput[throughput.len().saturating_sub(shown)..];
    let missing = shown - recent.len();
    let mut finished = 0;
    (0..shown)
        .map(|w| {
            finished += w
                .checked_sub(missing)
                .and_then(|at| recent.get(at))
                .copied()
                .unwrap_or(0);
            let at = |v: &[Option<u32>]| v.get(w).copied().flatten().unwrap_or(0);
            [finished, at(&started), at(&backlog) + at(&todo)]
        })
        .collect()
}

/// The most work one person should have in progress at once.
pub const WIP_LIMIT: usize = 3;

/// Time tasks spent in one status of `project`: `issues` of them, `minutes` in all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StageTime {
    pub project: ProjectId,
    pub category: StatusCategory,
    /// In progress, and waiting for a review.
    pub review: bool,
    pub minutes: u64,
    pub issues: u32,
}

/// The smallest change of pace worth telling, in percent.
const NOTABLE: u32 = 10;

/// Whether a change of pace is big enough to point at.
pub const fn stands_out(change: Change) -> bool {
    change.percent >= NOTABLE
}

/// Whether reviews take more of the time from start to done than the work does; `working` is the
/// work's percent of it.
pub const fn review_is_slowest(working: u32) -> bool {
    working < 50
}

/// Of the time in progress and in review, the percent (half up) spent in progress; and the hours
/// (half up) a task waited before work started. Each is `None` when no time was spent there.
///
/// A task that waited in two statuses counts once: the wait is shared among as many tasks as
/// the busiest of those statuses had, added up over the projects.
pub fn stage_shares(spent: &[StageTime]) -> (Option<u32>, Option<u32>) {
    let started = |review: bool| -> u64 {
        spent
            .iter()
            .filter(|s| s.category == StatusCategory::InProgress && s.review == review)
            .map(|s| s.minutes)
            .sum()
    };
    let (doing, review) = (started(false), started(true));
    let all = doing + review;
    let working = (all > 0).then(|| u32::try_from((doing * 200 + all) / (2 * all)).unwrap_or(100));
    let mut minutes = 0;
    let mut waited: BTreeMap<ProjectId, u64> = BTreeMap::new();
    for stage in spent {
        if matches!(
            stage.category,
            StatusCategory::Backlog | StatusCategory::Todo
        ) {
            minutes += stage.minutes;
            let busiest = waited.entry(stage.project).or_default();
            *busiest = u64::from(stage.issues).max(*busiest);
        }
    }
    let tasks: u64 = waited.values().sum();
    let waiting = (minutes > 0 && tasks > 0)
        .then(|| u32::try_from((minutes + 30 * tasks) / (60 * tasks)).unwrap_or(u32::MAX));
    (working, waiting)
}

#[cfg(test)]
mod tests;
