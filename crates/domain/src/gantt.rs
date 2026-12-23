//! Timeline maths: a bar's span from an issue's dates, zoom columns, moving and resizing a bar,
//! and the advisory check between a blocker and the issue it blocks.
use std::{collections::HashSet, hash::Hash};

use crate::Day;

/// A bar's first and last day, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: Day,
    pub end: Day,
}

impl Span {
    /// From an issue's start and due: one takes the other when it is missing; neither: one day
    /// on `today`. Dates stored the wrong way round are shown in order.
    pub fn from(start: Option<Day>, due: Option<Day>, today: Day) -> Self {
        let (start, end) = match (start, due) {
            (Some(start), Some(due)) => (start.min(due), start.max(due)),
            (Some(day), None) | (None, Some(day)) => (day, day),
            (None, None) => (today, today),
        };
        Self { start, end }
    }

    /// Days covered, both ends counted.
    pub fn days(self) -> u32 {
        u32::try_from(self.end.days() - self.start.days() + 1).unwrap_or(0)
    }

    pub fn contains(self, day: Day) -> bool {
        self.start <= day && day <= self.end
    }

    /// Both ends shifted by `days`, keeping the length.
    #[must_use]
    pub fn moved(self, days: i32) -> Self {
        Self {
            start: self.start.plus(days),
            end: self.end.plus(days),
        }
    }

    /// One end moved by `days`; never past the other, so a bar never inverts.
    #[must_use]
    pub fn resized(self, edge: Edge, days: i32) -> Self {
        match edge {
            Edge::Start => Self {
                start: self.start.plus(days).min(self.end),
                end: self.end,
            },
            Edge::End => Self {
                start: self.start,
                end: self.end.plus(days).max(self.start),
            },
        }
    }
}

/// Which end of a bar is dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Start,
    End,
}

/// How wide one timeline column is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scale {
    #[default]
    Day,
    Week,
    Month,
    Quarter,
}

impl Scale {
    /// Days in one column. Months and quarters are their average length: the header names the
    /// real date of each column.
    pub fn days(self) -> i32 {
        match self {
            Self::Day => 1,
            Self::Week => 7,
            Self::Month => 30,
            Self::Quarter => 91,
        }
    }

    /// The column `day` falls in, counted from `origin` (column 0 starts there).
    pub fn column(self, origin: Day, day: Day) -> i32 {
        (day.days() - origin.days()).div_euclid(self.days())
    }

    /// The first day of a column.
    pub fn column_start(self, origin: Day, column: i32) -> Day {
        origin.plus(column.saturating_mul(self.days()))
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Day => "Day",
            Self::Week => "Week",
            Self::Month => "Month",
            Self::Quarter => "Quarter",
        }
    }

    /// The next zoom in, or out; the same at either end.
    #[must_use]
    pub fn zoomed(self, step: isize) -> Self {
        let all = [Self::Day, Self::Week, Self::Month, Self::Quarter];
        let at = all.iter().position(|scale| *scale == self).unwrap_or(0);
        let next = at
            .cast_signed()
            .saturating_add(step)
            .clamp(0, all.len().cast_signed() - 1);
        all.get(next.cast_unsigned()).copied().unwrap_or(self)
    }
}

/// A successor that starts before its blocker ends breaks finish-to-start. Advisory only: the
/// plan shows it, nothing refuses it.
pub fn violated(blocker: Span, successor: Span) -> bool {
    // The blocker's last day is still its own: a successor starting on it overlaps.
    successor.start <= blocker.end
}

/// Whether adding `blocker` before `blocked` would close a loop, given the edges `(blocker,
/// blocked)` already there: true when `blocker` is reachable from `blocked`.
pub fn would_cycle<K: Copy + Eq + Hash>(edges: &[(K, K)], blocker: K, from: K) -> bool {
    let mut seen = HashSet::new();
    let mut stack = vec![from];
    while let Some(at) = stack.pop() {
        if at == blocker {
            return true;
        }
        if !seen.insert(at) {
            continue;
        }
        for (_, next) in edges.iter().filter(|(from, _)| *from == at) {
            stack.push(*next);
        }
    }
    false
}

#[cfg(test)]
mod tests;
