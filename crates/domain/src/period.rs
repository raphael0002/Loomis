//! One week or one month of a project: which of its tasks belong there.
use serde::{Deserialize, Serialize};

use crate::{Day, week_start};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Every {
    Week,
    Month,
}

/// A whole week, Monday to Sunday, or a whole month.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "Sent")]
pub struct Period {
    every: Every,
    first: Day,
}

/// One as an app sends it: any day in it will do.
#[derive(Deserialize)]
struct Sent {
    every: Every,
    first: Day,
}

impl From<Sent> for Period {
    fn from(sent: Sent) -> Self {
        Self::holding(sent.every, sent.first)
    }
}

/// What a task is counted by.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CountBy {
    /// The day it is due; without one its start, and without either the day it was made.
    #[default]
    Due,
    /// Every day from its start to the day it is due.
    Plan,
    Made,
}

/// What a period looks at in a task.
#[derive(Debug, Clone, Copy)]
pub struct Dated {
    pub start: Option<Day>,
    pub due: Option<Day>,
    pub made: Day,
    pub unfinished: bool,
}

fn month_start(day: Day) -> Day {
    let (_, _, date) = day.ymd();
    day.plus(1 - i32::try_from(date).unwrap_or(1))
}

impl Period {
    /// The one that `day` is in.
    pub fn holding(every: Every, day: Day) -> Self {
        let first = match every {
            Every::Week => week_start(day),
            Every::Month => month_start(day),
        };
        Self { every, first }
    }

    pub const fn every(self) -> Every {
        self.every
    }

    pub const fn first(self) -> Day {
        self.first
    }

    pub fn last(self) -> Day {
        self.next().first.plus(-1)
    }

    #[must_use]
    pub fn next(self) -> Self {
        // No month is longer than 31 days, and none shorter than 28.
        let days = match self.every {
            Every::Week => 7,
            Every::Month => 31,
        };
        Self::holding(self.every, self.first.plus(days))
    }

    #[must_use]
    pub fn previous(self) -> Self {
        Self::holding(self.every, self.first.plus(-1))
    }

    pub fn holds(self, day: Day) -> bool {
        (self.first..=self.last()).contains(&day)
    }

    /// Whether `task` belongs here. What is late and not finished stays in sight in the period of
    /// `today`, or nobody would find it again.
    pub fn shows(self, task: &Dated, by: CountBy, today: Day) -> bool {
        let days = match (by, task.start, task.due) {
            (CountBy::Made, ..) | (_, None, None) => return self.holds(task.made),
            (CountBy::Plan, Some(start), Some(due)) => (start.min(due), due),
            (_, _, Some(only)) | (_, Some(only), None) => (only, only),
        };
        let late = task.unfinished && task.due.is_some_and(|due| due < today);
        days.0 <= self.last() && days.1 >= self.first || late && self.holds(today)
    }
}

#[cfg(test)]
mod tests;
