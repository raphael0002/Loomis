//! The tasks of a project as a list, and which of them the list and the board show.
use domain::{
    Facets, Grouping, IssueId, MembershipStatus, MilestoneId, MilestoneKind, Priority, ProjectId,
    Ranked, priority_rank,
};
use protocol::{CycleRow, IssueRow, ViewRow};

use super::{View, due, project_ref, sprint_name, state_of};
use crate::message::{GroupBy, ListData, ListGroup, SavedView, Showing, SprintRef};

const PRIORITIES: [Priority; 5] = [
    Priority::Urgent,
    Priority::High,
    Priority::Medium,
    Priority::Low,
    Priority::None,
];

impl View<'_> {
    pub(super) fn list(&self, id: ProjectId) -> Option<ListData> {
        let row = self.model.project(id)?;
        let showing = self.showing(id);
        let mut views: Vec<_> = self.model.views().collect();
        views.retain(|view| view.project == id && !view.archived);
        views.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        Some(ListData {
            today: self.today,
            project: project_ref(row),
            groups: self.groups(id, &showing),
            showing,
            options: self.options(id),
            views: views.into_iter().map(saved_view).collect(),
            can_create_task: self.may(id, None, domain::Action::CreateIssue),
        })
    }

    /// How this person has `project` shown now.
    pub(super) fn showing(&self, project: ProjectId) -> Showing {
        self.showings.get(&project).cloned().unwrap_or_default()
    }

    pub(super) fn shows(&self, showing: &Showing, issue: &IssueRow) -> bool {
        fn any_of<T: PartialEq>(options: &[T], value: &T) -> bool {
            options.is_empty() || options.contains(value)
        }
        let labels = &showing.labels;
        let labelled = labels.is_empty() || issue.labels.iter().any(|label| labels.contains(label));
        labelled
            && showing.filter.matches(&Facets {
                state: issue.state,
                priority: issue.priority,
                assignee: issue.assignee,
                issue_type: issue.issue_type,
                milestone: issue.milestone,
                release: issue.release,
            })
            && any_of(&showing.due, &due(self.due_group(issue)))
            && any_of(&showing.sprints, &issue.cycle)
    }

    /// Which tasks of the project are in the week or month that shows.
    pub(super) fn within(
        &self,
        project: ProjectId,
        showing: &Showing,
    ) -> impl Fn(IssueId) -> bool + use<> {
        let period = showing.period;
        let tasks = period.map(|period| self.model.tasks_in(project, period, showing.count_by));
        move |id| tasks.as_ref().is_none_or(|tasks| tasks.contains(&id))
    }

    fn groups(&self, id: ProjectId, showing: &Showing) -> Vec<ListGroup> {
        let within = self.within(id, showing);
        let all = self.all_issues(id).iter().copied();
        let mut issues: Vec<_> = all
            .filter(|issue| !issue.triage && (showing.archived || !issue.archived))
            .filter(|issue| within(issue.id) && self.shows(showing, issue))
            .collect();
        issues.sort_by(|a, b| showing.order.compare(&ranked(a), &ranked(b)));
        let group = |name: &str, holds: &dyn Fn(&IssueRow) -> bool| ListGroup {
            name: name.to_owned(),
            state: None,
            person: None,
            priority: None,
            plan: None,
            tasks: issues
                .iter()
                .filter(|issue| holds(issue))
                .filter_map(|issue| self.task(issue))
                .collect(),
        };
        let mut groups: Vec<_> = match showing.group {
            GroupBy::Status => {
                let one = |state: &protocol::StateRow| ListGroup {
                    state: Some(state_of(state)),
                    ..group(&state.name, &|issue| issue.state == state.id)
                };
                self.board(id).into_iter().map(one).collect()
            }
            GroupBy::Milestone | GroupBy::Release => {
                type Of = fn(&IssueRow) -> Option<MilestoneId>;
                let (kind, none, of): (_, _, Of) = if showing.group == GroupBy::Release {
                    (MilestoneKind::Release, "No release", |issue| issue.release)
                } else {
                    (MilestoneKind::Goal, "No milestone", |issue| issue.milestone)
                };
                let named = self.model.planned(id, kind);
                let one = |row: &&protocol::MilestoneRow| ListGroup {
                    plan: Some(row.id),
                    ..group(&row.name, &|issue| of(issue) == Some(row.id))
                };
                let mut groups: Vec<_> = named.iter().map(one).collect();
                let rest = |issue: &IssueRow| !named.iter().any(|row| of(issue) == Some(row.id));
                groups.push(group(none, &rest));
                groups
            }
            GroupBy::Assignee => {
                let mut members: Vec<_> = self.model.members().collect();
                members.sort_by_key(|member| {
                    (
                        member.status != MembershipStatus::Active,
                        &member.name,
                        member.user,
                    )
                });
                let one = |member: &protocol::MemberRow| ListGroup {
                    person: self.person(member.user),
                    ..group(&member.name, &|issue| issue.assignee == Some(member.user))
                };
                let nobody = group("Nobody", &|issue| issue.assignee.is_none());
                std::iter::once(nobody)
                    .chain(members.into_iter().map(one))
                    .collect()
            }
            GroupBy::Priority => {
                let mut order = PRIORITIES;
                order.sort_by_key(|priority| priority_rank(*priority));
                let one = |priority: Priority| ListGroup {
                    priority: Some(priority),
                    ..group("", &|issue| issue.priority == priority)
                };
                order.into_iter().map(one).collect()
            }
            GroupBy::None => vec![group("", &|_| true)],
        };
        groups.retain(|group| !group.tasks.is_empty());
        groups
    }

    pub(super) fn sprint_refs(&self, project: ProjectId) -> Vec<SprintRef> {
        let cycles = self.model.cycles(project).into_iter();
        cycles
            .filter(|cycle| cycle.completed.is_none())
            .map(|cycle| self.sprint_ref(cycle))
            .collect()
    }

    pub(super) fn sprint_ref(&self, cycle: &CycleRow) -> SprintRef {
        SprintRef {
            id: cycle.id,
            name: sprint_name(cycle),
            starts: cycle.starts,
            ends: cycle.ends,
            now: (cycle.starts..=cycle.ends).contains(&self.today),
        }
    }
}

fn ranked(issue: &IssueRow) -> Ranked<'_> {
    Ranked {
        id: issue.id,
        sort_key: &issue.sort_key,
        priority: issue.priority,
        number: issue.number,
    }
}

fn saved_view(row: &ViewRow) -> SavedView {
    SavedView {
        id: row.id,
        name: row.name.clone(),
        showing: Showing {
            filter: row.filter.clone(),
            group: match row.grouping {
                Grouping::Status => GroupBy::Status,
                Grouping::Assignee => GroupBy::Assignee,
                Grouping::Priority => GroupBy::Priority,
                Grouping::None => GroupBy::None,
            },
            order: row.order,
            saved: Some(row.id),
            ..Showing::default()
        },
        layout: row.layout,
    }
}
