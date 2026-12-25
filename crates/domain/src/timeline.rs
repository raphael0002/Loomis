//! Issue history replayed from the activity log: what issues were at the end of past days, and
//! how long they stayed in each status. Only the value before each change is needed: rewinding
//! from now puts each one back.
use std::collections::HashMap;

use crate::{CycleId, StatusCategory, WorkflowStateId};

/// The fields history is kept for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    pub state: WorkflowStateId,
    pub archived: bool,
    pub cycle: Option<CycleId>,
    pub estimate: Option<u16>,
}

/// An issue as it is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IssueNow {
    pub created_ms: i64,
    pub facts: Facts,
}

/// A field's value before a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Was {
    State(WorkflowStateId),
    Archived(bool),
    Cycle(Option<CycleId>),
    Estimate(Option<u16>),
}

/// One recorded change to `issues[issue]` at `at_ms`, with the value it replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rewind {
    pub issue: usize,
    pub at_ms: i64,
    pub was: Was,
}

/// Calls `visit(end, issue, facts)` for every issue that existed at each instant `ends[end]`,
/// with what it was then: a change at or after the instant is undone. `changes` are newest
/// first, as recorded; `ends` may come in any order.
pub fn rewind(
    issues: &[IssueNow],
    changes: &[Rewind],
    ends: &[i64],
    mut visit: impl FnMut(usize, usize, &Facts),
) {
    let mut order: Vec<usize> = (0..ends.len()).collect();
    order.sort_by_key(|end| std::cmp::Reverse(ends[*end]));
    let mut current: Vec<Facts> = issues.iter().map(|issue| issue.facts).collect();
    let mut undone = 0;
    for end in order {
        let at = ends[end];
        while let Some(change) = changes.get(undone).filter(|change| change.at_ms >= at) {
            if let Some(facts) = current.get_mut(change.issue) {
                undo(facts, change.was);
            }
            undone += 1;
        }
        for (index, (issue, facts)) in issues.iter().zip(&current).enumerate() {
            if issue.created_ms < at {
                visit(end, index, facts);
            }
        }
    }
}

fn undo(facts: &mut Facts, was: Was) {
    match was {
        Was::State(state) => facts.state = state,
        Was::Archived(archived) => facts.archived = archived,
        Was::Cycle(cycle) => facts.cycle = cycle,
        Was::Estimate(estimate) => facts.estimate = estimate,
    }
}

/// For each state, the `most` live issues that have been in it longest and still are, by their place in
/// `issues`, with how long (ms). `changes` are newest first and go back to `from`: an issue that has
/// not moved since then counts from there, or from when it was created.
pub fn longest_in_status(
    issues: &[IssueNow],
    changes: &[Rewind],
    (from, to): (i64, i64),
    most: usize,
) -> HashMap<WorkflowStateId, Vec<(usize, i64)>> {
    let mut since: Vec<Option<i64>> = vec![None; issues.len()];
    for change in changes {
        if let (Was::State(_), Some(since)) = (&change.was, since.get_mut(change.issue)) {
            since.get_or_insert(change.at_ms);
        }
    }
    let mut stays: HashMap<WorkflowStateId, Vec<(usize, i64)>> = HashMap::new();
    let live = issues.iter().zip(since).enumerate();
    for (at, (issue, since)) in live.filter(|(_, (issue, _))| !issue.facts.archived) {
        let since = since.unwrap_or(issue.created_ms.max(from));
        let stay = (at, (to - since).max(0));
        stays.entry(issue.facts.state).or_default().push(stay);
    }
    for list in stays.values_mut() {
        list.sort_by_key(|(at, ms)| (std::cmp::Reverse(*ms), *at));
        list.truncate(most);
    }
    stays
}

/// Time issues spent in each state from `from` to `to` (ms), and how many issues were in it;
/// done and canceled states are left out, having no end. `changes` are newest first; changes
/// other than state ones are skipped.
pub fn time_in_status(
    issues: &[IssueNow],
    changes: &[Rewind],
    (from, to): (i64, i64),
    category: impl Fn(WorkflowStateId) -> Option<StatusCategory>,
) -> HashMap<WorkflowStateId, (i64, u32)> {
    // Each issue's state changes, oldest first: (when, state left).
    let mut histories: Vec<Vec<(i64, WorkflowStateId)>> = vec![Vec::new(); issues.len()];
    for change in changes.iter().rev() {
        if let (Was::State(left), Some(history)) = (change.was, histories.get_mut(change.issue)) {
            history.push((change.at_ms, left));
        }
    }
    let mut spent: HashMap<WorkflowStateId, (i64, u32)> = HashMap::new();
    for (issue, history) in issues.iter().zip(&histories) {
        let mut stays = Vec::with_capacity(history.len() + 1);
        let mut since = issue.created_ms;
        for (at, left) in history {
            stays.push((*left, since, *at));
            since = *at;
        }
        stays.push((issue.facts.state, since, to));
        let mut counted: Vec<WorkflowStateId> = Vec::new();
        for (state, starts, ends) in stays {
            let (starts, ends) = (starts.max(from), ends.min(to));
            let terminal = matches!(
                category(state),
                Some(StatusCategory::Done | StatusCategory::Canceled)
            );
            if ends <= starts || terminal {
                continue;
            }
            let entry = spent.entry(state).or_insert((0, 0));
            entry.0 += ends - starts;
            if !counted.contains(&state) {
                counted.push(state);
                entry.1 += 1;
            }
        }
    }
    spent
}

#[cfg(test)]
mod tests;
