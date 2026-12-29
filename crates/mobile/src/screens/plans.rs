//! A project's milestones and releases, each with its tasks.
use domain::{Action, Day, MilestoneId, MilestoneKind, ProjectId, milestone_reach};
use protocol::MilestoneRow;

use super::{View, project_ref};
use crate::message::{Plan, PlanRef, PlansData};

impl View<'_> {
    pub(super) fn plans(&self, id: ProjectId) -> Option<PlansData> {
        let row = self.model.project(id)?;
        let of = |kind| {
            let rows = self.model.planned(id, kind).into_iter();
            let mut plans: Vec<_> = rows.map(|row| self.plan(row)).collect();
            plans.sort_by_key(|plan| {
                // The newest release first.
                let went = plan.released.map(|day| std::cmp::Reverse(day.days()));
                (plan.reach, went, plan.day.map_or(i32::MAX, Day::days))
            });
            plans
        };
        Some(PlansData {
            today: self.today,
            project: project_ref(row),
            milestones: of(MilestoneKind::Goal),
            releases: of(MilestoneKind::Release),
            can_plan: self.may(id, None, Action::ManageProject),
        })
    }

    fn plan(&self, row: &MilestoneRow) -> Plan {
        let tasks = self.model.tasks_of(row);
        let (done, total) = self.model.progress_of(&tasks);
        let dates = (row.target, row.released);
        let mut tasks: Vec<_> = tasks
            .into_iter()
            .map(|task| (self.finished(task), task))
            .collect();
        tasks.sort_by_key(|(finished, _)| *finished);
        Plan {
            id: row.id,
            name: row.name.clone(),
            about: row.description.clone(),
            day: row.target,
            released: row.released,
            done,
            total,
            reach: milestone_reach(row.kind, dates, (done, total), self.today),
            tasks: tasks
                .into_iter()
                .filter_map(|(_, task)| self.task(task))
                .collect(),
        }
    }

    /// The ones a task can be put in: those still planned, by their order.
    pub(super) fn plan_refs(&self, project: ProjectId, kind: MilestoneKind) -> Vec<PlanRef> {
        let rows = self.model.planned(project, kind).into_iter();
        rows.filter(|row| row.released.is_none())
            .map(plan_ref)
            .collect()
    }

    /// The one a task names, while it is there.
    pub(super) fn named_plan(&self, id: Option<MilestoneId>) -> Option<PlanRef> {
        let row = self.model.milestone(id?).filter(|row| !row.archived);
        row.map(plan_ref)
    }
}

fn plan_ref(row: &MilestoneRow) -> PlanRef {
    PlanRef {
        id: row.id,
        name: row.name.clone(),
        day: row.target,
    }
}
