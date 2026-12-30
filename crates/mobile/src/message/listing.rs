//! The tasks of a project as a list: which show, how they group and in what order.
use domain::{
    CountBy, CycleId, Day, Filter, LabelId, Layout, MilestoneId, Order, Period, Priority, ViewId,
    WorkflowStateId,
};
use serde::{Deserialize, Serialize};

use super::{DueGroup, Options, Person, ProjectRef, State, Task};

/// Which tasks of a project its list and its board show, and how. A choice that is empty lets
/// all through.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Showing {
    #[serde(flatten)]
    pub filter: Filter,
    pub labels: Vec<LabelId>,
    pub due: Vec<DueGroup>,
    /// `None` stands for those without one.
    pub sprints: Vec<Option<CycleId>>,
    /// Only the tasks of this week or month.
    pub period: Option<Period>,
    /// Which day of a task `period` looks at.
    #[serde(rename = "countBy")]
    pub count_by: CountBy,
    /// Archived ones too, on the list.
    pub archived: bool,
    pub group: GroupBy,
    pub order: Order,
    /// The saved view that was opened.
    pub saved: Option<ViewId>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupBy {
    #[default]
    Status,
    Milestone,
    Release,
    Assignee,
    Priority,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListData {
    pub today: Day,
    pub project: ProjectRef,
    pub showing: Showing,
    /// Those that nothing falls into are left out.
    pub groups: Vec<ListGroup>,
    pub options: Options,
    pub views: Vec<SavedView>,
    pub can_create_task: bool,
}

/// Has at most one of the marks, and none where nobody or nothing is what its tasks share.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListGroup {
    pub name: String,
    pub state: Option<State>,
    pub person: Option<Person>,
    pub priority: Option<Priority>,
    /// The milestone or release: two of them can have one name.
    pub plan: Option<MilestoneId>,
    pub tasks: Vec<Task>,
}

/// A way to show the tasks that this person gave a name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedView {
    pub id: ViewId,
    pub name: String,
    pub showing: Showing,
    pub layout: Layout,
}

/// A sprint that a task can be in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SprintRef {
    pub id: CycleId,
    pub name: String,
    pub starts: Day,
    pub ends: Day,
    /// The days it is about now hold today.
    pub now: bool,
}

/// Where several tasks go at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum TasksTo {
    State { id: WorkflowStateId },
    Done,
    Review,
}
