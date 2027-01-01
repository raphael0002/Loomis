//! What the phone apps and Rust say to each other, as JSON. A `Call` gets one `Reply`; `Event`s
//! arrive on their own. A day is its number since 1970-01-01, times are milliseconds since then,
//! and every rule (who may edit, what is late) is worked out here: the app only draws it.
use domain::{
    AttachmentId, ChannelId, ChannelKind, Choice, ChosenStatus, CommentId, CycleId, Day, ExpenseId,
    FileKind, FileRules, FolderId, Health, InvitationId, IssueId, IssueType, LabelId, Layout,
    MessageId, MilestoneId, NotificationId, Notify, PictureId, Presence, Priority, ProjectId,
    ProjectRole, RateId, Reach, Reaction, RingsFrom, RoleId, Shout, Show, Shown, StatusCategory,
    SubscriptionId, SubscriptionState, TimeEntryId, UserId, ViewId, WorkflowStateId, WorkspaceId,
    WorkspaceRole, usual_look,
};
use protocol::{CallAction, EmailChoices, FileListing, InviteLinkChange, Provider};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod channel;
mod documents;
mod extras;
mod files;
mod github;
mod insights;
mod listing;
mod money;
mod project;
mod schedule;
mod setup;
mod sprints;
mod storage;
mod subscriptions;
mod team;
mod triage;
mod voice;

pub use channel::*;
pub use documents::*;
pub use extras::*;
pub use files::*;
pub use github::*;
pub use insights::*;
pub use listing::*;
pub use money::*;
pub use project::*;
pub use schedule::*;
pub use setup::*;
pub use sprints::*;
pub use storage::*;
pub use subscriptions::*;
pub use team::*;
pub use triage::*;
pub use voice::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all_fields = "camelCase")]
pub enum Call {
    /// Which ways to sign in `server` offers; replies with a list of `Provider`.
    Providers {
        server: String,
    },
    /// Opens Google's account sheet or the browser, and replies once the person is in.
    SignIn {
        server: String,
        provider: Provider,
    },
    CancelSignIn,
    SignOut,
    /// Someone asked whether a newer Loomis is out.
    LookForUpdate,
    /// Someone chose Later for this version, or has its file now.
    PutOffUpdate {
        version: String,
    },
    SwitchWorkspace {
        id: WorkspaceId,
    },
    /// Connect now instead of waiting.
    Retry,
    /// The app went to the background, or came back.
    Away {
        away: bool,
    },
    /// Someone's picture or a workspace's; replies with where on this phone it lies.
    Picture {
        id: PictureId,
    },
    /// The shapes a workspace can wear; replies with a list of `LookShape`, by their numbers.
    Looks,
    /// Makes the file at `path`, a PNG or JPEG the app has cut, this person's own picture or the
    /// workspace's.
    SetPicture {
        workspace: bool,
        path: String,
    },
    /// Takes this person's own picture away.
    RemovePicture,
    /// The workspace wears the shape numbered `look` in place of a picture.
    SetLook {
        look: u8,
    },
    /// What this person sets their own status to, all of it.
    SetStatus {
        status: OwnStatus,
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
        due_minute: Option<u16>,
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
    /// Changes what this person wrote under a task.
    EditComment {
        id: CommentId,
        body: String,
    },
    /// What answered it stays; its own place says that it is gone.
    DeleteComment {
        id: CommentId,
    },
    React {
        comment: CommentId,
        reaction: Reaction,
        on: bool,
    },
    /// A label for the tasks of a project. Replies with its id.
    MakeLabel {
        project: ProjectId,
        name: String,
        /// `#RRGGBB`.
        color: String,
    },
    /// `task` can only start once `other` is finished, or whenever it likes.
    WaitFor {
        task: IssueId,
        other: IssueId,
        on: bool,
    },
    /// Replies with a list of `Task`: those that `task` can still be tied to that way, by what
    /// `query` says of them or else the newest first.
    TiesFor {
        task: IssueId,
        tie: Tie,
        #[serde(default)]
        query: String,
    },
    LoadOlderComments {
        task: IssueId,
    },
    StartTimer {
        task: IssueId,
    },
    StopTimer,
    LogMinutes {
        task: IssueId,
        minutes: u32,
        day: Day,
        #[serde(default)]
        note: String,
    },
    /// With a `day` it moves there.
    EditEntry {
        id: TimeEntryId,
        minutes: u32,
        note: String,
        day: Option<Day>,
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
    /// A new milestone of a project, or a release. Replies with its id.
    MakePlan {
        project: ProjectId,
        release: bool,
        name: String,
        about: String,
        day: Option<Day>,
    },
    EditPlan {
        id: MilestoneId,
        name: String,
        about: String,
        day: Option<Day>,
    },
    /// Its tasks stay, without it.
    RemovePlan {
        id: MilestoneId,
    },
    EditProject {
        id: ProjectId,
        change: ProjectChange,
    },
    /// Puts someone in a project, gives them another role there, or takes them out.
    SetProjectRole {
        project: ProjectId,
        user: UserId,
        role: Option<ProjectRole>,
    },
    /// Gives someone another role in the workspace.
    SetRole {
        user: UserId,
        role: RoleId,
    },
    /// Puts someone in another person's team.
    SetTeamLead {
        user: UserId,
        lead: Option<UserId>,
    },
    /// Lets someone see budgets and rates.
    SetFinance {
        user: UserId,
        on: bool,
    },
    /// On every device they use.
    SignOutMember {
        user: UserId,
    },
    /// For someone who lost their phone and the spare codes.
    ResetSecondStep {
        user: UserId,
    },
    /// Replies with `Addressed`: what a typed or pasted text holds.
    CheckAddresses {
        text: String,
    },
    Invite {
        emails: Vec<String>,
        role: RoleId,
        projects: Vec<ProjectId>,
    },
    ResendInvitation {
        id: InvitationId,
    },
    CancelInvitation {
        id: InvitationId,
    },
    /// Replies with the workspace's `InviteLink`.
    InviteLink,
    /// Turns it on or off, or gives it another address. Replies with it as it is then.
    ChangeInviteLink {
        change: InviteLinkChange,
    },
    /// Without an id it is a new one, made from `copy_of`. Replies with its id.
    SaveRole {
        id: Option<RoleId>,
        copy_of: Option<RoleId>,
        name: String,
        about: String,
        rights: Vec<Grant>,
    },
    /// A new sprint, two weeks from the first free day. Replies with its id.
    MakeSprint {
        project: ProjectId,
    },
    /// It runs from today.
    StartSprint {
        id: CycleId,
        name: String,
        goal: String,
        ends: Day,
    },
    EditSprint {
        id: CycleId,
        /// Empty when it goes by its number.
        name: String,
        goal: String,
        starts: Day,
        ends: Day,
    },
    CompleteSprint {
        id: CycleId,
        to: SprintTo,
    },
    /// Its tasks go back to the backlog.
    RemoveSprint {
        id: CycleId,
    },
    /// A release went out today. Its unfinished tasks go to `rest`: another release, this one
    /// again to stay, or none.
    Ship {
        id: MilestoneId,
        rest: Option<MilestoneId>,
    },
    Unship {
        id: MilestoneId,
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
        /// It is there to talk in: it has a call.
        #[serde(default)]
        voice: bool,
        /// Guests can be in it, and `private` says nothing.
        #[serde(default)]
        client: bool,
        #[serde(default)]
        topic: String,
    },
    /// Joins, adds, leaves or takes out: `user` may be this person.
    SetChannelMember {
        channel: ChannelId,
        user: UserId,
        on: bool,
    },
    /// Lets someone in a channel moderate it and its calls too, or no longer.
    SetManager {
        channel: ChannelId,
        user: UserId,
        on: bool,
    },
    /// Times someone out, bans or suspends them.
    KeepOut(KeepOut),
    /// Takes that back.
    LetIn {
        user: UserId,
        what: Keep,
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
        /// The message it replies to, in the same place.
        #[serde(default)]
        reply_to: Option<MessageId>,
        /// Whoever wrote that one is not told.
        #[serde(default)]
        quiet: bool,
        #[serde(default)]
        shout: Option<Shout>,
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
    PinMessage {
        id: MessageId,
        on: bool,
    },
    /// Keeps a message for later.
    SaveMessage {
        id: MessageId,
        on: bool,
    },
    /// The channel is unread from this message on.
    UnreadFrom {
        id: MessageId,
    },
    /// Passes a message on, with `note` above it.
    ForwardMessage {
        id: MessageId,
        #[serde(default)]
        chats: Vec<ChannelId>,
        /// Those without a direct chat yet get one.
        #[serde(default)]
        people: Vec<UserId>,
        #[serde(default)]
        note: String,
    },
    /// Replies with the `Place` of a message, or nothing while it may still arrive.
    FindMessage {
        id: MessageId,
    },
    /// Replies with a list of `Reacted`: who answered a message with what.
    WhoReacted {
        id: MessageId,
    },
    /// Replies with the `EmojiBook`, once `tone` is kept if there is one.
    Emoji {
        #[serde(default)]
        tone: Option<Tone>,
    },
    /// Replies with a list of `Emoji`, the best match first.
    FindEmoji {
        query: String,
    },
    /// Replies with the emoji this person uses most, the most used first.
    OftenUsed,
    /// An emoji went into a text; one that a message was answered with counts by itself.
    UsedEmoji {
        emoji: String,
    },
    /// Replies with the `Draft` of a chat, if something unsent is kept there.
    Draft {
        channel: ChannelId,
        #[serde(default)]
        thread: Option<MessageId>,
    },
    /// Keeps on this phone what was written and not sent; nothing written takes it away.
    SaveDraft {
        channel: ChannelId,
        #[serde(default)]
        thread: Option<MessageId>,
        draft: Draft,
    },
    /// Makes a task of a message and puts its card there; replies with the task's id.
    TaskFromMessage {
        id: MessageId,
        project: ProjectId,
    },
    /// Everything in the channel is read, or everything that told of the answers to `thread`.
    ReadChat {
        channel: ChannelId,
        #[serde(default)]
        thread: Option<MessageId>,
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
    /// Nothing about the channel is told until then; unset, it is told again.
    MuteChat {
        channel: ChannelId,
        #[serde(default)]
        until_ms: Option<i64>,
    },
    /// Its name, topic and how many fit in its call from now on; none is as many as there can be.
    EditChannel {
        channel: ChannelId,
        name: String,
        topic: String,
        #[serde(default)]
        places: Option<u8>,
    },
    ArchiveChannel {
        channel: ChannelId,
    },
    /// Without an `Undo`: out of a private channel nobody lets themselves back in.
    LeaveChannel {
        channel: ChannelId,
    },
    /// Rings people into the call of a channel; one other person in the chat with them, which need
    /// not exist yet: its id is what `OpenDirect` would reply. Replies with a list of `NotRung`.
    Ring {
        channel: ChannelId,
        users: Vec<UserId>,
    },
    /// Makes a private voice channel and rings everyone into it. Without a name it is called after
    /// them. Replies with `Called`.
    CallPeople {
        #[serde(default)]
        name: String,
        users: Vec<UserId>,
    },
    /// Stops ringing `user`, or everyone this person rings into that call.
    StopRing {
        channel: ChannelId,
        #[serde(default)]
        user: Option<UserId>,
    },
    /// Takes the call that rings, or declines it, with a short answer if they like.
    AnswerRing {
        channel: ChannelId,
        accept: bool,
        #[serde(default)]
        said: String,
    },
    /// Declines a call that rings in another workspace than the open one.
    DeclineElsewhere {
        workspace: WorkspaceId,
        channel: ChannelId,
    },
    /// Puts away how a ring went.
    CloseRing {
        channel: ChannelId,
        user: UserId,
    },
    /// Asks for the way into the call of a channel. Replies with a `Door`; what it opens works for
    /// one minute.
    JoinCall {
        channel: ChannelId,
    },
    /// Before this phone sends its screen or camera to the call it is in, and once it no longer does.
    /// The error says why the server gives no place.
    Show {
        channel: ChannelId,
        show: Show,
        on: bool,
    },
    /// Which call this phone is in and how, whenever that changes; no channel once it left.
    InCall {
        #[serde(default)]
        channel: Option<ChannelId>,
        #[serde(default)]
        muted: bool,
        #[serde(default)]
        sound_off: bool,
    },
    /// Does something to someone in a call.
    ModerateCall {
        channel: ChannelId,
        user: UserId,
        action: CallAction,
    },
    /// Whose calls ring for this person.
    SetRingsFrom {
        from: RingsFrom,
    },
    /// Whether calls into this chat ring for this person.
    SetChatRings {
        channel: ChannelId,
        on: bool,
    },
    /// Who writes in a channel: everyone, or `people` of it.
    SetWriters {
        channel: ChannelId,
        everyone: bool,
        #[serde(default)]
        people: Vec<UserId>,
    },
    LoadOlderMessages {
        channel: ChannelId,
        #[serde(default)]
        thread: Option<MessageId>,
    },
    /// Sends the file at `path` on this phone as a message of its own, now or once there is a
    /// connection. Loomis takes the file over; until it is sent the chat shows it in `going`.
    #[serde(rename_all = "camelCase")]
    SendFile {
        channel: ChannelId,
        #[serde(default)]
        thread: Option<MessageId>,
        name: String,
        path: String,
        #[serde(default)]
        reply_to: Option<MessageId>,
        /// Whom it replies to is not told.
        #[serde(default)]
        quiet: bool,
    },
    /// Puts the file at `path` on a task in the same way; its page shows it in `going`.
    AddFile {
        task: IssueId,
        name: String,
        path: String,
    },
    /// The list and the board of `project` show its tasks like this from now on.
    ShowAs {
        project: ProjectId,
        showing: Showing,
    },
    /// The same change to each, taken back as one; those this person may not change stay as they
    /// are. Both reply with how many tasks changed.
    EditTasks {
        ids: Vec<IssueId>,
        change: TaskChange,
    },
    MoveTasks {
        ids: Vec<IssueId>,
        to: TasksTo,
    },
    /// Keeps the filter, the grouping and the order as a view, or as the one with this `id` from
    /// now on. Replies with its id.
    SaveView {
        project: ProjectId,
        #[serde(default)]
        id: Option<ViewId>,
        name: String,
        showing: Showing,
        layout: Layout,
    },
    RemoveView {
        id: ViewId,
    },
    /// Tries a file in `going` again.
    RetryFile {
        id: Uuid,
    },
    /// Takes a file in `going` back. Replies with a `Draft` of what it replied to.
    CancelFile {
        id: Uuid,
    },
    /// An ending that is not typed stays.
    RenameFile {
        id: AttachmentId,
        name: String,
    },
    /// Moves a file of a task to the trash, or brings it back.
    TrashFile {
        id: AttachmentId,
        on: bool,
    },
    /// Replies with where on this phone a picture of the file lies: itself made smaller, or a page
    /// of it, from 1.
    ShowFile {
        id: AttachmentId,
        #[serde(default)]
        page: Option<u32>,
        small: bool,
        /// The file itself will do on a server that makes no smaller pictures.
        #[serde(default)]
        itself: bool,
    },
    /// Replies with `FileWords`.
    ReadFile {
        id: AttachmentId,
    },
    /// Replies with `FileFacts`.
    AboutFile {
        id: AttachmentId,
    },
    /// Writes the file into `folder` and replies with where it lies. One for the app that opens its
    /// kind `outside` is refused when that could run it.
    SaveFile {
        id: AttachmentId,
        name: String,
        folder: String,
        outside: bool,
    },
    /// The documents of `project` show like this from now on.
    ShowDocuments {
        project: ProjectId,
        looking: Looking,
    },
    /// A folder among the documents of a project, in `parent` or at the top. Replies with its id.
    MakeFolder {
        project: ProjectId,
        #[serde(default)]
        parent: Option<FolderId>,
        name: String,
    },
    RenameFolder {
        id: FolderId,
        name: String,
    },
    /// Replies with a list of `FolderPlace`: the tree, with where all of `things` can go.
    PlacesFor {
        things: Vec<Thing>,
    },
    /// Into a folder of the same project, or to its top.
    MoveDocuments {
        things: Vec<Thing>,
        #[serde(default)]
        folder: Option<FolderId>,
    },
    /// Moves them to the trash, or brings them back.
    TrashDocuments {
        things: Vec<Thing>,
        on: bool,
    },
    /// They leave the server for good.
    EraseDocuments {
        things: Vec<Thing>,
    },
    /// Puts the file at `path` among the documents of a project, as `AddFile` does. Replies with
    /// `Taken`, and adds nothing, when the folder has that name already and `same` does not say
    /// what then.
    AddDocument {
        project: ProjectId,
        #[serde(default)]
        folder: Option<FolderId>,
        name: String,
        path: String,
        #[serde(default)]
        same: Option<Same>,
    },
    /// Replies with `FoundFiles`: those with the words of `query` in them that pass the filters, in
    /// one project or all over the workspace. Without a connection there are none.
    SearchFiles {
        query: String,
        #[serde(default)]
        project: Option<ProjectId>,
        #[serde(default)]
        kind: Option<FileKind>,
        #[serde(default)]
        person: Option<UserId>,
    },
    /// Replies with `Storage`: what the workspace keeps. This and the next four are for its owners
    /// and admins.
    Storage,
    /// Replies with `StoredFiles`.
    ListFiles {
        listing: FileListing,
    },
    /// Replies with the `StorageRules`.
    StorageRules,
    SetStorageRules {
        rules: FileRules,
    },
    /// Erases what lies in the trash of the projects this person can see. Replies with how many
    /// files that were.
    EmptyFileTrash,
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
    /// Sets a project's budgets and how it bills, as they were typed. An empty budget is taken
    /// away, one that is not given stays.
    SetBudget {
        project: ProjectId,
        #[serde(default)]
        hours: Option<String>,
        #[serde(default)]
        money: Option<String>,
        #[serde(default)]
        billed: Option<Billed>,
    },
    /// Writes down what a project paid for, or changes the one that `id` names.
    SaveExpense {
        project: ProjectId,
        #[serde(default)]
        id: Option<ExpenseId>,
        day: Day,
        amount: String,
        category: String,
        note: String,
        billable: bool,
    },
    RemoveExpense {
        id: ExpenseId,
    },
    /// Writes down what a project pays for again and again, or changes the one that `id` names.
    SaveSubscription {
        project: ProjectId,
        #[serde(default)]
        id: Option<SubscriptionId>,
        draft: Box<SubscriptionDraft>,
        /// What the sheet opened with, when it changes one: the rest stays as others made it since.
        #[serde(default)]
        opened: Option<Box<SubscriptionDraft>>,
    },
    /// Pauses, resumes or cancels one.
    TurnSubscription {
        id: SubscriptionId,
        state: SubscriptionState,
    },
    ArchiveSubscription {
        id: SubscriptionId,
        archived: bool,
    },
    /// The renewal of `due` was paid: it becomes an expense of today and the date moves on. Only
    /// the first of several calls for one day does anything.
    RenewSubscription {
        id: SubscriptionId,
        due: Day,
    },
    /// What an hour of someone costs and is billed at from a day on, in one project or in every
    /// one without its own. It takes the place of the one that starts that day.
    SaveRate {
        user: UserId,
        #[serde(default)]
        project: Option<ProjectId>,
        cost: String,
        bill: String,
        from: Day,
    },
    RemoveRate {
        id: RateId,
    },
    /// Replies with a `SharedReport`.
    ShareReport {
        of: ReportOf,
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
    #[serde(untagged)]
    Extra(Extra),
    #[serde(untagged)]
    Setup(Setup),
    #[serde(untagged)]
    Triage(Triage),
    #[serde(untagged)]
    Schedule(Schedule),
    #[serde(untagged)]
    GitHub(GitHubCall),
}

/// How one task belongs to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tie {
    /// The other holds it as a step.
    Parent,
    /// It waits for the other.
    WaitsFor,
    /// The other waits for it.
    Blocks,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum TaskChange {
    Title {
        value: String,
    },
    Description {
        value: String,
    },
    Priority {
        value: Priority,
    },
    Assignee {
        value: Option<UserId>,
    },
    Labels {
        value: Vec<LabelId>,
    },
    Kind {
        value: IssueType,
    },
    Due {
        value: Option<Day>,
    },
    /// A day and the time on it; no time is the whole day.
    DueAt {
        day: Day,
        minute: Option<u16>,
    },
    Start {
        value: Option<Day>,
    },
    Estimate {
        value: Option<u16>,
    },
    Archived {
        value: bool,
    },
    Milestone {
        value: Option<MilestoneId>,
    },
    Release {
        value: Option<MilestoneId>,
    },
    Sprint {
        value: Option<CycleId>,
    },
    /// The task it is a step of.
    Parent {
        value: Option<IssueId>,
    },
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
    /// A project's tasks, shown as `ShowAs` says.
    List {
        id: ProjectId,
    },
    Timeline {
        id: ProjectId,
    },
    /// A project's milestones and releases.
    Plans {
        id: ProjectId,
    },
    /// A project's documents, shown as `ShowDocuments` says.
    Documents {
        id: ProjectId,
    },
    Sprints {
        id: ProjectId,
        #[serde(default)]
        order: WaitingOrder,
    },
    /// The repositories of a project, and what happened in them.
    GitHub {
        id: ProjectId,
    },
    /// What GitHub has of a task.
    TaskGit {
        id: IssueId,
    },
    /// What waits for what in a project's plan, and when.
    Schedule {
        id: ProjectId,
    },
    /// What waits on a project's triage, its templates and what repeats.
    Triage {
        id: ProjectId,
    },
    /// What a project is and who is in it.
    Settings {
        id: ProjectId,
    },
    /// The people of the workspace, and who is asked to join.
    People,
    /// One of them, and what can be changed about them.
    Member {
        user: UserId,
    },
    Roles,
    /// This person's own name, job and hours.
    Profile,
    /// What the workspace is called and how it counts days and money.
    Workspace,
    /// Who may sign in to it, and for how long.
    Security,
    /// Where task updates go besides here.
    Connections,
    Inbox,
    Chats,
    /// A channel, or the answers to one message in it.
    Chat {
        channel: ChannelId,
        #[serde(default)]
        thread: Option<MessageId>,
    },
    /// What a channel is and what is kept in it.
    Channel {
        id: ChannelId,
    },
    /// What was decided in every channel this person sees.
    Decisions,
    /// A channel's pinned messages; the channel or its chat has to be open too.
    Pins {
        channel: ChannelId,
    },
    /// The messages this person keeps for later.
    Saved,
    /// What rings, and whom this person rings: to be watched all the time.
    Calls,
    /// The call of a channel.
    Voice {
        channel: ChannelId,
    },
    /// Someone, in a channel if there is one, and what can be done with them.
    Person {
        user: UserId,
        #[serde(default)]
        channel: Option<ChannelId>,
    },
    Time,
    Reports,
    /// How work moves through a project, or through all of them, over four weeks or eight.
    Insights {
        #[serde(default)]
        project: Option<ProjectId>,
        weeks: u16,
    },
    /// What a project may cost and costs, for people who may see money.
    Budget {
        id: ProjectId,
    },
    /// What a project pays for again and again, for people who may see money.
    Subscriptions {
        id: ProjectId,
    },
    /// What an hour of everyone costs, for those who set it.
    Rates,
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
    List(ListData),
    Task(Box<TaskData>),
    Timeline(TimelineData),
    Plans(PlansData),
    Documents(DocumentsData),
    Sprints(SprintsData),
    Triage(TriageData),
    Schedule(ScheduleData),
    GitHub(GitHubData),
    TaskGit(TaskGitData),
    Settings(Box<SettingsData>),
    People(PeopleData),
    Member(Box<MemberData>),
    Roles(RolesData),
    Profile(ProfileData),
    Workspace(Box<WorkspaceData>),
    Security(SecurityData),
    Connections(ConnectionsData),
    Inbox(InboxData),
    Chats(ChatsData),
    Chat(Box<ChatData>),
    Channel(Box<ChannelData>),
    Decisions(DecisionsData),
    Kept(KeptData),
    Calls(CallsData),
    Voice(Box<VoiceData>),
    Person(Box<PersonData>),
    Time(TimeData),
    Reports(ReportsData),
    Insights(Box<InsightsData>),
    Budget(Box<BudgetData>),
    Subscriptions(Box<SubscriptionsData>),
    Rates(RatesData),
    Compose(ComposeData),
    /// A watched project or task that is gone, or was never this person's to see.
    Gone {
        screen: Screen,
    },
    /// A sentence to show briefly: a change the server refused, say.
    Notice {
        text: String,
    },
    /// A newer Loomis is out.
    Update(Newer),
}

/// What came of a look for a newer version than `running`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Looked {
    pub running: String,
    pub newer: Option<Newer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Newer {
    pub version: String,
    /// What is new in it.
    pub page: String,
    /// The file that puts it on an Android phone. `None` when nobody vouches for one: the page is
    /// all there is.
    pub file: Option<NewerFile>,
    /// Whether to ask about it now; else it only waits on Today.
    pub asks: bool,
}

/// An app file as it was signed; one of another size or sum is not it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewerFile {
    pub address: String,
    pub size: u64,
    pub sha256: String,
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
        mark: Mark,
        /// Whether this person may change that mark.
        dresses: bool,
        /// The settings this person has besides their own.
        offers: Vec<Offer>,
        /// The workspace's own emoji, by name.
        #[serde(default)]
        emoji: Vec<OwnEmoji>,
        /// Whether this person may add and remove them.
        #[serde(default)]
        adds_emoji: bool,
        me: Box<Person>,
        /// What they set their status to.
        status: OwnStatus,
        status_texts: Box<StatusTexts>,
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
        /// Whether this person may see money.
        #[serde(default)]
        sees_money: bool,
        /// Whether they set what an hour of everyone costs.
        #[serde(default)]
        sets_rates: bool,
    },
}

/// What the text of one's own status may be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusTexts {
    /// How many characters it may have.
    pub longest: usize,
    /// Texts to take instead of writing one.
    pub quick: Vec<QuickText>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickText {
    pub text: String,
    /// For how long it stands; none is until the day is over.
    pub minutes: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceChoice {
    pub id: WorkspaceId,
    pub name: String,
    pub mark: Mark,
    /// Unknown until the server lists the workspaces.
    pub role: Option<WorkspaceRole>,
    /// What one has to do before it opens, in words.
    pub needs: Option<String>,
}

/// What stands for a workspace: its picture, or the shape numbered `look` until that is here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub picture: Option<PictureId>,
    pub look: u8,
}

impl Mark {
    pub(crate) fn of(id: WorkspaceId, picture: Option<PictureId>, look: Option<u8>) -> Self {
        Self {
            picture,
            look: look.unwrap_or_else(|| usual_look(id)),
        }
    }
}

/// A shape on its ground, drawn in a square of 64. The two forms are SVG path data, white; the
/// ground shows through the back one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LookShape {
    /// `0xRRGGBB` at the top left and at the bottom right.
    pub from: u32,
    pub to: u32,
    pub back: &'static str,
    pub front: &'static str,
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
    /// This sign-in does not open the workspace: another address, another way in, or a new sign-in.
    SignIn,
    /// The workspace asks for the code of the second step.
    SecondStep,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: UserId,
    pub name: String,
    /// Which avatar colour they have, counting from 0; the app wraps round its palette.
    pub slot: usize,
    pub picture: Option<PictureId>,
    /// The sign on their picture.
    pub presence: Presence,
}

/// What stands beside that sign in words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub presence: Presence,
    /// When do not disturb ends.
    pub until_ms: Option<i64>,
    pub text: String,
    pub last_seen_ms: Option<i64>,
}

impl From<Shown> for Status {
    fn from(shown: Shown) -> Self {
        Self {
            presence: shown.presence,
            until_ms: shown.until_ms,
            text: shown.text,
            last_seen_ms: shown.last_seen_ms,
        }
    }
}

/// What a person chose about their own status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnStatus {
    pub choice: Choice,
    #[serde(default)]
    pub until_ms: Option<i64>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub text_until_ms: Option<i64>,
    #[serde(default)]
    pub hides_last_seen: bool,
}

impl From<ChosenStatus> for OwnStatus {
    fn from(chosen: ChosenStatus) -> Self {
        Self {
            choice: chosen.choice,
            until_ms: chosen.until_ms,
            text: chosen.text,
            text_until_ms: chosen.text_until_ms,
            hides_last_seen: chosen.hides_last_seen,
        }
    }
}

impl From<OwnStatus> for ChosenStatus {
    fn from(own: OwnStatus) -> Self {
        Self {
            choice: own.choice,
            until_ms: own.until_ms,
            text: own.text,
            text_until_ms: own.text_until_ms,
            hides_last_seen: own.hides_last_seen,
        }
    }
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
#[expect(
    clippy::struct_excessive_bools,
    reason = "separate facts the app draws"
)]
pub struct Task {
    pub id: IssueId,
    /// "WEB-12", or the project's key alone until the server numbers it.
    pub key: String,
    pub title: String,
    pub project: ProjectRef,
    pub state: State,
    pub priority: Priority,
    /// Its priority and its date ask for work on it now.
    pub pressing: bool,
    pub assignee: Option<Person>,
    pub labels: Vec<Label>,
    pub due: Option<Day>,
    /// The time it is due on that day, in minutes after midnight.
    pub due_minute: Option<u16>,
    pub due_group: DueGroup,
    pub estimate: Option<u16>,
    pub subtasks: Progress,
    /// Whether this person may change it.
    pub can_edit: bool,
    /// Whether this person may also change its dates.
    pub can_plan: bool,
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
    /// What a status is in any project, in workflow order: the columns of a board of these tasks.
    pub stages: Vec<Stage>,
    pub timer: Option<Timer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stage {
    pub name: String,
    pub category: StatusCategory,
    /// The statuses that are this one, of the projects these tasks are in.
    pub states: Vec<StageState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageState {
    pub project: ProjectId,
    pub state: State,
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
    /// Archived ones this person can bring back.
    pub archived: Vec<ProjectRef>,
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
    /// Whether its budget opens for this person.
    #[serde(default)]
    pub budget: bool,
    /// Whether its subscriptions open for this person.
    #[serde(default)]
    pub subscriptions: bool,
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
    /// Which of its tasks the columns hold.
    pub showing: Showing,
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
    pub milestone: Option<PlanRef>,
    pub release: Option<PlanRef>,
    pub archived: bool,
    /// Whether it waits on triage.
    pub triage: bool,
    pub parent: Option<Task>,
    pub subtasks: Vec<Task>,
    pub blocked_by: Vec<Task>,
    /// Those that wait for it.
    pub blocking: Vec<Task>,
    pub logged_minutes: u32,
    pub kind: IssueType,
    pub sprint: Option<SprintRef>,
    pub options: Options,
    /// Oldest first. Whoever can comment can add one.
    pub files: Vec<TaskFile>,
    /// Its files in the trash, by name.
    pub trashed: Vec<TaskFile>,
    /// Those on their way onto it from this phone.
    pub going: Vec<Going>,
    /// Oldest first.
    pub comments: Vec<Comment>,
    /// False until the server sent them.
    pub comments_loaded: bool,
    /// Something about it is new to this person, and is here to be read.
    pub news: bool,
    pub older_comments: bool,
    /// What happened to it, newest first.
    pub changes: Vec<TaskChanged>,
    /// The server has more of them than it sent.
    pub older_changes: bool,
    pub can_comment: bool,
}

/// One change of a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskChanged {
    /// `None` for an integration, or someone unknown here.
    pub who: Option<Person>,
    /// "Asha Gurung", "An integration" or "Former member".
    pub name: String,
    /// "moved it from Todo to In progress".
    pub did: String,
    pub at_ms: i64,
}

/// What a project's tasks can be set to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    pub states: Vec<State>,
    pub labels: Vec<Label>,
    pub people: Vec<Person>,
    pub milestones: Vec<PlanRef>,
    pub releases: Vec<PlanRef>,
    /// Those that are not completed, by day.
    pub sprints: Vec<SprintRef>,
    /// Whether this person can add a label.
    pub can_label: bool,
    /// Whether this person may give tasks dates.
    pub can_plan: bool,
}

/// A milestone or release that a task can name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanRef {
    pub id: MilestoneId,
    pub name: String,
    pub day: Option<Day>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlansData {
    pub today: Day,
    pub project: ProjectRef,
    /// Late ones first, reached ones last.
    pub milestones: Vec<Plan>,
    pub releases: Vec<Plan>,
    /// Whether this person may make and change them.
    pub can_plan: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub id: MilestoneId,
    pub name: String,
    /// What it is for, in a line; may be empty.
    pub about: String,
    pub day: Option<Day>,
    /// The day a release went out.
    pub released: Option<Day>,
    pub done: u32,
    pub total: u32,
    pub reach: Reach,
    /// Open ones first.
    pub tasks: Vec<Task>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "separate facts the app draws"
)]
pub struct Comment {
    pub id: CommentId,
    pub author: Option<Person>,
    pub parent: Option<CommentId>,
    /// Markdown; empty for a deleted one.
    pub body: String,
    pub created_ms: i64,
    pub edited: bool,
    pub deleted: bool,
    pub can_edit: bool,
    pub can_delete: bool,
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
    /// A message told everyone in its channel.
    Shouted,
    /// They missed a call.
    Called,
    /// The message they asked to be reminded of.
    Reminded,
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
    /// Something a project pays for renews soon.
    Renewal,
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
    /// What it is about: a task, a message, a week or a renewal.
    pub task: Option<Task>,
    pub message: Option<Place>,
    pub week: Option<WeekRef>,
    #[serde(default)]
    pub renewal: Option<RenewalRef>,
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
    /// The message itself.
    pub message: Option<MessageId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatsData {
    /// The newest word first.
    pub chats: Vec<Chat>,
    /// Whom this person may write to, by name.
    pub people: Vec<Colleague>,
    pub can_create: bool,
    /// The server has calls, so a channel can be one to talk in.
    pub voice: bool,
    /// How many messages are kept for later.
    pub saved: usize,
    /// How many messages wait to be sent or are brought back.
    #[serde(default)]
    pub waiting: usize,
    /// The favourites, if there are any, and this person's groups. No chat is in two of them.
    #[serde(default)]
    pub groups: Vec<Kin>,
}

/// A channel or a direct chat as lists and headers show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "separate facts the app draws"
)]
pub struct Chat {
    pub id: ChannelId,
    pub kind: ChannelKind,
    /// The other person's name in a direct one.
    pub name: String,
    pub topic: String,
    pub person: Option<Person>,
    /// Theirs.
    pub status: Option<Status>,
    pub people: usize,
    pub last: Option<LastWord>,
    pub unread: usize,
    pub notify: Notify,
    /// Nothing about it is told until then.
    pub muted_until: Option<i64>,
    /// Nothing about it is told now, for a while or for good.
    pub quiet: bool,
    /// This person lets calls into it ring; while it is `quiet` they do not all the same.
    pub rings: bool,
    /// It can have a call.
    pub calls: bool,
    /// It is a channel to talk in.
    pub voice: bool,
    /// Who is in its call now, the first one first.
    pub in_call: Vec<Person>,
    /// Something was written here and not sent.
    pub draft: bool,
    /// This person is in it, and it is not archived.
    pub joined: bool,
    pub can_post: bool,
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
    pub status: Status,
    /// Of the channels, they can only be in those for clients.
    pub guest: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "separate facts the app draws"
)]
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
    /// Only chosen people write here.
    pub chosen: bool,
    /// How many messages are pinned.
    pub pins: usize,
    /// What the message says that was pinned last, in one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<String>,
    /// How many messages here this person has not read, muted or not, and the first of them.
    pub news: usize,
    pub first_new: Option<MessageId>,
    /// Whom `@everyone` and `@here` tell, for someone who may write them.
    pub shout: Option<ShoutSize>,
    /// Who writes here, for someone who may change that.
    pub writers: Option<WhoWrites>,
    /// This person's files that are not sent yet.
    pub going: Vec<Going>,
    /// How many of this person's messages here wait for their time.
    #[serde(default)]
    pub waiting: usize,
}

/// All times are by this device's clock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallsData {
    /// What rings now, the first one first.
    pub coming: Vec<Coming>,
    /// Whom this person rings, and how it went for those they rang.
    pub going: Vec<Rings>,
    pub rings_from: RingsFrom,
    /// What can be said with one touch when declining.
    pub answers: Vec<String>,
    /// How far the server's clock is ahead of this device's: push tells times by that one.
    #[serde(default)]
    pub ahead_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Coming {
    pub channel: ChannelId,
    /// The channel's name, or the other person's in a direct one.
    pub name: String,
    pub by: Person,
    /// It ends by itself then.
    pub until_ms: i64,
    /// This person is in another call: a small card, one soft sound, no ringtone.
    pub soft: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rings {
    pub channel: ChannelId,
    pub person: Person,
    pub until_ms: i64,
    pub went: RingWent,
    /// What they answered when they declined; may be empty.
    pub said: String,
    /// Until when they are not to be disturbed, if they said so.
    pub quiet_until: Option<i64>,
    /// They are in another call.
    pub in_call: bool,
    /// They were rung too often: not before then.
    pub again_ms: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RingWent {
    Rings,
    Accepted,
    Declined,
    NoAnswer,
    /// They are not to be disturbed: it did not ring.
    Quiet,
}

/// A call as its line in the chat shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallLine {
    pub went: CallWent,
    pub began_ms: i64,
    /// Since when there were two in it: from here to the end it lasted.
    pub met_ms: Option<i64>,
    pub ended_ms: Option<i64>,
    /// Who was in it, the first one first.
    pub people: Vec<Person>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallWent {
    Runs,
    Over,
    /// Nobody came.
    Missed,
}

/// Someone who was not rung.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotRung {
    pub user: UserId,
    /// They are in this very call: just join it.
    pub here: bool,
    /// A sentence to show.
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Called {
    pub channel: ChannelId,
    pub refused: Vec<NotRung>,
}

/// How many people a message to all of them tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShoutSize {
    pub everyone: usize,
    pub here: usize,
    /// Telling more than this asks first.
    pub asks_above: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhoWrites {
    pub everyone: bool,
    pub people: Vec<UserId>,
    /// Who can be chosen, by name.
    pub members: Vec<Person>,
}

/// Pinned messages of a channel, or those kept for later without one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptData {
    pub channel: Option<ChannelId>,
    /// The last pinned or kept first.
    pub items: Vec<Kept>,
    /// Beside what is saved: what this person sends later, and what they are told of again, the
    /// next one first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<Waiting>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reminders: Vec<Kept>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub message: Message,
    pub place: Place,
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
    /// `text` as it is drawn.
    pub body: Vec<Block>,
    /// All of the message in one line, for where only that fits; hidden words stay hidden.
    pub said: String,
    /// It is a few emoji and nothing else, which show large.
    pub large: bool,
    /// What happened, for a line that nobody wrote: "Ravi pinned a message".
    pub event: Option<String>,
    /// The call that this line is about.
    pub call: Option<CallLine>,
    pub reply: Option<Replied>,
    /// The message it passes on: who said it, and what.
    pub shared: Option<Quote>,
    pub created_ms: i64,
    pub edited: bool,
    pub deleted: bool,
    pub decided: bool,
    pub pinned: bool,
    /// Kept for later.
    pub saved: bool,
    /// When this person is told of it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remind_ms: Option<i64>,
    /// The server has not answered yet.
    pub sending: bool,
    pub task: Option<Task>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll: Option<Poll>,
    pub files: Vec<File>,
    pub reactions: Vec<EmojiCount>,
    pub replies: u32,
    pub can_edit: bool,
    pub can_delete: bool,
    /// Reply to it, and answer it with an emoji.
    pub can_answer: bool,
    /// Pin it, mark it as a decision, make a task of it.
    pub can_mark: bool,
    pub can_forward: bool,
}

/// The message that one replies to, as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replied {
    pub id: MessageId,
    pub state: RepliedState,
    pub author: Option<Person>,
    /// One line; "Photo" or "File" when it has no words.
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepliedState {
    Here,
    Deleted,
    /// It was asked for.
    Loading,
}

/// A part of a message's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Block {
    Text {
        spans: Vec<Span>,
    },
    Quote {
        spans: Vec<Span>,
    },
    List {
        /// The first number, for a list that has them.
        from: Option<u32>,
        items: Vec<Vec<Span>>,
    },
    Code {
        language: String,
        text: String,
    },
}

/// Words that look alike, and what a press on them opens. What is not so is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "separate facts the app draws"
)]
pub struct Span {
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub struck: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub code: bool,
    /// Shown once it is pressed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// The address it opens. One that is not `text` itself is shown before it opens: words can lie.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<IssueId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<MessageId>,
    /// It names someone, and `me` whether that is this person.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub person: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub me: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Quote {
    pub id: MessageId,
    pub author: String,
    pub text: String,
    pub body: Vec<Block>,
    pub created_ms: Option<i64>,
    pub files: Vec<File>,
    /// Where it stands, for someone who reads that channel.
    pub place: Option<Place>,
}

/// What was written in a chat and not sent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Draft {
    /// With first names, as in a message.
    pub text: String,
    pub mentions: Vec<UserId>,
    pub reply_to: Option<MessageId>,
    pub quiet: bool,
}

/// Everyone who answered a message with one emoji.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reacted {
    pub emoji: String,
    pub people: Vec<Person>,
}

/// The skin of the hands and people among emoji.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tone {
    None,
    Light,
    MediumLight,
    Medium,
    MediumDark,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Emoji {
    pub glyph: String,
    pub name: String,
    /// What stands for it in a text, between colons.
    pub code: String,
}

/// Every emoji there is, in the chosen skin tone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmojiBook {
    pub tone: Tone,
    pub often: Vec<String>,
    pub groups: Vec<EmojiGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmojiGroup {
    pub name: String,
    pub emoji: Vec<Emoji>,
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
    /// What they wrote with it; empty for nothing.
    pub note: String,
    /// All its time; absent only from an older server.
    pub minutes: Option<u32>,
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

#[cfg(test)]
mod tests;
