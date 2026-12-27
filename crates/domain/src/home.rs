//! Home: which of a person's open issues need them now, and how far each project has come.
use crate::{Calendar, Day, Health, StatusCategory};

/// Home's My focus tabs (`Dashboard.dc.html:177-180`): what is due by today, within a week, or
/// already late.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusRange {
    Today,
    #[default]
    Week,
    Overdue,
}

impl FocusRange {
    /// Whether an issue due `due` shows under this tab as of `today`; undated ones never do.
    pub fn holds(self, due: Option<Day>, today: Day) -> bool {
        due.is_some_and(|due| match self {
            Self::Today => due <= today,
            Self::Week => due <= today.plus(7),
            Self::Overdue => due < today,
        })
    }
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

/// Unfinished work never shows more than this on a Timeline.
const NEARLY_DONE: u8 = 95;

/// How full a task's bar on a Timeline is: all of it only once the task is done.
pub fn bar_percent(done: bool, percent: u8) -> u8 {
    if done { 100 } else { percent.min(NEARLY_DONE) }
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

/// A full working day, a fifth of the week's target.
pub const DAY_TARGET_MINUTES: u32 = WEEK_TARGET_MINUTES / 5;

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

/// Where My tasks puts an open task by its due date (`MyTasks.dc.html:300`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DueGroup {
    Overdue,
    Today,
    /// In one to seven days.
    Week,
    Later,
    Undated,
}

impl DueGroup {
    /// Soonest first.
    pub const ALL: [Self; 5] = [
        Self::Overdue,
        Self::Today,
        Self::Week,
        Self::Later,
        Self::Undated,
    ];

    pub fn of(due: Option<Day>, today: Day) -> Self {
        match due {
            None => Self::Undated,
            Some(due) if due < today => Self::Overdue,
            Some(due) if due == today => Self::Today,
            Some(due) if due <= today.plus(7) => Self::Week,
            Some(_) => Self::Later,
        }
    }

    /// The due date a task gets by joining the group; nothing is made overdue on purpose, so
    /// Overdue gives none.
    pub fn date(self, today: Day) -> Option<Day> {
        match self {
            Self::Overdue | Self::Undated => None,
            Self::Today => Some(today),
            Self::Week => Some(today.plus(7)),
            Self::Later => Some(today.plus(12)),
        }
    }
}

/// A person's open tasks as My tasks sums them up (`MyTasks.dc.html:306-310`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Workload {
    pub open: u32,
    pub overdue: u32,
    pub today: u32,
    /// Due in one to seven days, and their points.
    pub week: u32,
    pub week_points: u32,
    /// Points in progress, in review, and in all.
    pub doing: u32,
    pub review: u32,
    pub points: u32,
}

impl Workload {
    /// Counts one task: its category, whether its status is the review one, its due date and its
    /// estimate. Done and canceled ones add nothing.
    pub fn add(
        &mut self,
        category: StatusCategory,
        review: bool,
        due: Option<Day>,
        estimate: Option<u16>,
        today: Day,
    ) {
        if matches!(category, StatusCategory::Done | StatusCategory::Canceled) {
            return;
        }
        let points = u32::from(estimate.unwrap_or(0));
        self.open += 1;
        self.points += points;
        if review {
            self.review += points;
        } else if category == StatusCategory::InProgress {
            self.doing += points;
        }
        match DueGroup::of(due, today) {
            DueGroup::Overdue => self.overdue += 1,
            DueGroup::Today => self.today += 1,
            DueGroup::Week => {
                self.week += 1;
                self.week_points += points;
            }
            DueGroup::Later | DueGroup::Undated => {}
        }
    }
}

/// How far My tasks' plan looks, today included.
const PLAN_DAYS: i32 = 14;

/// The days of a person's next two weeks (`MyTasks.dc.html:71600`): today, the working days after
/// it, and a day off only when one of `dues` falls on it.
pub fn plan_days(today: Day, calendar: &Calendar, dues: &[Day]) -> Vec<Day> {
    (0..PLAN_DAYS)
        .map(|ahead| today.plus(ahead))
        .filter(|day| *day == today || calendar.works(*day) || dues.contains(day))
        .collect()
}

/// Whether a task with `due` stands under `day` of the plan: today's holds what is late too.
pub fn planned_on(due: Option<Day>, day: Day, today: Day) -> bool {
    due.is_some_and(|due| due == day || (day == today && due < today))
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

/// The pill on a Home project row (`Dashboard.dc.html:116-121`): past its budget first, else the
/// project's health from its dates (UX-06 D8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    OnTrack,
    AtRisk,
    OffTrack,
    OverBudget,
}

/// A project's standing from its health and the share of its budget used; `None` when it has
/// no dates and is within budget, or has neither.
pub fn standing(health: Option<Health>, budget_percent: Option<u32>) -> Option<Standing> {
    if budget_percent.is_some_and(|percent| percent > 100) {
        return Some(Standing::OverBudget);
    }
    health.map(|health| match health {
        Health::OnTrack => Standing::OnTrack,
        Health::AtRisk => Standing::AtRisk,
        Health::OffTrack => Standing::OffTrack,
    })
}

/// Of milestone targets in plan order, the earliest due today or later; the first in plan order
/// on a tie. Undated and past milestones are never next.
pub fn next_milestone(targets: &[Option<Day>], today: Day) -> Option<usize> {
    targets
        .iter()
        .enumerate()
        .filter_map(|(at, target)| target.filter(|day| *day >= today).map(|day| (day, at)))
        .min()
        .map(|(_, at)| at)
}

#[cfg(test)]
mod tests;
