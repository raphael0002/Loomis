//! The open project's Insights as the server last worked them out. Kept in memory only, for one
//! project at a time; the engine asks again after changes that touch it.
use domain::ProjectId;
use protocol::{Report, Row};

use super::Model;

/// Where the watched project's Insights stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Insights<'a> {
    Loading,
    /// The server sent none: the project is gone or this user may not see its figures.
    Hidden,
    Ready(&'a Report),
}

impl Model {
    pub fn insights(&self, project: ProjectId) -> Insights<'_> {
        match &self.insights {
            Some((watched, Some(report))) if *watched == project => Insights::Ready(report),
            Some((watched, None)) if *watched == project => Insights::Hidden,
            _ => Insights::Loading,
        }
    }

    /// Drops a report for any other project.
    pub(crate) fn watch_insights(&mut self, project: Option<ProjectId>) {
        if self.insights.as_ref().map(|(watched, _)| *watched) != project {
            self.insights = None;
        }
    }

    /// Keeps `report` while its project is the one watched.
    pub(crate) fn load_insights(
        &mut self,
        watching: Option<ProjectId>,
        project: ProjectId,
        report: Option<Report>,
    ) {
        if watching == Some(project) {
            self.insights = Some((project, report));
        }
    }
}

/// Whether a streamed row can change `project`'s Insights.
pub(crate) fn touches(row: &Row, project: ProjectId) -> bool {
    match row {
        Row::Project(r) => r.id == project,
        Row::State(r) => r.project == project,
        Row::Issue(r) => r.project == project,
        Row::TimeEntry(r) => r.project == project,
        Row::Budget(r) => r.project == project,
        Row::ProjectCost(r) => r.project == project,
        Row::Expense(r) => r.project == project,
        Row::Billing(r) => r.project == project,
        Row::ProjectProfit(r) => r.project == project,
        Row::Purged(r) => r.project == project,
        Row::Cycle(r) => r.project == project,
        // The zone moves which day is today.
        Row::Rate(_) | Row::Currency(_) | Row::TimeZone(_) => true,
        Row::Member(_)
        | Row::View(_)
        | Row::ProjectMember(_)
        | Row::Comment(_)
        | Row::Reaction(_)
        | Row::Notification(_)
        | Row::Label(_)
        | Row::Milestone(_)
        | Row::Attachment(_)
        | Row::Repo(_)
        | Row::GitLink(_)
        | Row::WeekApproval(_)
        | Row::Template(_)
        | Row::Recurring(_)
        | Row::Dependency(_)
        | Row::Webhook(_)
        | Row::Unknown => false,
    }
}
