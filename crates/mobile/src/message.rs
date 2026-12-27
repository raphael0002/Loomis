//! What the phone apps and Rust say to each other, as JSON. A `Call` gets one `Reply`; `Event`s
//! arrive on their own. A day is its number since 1970-01-01, times are milliseconds since then,
//! and every rule (who may edit, what is late) is worked out here: the app only draws it.
use domain::{
    AttachmentId, ChannelId, ChannelKind, CommentId, Day, Health, IssueId, LabelId, MessageId,
    MilestoneId, NotificationId, Notify, Priority, ProjectId, Reaction, StatusCategory,
    TimeEntryId, UserId, WorkflowStateId, WorkspaceId,
};
use protocol::{EmailChoices, Provider};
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
    /// Where Firebase reaches this app, for whoever is signed in; none turns notifications off.
    Push {
        #[serde(default)]
        token: Option<String>,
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
    /// As the stepper on the sheet gives it, without anything to read.
    LogMinutes {
        task: IssueId,
        minutes: u32,
        day: Day,
        #[serde(default)]
        note: String,
    },
    EditEntry {
        id: TimeEntryId,
        minutes: u32,
        note: String,
    },
    DeleteEntry {
        id: TimeEntryId,
    },
    /// Sends the caller's week for approval.
    SubmitWeek {
        monday: Day,
    },
    /// Takes a sent week back to change it.
    WithdrawWeek {
        monday: Day,
    },
    DecideWeek {
        user: UserId,
        monday: Day,
        approve: bool,
        /// Why it goes back.
        #[serde(default)]
        note: String,
    },
    MoveMilestone {
        id: MilestoneId,
        day: Day,
    },
    /// Replies with the channel's id; opens the one that is there already.
    OpenDirect {
        user: UserId,
    },
    /// Replies with the new channel's id.
    CreateChannel {
        name: String,
        private: bool,
        members: Vec<UserId>,
    },
    SendMessage {
        channel: ChannelId,
        /// The message it answers.
        #[serde(default)]
        thread: Option<MessageId>,
        text: String,
        /// Whom each "@Rohan" in `text` means, in the order of the text.
        #[serde(default)]
        mentions: Vec<UserId>,
        #[serde(default)]
        files: Vec<AttachmentId>,
        /// The task whose card it carries.
        #[serde(default)]
        task: Option<IssueId>,
    },
    EditMessage {
        id: MessageId,
        text: String,
        #[serde(default)]
        mentions: Vec<UserId>,
    },
    DeleteMessage {
        id: MessageId,
    },
    ReactMessage {
        id: MessageId,
        emoji: String,
        on: bool,
    },
    DecideMessage {
        id: MessageId,
        on: bool,
    },
    /// Makes a task of a message and puts its card there; replies with the task's id.
    TaskFromMessage {
        id: MessageId,
        project: ProjectId,
    },
    /// Everything in the channel is read.
    ReadChat {
        channel: ChannelId,
    },
    Typing {
        channel: ChannelId,
        #[serde(default)]
        thread: Option<MessageId>,
    },
    NotifyChat {
        channel: ChannelId,
        notify: Notify,
    },
    LoadOlderMessages {
        channel: ChannelId,
        #[serde(default)]
        thread: Option<MessageId>,
    },
    /// Sends the file at `path` on this phone up for a message in `channel`, and replies with its
    /// `File`. The app removes its copy once it has the answer.
    Upload {
        channel: ChannelId,
        name: String,
        path: String,
    },
    /// Replies with a link to the file that works for a few minutes.
    FileLink {
        id: AttachmentId,
    },
    /// Replies with the id of the task with this key, or nothing while it may still arrive.
    FindTask {
        key: String,
    },
    /// Replies with what this person gets by email here, once `choices` are saved if there are any.
    Email {
        #[serde(default)]
        choices: Option<EmailChoices>,
    },
    /// All news about the task is read: its page is open.
    ReadTask {
        task: IssueId,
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
        /// Whether how long the budget lasts is shown too. The server takes a second between two
        /// of these reports, and other changes wait for it.
        #[serde(default)]
        facts: bool,
    },
    Task {
        id: IssueId,
    },
    Timeline {
        id: ProjectId,
    },
    Inbox,
    Chats,
    /// A channel, or the answers to one message in it.
    Chat {
        channel: ChannelId,
        #[serde(default)]
        thread: Option<MessageId>,
    },
    Time,
    Reports,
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
    Timeline(TimelineData),
    Inbox(InboxData),
    Chats(ChatsData),
    Chat(Box<ChatData>),
    Time(TimeData),
    Reports(ReportsData),
    Compose(ComposeData),
    /// A watched project or task that is gone, or was never this person's to see.
    Gone {
        screen: Screen,
    },
    /// A sentence to show briefly: a change the server refused, say.
    Notice {
        text: String,
    },
    /// A newer Loomis is out, on the page `page`.
    Update {
        version: String,
        page: String,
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
        /// Unread activity: tasks and messages.
        unread: usize,
        /// Channels with something unread, and unread activity that is not in one.
        chats: usize,
        /// Weeks that wait for this person's yes.
        approvals: usize,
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
    pub project: ProjectRef,
    pub started_ms: Option<i64>,
    /// On the task so far, without this run.
    pub logged_minutes: u32,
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
    /// Today's minutes by project, in the projects' order.
    pub split: Vec<Slice>,
    /// What waits for this person, most pressing first.
    pub needs: Vec<Need>,
    pub can_track: bool,
}

/// Minutes that went into one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slice {
    pub project: ProjectRef,
    pub minutes: u32,
}

/// One card of "Needs you".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Need {
    /// Weeks to approve, by the people who sent them.
    Weeks { people: Vec<Person> },
    /// The newest unread mention or answer.
    Word { item: Box<InboxItem> },
    /// A task that ends after the milestone it belongs to.
    Late { risk: Risk, project: ProjectRef },
    /// A project past its budget.
    Budget { standing: Standing },
}

/// A milestone that a task runs past.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Risk {
    pub milestone: Milestone,
    /// The one that ends last.
    pub task: IssueId,
    pub title: String,
    pub ends: Day,
    /// How many run past it, this one too.
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone {
    pub id: MilestoneId,
    pub name: String,
    pub day: Day,
}

/// How a project stands, for its sheet and for Reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    pub project: ProjectRef,
    pub health: Option<Health>,
    /// Percent of the budget used, past 100 too. `None` without a budget this person may see.
    pub used: Option<u32>,
    /// "$18,420 of $32,000", or in hours.
    pub budget: Option<String>,
    pub lasts: Option<Lasts>,
    /// The next milestone from today on.
    pub next: Option<Milestone>,
    pub progress: Progress,
    pub target: Option<Day>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Lasts {
    UsedUp,
    Until {
        day: Day,
    },
    /// Nothing went lately.
    Open,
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
    pub standing: Standing,
    pub can_create_task: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineData {
    pub today: Day,
    pub project: ProjectRef,
    /// Open and recently finished tasks with dates, earliest first.
    pub bars: Vec<Bar>,
    /// By day.
    pub milestones: Vec<Milestone>,
    /// The first milestone that a task runs past, and `None` when everything fits.
    pub risk: Option<Risk>,
    pub can_plan: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bar {
    pub task: Task,
    pub start: Day,
    pub end: Day,
    /// How much of the bar is filled.
    pub percent: u8,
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
    /// Something about it is new to this person, and is here to be read.
    pub news: bool,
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
    /// On a task.
    Mention,
    Assigned,
    /// In a message.
    Named,
    /// Someone answered their message.
    Answered,
    /// On a task that is theirs.
    Commented,
    /// It has another status.
    Moved,
    PullOpened,
    PullMerged,
    PullClosed,
    /// A week that this person may decide on.
    WeekSent,
    /// Their own week.
    WeekApproved,
    WeekReturned,
}

/// A timesheet week and how it stands now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeekRef {
    pub monday: Day,
    pub approval: WeekApproval,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    pub id: NotificationId,
    pub kind: InboxKind,
    /// `None` for an integration.
    pub actor: Option<Person>,
    /// What it is about: a task, a message or a week.
    pub task: Option<Task>,
    pub message: Option<Place>,
    pub week: Option<WeekRef>,
    /// The comment, message or note in one line, empty when there is none here.
    pub text: String,
    pub created_ms: i64,
    pub read: bool,
}

/// Where a message stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub channel: ChannelId,
    pub name: String,
    pub thread: Option<MessageId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsData {
    /// The newest word first.
    pub chats: Vec<Chat>,
    /// Whom this person may write to, by name.
    pub people: Vec<Colleague>,
    pub can_create: bool,
}

/// A channel or a direct chat as lists and headers show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    pub id: ChannelId,
    pub kind: ChannelKind,
    /// The other person's name in a direct one.
    pub name: String,
    pub topic: String,
    pub person: Option<Person>,
    pub online: bool,
    pub people: usize,
    pub last: Option<LastWord>,
    pub unread: usize,
    pub notify: Notify,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastWord {
    /// First name; empty in a direct chat.
    pub author: String,
    pub mine: bool,
    /// One line; "Sent a file" or "Shared WEB-12" when it has no words.
    pub text: String,
    pub created_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Colleague {
    pub person: Person,
    /// Their title, or the name of their role.
    pub role: String,
    pub online: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatData {
    pub chat: Chat,
    /// Which answers these are, as the screen asked; `None` for the channel itself.
    pub thread: Option<MessageId>,
    /// The message they answer, once it is here.
    pub root: Option<Message>,
    /// Oldest first.
    pub messages: Vec<Message>,
    /// False until the server sent them.
    pub loaded: bool,
    pub older: bool,
    /// First names of those writing now.
    pub typing: Vec<String>,
    /// Who can be mentioned here, by name.
    pub people: Vec<Person>,
    pub can_post: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "separate facts the app draws"
)]
pub struct Message {
    pub id: MessageId,
    pub author: Option<Person>,
    pub mine: bool,
    /// People stand in it by first name: "@Rohan".
    pub text: String,
    /// Whom `text` names, in the order it does, repeats too: an edit starts from these.
    pub mentions: Vec<UserId>,
    /// The message it passes on: who said it, and what.
    pub shared: Option<Quote>,
    pub created_ms: i64,
    pub edited: bool,
    pub deleted: bool,
    pub decided: bool,
    /// The server has not answered yet.
    pub sending: bool,
    pub task: Option<Task>,
    pub files: Vec<File>,
    pub reactions: Vec<EmojiCount>,
    pub replies: u32,
    pub can_edit: bool,
    pub can_delete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quote {
    pub author: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub id: AttachmentId,
    pub name: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmojiCount {
    pub emoji: String,
    pub count: usize,
    pub mine: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeData {
    pub today: Day,
    pub timer: Option<Timer>,
    /// This week and the four before it, newest first.
    pub weeks: Vec<TimeWeek>,
    pub can_track: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeWeek {
    pub monday: Day,
    pub total: u32,
    /// Minutes that fill this person's usual week.
    pub target: u32,
    /// Monday to Sunday, always seven.
    pub days: Vec<TimeDay>,
    pub approval: WeekApproval,
    /// The reason it came back.
    pub note: String,
    /// Whether it may be sent now.
    pub can_submit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeekApproval {
    Open,
    Sent,
    Approved,
    Returned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeDay {
    pub day: Day,
    pub minutes: u32,
    pub split: Vec<Slice>,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportsData {
    pub today: Day,
    /// Sent weeks this person decides on, the longest waiting first.
    pub approvals: Vec<SentWeek>,
    pub can_approve: bool,
    /// The first day of each of the last eight weeks, oldest first; the last one ends today.
    pub weeks: Vec<Day>,
    /// Finished, Hours, and Spent for finance members; empty until the server sent them. Spent
    /// comes last and has no values until every project's cost is here.
    pub measures: Vec<Measure>,
    pub projects: Vec<Standing>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentWeek {
    pub user: Person,
    pub monday: Day,
    /// What they wrote with it; empty for nothing. Their hours never reach this phone.
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeasureKind {
    Finished,
    Hours,
    Spent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Measure {
    pub kind: MeasureKind,
    /// One per week: tasks, minutes, or money spent so far in minor units.
    pub values: Vec<i64>,
    /// The same as people read them: "21", "129h", "$45.5k".
    pub shown: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: TimeEntryId,
    pub task: IssueId,
    pub key: String,
    pub title: String,
    pub project: ProjectRef,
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
    pub people: Vec<Colleague>,
    pub tasks: Vec<Task>,
}
