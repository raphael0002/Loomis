//! The People page: what one person's recorded time and tasks say. No score, no order of people
//! by a figure; each figure stands beside the range usual for the team.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Calendar, Day, WIP_LIMIT, insights::week_of, median_between, percentile};

/// How many weeks the page can cover.
pub const PEOPLE_WEEKS: [u16; 2] = [4, 8];

/// Fewer people than this and a range would tell what each of them did.
const USUAL_MIN: usize = 5;
/// Days with a start time before a usual day can be told.
const USUAL_DAYS_MIN: usize = 5;
/// Finished tasks with points and time before a point can be told in minutes.
const POINTS_MIN: usize = 5;
/// Days ahead that work is planned over.
const PLAN_DAYS: i32 = 14;
const DAY_MINUTES: u32 = 24 * 60;

/// First day of the `weeks` weeks ending `today`.
pub fn period_start(today: Day, weeks: u16) -> Day {
    today.plus(1 - 7 * i32::from(weeks))
}

/// Minutes in each of the `weeks` weeks ending `today`, oldest first.
pub fn minutes_by_week(entries: &[(Day, u32)], today: Day, weeks: u16) -> Vec<u32> {
    let mut sums = vec![0_u32; usize::from(weeks)];
    for (day, minutes) in entries {
        if let Some(sum) = week_of(*day, today, weeks).and_then(|week| sums.get_mut(week)) {
            *sum = sum.saturating_add(*minutes);
        }
    }
    sums
}

/// The agreed minutes of `weeks` weeks.
pub fn agreed_minutes(week_minutes: u16, weeks: u16) -> u32 {
    u32::from(week_minutes) * u32::from(weeks)
}

/// The agreed minutes of one working day, by the company's usual week.
pub fn agreed_day(week_minutes: u16, week: &Calendar) -> u32 {
    let days = (0..7).filter(|day| week.works(Day::from_days(*day)));
    let days = u32::try_from(days.count()).unwrap_or(7).max(1);
    u32::from(week_minutes) / days
}

/// `part` as a whole percent of `whole`, half up; it may pass 100. `None` of nothing.
pub fn percent_of(part: u32, whole: u32) -> Option<u32> {
    if whole == 0 {
        return None;
    }
    let (part, whole) = (u64::from(part), u64::from(whole));
    u32::try_from((part * 200 + whole) / (whole * 2)).ok()
}

/// Between which figures the middle half of the team lies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsualRange {
    pub low: u32,
    pub high: u32,
}

/// `None` with too few people for a range that names nobody. `hidden` of the values belong to
/// people the reader may not open: a few of them among known ones would show their very figures.
pub fn usual_range(values: &[u32], hidden: usize) -> Option<UsualRange> {
    if values.len() < USUAL_MIN || (1..USUAL_MIN).contains(&hidden) {
        return None;
    }
    Some(UsualRange {
        low: percentile(values, 25)?,
        high: percentile(values, 75)?,
    })
}

/// A task done, and the hours from its start to then when it was ever started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinishedTask {
    pub completed: Day,
    pub due: Option<Day>,
    pub hours: Option<u32>,
}

/// What a person finished in a period.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinishedWork {
    pub finished: u32,
    /// Those with a due date, and those of them finished by it.
    pub dated: u32,
    pub on_time: u32,
    /// Hours from started to done, the middle task.
    pub hours: Option<u32>,
}

impl FinishedWork {
    /// `None` when nothing finished had a due date.
    pub fn on_time_percent(&self) -> Option<u32> {
        percent_of(self.on_time, self.dated)
    }
}

/// The tasks finished from `from` to `to`, both included.
pub fn finished_work(tasks: &[FinishedTask], from: Day, to: Day) -> FinishedWork {
    let mut work = FinishedWork::default();
    let mut hours = Vec::new();
    for task in tasks.iter().filter(|t| (from..=to).contains(&t.completed)) {
        work.finished += 1;
        if let Some(due) = task.due {
            work.dated += 1;
            work.on_time += u32::from(task.completed <= due);
        }
        hours.extend(task.hours.map(|hours| (task.completed, hours)));
    }
    work.hours = median_between(&hours, from, to);
    work
}

/// Time logged with a start: the day and minute it began, in the workspace's time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stretch {
    pub day: Day,
    /// Minutes after midnight.
    pub start: u16,
    pub minutes: u16,
}

/// Minutes worked in each hour of each weekday, Monday first, in an average week of `weeks`.
pub fn clock_grid(stretches: &[Stretch], weeks: u16) -> [[u16; 24]; 7] {
    let mut sums = [[0_u32; 24]; 7];
    for stretch in stretches {
        let mut at = u32::from(stretch.start);
        let end = at + u32::from(stretch.minutes);
        while at < end {
            let next = ((at / 60 + 1) * 60).min(end);
            let day = stretch
                .day
                .plus(i32::try_from(at / DAY_MINUTES).unwrap_or(0));
            let hour = usize::try_from(at % DAY_MINUTES / 60).unwrap_or(0);
            if let Some(sum) = sums.get_mut(weekday(day)).and_then(|day| day.get_mut(hour)) {
                *sum += next - at;
            }
            at = next;
        }
    }
    let weeks = u32::from(weeks.max(1));
    sums.map(|day| day.map(|sum| u16::try_from((sum + weeks / 2) / weeks).unwrap_or(u16::MAX)))
}

/// Monday is 0.
fn weekday(day: Day) -> usize {
    usize::try_from(day.days() - crate::week_start(day).days()).unwrap_or(0)
}

/// When a person's days usually begin and end, in minutes after midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsualDay {
    pub starts: u16,
    /// Past 24 hours when the day usually ends after midnight.
    pub ends: u16,
    /// How far the start is from the usual one on the middle day.
    pub varies: u16,
}

/// `None` with too few days that have a start time.
pub fn usual_day(stretches: &[Stretch]) -> Option<UsualDay> {
    let mut days: BTreeMap<Day, (u32, u32)> = BTreeMap::new();
    for stretch in stretches {
        let start = u32::from(stretch.start);
        let end = start + u32::from(stretch.minutes);
        let day = days.entry(stretch.day).or_insert((start, end));
        *day = (day.0.min(start), day.1.max(end));
    }
    if days.len() < USUAL_DAYS_MIN {
        return None;
    }
    let (starts, ends): (Vec<u32>, Vec<u32>) = days.into_values().unzip();
    let usual = percentile(&starts, 50)?;
    let away: Vec<u32> = starts.iter().map(|start| start.abs_diff(usual)).collect();
    Some(UsualDay {
        starts: u16::try_from(usual).ok()?,
        ends: u16::try_from(percentile(&ends, 50)?).ok()?,
        varies: u16::try_from(percentile(&away, 50)?).ok()?,
    })
}

/// Minutes logged on the days the company's usual `week` leaves free.
pub fn weekend_minutes(entries: &[(Day, u32)], week: &Calendar) -> u32 {
    entries
        .iter()
        .filter(|(day, _)| !week.works(*day))
        .fold(0, |sum, (_, minutes)| sum.saturating_add(*minutes))
}

/// The middle time a point took, from `(points, minutes)` of finished tasks; `None` while too few
/// have both.
pub fn minutes_per_point(finished: &[(u32, u32)]) -> Option<u32> {
    let each: Vec<u32> = finished
        .iter()
        .filter(|(points, minutes)| *points > 0 && *minutes > 0)
        .map(|(points, minutes)| minutes / points)
        .collect();
    if each.len() < POINTS_MIN {
        return None;
    }
    percentile(&each, 50)
}

/// A task still open, and the minutes of work left in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenTask {
    pub minutes: u32,
    pub start: Option<Day>,
    pub due: Option<Day>,
}

/// A day of the usual week and the minutes planned on it; `None` on a day off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedDay {
    pub day: Day,
    pub minutes: Option<u32>,
}

/// The next two weeks from `today`: each task's work in equal parts over the working days left
/// to its due date. Late work falls on the next working day, and a task without a due date on none.
/// `week` is the company's usual week, `calendar` the same with its days off.
pub fn planned_days(
    tasks: &[OpenTask],
    week: &Calendar,
    calendar: &Calendar,
    today: Day,
) -> Vec<PlannedDay> {
    let mut planned: BTreeMap<Day, u32> = BTreeMap::new();
    for task in tasks {
        let Some(due) = task.due else {
            continue;
        };
        let start = task.start.unwrap_or(today).min(due).max(today);
        // Two years of days at most: past that a day's part is nothing.
        let last = due.max(today).min(today.plus(2 * 366));
        let mut days: Vec<Day> = (start.days()..=last.days())
            .map(Day::from_days)
            .filter(|day| calendar.works(*day))
            .collect();
        if days.is_empty() {
            days.push(calendar.step(start, 0));
        }
        let count = u64::try_from(days.len()).unwrap_or(1);
        let upto = |part: u64| u64::from(task.minutes) * part / count;
        for (part, day) in (0..).zip(days) {
            let minutes = u32::try_from(upto(part + 1) - upto(part)).unwrap_or(u32::MAX);
            let sum = planned.entry(day).or_default();
            *sum = sum.saturating_add(minutes);
        }
    }
    (0..PLAN_DAYS)
        .map(|ahead| today.plus(ahead))
        .filter(|day| week.works(*day))
        .map(|day| PlannedDay {
            day,
            minutes: calendar
                .works(day)
                .then(|| planned.get(&day).copied().unwrap_or(0)),
        })
        .collect()
}

/// How a day's planned work compares with its agreed hours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayLoad {
    Room,
    /// Four fifths of the hours or more.
    Full,
    Over,
}

pub fn day_load(minutes: u32, agreed: u32) -> DayLoad {
    if minutes > agreed {
        DayLoad::Over
    } else if agreed > 0 && u64::from(minutes) * 5 >= u64::from(agreed) * 4 {
        DayLoad::Full
    } else {
        DayLoad::Room
    }
}

/// A fact about someone's load that is better talked over than read off a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Talk {
    /// More than the agreed hours in most of the weeks.
    PastAgreed { weeks: usize },
    /// Coming days with more planned than their hours hold.
    PlannedOver { days: usize },
    /// More tasks in progress than `WIP_LIMIT`.
    ManyAtOnce { tasks: u32 },
}

/// `weeks` are minutes logged by week, `over_days` the coming days planned past their hours and
/// `doing` the tasks in progress.
pub fn worth_a_talk(weeks: &[u32], week_minutes: u16, over_days: usize, doing: u32) -> Vec<Talk> {
    let past = weeks
        .iter()
        .filter(|minutes| **minutes > u32::from(week_minutes))
        .count();
    [
        (past * 2 > weeks.len()).then_some(Talk::PastAgreed { weeks: past }),
        (over_days > 0).then_some(Talk::PlannedOver { days: over_days }),
        usize::try_from(doing)
            .is_ok_and(|doing| doing > WIP_LIMIT)
            .then_some(Talk::ManyAtOnce { tasks: doing }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(test)]
mod tests;
