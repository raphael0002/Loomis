//! Your time entries as the UI reads them, and the optimistic effect of timer and worklog
//! writes. The server's clock decides the minutes; these show the local guess until it answers.

use domain::{Approval, Day, IssueId, TimeEntryId, UserId, elapsed_minutes, week_start};
use protocol::{Op, Set, TimeEntryRow, TimeSource, WeekApprovalRow};

use super::{Model, Rows};
use crate::now_ms;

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

    /// The approval of `user`'s week that starts on `monday`.
    pub fn week_approval(&self, user: UserId, monday: Day) -> Option<&WeekApprovalRow> {
        self.shown.week_approvals.get(&(user, monday))
    }

    /// Whether your week with `day` in it was submitted or approved, so its time stands.
    pub fn week_locked(&self, day: Day) -> bool {
        self.week_approval(self.me, week_start(day))
            .is_some_and(|week| week.status.locks())
    }

    /// Every week approval held, in week then person order.
    pub fn week_approvals(&self) -> Vec<&WeekApprovalRow> {
        let mut weeks: Vec<&WeekApprovalRow> = self.shown.week_approvals.values().collect();
        weeks.sort_by_key(|week| (week.week_start, week.user));
        weeks
    }

    /// The write that puts back what `op` changes: an entry update, or a week taken back, which
    /// is sent again.
    pub(super) fn time_inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::UpdateTimeEntry {
                id,
                billable,
                minutes,
                archived,
                note,
                day,
                started_ms,
            } => {
                let was = self.shown.time_entries.get(id)?;
                Some(Op::UpdateTimeEntry {
                    id: *id,
                    billable: billable.map(|_| was.billable),
                    minutes: minutes.map(|_| was.minutes),
                    archived: archived.map(|_| was.archived),
                    note: note.as_ref().map(|_| was.note.clone()),
                    day: day.map(|_| was.day),
                    started_ms: started_ms.map(|_| Set::from_option(was.started_ms)),
                })
            }
            Op::WithdrawWeek { week_start: day } => {
                let was = self.week_approval(self.me, week_start(*day))?;
                Some(Op::SubmitWeek {
                    week_start: was.week_start,
                    note: was.note.clone(),
                })
            }
            _ => None,
        }
    }

    /// All your entries that hold time: not archived, not a running timer.
    pub fn my_entries(&self) -> impl Iterator<Item = &TimeEntryRow> {
        self.shown
            .time_entries
            .values()
            .filter(|e| e.user == self.me && !e.archived && !e.running())
    }

    /// Whether your day can hold the time `op` leaves on it; the server checks the same.
    pub fn day_holds(&self, op: &Op) -> bool {
        let (id, day, minutes) = match op {
            Op::LogTime {
                id, day, minutes, ..
            } => (*id, *day, *minutes),
            Op::UpdateTimeEntry {
                id,
                minutes,
                archived,
                day,
                ..
            } if minutes.is_some() || day.is_some() || *archived == Some(false) => {
                match self.time_entry(*id) {
                    Some(entry) if !archived.unwrap_or(entry.archived) => (
                        *id,
                        day.unwrap_or(entry.day),
                        minutes.unwrap_or(entry.minutes),
                    ),
                    _ => return true,
                }
            }
            _ => return true,
        };
        let (mut was, mut now) = (0, u32::from(minutes));
        for entry in self.my_entries().filter(|e| e.day == day) {
            was += u32::from(entry.minutes);
            if entry.id != id {
                now += u32::from(entry.minutes);
            }
        }
        domain::day_holds(was, now)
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
            started_ms,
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
                    started_ms: *started_ms,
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
            billable,
            minutes,
            archived,
            note,
            day,
            started_ms,
        } => {
            if let Some(entry) = rows.time_entries.get_mut(id) {
                entry.billable = billable.unwrap_or(entry.billable);
                entry.minutes = minutes.unwrap_or(entry.minutes);
                entry.archived = archived.unwrap_or(entry.archived);
                entry.day = day.unwrap_or(entry.day);
                if let Some(note) = note {
                    note.trim().clone_into(&mut entry.note);
                }
                if let Some(start) = started_ms.map(Set::into_option) {
                    // A timer's stop moves with its start.
                    let moved = start.zip(entry.started_ms).map_or(0, |(to, was)| to - was);
                    entry.ended_ms = entry.ended_ms.map(|end| end + moved);
                    entry.started_ms = start;
                }
            }
        }
        Op::SubmitWeek { .. } | Op::WithdrawWeek { .. } | Op::DecideWeek { .. } => {
            apply_approval(rows, me, op);
        }
        _ => {}
    }
}

/// The optimistic effect of a week approval write.
fn apply_approval(rows: &mut Rows, me: UserId, op: &Op) {
    match op {
        Op::SubmitWeek {
            week_start: day,
            note,
        } => {
            let key = (me, week_start(*day));
            rows.week_approvals.insert(
                key,
                WeekApprovalRow {
                    user: me,
                    week_start: key.1,
                    status: Approval::Submitted,
                    note: note.trim().to_owned(),
                    decided_by: None,
                    minutes: None,
                },
            );
        }
        Op::WithdrawWeek { week_start: day } => {
            if let Some(week) = rows.week_approvals.get_mut(&(me, week_start(*day)))
                && week.status.waits()
            {
                week.status = Approval::Withdrawn;
                week.minutes = None;
            }
        }
        Op::DecideWeek {
            user,
            week_start: day,
            approved,
            note,
            minutes: _,
        } => {
            let key = (*user, week_start(*day));
            if let Some(week) = rows.week_approvals.get_mut(&key)
                && week.status.waits()
            {
                week.status = if *approved {
                    Approval::Approved
                } else {
                    Approval::Rejected
                };
                week.decided_by = Some(me);
                week.minutes = None;
                note.trim().clone_into(&mut week.note);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
