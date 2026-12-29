//! What waits on a project's triage, its templates, and the tasks that repeat.
use domain::{Action, ProjectId, RECURRENCE_EVERY_MAX, TemplateId};

use super::{View, project_ref};
use crate::message::{Repeat, Template, TriageData, Triaged};

impl View<'_> {
    pub(super) fn triage(&self, id: ProjectId) -> Option<TriageData> {
        let row = self.model.project(id)?;
        let waiting = self.model.triaged().filter(|issue| issue.project == id);
        let templates = self.model.templates(id).into_iter();
        let repeats = self.model.recurring(id).into_iter();
        Some(TriageData {
            today: self.today,
            project: project_ref(row),
            waiting: waiting
                .filter_map(|issue| {
                    Some(Triaged {
                        task: self.task(issue)?,
                        can_decide: self.may(id, issue.assignee, Action::EditIssue),
                    })
                })
                .collect(),
            templates: templates
                .map(|row| Template {
                    id: row.id,
                    name: row.name.clone(),
                    title: row.title.clone(),
                })
                .collect(),
            repeats: repeats
                .map(|row| Repeat {
                    id: row.id,
                    name: self.template_name(row.template),
                    every_days: row.every_days,
                    next: row.next_on,
                })
                .collect(),
            can_make: self.may(id, None, Action::CreateIssue),
            can_repeat: self.may(id, None, Action::ManageProject),
            every_max: RECURRENCE_EVERY_MAX,
        })
    }

    /// `None` once the template is removed.
    fn template_name(&self, id: TemplateId) -> Option<String> {
        let row = self.model.template(id).filter(|row| !row.archived);
        row.map(|row| row.name.clone())
    }
}
