//! A project's plan as the timeline draws and previews it, and the optimistic effect of moving,
//! linking and locking. `domain::Schedule` holds the rules, as on the server.
use std::collections::HashMap;

use domain::{
    Calendar, Day, IssueId, LinkedMoves, MilestoneId, MilestoneKind, PlanItem, Planned, ProjectId,
    Schedule, Span, due_for, start_for, unfinished,
};
use protocol::{
    CalendarRow, DayOff, IssuePatch, IssueRow, LinkState, MilestoneLinkRow, Op, PlanDates, Row, Set,
};

use super::{Model, Rows, planning};

impl Model {
    /// `project`'s dated tasks and milestones with their links. Without `skip_days_off` every day
    /// counts as a working day.
    pub fn schedule(&self, project: ProjectId, skip_days_off: bool) -> Schedule<PlanItem> {
        self.shown.schedule(project, skip_days_off)
    }

    pub fn calendar(&self) -> &CalendarRow {
        &self.shown.calendar
    }

    /// `op` with a task's other date put right, `today` being the day it is: a due date gives a
    /// task without a start one, and neither date passes the other.
    pub(crate) fn dated(&self, mut op: Op, today: Day) -> Op {
        if let Op::UpdateIssue { id, patch } = &mut op
            && let Some(issue) = self.issue(*id)
        {
            match (patch.start, patch.due) {
                (None, Some(Set::To(due))) => {
                    let start = self.start_by(issue, due, today);
                    if start != issue.start {
                        patch.start = start.map(Set::To);
                    }
                }
                (Some(Set::To(start)), None) => {
                    let due = due_for(start, issue.due);
                    if due != issue.due {
                        patch.due = due.map(Set::To);
                    }
                }
                _ => {}
            }
        }
        op
    }

    /// The start `issue` gets with the due date `due`: its own, or the first day from `today` on
    /// that its links allow; none when that is after `due`.
    pub fn start_by(&self, issue: &IssueRow, due: Day, today: Day) -> Option<Day> {
        let ready = match issue.start {
            Some(start) => start,
            None => self.ready(issue, due).max(today),
        };
        start_for(issue.start, due, ready)
    }

    /// The first day the links into `issue`, due on `due`, let it start.
    fn ready(&self, issue: &IssueRow, due: Day) -> Day {
        let plan = self.schedule(issue.project, false);
        let task = Planned {
            id: PlanItem::Issue(issue.id),
            span: Span {
                start: due,
                end: due,
            },
            milestone: false,
            locked: false,
            done: false,
        };
        plan.links
            .iter()
            .filter(|link| link.after == task.id && link.rule.to_start())
            .filter_map(|link| {
                let before = plan.task(link.before)?;
                Some(plan.calendar.earliest(link, before, &task))
            })
            .max()
            .unwrap_or(Day::from_days(0))
    }

    /// `inverse` for the timeline's writes and the company calendar.
    pub(super) fn schedule_inverse(&self, op: &Op) -> Option<Op> {
        let rows = &self.shown;
        match op {
            Op::Reschedule { .. } => Some(Op::RestorePlan {
                dates: rows.dates_before(op)?,
                link: None,
            }),
            Op::LinkTasks { link, .. } => Some(Op::RestorePlan {
                dates: rows.dates_before(op)?,
                link: rows.link(link.before, link.after).or(Some(LinkState {
                    link: *link,
                    removed: true,
                })),
            }),
            Op::UnlinkTasks { before, after } => Some(Op::RestorePlan {
                dates: Vec::new(),
                link: Some(rows.link(*before, *after)?),
            }),
            Op::RestorePlan { dates, link } => Some(Op::RestorePlan {
                dates: dates.iter().map(|dates| rows.dates(dates.item)).collect(),
                link: link.and_then(|state| rows.link(state.link.before, state.link.after)),
            }),
            Op::LockDates { item, .. } => Some(Op::LockDates {
                item: *item,
                locked: match item {
                    PlanItem::Issue(id) => self.issue(*id)?.dates_locked,
                    PlanItem::Milestone(id) => self.milestone(*id)?.dates_locked,
                },
            }),
            Op::SetWorkWeek { .. } => Some(Op::SetWorkWeek {
                week: rows.calendar.week,
                day_minutes: rows.calendar.day_minutes,
            }),
            Op::SetDayOff { day, .. } => Some(Op::SetDayOff {
                day: *day,
                name: rows
                    .calendar
                    .days_off
                    .iter()
                    .find(|off| off.day == *day)
                    .map(|off| off.name.clone()),
            }),
            _ => None,
        }
    }
}

impl Rows {
    fn schedule(&self, project: ProjectId, skip_days_off: bool) -> Schedule<PlanItem> {
        let issues = self
            .issues
            .values()
            .filter(|issue| issue.project == project && !issue.archived && !issue.triage)
            .filter_map(|issue| {
                Some(Planned {
                    id: PlanItem::Issue(issue.id),
                    span: Span::planned(issue.start, issue.due)?,
                    milestone: false,
                    locked: issue.dates_locked,
                    done: self
                        .states
                        .get(&issue.state)
                        .is_some_and(|state| !unfinished(state.category)),
                })
            });
        let milestones = self
            .milestones
            .values()
            .filter(|milestone| {
                milestone.project == project
                    && milestone.kind == MilestoneKind::Goal
                    && !milestone.archived
            })
            .filter_map(|milestone| {
                Some(Planned {
                    id: PlanItem::Milestone(milestone.id),
                    span: Span::planned(None, milestone.target)?,
                    milestone: true,
                    locked: milestone.dates_locked,
                    done: false,
                })
            });
        let between = self
            .dependencies
            .values()
            .filter(|edge| edge.project == project && !edge.removed)
            .map(protocol::DependencyRow::link);
        let with_milestones = self
            .milestone_links
            .values()
            .filter(|row| row.project == project && !row.removed)
            .map(|row| row.link);
        let mut tasks: Vec<_> = issues.chain(milestones).collect();
        tasks.sort_unstable_by_key(|task| task.id);
        let mut links: Vec<_> = between.chain(with_milestones).collect();
        links.sort_unstable_by_key(|link| (link.before, link.after));
        Schedule {
            tasks,
            links,
            calendar: if skip_days_off {
                self.calendar.calendar()
            } else {
                Calendar::every_day()
            },
            moves: self
                .projects
                .get(&project)
                .map_or(LinkedMoves::IfNeeded, |project| project.linked_moves),
        }
    }

    fn project_of(&self, item: PlanItem) -> Option<ProjectId> {
        match item {
            PlanItem::Issue(id) => self.issues.get(&id).map(|issue| issue.project),
            PlanItem::Milestone(id) => self.milestones.get(&id).map(|m| m.project),
        }
    }

    /// What a move or a link changes; `None` when it is refused.
    fn moved_by(&self, op: &Op) -> Option<Vec<(PlanItem, Span)>> {
        match op {
            Op::Reschedule {
                item,
                to,
                skip_days_off,
            } => Some(
                self.schedule(self.project_of(*item)?, *skip_days_off)
                    .reschedule(*item, *to),
            ),
            Op::LinkTasks {
                link,
                skip_days_off,
            } => self
                .schedule(self.project_of(link.before)?, *skip_days_off)
                .with_link(*link),
            _ => None,
        }
    }

    /// The dates as they are now of everything `op` changes.
    fn dates_before(&self, op: &Op) -> Option<Vec<PlanDates>> {
        let moved = self.moved_by(op)?;
        Some(moved.iter().map(|(item, _)| self.dates(*item)).collect())
    }

    /// The link between the two as it is now, removed or not.
    fn link(&self, before: PlanItem, after: PlanItem) -> Option<LinkState> {
        let (milestone, issue) = match (before, after) {
            (PlanItem::Issue(first), PlanItem::Issue(second)) => {
                let edge = self.dependencies.get(&(first, second))?;
                return Some(LinkState {
                    link: edge.link(),
                    removed: edge.removed,
                });
            }
            (PlanItem::Milestone(milestone), PlanItem::Issue(issue))
            | (PlanItem::Issue(issue), PlanItem::Milestone(milestone)) => (milestone, issue),
            (PlanItem::Milestone(_), PlanItem::Milestone(_)) => return None,
        };
        self.milestone_links
            .get(&(milestone, issue))
            .filter(|row| row.link.before == before)
            .map(|row| LinkState {
                link: row.link,
                removed: row.removed,
            })
    }

    fn dates(&self, item: PlanItem) -> PlanDates {
        let (start, due) = match item {
            PlanItem::Issue(id) => self
                .issues
                .get(&id)
                .map_or((None, None), |issue| (issue.start, issue.due)),
            PlanItem::Milestone(id) => (None, self.milestones.get(&id).and_then(|m| m.target)),
        };
        PlanDates { item, start, due }
    }

    fn set_dates(&mut self, dates: PlanDates) {
        match dates.item {
            PlanItem::Issue(id) => {
                if let Some(issue) = self.issues.get_mut(&id) {
                    let patch = IssuePatch {
                        start: Some(Set::from_option(dates.start)),
                        due: Some(Set::from_option(dates.due)),
                        ..IssuePatch::default()
                    };
                    planning::apply_patch(issue, &patch);
                }
            }
            PlanItem::Milestone(id) => {
                if let Some(milestone) = self.milestones.get_mut(&id) {
                    milestone.target = dates.due;
                }
            }
        }
    }

    fn set_link(&mut self, state: LinkState) {
        if let Some(project) = self.project_of(state.link.before) {
            self.put(Row::plan_link(project, state));
        }
    }
}

pub(super) fn keep_link(
    links: &mut HashMap<(MilestoneId, IssueId), MilestoneLinkRow>,
    row: MilestoneLinkRow,
) {
    if let (PlanItem::Milestone(milestone), PlanItem::Issue(issue))
    | (PlanItem::Issue(issue), PlanItem::Milestone(milestone)) =
        (row.link.before, row.link.after)
    {
        links.insert((milestone, issue), row);
    }
}

pub(super) fn apply_op(rows: &mut Rows, op: &Op) {
    match op {
        Op::Reschedule { .. } | Op::LinkTasks { .. } => apply_move(rows, op),
        Op::UnlinkTasks { before, after } => {
            if let Some(state) = rows.link(*before, *after) {
                rows.set_link(LinkState {
                    removed: true,
                    ..state
                });
            }
        }
        Op::RestorePlan { dates, link } => {
            if let Some(state) = link {
                rows.set_link(*state);
            }
            for dates in dates {
                rows.set_dates(*dates);
            }
        }
        Op::LockDates { item, locked } => match item {
            PlanItem::Issue(id) => {
                if let Some(issue) = rows.issues.get_mut(id) {
                    issue.dates_locked = *locked;
                }
            }
            PlanItem::Milestone(id) => {
                if let Some(milestone) = rows.milestones.get_mut(id) {
                    milestone.dates_locked = *locked;
                }
            }
        },
        Op::SetWorkWeek { week, day_minutes } => {
            rows.calendar.week = *week;
            rows.calendar.day_minutes = *day_minutes;
        }
        Op::SetDayOff { day, name } => {
            let days_off = &mut rows.calendar.days_off;
            days_off.retain(|off| off.day != *day);
            if let Some(name) = name {
                days_off.push(DayOff {
                    day: *day,
                    name: name.trim().to_owned(),
                });
                days_off.sort_by_key(|off| off.day);
            }
        }
        _ => {}
    }
}

/// A move or a link with everything that follows; one the server will refuse changes nothing.
fn apply_move(rows: &mut Rows, op: &Op) {
    let Some(moved) = rows.moved_by(op) else {
        return;
    };
    if let Op::LinkTasks { link, .. } = op {
        rows.set_link(LinkState {
            link: *link,
            removed: false,
        });
    }
    for (item, span) in moved {
        let was = rows.dates(item);
        let (start, due) = match item {
            PlanItem::Issue(_) => span.dates(was.start, was.due),
            PlanItem::Milestone(_) => (None, Some(span.end)),
        };
        rows.set_dates(PlanDates { item, start, due });
    }
}
