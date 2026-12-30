//! Linked tasks on the timeline: which dates a link allows, what moves when a task moves, and how
//! far a task can slip. The app previews with these rules and the server saves with them.
//! Every day passed in must be a checked one (`Day::checked`).
use std::{
    collections::{HashMap, HashSet, VecDeque},
    hash::Hash,
};

use serde::{Deserialize, Serialize};

use crate::{Day, DomainError, IssueId, MilestoneId, Span, would_cycle};

/// A milestone that work in it runs past.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overrun {
    pub milestone: MilestoneId,
    /// The task that ends last, and when.
    pub task: IssueId,
    pub ends: Day,
    /// How many tasks end after the milestone, this one too.
    pub count: usize,
}

/// The earliest of `milestones` with a task that ends after it, the first listed on a tie. `tasks`
/// are the unfinished ones: each with its milestone and the last day it takes.
pub fn first_overrun(
    milestones: &[(MilestoneId, Day)],
    tasks: &[(IssueId, MilestoneId, Day)],
) -> Option<Overrun> {
    let over = milestones.iter().filter_map(|&(milestone, day)| {
        let past = || {
            tasks
                .iter()
                .filter(move |(_, of, ends)| *of == milestone && *ends > day)
        };
        let &(task, _, ends) = past().max_by_key(|(task, _, ends)| (*ends, *task))?;
        let overrun = Overrun {
            milestone,
            task,
            ends,
            count: past().count(),
        };
        Some((day, overrun))
    });
    over.min_by_key(|(day, _)| *day).map(|(_, overrun)| overrun)
}

/// Longest wait, and longest overlap, a link may have, in working days.
pub const LINK_GAP_MAX: i16 = 30;
pub const LINK_OVERLAP_MAX: i16 = 10;

/// What the later task of a link waits for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LinkRule {
    /// Starts after the other finishes.
    #[default]
    FinishStart,
    /// Starts after the other starts.
    StartStart,
    /// Finishes after the other finishes.
    FinishFinish,
    /// Finishes after the other starts.
    StartFinish,
}

impl LinkRule {
    /// Whether the rule counts from the earlier task's finish, not its start.
    pub const fn from_finish(self) -> bool {
        matches!(self, Self::FinishStart | Self::FinishFinish)
    }

    /// Whether the rule holds back the later task's start, not its finish.
    pub const fn to_start(self) -> bool {
        matches!(self, Self::FinishStart | Self::StartStart)
    }
}

/// What happens to linked tasks when one moves: each project picks one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LinkedMoves {
    /// They move only when they would break a link.
    #[default]
    IfNeeded,
    /// They move by as many working days.
    Together,
    /// They stay, and the broken link shows as a conflict.
    Leave,
}

/// What the timeline plans and links.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PlanItem {
    Issue(IssueId),
    Milestone(MilestoneId),
}

/// `after` waits for `before`; `gap` is in working days, and below zero they overlap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link<K> {
    pub before: K,
    pub after: K,
    pub rule: LinkRule,
    pub gap: i16,
}

/// A task or milestone as the schedule sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Planned<K> {
    pub id: K,
    pub span: Span,
    pub milestone: bool,
    /// Linked changes never move it.
    pub locked: bool,
    /// Finished work never moves and never conflicts.
    pub done: bool,
}

impl<K: Eq> Link<K> {
    /// The link itself when it joins two different things and its gap is one Loomis accepts.
    pub fn checked(self) -> Result<Self, DomainError> {
        if self.before != self.after && (-LINK_OVERLAP_MAX..=LINK_GAP_MAX).contains(&self.gap) {
            Ok(self)
        } else {
            Err(DomainError::InvalidLink)
        }
    }
}

/// The days a company works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Calendar {
    /// Monday first.
    week: [bool; 7],
    /// The days off that would be worked otherwise, in order.
    off: Vec<i64>,
}

/// 1970-01-01 was a Thursday: the first Monday since is day 4.
const MONDAY: i64 = 4;

impl Calendar {
    /// `week` is Monday first; a week with no working day counts as all working.
    pub fn new(week: [bool; 7], off: impl IntoIterator<Item = Day>) -> Self {
        if week.contains(&true) {
            let mut calendar = Self {
                week,
                off: Vec::new(),
            };
            let mut off: Vec<i64> = off.into_iter().map(|day| i64::from(day.days())).collect();
            off.retain(|day| calendar.in_week(*day));
            off.sort_unstable();
            off.dedup();
            calendar.off = off;
            calendar
        } else {
            Self::every_day()
        }
    }

    /// No day is off: the timeline with "Skip days off" turned off.
    pub fn every_day() -> Self {
        Self {
            week: [true; 7],
            off: Vec::new(),
        }
    }

    fn in_week(&self, day: i64) -> bool {
        usize::try_from((day - MONDAY).rem_euclid(7))
            .ok()
            .and_then(|weekday| self.week.get(weekday))
            .is_some_and(|works| *works)
    }

    /// Working days from a fixed Monday up to and with `day`, below zero before it. Counted by whole
    /// weeks: dates may lie centuries apart, and one move counts many of them.
    fn worked(&self, day: i64) -> i64 {
        let days = day - MONDAY + 1;
        let first = |days: i64| {
            let days = usize::try_from(days).unwrap_or(0);
            let worked = self.week.iter().take(days).filter(|works| **works).count();
            i64::try_from(worked).unwrap_or(0)
        };
        let off = self.off.partition_point(|off| *off <= day);
        days.div_euclid(7) * first(7) + first(days.rem_euclid(7)) - i64::try_from(off).unwrap_or(0)
    }

    pub fn works(&self, day: Day) -> bool {
        let day = i64::from(day.days());
        self.in_week(day) && self.off.binary_search(&day).is_err()
    }

    /// `count` working days after `from`, or before it when negative. A day off counts as the
    /// next working day in that direction.
    #[must_use]
    pub fn step(&self, from: Day, count: i32) -> Day {
        let (from, count) = (i64::from(from.days()), i64::from(count));
        let wanted = if count < 0 {
            self.worked(from) + count
        } else {
            self.worked(from - 1) + 1 + count
        };
        // The first day by which that many are worked. Every week has a working day, and each day
        // off takes one away.
        let reach = (count.abs() + i64::try_from(self.off.len()).unwrap_or(0) + 2) * 7;
        let (mut low, mut high) = (from - reach, from + reach);
        while low < high {
            let middle = low + (high - low) / 2;
            if self.worked(middle) < wanted {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        let edge = if low < 0 { i32::MIN } else { i32::MAX };
        Day::from_days(i32::try_from(low).unwrap_or(edge))
    }

    /// Working days in `span`, both ends counted.
    pub fn length(&self, span: Span) -> i32 {
        self.between(span.start.plus(-1), span.end)
    }

    /// Working days passed going from `from` to `to`; negative going back.
    pub fn between(&self, from: Day, to: Day) -> i32 {
        let (from, to) = (i64::from(from.days()), i64::from(to.days()));
        let days = if from <= to {
            self.worked(to) - self.worked(from)
        } else {
            self.worked(to - 1) - self.worked(from - 1)
        };
        let edge = if days < 0 { i32::MIN } else { i32::MAX };
        i32::try_from(days).unwrap_or(edge)
    }

    /// `task` starting on `start`, or the next working day, with as many working days as now.
    pub fn place<K>(&self, task: &Planned<K>, start: Day) -> Span {
        if task.milestone {
            return Span { start, end: start };
        }
        let start = self.step(start, 0);
        let end = match self.length(task.span) {
            // Planned wholly on days off: keep its calendar length.
            0 => start.plus(task.span.end.days() - task.span.start.days()),
            days => self.step(start, days - 1),
        };
        Span { start, end }
    }

    /// The first day `link` allows for the end of `after` it holds back.
    fn limit<K>(&self, link: &Link<K>, before: &Planned<K>, after: &Planned<K>) -> Day {
        let from = if link.rule.from_finish() {
            before.span.end
        } else {
            before.span.start
        };
        // A milestone is a moment: it may fall on the day the work before it ends.
        let next_day = link.rule == LinkRule::FinishStart && !after.milestone;
        match i32::from(link.gap) {
            0 => from.plus(i32::from(next_day)),
            gap => self.step(from, gap + i32::from(next_day)),
        }
    }

    /// Whether the dates of the two tasks break `link`.
    pub fn broken<K>(&self, link: &Link<K>, before: &Planned<K>, after: &Planned<K>) -> bool {
        let held = if link.rule.to_start() {
            after.span.start
        } else {
            after.span.end
        };
        !after.done && held < self.limit(link, before, after)
    }

    /// The earliest start for `after` that keeps `link`; for a finish rule, never before the
    /// start it has.
    pub fn earliest<K>(&self, link: &Link<K>, before: &Planned<K>, after: &Planned<K>) -> Day {
        let limit = self.limit(link, before, after);
        match (link.rule.to_start(), after.milestone) {
            (true, true) => limit,
            (true, false) => self.step(limit, 0),
            (false, true) => limit.max(after.span.start),
            (false, false) => {
                let start = match self.length(after.span) {
                    0 => limit.plus(after.span.start.days() - after.span.end.days()),
                    days => self.step(self.step(limit, 0), 1 - days),
                };
                start.max(after.span.start)
            }
        }
    }
}

/// One project's plan: what is dated, how it is linked and the rules it moves by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule<K> {
    pub tasks: Vec<Planned<K>>,
    pub links: Vec<Link<K>>,
    pub calendar: Calendar,
    pub moves: LinkedMoves,
}

impl<K: Copy + Eq + Hash> Schedule<K> {
    pub fn task(&self, id: K) -> Option<&Planned<K>> {
        self.tasks.iter().find(|task| task.id == id)
    }

    /// Every task whose dates change when `id` moves to `to`, itself first. Tasks after it follow
    /// the project's setting; finished and locked ones stay where they are.
    pub fn shift(&self, id: K, to: Span) -> Vec<(K, Span)> {
        let Self {
            tasks,
            links,
            calendar,
            moves,
        } = self;
        let was: HashMap<K, Planned<K>> = tasks.iter().map(|task| (task.id, *task)).collect();
        let mut now = was.clone();
        let Some(first) = now.get_mut(&id) else {
            return Vec::new();
        };
        first.span = to;
        let mut changed = vec![(id, to)];
        if *moves == LinkedMoves::Leave {
            return changed;
        }
        let mut waits: HashMap<K, Vec<&Link<K>>> = HashMap::new();
        for link in links {
            waits.entry(link.after).or_default().push(link);
        }
        let mut followed = HashSet::from([id]);
        for key in self.in_order() {
            let Some(task) = now.get(&key).copied() else {
                continue;
            };
            if key == id || task.locked || task.done {
                continue;
            }
            let incoming: Vec<(&Link<K>, Planned<K>)> = (waits.get(&key).into_iter().flatten())
                .filter_map(|link| Some((*link, *now.get(&link.before)?)))
                .collect();
            if !incoming
                .iter()
                .any(|(link, _)| followed.contains(&link.before))
            {
                continue;
            }
            let mut start = task.span.start;
            if *moves == LinkedMoves::Together {
                let most = incoming
                    .iter()
                    .filter(|(link, _)| followed.contains(&link.before))
                    .filter_map(|(link, before)| {
                        let old = was.get(&link.before)?.span;
                        Some(if link.rule.from_finish() {
                            calendar.between(old.end, before.span.end)
                        } else {
                            calendar.between(old.start, before.span.start)
                        })
                    })
                    .max();
                if let Some(days) = most.filter(|days| *days != 0) {
                    start = calendar.step(start, days);
                }
            }
            let probe = if start == task.span.start {
                task
            } else {
                Planned {
                    span: calendar.place(&task, start),
                    ..task
                }
            };
            for (link, before) in &incoming {
                if calendar.broken(link, before, &probe) {
                    start = start.max(calendar.earliest(link, before, &probe));
                }
            }
            if start != task.span.start {
                // The probe, not the task: work planned on days off only got its length there.
                let span = calendar.place(&probe, start);
                now.insert(key, Planned { span, ..task });
                followed.insert(key);
                changed.push((key, span));
            }
        }
        changed
    }

    /// Every task whose dates change to keep `link`, one of `links`: none when it already holds, its
    /// later task is locked, or the project leaves linked tasks alone.
    pub fn settle(&self, link: &Link<K>) -> Vec<(K, Span)> {
        match self.fix(link) {
            Some((id, to))
                if self.moves != LinkedMoves::Leave
                    && self.task(id).is_some_and(|after| !after.locked) =>
            {
                self.shift(id, to)
            }
            _ => Vec::new(),
        }
    }

    /// Where the later task of a broken `link` must go to keep it; `None` while it holds.
    pub fn fix(&self, link: &Link<K>) -> Option<(K, Span)> {
        let (before, after) = (self.task(link.before)?, self.task(link.after)?);
        self.calendar.broken(link, before, after).then(|| {
            let start = self.calendar.earliest(link, before, after);
            (after.id, self.calendar.place(after, start))
        })
    }

    /// Whether `after` waiting on `before` would close a loop.
    pub fn loops(&self, before: K, after: K) -> bool {
        let edges: Vec<(K, K)> = self
            .links
            .iter()
            .map(|link| (link.before, link.after))
            .collect();
        would_cycle(&edges, before, after)
    }

    /// How many working days each task can slip before it pushes another task out or ends the project
    /// later. A milestone has none of its own to give, so it is left out.
    pub fn spare_days(&self) -> HashMap<K, i32> {
        let Self {
            tasks,
            links,
            calendar,
            ..
        } = self;
        let by_id: HashMap<K, &Planned<K>> = tasks.iter().map(|task| (task.id, task)).collect();
        let Some(end) = tasks.iter().map(|task| task.span.end).max() else {
            return HashMap::new();
        };
        let mut held_up: HashMap<K, Vec<&Link<K>>> = HashMap::new();
        for link in links {
            held_up.entry(link.before).or_default().push(link);
        }
        let mut spare: HashMap<K, i32> = HashMap::with_capacity(tasks.len());
        for id in self.in_order().into_iter().rev() {
            let Some(task) = by_id.get(&id) else {
                continue;
            };
            let own = if task.milestone {
                i32::MAX
            } else {
                calendar.between(task.span.end, end)
            };
            let least = (held_up.get(&id).into_iter().flatten())
                .filter_map(|link| {
                    let after = by_id.get(&link.after).filter(|after| !after.locked)?;
                    let limit = calendar.limit(link, task, after);
                    let held = if link.rule.to_start() {
                        after.span.start
                    } else {
                        after.span.end
                    };
                    let room = calendar.between(limit, held).max(0);
                    Some(room.saturating_add(spare.get(&link.after).copied().unwrap_or(0)))
                })
                .fold(own, i32::min);
            spare.insert(id, least);
        }
        spare.retain(|id, _| by_id.get(id).is_some_and(|task| !task.milestone));
        spare
    }

    /// Tasks ordered so each comes after everything it waits for. Tasks in a loop are left out; the
    /// server never saves one.
    fn in_order(&self) -> Vec<K> {
        let Self { tasks, links, .. } = self;
        let mut waits: HashMap<K, usize> = tasks.iter().map(|task| (task.id, 0)).collect();
        let mut next: HashMap<K, Vec<K>> = HashMap::new();
        for link in links {
            if waits.contains_key(&link.before)
                && let Some(count) = waits.get_mut(&link.after)
            {
                *count += 1;
                next.entry(link.before).or_default().push(link.after);
            }
        }
        let mut ready: VecDeque<K> = tasks
            .iter()
            .map(|task| task.id)
            .filter(|id| waits.get(id) == Some(&0))
            .collect();
        let mut order = Vec::with_capacity(tasks.len());
        while let Some(id) = ready.pop_front() {
            order.push(id);
            for after in next.get(&id).into_iter().flatten() {
                if let Some(count) = waits.get_mut(after) {
                    *count -= 1;
                    if *count == 0 {
                        ready.push_back(*after);
                    }
                }
            }
        }
        order
    }
}

impl Schedule<PlanItem> {
    /// `shift`, also for an item without dates until now: nothing follows from where it was.
    pub fn reschedule(mut self, item: PlanItem, to: Span) -> Vec<(PlanItem, Span)> {
        if self.task(item).is_none() {
            self.tasks.push(Planned {
                id: item,
                span: to,
                milestone: matches!(item, PlanItem::Milestone(_)),
                locked: false,
                done: false,
            });
        }
        self.shift(item, to)
    }

    /// Every task whose dates change once `link` is added, or replaces the one between the same
    /// two; `None` when it would close a loop.
    pub fn with_link(mut self, link: Link<PlanItem>) -> Option<Vec<(PlanItem, Span)>> {
        if self.loops(link.before, link.after) {
            return None;
        }
        self.links
            .retain(|old| (old.before, old.after) != (link.before, link.after));
        self.links.push(link);
        Some(self.settle(&link))
    }
}

#[cfg(test)]
mod tests;
