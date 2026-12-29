//! Logged time: this person's weeks, their timer, and the weeks others sent them to approve.
use domain::{
    Approval, DAY_TARGET_MINUTES, Day, MembershipStatus, UserId, can_approve_week, week_hours,
    week_start,
};
use protocol::{TimeEntryRow, WeekApprovalRow};

use super::{View, issue_key, project_ref};
use crate::message::{
    Entry, SentWeek, Slice, TimeData, TimeDay, TimeWeek, Timer, Week, WeekApproval,
};

/// How many weeks Time goes back, this one too.
const WEEKS: i32 = 5;

impl View<'_> {
    pub(super) fn timer(&self) -> Option<Timer> {
        let entry = self.model.running_timer()?;
        let issue = self.model.issue(entry.issue)?;
        let project = self.model.project(issue.project)?;
        Some(Timer {
            entry: entry.id,
            task: issue.id,
            key: issue_key(project, issue),
            title: issue.title.clone(),
            project: project_ref(project),
            started_ms: entry.started_ms,
            logged_minutes: issue.logged_minutes,
        })
    }

    /// This person's entries whose task and project are here to show.
    fn entries(&self) -> impl Iterator<Item = &TimeEntryRow> {
        self.model.my_entries().filter(|entry| {
            self.model.issue(entry.issue).is_some() && self.model.project(entry.project).is_some()
        })
    }

    pub(super) fn entries_on(&self, day: Day) -> Vec<&TimeEntryRow> {
        self.entries().filter(|entry| entry.day == day).collect()
    }

    pub(super) fn week(&self) -> Week {
        let entries: Vec<_> = self
            .entries()
            .map(|entry| (entry.day, entry.minutes, entry.billable))
            .collect();
        let week = week_hours(&entries, self.today);
        Week {
            monday: week.monday,
            days: week.days,
            total: week.total,
            billable: week.billable,
            today: week.today,
            day_target: DAY_TARGET_MINUTES,
        }
    }

    /// The minutes of `entries` by project, in the projects' order.
    pub(super) fn split(&self, entries: &[&TimeEntryRow]) -> Vec<Slice> {
        let mut split: Vec<Slice> = Vec::new();
        for entry in entries {
            match split
                .iter_mut()
                .find(|part| part.project.id == entry.project)
            {
                Some(part) => part.minutes += u32::from(entry.minutes),
                None => split.extend(self.model.project(entry.project).map(|project| Slice {
                    project: project_ref(project),
                    minutes: entry.minutes.into(),
                })),
            }
        }
        split.sort_by(|a, b| {
            let order = a.project.name.cmp(&b.project.name);
            order.then(a.project.key.cmp(&b.project.key))
        });
        split
    }

    pub(super) fn time(&self) -> TimeData {
        let monday = week_start(self.today);
        let mut entries: Vec<_> = self.entries().collect();
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.id));
        TimeData {
            today: self.today,
            timer: self.timer(),
            weeks: (0..WEEKS)
                .map(|back| self.time_week(monday.plus(-7 * back), &entries))
                .collect(),
            can_track: self.tracks(),
        }
    }

    fn time_week(&self, monday: Day, entries: &[&TimeEntryRow]) -> TimeWeek {
        let days: Vec<_> = (0..7)
            .map(|at| {
                let day = monday.plus(at);
                let mut on = entries.to_vec();
                on.retain(|entry| entry.day == day);
                TimeDay {
                    day,
                    minutes: on.iter().map(|entry| u32::from(entry.minutes)).sum(),
                    split: self.split(&on),
                    entries: on.iter().filter_map(|entry| self.entry(entry)).collect(),
                }
            })
            .collect();
        let me = self.model.me();
        let sent = self.model.week_approval(me, monday);
        let approval = approval(sent);
        let returned = sent.filter(|_| approval == WeekApproval::Returned);
        TimeWeek {
            monday,
            total: days.iter().map(|day| day.minutes).sum(),
            target: self.model.member(me).map_or(0, |me| me.week_minutes.into()),
            days,
            approval,
            note: returned.map_or_else(String::new, |week| week.note.clone()),
            can_submit: self.tracks() && !self.model.week_locked(monday),
        }
    }

    fn entry(&self, row: &TimeEntryRow) -> Option<Entry> {
        let issue = self.model.issue(row.issue)?;
        let project = self.model.project(row.project)?;
        Some(Entry {
            id: row.id,
            task: row.issue,
            key: issue_key(project, issue),
            title: issue.title.clone(),
            project: project_ref(project),
            minutes: row.minutes.into(),
            note: row.note.clone(),
            billable: row.billable,
            locked: self.model.week_locked(row.day),
        })
    }

    fn may_approve(&self, owner: UserId) -> bool {
        let me = self.model.actor(None);
        me.is_some_and(|me| can_approve_week(&me, owner, self.model.leads(owner)))
    }

    /// Whether anyone's weeks come to this person.
    pub(super) fn approves(&self) -> bool {
        self.model
            .members()
            .filter(|member| member.status == MembershipStatus::Active)
            .any(|member| self.may_approve(member.user))
    }

    /// The week `user` sent, while it waits for this person's yes.
    pub(crate) fn waits_for_me(&self, user: UserId, monday: Day) -> Option<&WeekApprovalRow> {
        let week = self.model.week_approval(user, monday)?;
        (week.status.waits() && self.may_approve(user)).then_some(week)
    }

    /// Weeks that wait for this person, the oldest first.
    pub(crate) fn sent_weeks(&self) -> Vec<SentWeek> {
        let weeks = self.model.week_approvals().into_iter();
        weeks
            .filter_map(|week| self.waits_for_me(week.user, week.week_start))
            .filter_map(|week| {
                Some(SentWeek {
                    user: self.person(week.user)?,
                    monday: week.week_start,
                    note: week.note.clone(),
                    minutes: week.minutes,
                })
            })
            .collect()
    }
}

pub(super) fn approval(week: Option<&WeekApprovalRow>) -> WeekApproval {
    match week.map(|week| week.status) {
        Some(Approval::Submitted) => WeekApproval::Sent,
        Some(Approval::Approved) => WeekApproval::Approved,
        Some(Approval::Rejected) => WeekApproval::Returned,
        Some(Approval::Withdrawn) | None => WeekApproval::Open,
    }
}
