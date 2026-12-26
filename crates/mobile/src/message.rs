//! What the phone apps and Rust say to each other, as JSON. A `Call` gets one `Reply`; `Event`s
//! arrive on their own. A day is its number since 1970-01-01, times are milliseconds since then,
//! and every rule (who may edit, what is late) is worked out here: the app only draws it.
use domain::{
    CommentId, Day, Health, IssueId, LabelId, NotificationId, Priority, ProjectId, Reaction,
    StatusCategory, TimeEntryId, UserId, WorkflowStateId, WorkspaceId,
};
use protocol::Provider;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all_fields = "camelCase")]
pub enum Call {
    /// Which ways to sign in `server` offers; replies with a list of `Provider`.
    Providers {
        server: String,
    },
    /// Opens the browser, and replies once the person is in.
    SignIn {
        server: String,
        provider: Provider,
    },
    CancelSignIn,
    SignOut,
    SwitchWorkspace {
        id: WorkspaceId,
    },
    /// Connect now instead of waiting.
    Retry,
    /// The app went to the background, or came back.
    Away {
        away: bool,
    },
    /// Sends these screens now and whenever something on them changes, and no others.
    Watch {
        screens: Vec<Screen>,
    },
    /// Replies with `SearchHits`.
    Search {
        query: String,
    },
    /// Replies with the new task's id.
    CreateTask {
        project: ProjectId,
        title: String,
        #[serde(default)]
        description: String,
        /// The project's first to-do status when unset.
        #[serde(default)]
        state: Option<WorkflowStateId>,
        #[serde(default)]
        priority: Option<Priority>,
        #[serde(default)]
        assignee: Option<UserId>,
        #[serde(default)]
        labels: Vec<LabelId>,
        #[serde(default)]
        due: Option<Day>,
        #[serde(default)]
        parent: Option<IssueId>,
    },
    EditTask {
        id: IssueId,
        change: TaskChange,
    },
    /// Puts a task into a status, above `before` or at the end.
    MoveTask {
        id: IssueId,
        state: WorkflowStateId,
        #[serde(default)]
        before: Option<IssueId>,
    },
    /// Finishes a task, or reopens a finished one.
    ToggleDone {
        id: IssueId,
    },
    Comment {
        task: IssueId,
        body: String,
        #[serde(default)]
        parent: Option<CommentId>,
    },
    React {
        comment: CommentId,
        reaction: Reaction,
        on: bool,
    },
    LoadOlderComments {
        task: IssueId,
    },
    StartTimer {
        task: IssueId,
    },
    StopTimer,
    /// `text` as people write it: "1h 30m yesterday fixing the login".
    LogTime {
        task: IssueId,
        text: String,
    },
    DeleteEntry {
        id: TimeEntryId,
    },
    ReadInbox {
        ids: Vec<NotificationId>,
        read: bool,
    },
    /// Replies with the new project's id. The key is made from the name when unset.
    CreateProject {
        name: String,
        #[serde(default)]
        key: Option<String>,
        color: String,
    },
    /// Takes back the newest change that `Reply::undo` offered.
    Undo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum TaskChange {
    Title { value: String },
    Description { value: String },
    Priority { value: Priority },
    Assignee { value: Option<UserId> },
    Labels { value: Vec<LabelId> },
    Due { value: Option<Day> },
    Start { value: Option<Day> },
    Estimate { value: Option<u16> },
    Archived { value: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    /// What went wrong, ready to show; the change was not made.
    pub error: Option<String>,
    pub value: serde_json::Value,
    /// Whether `Undo` can take this back.
    pub undo: bool,
}

/// Something the app can show, kept current while it is watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Screen {
    Home,
    Tasks,
    Projects,
    Project {
        id: ProjectId,
    },
    Task {
        id: IssueId,
    },
    Inbox,
    Time,
    /// What the new-task sheet offers.
    Compose,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Event {
    Session(Session),
    Home(Box<HomeData>),
    Tasks(TasksData),
    Projects(ProjectsData),
    Project(ProjectData),
    Task(Box<TaskData>),
    Inbox(InboxData),
    Time(TimeData),
    Compose(ComposeData),
    /// A watched project or task that is gone, or was never this person's to see.
    Gone {
        screen: Screen,
    },
    /// A sentence to show briefly: a change the server refused, say.
    Notice {
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all_fields = "camelCase")]
pub enum Session {
    SignedOut {
        /// Where to sign in: the last server used, or the hosted one.
        server: String,
        /// The hosted server, to go back to from another.
        hosted: String,
        /// Why, when it was not this person's choice.
        reason: Option<String>,
    },
    SignedIn {
        server: String,
        workspace: WorkspaceId,
        workspace_name: String,
        me: Person,
        workspaces: Vec<WorkspaceChoice>,
        link: Link,
        /// False until the workspace first arrives: screens are empty because nothing is here yet.
        loaded: bool,
        /// Changes the server has not answered yet.
        waiting: usize,
        /// Unread in the Inbox.
        unread: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceChoice {
    pub id: WorkspaceId,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link {
    Connecting,
    Online,
    Offline,
    /// The server needs a newer app.
    TooOld,
    /// No longer a member here.
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: UserId,
    pub name: String,
    /// Which avatar colour they have, counting from 0; the app wraps round its palette.
    pub slot: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRef {
    pub id: ProjectId,
    pub key: String,
    pub name: String,
    /// `#RRGGBB`.
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub id: WorkflowStateId,
    pub name: String,
    pub category: StatusCategory,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    pub id: LabelId,
    pub name: String,
    /// `#RRGGBB`.
    pub color: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DueGroup {
    Overdue,
    Today,
    Week,
    Later,
    Undated,
}

/// A task as every list and card shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: IssueId,
    /// "WEB-12", or the project's key alone until the server numbers it.
    pub key: String,
    pub title: String,
    pub project: ProjectRef,
    pub state: State,
    pub priority: Priority,
    pub assignee: Option<Person>,
    pub labels: Vec<Label>,
    pub due: Option<Day>,
    pub due_group: DueGroup,
    pub estimate: Option<u16>,
    pub subtasks: Progress,
    /// Whether this person may change it.
    pub can_edit: bool,
    /// Whether this person may start a timer on it.
    pub can_track: bool,
    /// Their timer runs on it now.
    pub timing: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub done: u32,
    pub total: u32,
    pub percent: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timer {
    pub entry: TimeEntryId,
    pub task: IssueId,
    pub key: String,
    pub title: String,
    pub started_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Week {
    pub monday: Day,
    /// Minutes, Monday to Sunday.
    pub days: [u32; 7],
    pub total: u32,
    pub billable: u32,
    /// Today's place in `days`.
    pub today: usize,
    /// Minutes that fill a usual day.
    pub day_target: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeData {
    pub today: Day,
    /// The person's first name.
    pub name: String,
    pub open: u32,
    /// Due within three days, or late.
    pub soon: u32,
    pub overdue: u32,
    /// Late and due today first, then the rest of the week.
    pub focus: Vec<Task>,
    pub timer: Option<Timer>,
    pub week: Week,
    pub projects: Vec<ProjectCard>,
    pub can_track: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TasksData {
    pub today: Day,
    /// This person's open tasks, by due date; groups with none are left out.
    pub groups: Vec<TaskGroup>,
    /// Finished ones, the newest task first.
    pub done: Vec<Task>,
    pub timer: Option<Timer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskGroup {
    pub group: DueGroup,
    pub tasks: Vec<Task>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectsData {
    pub projects: Vec<ProjectCard>,
    pub can_create: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCard {
    pub project: ProjectRef,
    pub progress: Progress,
    pub health: Option<Health>,
    pub target: Option<Day>,
    /// Up to five faces.
    pub team: Vec<Person>,
    pub people: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectData {
    pub today: Day,
    pub card: ProjectCard,
    /// Every status in board order, each with its tasks in board order.
    pub columns: Vec<Column>,
    pub can_create_task: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub state: State,
    pub tasks: Vec<Task>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "separate facts the app draws"
)]
pub struct TaskData {
    pub today: Day,
    pub task: Task,
    /// Markdown.
    pub description: String,
    pub start: Option<Day>,
    pub archived: bool,
    pub parent: Option<Task>,
    pub subtasks: Vec<Task>,
    pub blocked_by: Vec<Task>,
    pub logged_minutes: u32,
    pub options: Options,
    /// Oldest first.
    pub comments: Vec<Comment>,
    /// False until the server sent them.
    pub comments_loaded: bool,
    pub older_comments: bool,
    pub can_comment: bool,
}

/// What a project's tasks can be set to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Options {
    pub states: Vec<State>,
    pub labels: Vec<Label>,
    pub people: Vec<Person>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: CommentId,
    pub author: Option<Person>,
    pub parent: Option<CommentId>,
    /// Markdown; empty for a deleted one.
    pub body: String,
    pub created_ms: i64,
    pub edited: bool,
    pub deleted: bool,
    pub reactions: Vec<ReactionCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionCount {
    pub reaction: Reaction,
    pub emoji: String,
    pub count: usize,
    pub mine: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxData {
    /// Newest first.
    pub items: Vec<InboxItem>,
    pub unread: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InboxKind {
    Mention,
    Assigned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    pub id: NotificationId,
    pub kind: InboxKind,
    /// `None` for an integration.
    pub actor: Option<Person>,
    pub task: Task,
    pub created_ms: i64,
    pub read: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeData {
    pub today: Day,
    pub timer: Option<Timer>,
    pub week: Week,
    /// This week and the one before, newest day first; days without time are left out.
    pub days: Vec<TimeDay>,
    pub can_track: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeDay {
    pub day: Day,
    pub minutes: u32,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: TimeEntryId,
    pub task: IssueId,
    pub key: String,
    pub title: String,
    pub color: String,
    pub minutes: u32,
    pub note: String,
    pub billable: bool,
    /// Its week was sent in, so it stays as it is.
    pub locked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposeData {
    pub today: Day,
    /// The projects this person may add tasks to.
    pub projects: Vec<ComposeProject>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposeProject {
    pub project: ProjectRef,
    pub options: Options,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHits {
    pub projects: Vec<ProjectRef>,
    pub tasks: Vec<Task>,
}
