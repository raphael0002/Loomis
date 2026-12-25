//! The People page, worked out by the server for one viewer. It never holds rates, costs or
//! revenue, and names no project or task the viewer cannot see.
use domain::{
    Day, FinishedWork, IssueId, PlannedDay, ProjectId, UserId, UsualDay, UsualRange,
    WorkflowStateId,
};
use serde::{Deserialize, Serialize};

/// `GET /workspaces/{id}/people` and `/people/{user}`: the weeks ending today, one of
/// `domain::PEOPLE_WEEKS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeopleQuery {
    pub weeks: u16,
}

/// What one person's records of the period say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonWork {
    pub user: UserId,
    /// Minutes logged by week, oldest first, the last week ending today.
    pub weeks: Vec<u32>,
    /// Agreed minutes a week, and on one working day.
    pub week_minutes: u16,
    pub day_minutes: u32,
    pub done: FinishedWork,
    /// Tasks finished in as many weeks before.
    pub finished_before: u32,
    /// Tasks that went back from done, of those finished or gone back.
    pub reopened: u32,
    pub reopened_of: u32,
    /// In progress now.
    pub doing: u32,
    /// The next two weeks; empty while the workspace has too few finished tasks to tell how long
    /// a point takes.
    pub plan: Vec<PlannedDay>,
    /// Open tasks no plan can hold: without points or a due date.
    pub unplanned: u32,
}

impl PersonWork {
    /// Minutes logged in the period.
    pub fn minutes(&self) -> u32 {
        self.weeks.iter().sum()
    }
}

/// The range usual for everyone in the workspace, whoever asks; `None` with too few people.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsualRanges {
    /// Percent of the agreed hours.
    pub hours: Option<UsualRange>,
    pub finished: Option<UsualRange>,
    /// Percent of the tasks with a due date.
    pub on_time: Option<UsualRange>,
    /// Hours from started to done.
    pub to_finish: Option<UsualRange>,
    /// Percent of the tasks finished.
    pub reopened: Option<UsualRange>,
    pub doing: Option<UsualRange>,
}

/// Everyone the viewer may see, by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeopleReport {
    /// The server's day, the last of the period.
    pub today: Day,
    pub people: Vec<PersonWork>,
    /// Those with no time or tasks in the period, left out of `people`.
    pub quiet: Vec<UserId>,
    pub usual: UsualRanges,
}

/// What the audit log says of an opening of someone's page; the address tells namesakes apart.
pub fn opened_page(name: &str, email: &str) -> String {
    format!("Opened {name}'s page ({email})")
}

/// One person's page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonReport {
    pub today: Day,
    pub work: PersonWork,
    pub usual: UsualRanges,
    /// Minutes logged in each of the last eight weeks, whatever the period.
    pub trend: Vec<u32>,
    /// Minutes by project, most first; `None` for the projects the viewer cannot see, together.
    pub projects: Vec<(Option<ProjectId>, u32)>,
    /// Minutes by weekday, Monday first, and hour in an average week, in the workspace's time
    /// zone.
    pub clock: [[u16; 24]; 7],
    pub day: Option<UsualDay>,
    /// Minutes on the days the company's week leaves free.
    pub weekend: u32,
    /// Their tasks in progress, those finished in the period and those with their time in it.
    pub tasks: Vec<WorkedTask>,
    /// How many more there are: past the most sent, or in projects the viewer cannot see.
    pub more_tasks: u32,
    /// Newest first.
    pub log: Vec<WorkEvent>,
    pub more_log: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkedTask {
    pub issue: IssueId,
    pub project: ProjectId,
    pub number: u32,
    pub title: String,
    pub state: WorkflowStateId,
    /// Their time on it in the period.
    pub minutes: u32,
    /// When it was finished.
    pub completed: Option<Day>,
    pub due: Option<Day>,
}

/// What someone did to a task, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkEvent {
    pub at_ms: i64,
    pub kind: WorkEventKind,
    pub issue: IssueId,
    pub project: ProjectId,
    pub title: String,
    /// Of logged time.
    pub minutes: Option<u32>,
    /// The status a task moved to.
    pub state: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkEventKind {
    Logged,
    Created,
    Started,
    /// Sent to review.
    Review,
    Finished,
    /// Back from done.
    Reopened,
    Moved,
    /// A kind from a newer server.
    #[serde(other)]
    Unknown,
}
