//! A project's triage, its templates, and the tasks that repeat.
use domain::{Day, IssueId, RecurringId, TemplateId};
use protocol::TriageAction;
use serde::{Deserialize, Serialize};

use super::{ProjectRef, Task};

/// Calls about triage, templates and repeats, told apart by the same tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all_fields = "camelCase")]
pub enum Triage {
    /// Puts a task on triage, or takes it from there into the project or into the archive.
    TriageTask {
        task: IssueId,
        action: TriageAction,
    },
    /// Keeps what a task is made of, under its title, to start others from.
    SaveTemplate {
        task: IssueId,
    },
    RemoveTemplate {
        id: TemplateId,
    },
    /// Replies with the id of the task it made.
    StartTemplate {
        id: TemplateId,
    },
    /// Makes a task from a template every so many days, the first one on `starts`.
    RepeatTemplate {
        id: TemplateId,
        every_days: u32,
        starts: Day,
    },
    StopRepeat {
        id: RecurringId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriageData {
    pub today: Day,
    pub project: ProjectRef,
    /// The one that came first is first.
    pub waiting: Vec<Triaged>,
    /// By name.
    pub templates: Vec<Template>,
    /// By the day the next task is made.
    pub repeats: Vec<Repeat>,
    /// Whether this person may make and remove templates, and start tasks from them.
    pub can_make: bool,
    /// Whether this person may have a task repeat, and stop that.
    pub can_repeat: bool,
    /// The most days between two tasks of a repeat.
    pub every_max: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Triaged {
    pub task: Task,
    /// Whether this person may accept or decline it.
    pub can_decide: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    pub id: TemplateId,
    pub name: String,
    /// What a task made from it is called.
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repeat {
    pub id: RecurringId,
    /// Its template; without one it makes nothing.
    pub name: Option<String>,
    pub every_days: u32,
    pub next: Day,
}
