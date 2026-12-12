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

#[cfg(test)]
mod tests;
