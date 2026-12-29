//! What waits for what in a project's plan, and when.
use std::collections::HashSet;

use domain::{Action, LINK_GAP_MAX, LINK_OVERLAP_MAX, MilestoneKind, PlanItem, ProjectId, Span};
use protocol::{IssueRow, MilestoneRow};
use uuid::Uuid;

use super::{View, issue_key, project_ref};
use crate::message::{Dates, PlanLine, PlanLink, ScheduleData};

const fn id_of(item: PlanItem) -> Uuid {
    match item {
        PlanItem::Issue(id) => id.as_uuid(),
        PlanItem::Milestone(id) => id.as_uuid(),
    }
}

const fn dates(span: Span) -> Dates {
    Dates {
        start: span.start,
        end: span.end,
    }
}

impl View<'_> {
    pub(super) fn schedule(&self, id: ProjectId) -> Option<ScheduleData> {
        let row = self.model.project(id)?;
        let plan = self.model.schedule(id, true);
        let linked: HashSet<_> = plan
            .links
            .iter()
            .flat_map(|link| [link.before, link.after])
            .collect();
        let task = |issue: &IssueRow| {
            let now = Span::planned(issue.start, issue.due);
            let first = Span::planned(issue.first_start, issue.first_due);
            let shown = now.is_some() || linked.contains(&PlanItem::Issue(issue.id));
            shown.then(|| PlanLine {
                id: issue.id.as_uuid(),
                key: Some(issue_key(row, issue)),
                name: issue.title.clone(),
                dates: now.map(dates),
                locked: issue.dates_locked,
                first: first.filter(|_| now != first).map(dates),
                late: first
                    .zip(now)
                    .map_or(0, |(first, now)| plan.calendar.between(first.end, now.end)),
            })
        };
        let milestone = |row: &MilestoneRow| PlanLine {
            id: row.id.as_uuid(),
            key: None,
            name: row.name.clone(),
            dates: Span::planned(None, row.target).map(dates),
            locked: row.dates_locked,
            first: None,
            late: 0,
        };
        let goals = self.model.planned(id, MilestoneKind::Goal).into_iter();
        let mut items: Vec<_> = self.issues(id).filter_map(task).collect();
        items.sort_unstable_by_key(|line| line.id);
        items.extend(goals.map(milestone));
        Some(ScheduleData {
            today: self.today,
            project: project_ref(row),
            links: plan
                .links
                .iter()
                .map(|link| PlanLink {
                    before: id_of(link.before),
                    after: id_of(link.after),
                    rule: link.rule,
                    gap: link.gap,
                    fix: plan.fix(link).map(|(_, to)| dates(to)),
                })
                .collect(),
            items,
            can_plan: !row.archived && self.may(id, None, Action::PlanTimeline),
            gap_max: LINK_GAP_MAX,
            overlap_max: LINK_OVERLAP_MAX,
        })
    }
}
