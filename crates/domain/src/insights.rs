//! Insights formulas (PLAN metrics): cycle time, throughput, burn vs plan and burn rate. Pure
//! functions over plain values; the server gathers the rows and calls these.
use std::collections::BTreeMap;

use crate::{
    Day, DomainError, ProjectId, Rate, Work,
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
    let at = |day: Day| {
        cumulative
            .iter()
            .take_while(|(d, _)| *d <= day)
            .last()
            .map_or(0, |(_, cost)| *cost)
    };
    let spent = i128::from(at(today)) - i128::from(at(today.plus(-28)));
    i64::try_from((spent + 2).div_euclid(4)).unwrap_or(0)
}

/// A project's start and target dates as typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dates {
    pub start: Option<Day>,
    pub target: Option<Day>,
}

/// `2026-01-05 to 2026-03-31`, `to 2026-03-31` or `clear`; `today` and `tomorrow` work for
/// either day. The target never comes before the start.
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
        Some((start, target)) if start.trim().is_empty() => (None, day(target)?),
        Some((start, target)) => (Some(day(start)?), day(target)?),
        None => return Err(DomainError::InvalidDate),
    };
    if start.is_some_and(|s| s > target) {
        return Err(DomainError::InvalidDate);
    }
    Ok(Dates {
        start,
        target: Some(target),
    })
}

#[cfg(test)]
mod tests;
