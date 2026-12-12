//! Your time entries as the UI reads them, and the optimistic effect of timer and worklog
//! writes. The server's clock decides the minutes; these show the local guess until it answers.
use std::time::{SystemTime, UNIX_EPOCH};

use domain::{IssueId, TimeEntryId, UserId, elapsed_minutes};
use protocol::{Op, TimeEntryRow, TimeSource};

use super::{Model, Rows};

impl Model {
    /// Your timer, if one runs.
    pub fn running_timer(&self) -> Option<&TimeEntryRow> {
        self.shown
            .time_entries
            .values()
            .find(|entry| entry.user == self.me && entry.running())
    }

    /// One of your entries, archived or not.
    pub fn time_entry(&self, id: TimeEntryId) -> Option<&TimeEntryRow> {
        self.shown.time_entries.get(&id)
    }

    /// The update that puts back what `op` (an entry update) changes.
    pub(super) fn entry_inverse(&self, op: &Op) -> Option<Op> {
        let Op::UpdateTimeEntry {
            id,
            minutes,
            archived,
        } = op
        else {
            return None;
        };
        let was = self.shown.time_entries.get(id)?;
        Some(Op::UpdateTimeEntry {
            id: *id,
            minutes: minutes.map(|_| was.minutes),
            archived: archived.map(|_| was.archived),
        })
    }

    /// All your entries that hold time: not archived, not a running timer.
    pub fn my_entries(&self) -> impl Iterator<Item = &TimeEntryRow> {
        self.shown
            .time_entries
            .values()
            .filter(|e| e.user == self.me && !e.archived && !e.running())
    }

    /// Your entries on `issue` that hold time (not a running timer), newest day first.
    pub fn time_entries(&self, issue: IssueId) -> Vec<&TimeEntryRow> {
        let mut entries: Vec<&TimeEntryRow> = self
            .shown
            .time_entries
            .values()
            .filter(|e| e.user == self.me && e.issue == issue && !e.archived && !e.running())
            .collect();
        entries.sort_by_key(|e| std::cmp::Reverse((e.day, e.id)));
        entries
    }
}

/// The local clock, in ms since 1970.
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// Stops a running entry at `now`; under a minute it logs nothing, as on the server.
fn stop(entry: &mut TimeEntryRow, now: i64) {
    let minutes = entry
        .started_ms
        .and_then(|start| elapsed_minutes(start, now));
    entry.ended_ms = Some(now);
    entry.minutes = minutes.unwrap_or(0);
    entry.archived = minutes.is_none();
}

/// A create never overwrites a row the server already confirmed.
pub(super) fn apply_op(me: UserId, rows: &mut Rows, op: &Op) {
    match op {
        Op::StartTimer { id, issue, day } => {
            let now = now_ms();
            for entry in rows
                .time_entries
                .values_mut()
                .filter(|e| e.user == me && e.running())
            {
                stop(entry, now);
            }
            let Some(project) = rows.issues.get(issue).map(|i| i.project) else {
                return;
            };
            rows.time_entries
                .entry(*id)
                .or_insert_with(|| TimeEntryRow {
                    id: *id,
                    issue: *issue,
                    project,
                    user: me,
                    day: *day,
                    started_ms: Some(now),
                    ended_ms: None,
                    minutes: 0,
                    billable: true,
                    note: String::new(),
                    source: TimeSource::Timer,
                    archived: false,
                });
        }
        Op::StopTimer { id } => {
            if let Some(entry) = rows.time_entries.get_mut(id).filter(|e| e.running()) {
                stop(entry, now_ms());
            }
        }
        Op::LogTime {
            id,
            issue,
            day,
            minutes,
            note,
            billable,
        } => {
            let Some(project) = rows.issues.get(issue).map(|i| i.project) else {
                return;
            };
            rows.time_entries
                .entry(*id)
                .or_insert_with(|| TimeEntryRow {
                    id: *id,
                    issue: *issue,
                    project,
                    user: me,
                    day: *day,
                    started_ms: None,
                    ended_ms: None,
                    minutes: *minutes,
                    billable: *billable,
                    note: note.trim().to_owned(),
                    source: TimeSource::Manual,
                    archived: false,
                });
        }
        Op::UpdateTimeEntry {
            id,
            minutes,
            archived,
        } => {
            if let Some(entry) = rows.time_entries.get_mut(id) {
                if let Some(minutes) = minutes {
                    entry.minutes = *minutes;
                }
                if let Some(archived) = archived {
                    entry.archived = *archived;
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
