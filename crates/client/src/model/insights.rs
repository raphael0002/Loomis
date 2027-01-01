//! The open Insights, of projects or of the whole workspace, as the server last worked them
//! out. Kept in memory only, the watched ones; the engine asks again after changes that touch them.
use domain::ProjectId;
use protocol::{Report, Row};

use super::Model;

/// What a report covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsightsOf {
    /// Every project this user reads.
    Workspace,
    Project(ProjectId),
}

impl InsightsOf {
    /// The one project, as a request names it.
    pub fn project(self) -> Option<ProjectId> {
        match self {
            Self::Workspace => None,
            Self::Project(project) => Some(project),
        }
    }
}

/// Where the watched Insights stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Insights<'a> {
    Loading,
    /// The server sent none: the project is gone or this user may not see its figures.
    Hidden,
    Ready(&'a Report),
}

impl Model {
    pub fn insights(&self, scope: InsightsOf) -> Insights<'_> {
        let kept = self.insights.iter().find(|(watched, _)| *watched == scope);
        match kept {
            Some((_, Some(report))) => Insights::Ready(report),
            Some((_, None)) => Insights::Hidden,
            None => Insights::Loading,
        }
    }

    /// Drops the reports of anything else.
    pub(crate) fn watch_insights(&mut self, scopes: &[InsightsOf]) {
        self.insights
            .retain(|(watched, _)| scopes.contains(watched));
    }

    /// Keeps `report` while what it covers is watched. `project` is as the answer names it.
    pub(crate) fn load_insights(
        &mut self,
        watching: &[InsightsOf],
        project: Option<ProjectId>,
        report: Option<Report>,
    ) {
        let scope = project.map_or(InsightsOf::Workspace, InsightsOf::Project);
        if !watching.contains(&scope) {
            return;
        }
        self.insights.retain(|(watched, _)| *watched != scope);
        self.insights.push((scope, report));
    }
}

/// Whether a streamed row can change the Insights of `scope`.
pub(crate) fn touches(row: &Row, scope: InsightsOf) -> bool {
    let covers = |project| scope.project().is_none_or(|only| only == project);
    match row {
        Row::Project(r) => covers(r.id),
        Row::State(r) => covers(r.project),
        Row::Issue(r) => covers(r.project),
        Row::TimeEntry(r) => covers(r.project),
        Row::Budget(r) => covers(r.project),
        Row::ProjectCost(r) => covers(r.project),
        Row::Expense(r) => covers(r.project),
        Row::Billing(r) => covers(r.project),
        Row::ProjectProfit(r) => covers(r.project),
        Row::Purged(r) => covers(r.project),
        Row::Cycle(r) => covers(r.project),
        // Who runs the project decides whose hours the report names.
        Row::ProjectMember(r) => covers(r.project),
        // A member's role reaches every project; the zone moves which day is today.
        Row::Member(_) | Row::Role(_) | Row::Rate(_) | Row::Currency(_) | Row::TimeZone(_) => true,
        Row::View(_)
        | Row::Comment(_)
        | Row::Reaction(_)
        | Row::Notification(_)
        | Row::Label(_)
        | Row::Milestone(_)
        | Row::Attachment(_)
        | Row::FilePurged(_)
        | Row::Folder(_)
        | Row::FolderPurged(_)
        | Row::Repo(_)
        | Row::GitLink(_)
        | Row::WeekApproval(_)
        | Row::Template(_)
        | Row::Recurring(_)
        | Row::Dependency(_)
        | Row::MilestoneLink(_)
        | Row::Calendar(_)
        | Row::Webhook(_)
        | Row::Invitation(_)
        | Row::Workspace(_)
        | Row::Channel(_)
        | Row::ChannelMember(_)
        | Row::ChannelRead(_)
        | Row::ChannelNotify(_)
        | Row::Message(_)
        | Row::SavedMessage(_)
        | Row::ChatNotice(_)
        | Row::TimeOut(_)
        | Row::ChannelBan(_)
        | Row::WorkspaceBan(_)
        | Row::WeekNotice(_)
        | Row::Subscription(_)
        | Row::RenewalNotice(_)
        | Row::RingsFrom(_)
        | Row::ScheduledMessage(_)
        | Row::Reminder(_)
        | Row::ChannelLayout(_)
        | Row::Unknown => false,
    }
}
