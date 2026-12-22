//! Home: which of a person's open issues need them now, and how far each project has come.
use crate::{Day, StatusCategory};

/// Where an open issue shows on Home; each issue shows once, in the first that fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    Overdue,
    DueThisWeek,
    InProgress,
}

/// Sunday of `day`'s week (weeks run Monday to Sunday).
fn week_end(day: Day) -> Day {
    // 1970-01-01, day 0, was a Thursday: Monday is 0 here.
    let weekday = (day.days() + 3).rem_euclid(7);
    day.plus(6 - weekday)
}

/// Monday of `day`'s week.
pub fn week_start(day: Day) -> Day {
    week_end(day).plus(-6)
}

/// The Home section of an issue in `category` due `due`, as of `today`; `None` when it stays
/// off Home.
pub fn section(category: StatusCategory, due: Option<Day>, today: Day) -> Option<Section> {
    if matches!(category, StatusCategory::Done | StatusCategory::Canceled) {
        return None;
    }
    match due {
        Some(due) if due < today => Some(Section::Overdue),
        Some(due) if due <= week_end(today) => Some(Section::DueThisWeek),
        _ => (category == StatusCategory::InProgress).then_some(Section::InProgress),
    }
}

/// What an issue in `category` adds to its project's (done, total): canceled work counts for
/// neither, so dropping scope never looks like progress or like work left.
pub fn progress_step(category: StatusCategory) -> (u32, u32) {
    match category {
        StatusCategory::Canceled => (0, 0),
        StatusCategory::Done => (1, 1),
        StatusCategory::Backlog | StatusCategory::Todo | StatusCategory::InProgress => (0, 1),
    }
}

/// `done` of `total` as a whole percent, rounded down, at most 100; 0 when there is nothing.
pub fn progress_percent(done: u32, total: u32) -> u8 {
    if total == 0 {
        return 0;
    }
    let percent = u64::from(done.min(total)) * 100 / u64::from(total);
    u8::try_from(percent).unwrap_or(100)
}

/// A task's progress (UX-06 D9): its counted sub-issues, `subs` as done and counted, when it has
/// any; else its own status.
pub fn task_percent(subs: (u32, u32), own: Option<StatusCategory>) -> u8 {
    let (done, counted) = if subs.1 > 0 {
        subs
    } else {
        own.map_or((0, 0), progress_step)
    };
    progress_percent(done, counted)
}

/// One person's logged time over a Monday-to-Sunday week.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeekHours {
    /// The week's first day.
    pub monday: Day,
    /// Minutes logged Monday to Sunday.
    pub days: [u32; 7],
    /// Minutes logged over the week, and those billable.
    pub total: u32,
    pub billable: u32,
    /// Today's place in `days`, 0 for Monday.
    pub today: usize,
}

/// Sums `(day, minutes, billable)` entries falling in `today`'s week, by day.
pub fn week_hours(entries: &[(Day, u16, bool)], today: Day) -> WeekHours {
    let monday = week_end(today).plus(-6);
    let mut days = [0_u32; 7];
    let mut billable = 0;
    for &(day, minutes, bill) in entries {
        let Ok(at) = usize::try_from(day.days() - monday.days()) else {
            continue;
        };
        if let Some(slot) = days.get_mut(at) {
            *slot += u32::from(minutes);
            billable += if bill { u32::from(minutes) } else { 0 };
        }
    }
    WeekHours {
        monday,
        days,
        total: days.iter().sum(),
        billable,
        today: usize::try_from(today.days() - monday.days()).unwrap_or(0),
    }
}

/// The week Home measures logged time against: a full-time week, until people set their own.
pub const WEEK_TARGET_MINUTES: u32 = 40 * 60;

/// How many days ahead an open issue counts as due soon (`Dashboard.dc.html` dueSoon).
const SOON_DAYS: i32 = 3;

/// Home's figures over a person's issues: open ones, those due within three days or late,
/// those late.
/// Open counts every issue not done or canceled, dated or not, so it can exceed the focus list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HomeCounts {
    pub open: u32,
    pub soon: u32,
    pub overdue: u32,
}

/// Counts `(category, due)` pairs into Home's figures as of `today`.
pub fn home_counts(mine: &[(StatusCategory, Option<Day>)], today: Day) -> HomeCounts {
    let mut counts = HomeCounts {
        open: 0,
        soon: 0,
        overdue: 0,
    };
    for &(category, due) in mine {
        if matches!(category, StatusCategory::Done | StatusCategory::Canceled) {
            continue;
        }
        counts.open += 1;
        if let Some(due) = due {
            counts.soon += u32::from(due <= today.plus(SOON_DAYS));
            counts.overdue += u32::from(due < today);
        }
    }
    counts
}

/// One row of a week's timesheet: minutes Monday to Sunday, their sum, and those billable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SheetRow<K> {
    pub key: K,
    pub days: [u32; 7],
    pub total: u32,
    pub billable: u32,
}

/// Sums `(key, day, minutes, billable)` entries in the week from `monday` into one row per key,
/// in key order; entries on other weeks are left out.
pub fn timesheet<K: Ord + Copy>(entries: &[(K, Day, u16, bool)], monday: Day) -> Vec<SheetRow<K>> {
    let mut rows = std::collections::BTreeMap::new();
    for &(key, day, minutes, bill) in entries {
        let Some(at) = usize::try_from(day.days() - monday.days())
            .ok()
            .filter(|at| *at < 7)
        else {
            continue;
        };
        let row = rows.entry(key).or_insert(SheetRow {
            key,
            days: [0; 7],
            total: 0,
            billable: 0,
        });
        let minutes = u32::from(minutes);
        if let Some(slot) = row.days.get_mut(at) {
            *slot = slot.saturating_add(minutes);
        }
        row.total = row.total.saturating_add(minutes);
        if bill {
            row.billable = row.billable.saturating_add(minutes);
        }
    }
    rows.into_values().collect()
}

#[cfg(test)]
mod tests;
