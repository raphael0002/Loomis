//! Client write requests. The server validates, applies and acknowledges each one.
use domain::{
    AttachmentId, Cadence, ChannelId, ChannelKind, CommentId, CycleId, Day, ExpenseId, Filter,
    FolderId, GitLinkId, Grouping, Health, InvitationId, IssueId, IssueType, LabelId, Layout, Link,
    LinkedMoves, MessageId, MilestoneId, MilestoneKind, NotificationId, Notify, Order, PlanItem,
    Priority, ProjectId, ProjectRole, RateId, Reaction, RecurringId, RepoId, Rights, RingsFrom,
    RoleId, Shout, SortKey, Span, SubscriptionId, SubscriptionKind, SubscriptionState, TemplateId,
    TimeEntryId, UserId, ViewId, Visibility, WebhookId, WorkflowStateId, WorkspaceRole, Writers,
    edited_anchor, renewal_anchor,
};
use serde::{Deserialize, Serialize};

use crate::{
    Billing, BudgetKind, ChannelLayout, GitKind, GitState, Provider, SubscriptionRow, VoiceNote,
    WebhookKind,
};
use uuid::Uuid;

/// A credential on the wire: sent as a plain string, never printed by `Debug`, so a logged op
/// does not leak it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// `id` is the client mutation id: retries with the same id apply once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mutation {
    pub id: Uuid,
    pub op: Op,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Op {
    CreateProject {
        id: ProjectId,
        key: String,
        name: String,
        color: String,
        visibility: Visibility,
        /// IDs for its `domain::DEFAULT_STATES`, in that order, so issues can go into it before
        /// the server answers. Any other number of them and the server makes its own.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        states: Vec<WorkflowStateId>,
    },
    /// The server assigns the issue number.
    CreateIssue {
        id: IssueId,
        project: ProjectId,
        title: String,
        description_md: String,
        state: WorkflowStateId,
        issue_type: IssueType,
        priority: Priority,
        assignee: Option<UserId>,
        sort_key: SortKey,
    },
    UpdateIssue {
        id: IssueId,
        patch: IssuePatch,
    },
    MoveIssue {
        id: IssueId,
        state: WorkflowStateId,
        sort_key: SortKey,
    },
    /// Creates the caller's view or replaces it whole (last writer wins).
    SaveView {
        id: ViewId,
        project: ProjectId,
        name: String,
        filter: Filter,
        grouping: Grouping,
        order: Order,
        layout: Layout,
    },
    /// Deleting a view archives it, so Undo can bring it back.
    ArchiveView {
        id: ViewId,
        archived: bool,
    },
    /// Lets `email` sign in as a member. `user` is client-made; an email that already has an
    /// account keeps that account's id. `name` is shown until their first sign-in.
    InviteMember {
        user: UserId,
        email: String,
        name: String,
        role: WorkspaceRole,
    },
    SetMemberRole {
        user: UserId,
        role: WorkspaceRole,
    },
    /// Members are never deleted; archiving ends their access and keeps their history.
    ArchiveMember {
        user: UserId,
        archived: bool,
        /// Why; they see it when they sign in.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        reason: String,
    },
    /// They write, react, speak and ring nowhere until then; `None` lifts it.
    TimeOut {
        user: UserId,
        /// Server time, milliseconds since 1970: `domain::can_time_out_until`.
        until_ms: Option<i64>,
        reason: String,
    },
    /// Out of a channel and its call, and not in again until it is lifted (`on: false`).
    BanFromChannel {
        channel: ChannelId,
        user: UserId,
        on: bool,
        reason: String,
    },
    /// Suspends a member and refuses invitations to their email, until then or until it is lifted
    /// (`on: false`), which lets them back in.
    BanFromWorkspace {
        user: UserId,
        on: bool,
        until_ms: Option<i64>,
        reason: String,
    },
    /// Lets someone in a channel moderate it and its calls too, or no longer.
    SetChannelManager {
        channel: ChannelId,
        user: UserId,
        on: bool,
    },
    /// Most people in the call of a voice channel; `None` for `domain::VOICE_MAX`.
    SetCallPlaces {
        channel: ChannelId,
        most: Option<u8>,
    },
    /// Deletes what someone wrote in the last `days` (one of `domain::WIPE_DAYS`), in one channel or
    /// in all that the caller moderates; `None` brings back what this deleted. For whoever may ban
    /// them there.
    WipeMessages {
        user: UserId,
        channel: Option<ChannelId>,
        days: Option<u8>,
    },
    /// Whose calls ring for the caller.
    SetRingsFrom {
        from: RingsFrom,
    },
    /// Whether calls into a channel ring for the caller.
    SetChannelRings {
        channel: ChannelId,
        on: bool,
    },
    /// `None` takes the member out of the project.
    SetProjectRole {
        project: ProjectId,
        user: UserId,
        role: Option<ProjectRole>,
    },
    /// `parent` is a top-level comment on the same issue: replies nest one level.
    CreateComment {
        id: CommentId,
        issue: IssueId,
        parent: Option<CommentId>,
        body_md: String,
    },
    EditComment {
        id: CommentId,
        body_md: String,
    },
    /// Deleting a comment archives it; `archived: false` is its Undo.
    ArchiveComment {
        id: CommentId,
        archived: bool,
    },
    /// Adds (`on`) or removes the caller's `reaction`.
    React {
        comment: CommentId,
        reaction: Reaction,
        on: bool,
    },
    /// Marks the caller's own notifications read or unread.
    ReadNotifications {
        ids: Vec<NotificationId>,
        read: bool,
    },
    /// A label anyone who creates issues in `project` may then put on them.
    CreateLabel {
        id: LabelId,
        project: ProjectId,
        name: String,
        color: String,
    },
    /// Project managers only.
    CreateMilestone {
        id: MilestoneId,
        project: ProjectId,
        name: String,
        target: Option<Day>,
        sort_key: SortKey,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        description: String,
        #[serde(default, skip_serializing_if = "crate::row::unset")]
        kind: MilestoneKind,
    },
    /// Project managers only: a milestone's or release's words, day, or that it shipped.
    UpdateMilestone {
        id: MilestoneId,
        patch: MilestonePatch,
    },
    /// When a milestone should be reached, or none; project managers only.
    SetMilestoneTarget {
        id: MilestoneId,
        target: Option<Day>,
    },
    /// Project managers only. Cycles in a project never overlap.
    CreateCycle {
        id: CycleId,
        project: ProjectId,
        starts: Day,
        ends: Day,
    },
    /// Undo of creating a cycle; `archived: false` brings it back if no other cycle took its days.
    ArchiveCycle {
        id: CycleId,
        archived: bool,
    },
    /// Project managers only: a cycle's name, goal or days. A completed cycle keeps its days.
    UpdateCycle {
        id: CycleId,
        patch: CyclePatch,
    },
    /// Project managers only: ends a cycle now and moves its unfinished issues `to` another cycle
    /// of the project, or to the backlog.
    CompleteCycle {
        id: CycleId,
        to: Option<CycleId>,
        /// Set by Undo: opens the cycle again and brings these issues back from `to`. One that
        /// has moved on since then stays where it is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        undo: Option<Vec<IssueId>>,
    },
    /// Removing an attachment archives it; `archived: false` is its Undo.
    ArchiveAttachment {
        id: AttachmentId,
        archived: bool,
    },
    RenameAttachment {
        id: AttachmentId,
        name: String,
    },
    /// Deletes a removed file for good, before its time. For whoever may purge; there is no Undo.
    EraseAttachment {
        id: AttachmentId,
    },
    /// Puts a document in a folder of its project, or at the top.
    MoveAttachment {
        id: AttachmentId,
        folder: Option<FolderId>,
    },
    /// A folder for documents. Where its name is taken it gets a number, as does one that is
    /// renamed, moved or brought back.
    CreateFolder {
        id: FolderId,
        project: ProjectId,
        parent: Option<FolderId>,
        name: String,
    },
    RenameFolder {
        id: FolderId,
        name: String,
    },
    MoveFolder {
        id: FolderId,
        parent: Option<FolderId>,
    },
    /// Removes a folder with all that lies in it; `archived: false` is its Undo.
    ArchiveFolder {
        id: FolderId,
        archived: bool,
    },
    /// Deletes a removed folder and what lies in it for good. For whoever may purge; no Undo.
    EraseFolder {
        id: FolderId,
    },
    /// Deletes an archived issue for good. Admins and owners only; there is no Undo.
    PurgeIssue {
        id: IssueId,
    },
    /// Starts your timer on an issue, stopping any other you have running. `day` is your local
    /// date; the server stamps the time.
    StartTimer {
        id: TimeEntryId,
        issue: IssueId,
        day: Day,
    },
    /// Stops a running timer; under a minute it logs nothing.
    StopTimer {
        id: TimeEntryId,
    },
    /// Time logged by hand.
    LogTime {
        id: TimeEntryId,
        issue: IssueId,
        day: Day,
        minutes: u16,
        note: String,
        billable: bool,
        /// When the work began, on `day` (milliseconds since 1970); none when nobody said.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        started_ms: Option<i64>,
    },
    /// Changes your entry: its minutes, whether it is billed, its note, its day and when it began
    /// (on that day; an entry that has a start moves with a new one). Or archives it
    /// (`archived: false` is its Undo).
    UpdateTimeEntry {
        id: TimeEntryId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        billable: Option<bool>,
        #[serde(default)]
        minutes: Option<u16>,
        #[serde(default)]
        archived: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        day: Option<Day>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        started_ms: Option<Set<i64>>,
    },
    /// A member's cost rate (minor units per hour, workspace currency) from `from` on, by
    /// default or for one project. Finance admins only.
    SetRate {
        id: RateId,
        user: UserId,
        #[serde(default)]
        project: Option<ProjectId>,
        cost_minor: i64,
        #[serde(default)]
        bill_minor: Option<i64>,
        from: Day,
    },
    /// Removes a rate; `archived: false` is its Undo.
    ArchiveRate {
        id: RateId,
        archived: bool,
    },
    /// Sets a project's budget of `kind` (minutes, or minor units of the workspace currency);
    /// `None` clears it.
    SetBudget {
        project: ProjectId,
        kind: BudgetKind,
        #[serde(default)]
        amount: Option<i64>,
    },
    /// Gives or takes a member's access to rates, costs and money budgets.
    SetFinanceAccess {
        user: UserId,
        on: bool,
    },
    /// Logs a project expense in the workspace currency; finance members only.
    AddExpense {
        id: ExpenseId,
        project: ProjectId,
        day: Day,
        amount_minor: i64,
        category: String,
        #[serde(default)]
        note: String,
        #[serde(default)]
        billable: bool,
    },
    /// Changed fields only; absent = unchanged. `archived` is the Undo of a removal.
    UpdateExpense {
        id: ExpenseId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        amount_minor: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        billable: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        archived: Option<bool>,
    },
    /// Adds what a project pays for again and again, in the workspace currency; whoever may log its
    /// expenses, like the two below.
    AddSubscription {
        id: SubscriptionId,
        project: ProjectId,
        fields: SubscriptionFields,
    },
    /// Changes, pauses, cancels or archives one, or takes any of that back.
    UpdateSubscription {
        id: SubscriptionId,
        patch: SubscriptionPatch,
    },
    /// The renewal of `due` was paid: writes it as the expense `expense` of `day` and moves the
    /// date on. Nothing happens for one that was recorded before.
    RenewSubscription {
        id: SubscriptionId,
        due: Day,
        expense: ExpenseId,
        day: Day,
        /// Set by Undo: archives that expense and has `due` wait again, if nothing moved it since.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        undo: bool,
    },
    /// How a project bills its work, with the fee for a fixed fee; `None` clears the fee.
    SetBilling {
        project: ProjectId,
        billing: Billing,
        #[serde(default)]
        fee_minor: Option<i64>,
    },
    /// Sends your own week (Monday to Sunday) for approval; its time locks until decided.
    SubmitWeek {
        week_start: Day,
        #[serde(default)]
        note: String,
    },
    /// Takes back your own week before anyone decided it; its time may change again.
    WithdrawWeek {
        week_start: Day,
    },
    /// An admin's decision on someone's submitted week: approving or rejecting it.
    DecideWeek {
        user: UserId,
        week_start: Day,
        approved: bool,
        #[serde(default)]
        note: String,
        /// The time of the week as whoever decides saw it; an older app does not say.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        minutes: Option<u32>,
    },
    /// A saved shape for new issues in a project; anyone who may create issues there.
    CreateTemplate {
        id: TemplateId,
        project: ProjectId,
        name: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        description_md: String,
        issue_type: IssueType,
        priority: Priority,
        #[serde(default)]
        labels: Vec<LabelId>,
        #[serde(default)]
        estimate: Option<u16>,
    },
    /// Removing a template archives it; `archived: false` is its Undo and also archives its
    /// recurring issues' future work until they are restored.
    ArchiveTemplate {
        id: TemplateId,
        archived: bool,
    },
    /// Makes an issue from a template, with all its fields.
    CreateIssueFromTemplate {
        id: IssueId,
        template: TemplateId,
        state: WorkflowStateId,
        sort_key: SortKey,
    },
    /// Sends an issue to Triage, accepts it into the project's Todo, or declines (archives) it.
    TriageIssue {
        id: IssueId,
        action: TriageAction,
    },
    /// Makes an issue from `template` every `every_days` days from `starts_on`; project
    /// managers only.
    CreateRecurring {
        id: RecurringId,
        project: ProjectId,
        template: TemplateId,
        starts_on: Day,
        every_days: u32,
    },
    /// Removing a recurrence archives it; `archived: false` is its Undo.
    ArchiveRecurring {
        id: RecurringId,
        archived: bool,
    },
    /// `blocked` waits on `blocker`, both in one project; a dependency that would close a loop
    /// is refused.
    AddDependency {
        blocker: IssueId,
        blocked: IssueId,
    },
    RemoveDependency {
        blocker: IssueId,
        blocked: IssueId,
    },
    /// Moves a task or milestone on the timeline, and the tasks linked after it as their project
    /// says. `skip_days_off` plans around the company calendar.
    Reschedule {
        item: PlanItem,
        to: Span,
        skip_days_off: bool,
    },
    /// Links two of a project's tasks, or a task and a milestone, or changes the link they have;
    /// the later one moves if the link needs it. One that would close a loop is refused.
    LinkTasks {
        link: Link<PlanItem>,
        skip_days_off: bool,
    },
    UnlinkTasks {
        before: PlanItem,
        after: PlanItem,
    },
    /// Puts back dates and at most one link exactly as they were, moving nothing else: the Undo
    /// of the three above.
    RestorePlan {
        dates: Vec<PlanDates>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<LinkState>,
    },
    /// Linked changes never move locked dates.
    LockDates {
        item: PlanItem,
        locked: bool,
    },
    /// The days the company works, Monday first, and how long one is; owners and admins only.
    SetWorkWeek {
        week: [bool; 7],
        day_minutes: u16,
    },
    /// Names a company day off, or with no name makes it a normal day again; owners and admins
    /// only.
    SetDayOff {
        day: Day,
        name: Option<String>,
    },
    /// Changes a role, or with `copy_of` makes a custom one that starts as a copy of another.
    SaveRole {
        id: RoleId,
        copy_of: Option<RoleId>,
        name: String,
        description: String,
        rights: Rights,
        /// How many permissions of `Permission::ALL` the app knows; unset, `Permission::FIRST`.
        /// The server leaves the others as they are.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        known: Option<usize>,
    },
    AssignRole {
        user: UserId,
        role: RoleId,
    },
    /// Puts a member in someone's team, or in nobody's.
    SetLead {
        user: UserId,
        lead: Option<UserId>,
    },
    /// Emails an invitation; its address becomes a member by signing in while it lasts.
    Invite {
        id: InvitationId,
        email: String,
        role: RoleId,
        projects: Vec<ProjectId>,
    },
    /// Sends it again with a new link; the old one stops working.
    ResendInvitation {
        id: InvitationId,
    },
    /// `cancelled: false` is its Undo.
    CancelInvitation {
        id: InvitationId,
        cancelled: bool,
    },
    /// Has a member sign in again for this workspace, on every device.
    SignOutMember {
        user: UserId,
    },
    /// Your own name, everywhere you are a member, and your title and usual day in this
    /// workspace: minutes from midnight, both or neither.
    SetProfile {
        name: String,
        title: String,
        starts: Option<u16>,
        ends: Option<u16>,
    },
    /// The hours a member agreed to work a week, in minutes; whoever manages members.
    SetWeekHours {
        user: UserId,
        minutes: u16,
    },
    /// Whoever runs the workspace only, like the next one.
    RenameWorkspace {
        name: String,
    },
    /// After how many days without use its people's sign-ins end (`domain::IDLE_DAYS`, or never),
    /// and the sign-in methods that open it, the caller's own among them.
    SetSecurity {
        idle_days: Option<u16>,
        providers: Vec<Provider>,
    },
    /// Who else gets in, beside `SetSecurity`: only addresses of `email_domains` (all, if none is
    /// named), for at most `session_days` after a sign-in (`domain::SESSION_DAYS`), and with a
    /// second step. Whoever runs the workspace only, who has to get in by the new rules themself.
    SetEntryRules {
        email_domains: Vec<String>,
        session_days: Option<u16>,
        second_step: bool,
    },
    /// Has everybody sign in again for this workspace, the caller too, and ends its API tokens.
    SignEverybodyOut,
    /// Takes away the second step of a member who lost the phone and the spare codes.
    ResetSecondStep {
        user: UserId,
    },
    /// Posts a project's issue events to `url`; project managers only. `secret` signs the body
    /// and is never sent back.
    ConnectWebhook {
        id: WebhookId,
        project: ProjectId,
        kind: WebhookKind,
        url: String,
        secret: Secret,
    },
    /// Removing a webhook archives it; `archived: false` is its Undo.
    ArchiveWebhook {
        id: WebhookId,
        archived: bool,
    },
    /// When a project starts and should finish; project managers only.
    SetProjectDates {
        project: ProjectId,
        start: Option<Day>,
        target: Option<Day>,
    },
    /// Renames or recolours a project, or sets its lead or health; project managers only. A new
    /// lead gets the Lead role in it, and the one before keeps theirs.
    UpdateProject {
        id: ProjectId,
        patch: ProjectPatch,
    },
    /// Hides a project and refuses writes to its tasks, or with `archived: false` brings all of
    /// it back; project managers only.
    ArchiveProject {
        id: ProjectId,
        archived: bool,
    },
    /// The workspace currency, while no rate or money budget uses the old one.
    SetCurrency {
        code: String,
    },
    /// The workspace time zone, an IANA name; owners and admins only.
    SetTimeZone {
        name: String,
    },
    /// Links a GitHub repo to a project; project managers only. `secret` signs the repo's
    /// webhook deliveries and is never sent back.
    ConnectRepo {
        id: RepoId,
        project: ProjectId,
        full_name: String,
        secret: Secret,
    },
    /// Disconnects a repo (or, with `archived: false`, connects it again).
    ArchiveRepo {
        id: RepoId,
        archived: bool,
    },
    /// Links a branch, pull request or commit of a connected repo to an issue by hand. The server
    /// builds the address itself; GitHub's deliveries keep the link up to date from then on.
    LinkGit {
        id: GitLinkId,
        issue: IssueId,
        repo: RepoId,
        kind: GitKind,
        /// The branch name, pull request number or commit hash.
        external: String,
        title: String,
        state: GitState,
    },
    /// Takes a link away from its issue (or, with `archived: false`, puts it back). Deliveries
    /// never bring back one that was taken away.
    ArchiveGitLink {
        id: GitLinkId,
        archived: bool,
    },
    /// Makes a channel with the caller and `members` in it; `kind` is not `Direct`.
    CreateChannel {
        id: ChannelId,
        kind: ChannelKind,
        name: String,
        #[serde(default)]
        topic: String,
        #[serde(default)]
        members: Vec<UserId>,
        /// Refused by a server without voice.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        voice: bool,
    },
    /// Changed fields only; absent = unchanged. `archived: false` is the Undo of archiving.
    UpdateChannel {
        id: ChannelId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        topic: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        archived: Option<bool>,
    },
    /// Opens the caller's direct channel with `user`, `domain::direct_channel` of the two; does
    /// nothing when it is there.
    OpenDirect {
        user: UserId,
    },
    /// Joins, adds, leaves or takes out: `user` may be the caller.
    SetChannelMember {
        channel: ChannelId,
        user: UserId,
        on: bool,
    },
    /// The caller has read up to this number; never goes back.
    ReadChannel {
        channel: ChannelId,
        up_to: i64,
    },
    SetChannelNotify {
        channel: ChannelId,
        notify: Notify,
    },
    /// The caller hears nothing about a channel until then; `None` ends it.
    MuteChannel {
        channel: ChannelId,
        /// Server time, milliseconds since 1970.
        until_ms: Option<i64>,
    },
    /// Who writes in a channel; `people` are the chosen ones, and all of them.
    SetChannelWriters {
        channel: ChannelId,
        writers: Writers,
        people: Vec<UserId>,
    },
    /// Marks a channel unread from this message of its own on, for the caller alone.
    UnreadFrom {
        id: MessageId,
    },
    /// The server gives the number that orders it. Whoever writes in a public channel joins it.
    PostMessage {
        id: MessageId,
        channel: ChannelId,
        /// The message it answers, itself not an answer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<MessageId>,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mentions: Vec<UserId>,
        /// The caller's files, uploaded to this channel before.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<AttachmentId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        card: Option<IssueId>,
        /// A message the caller reads, passed on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        share: Option<MessageId>,
        /// The message it replies to; whoever wrote that is told, unless `quiet`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply_to: Option<MessageId>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        quiet: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shout: Option<Shout>,
    },
    EditMessage {
        id: MessageId,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mentions: Vec<UserId>,
    },
    /// `deleted: false` is its Undo, until the message is removed for good.
    DeleteMessage {
        id: MessageId,
        deleted: bool,
    },
    PinMessage {
        id: MessageId,
        on: bool,
    },
    /// Marks a message as a decision.
    DecideMessage {
        id: MessageId,
        on: bool,
    },
    /// Puts a task's card on a message, or takes it off.
    SetMessageCard {
        id: MessageId,
        card: Option<IssueId>,
    },
    /// Adds (`on`) or removes the caller's `emoji`, one `domain::message_emoji` knows.
    ReactToMessage {
        id: MessageId,
        emoji: String,
        on: bool,
    },
    /// Keeps a message for later, for the caller alone.
    SaveMessage {
        id: MessageId,
        on: bool,
    },
    /// A spoken message: a file the caller uploaded to this channel before, and what is shown of it.
    PostVoice {
        id: MessageId,
        channel: ChannelId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<MessageId>,
        file: AttachmentId,
        voice: VoiceNote,
        /// As in `PostMessage`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply_to: Option<MessageId>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        quiet: bool,
    },
    /// A message that asks everyone; its text is the question.
    PostPoll {
        id: MessageId,
        channel: ChannelId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<MessageId>,
        question: String,
        options: Vec<String>,
        /// Whether one person may choose several.
        #[serde(default)]
        many: bool,
        /// Whether nobody sees who chose what.
        #[serde(default)]
        secret: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ends_ms: Option<i64>,
    },
    /// The caller's whole choice, by the places of the options; none takes their vote back.
    Vote {
        id: MessageId,
        chosen: Vec<u8>,
    },
    /// Ends a poll before its time.
    ClosePoll {
        id: MessageId,
    },
    /// Sends a message at a time, or changes one that waits. `PostMessage` with its id sends it
    /// at once.
    ScheduleMessage {
        id: MessageId,
        channel: ChannelId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<MessageId>,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mentions: Vec<UserId>,
        /// Server time, milliseconds since 1970.
        send_ms: i64,
    },
    /// Takes back a message that waits to be sent.
    UnscheduleMessage {
        id: MessageId,
    },
    /// Tells the caller of a message again at a time, or no more.
    RemindOfMessage {
        id: MessageId,
        at_ms: Option<i64>,
    },
    /// The caller's favourites and channel groups, whole.
    SortChannels {
        layout: ChannelLayout,
    },
    /// An operation from a newer client; the server rejects it.
    #[serde(other)]
    Unknown,
}

/// A task's or milestone's own dates; a milestone has only `due`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanDates {
    pub item: PlanItem,
    pub start: Option<Day>,
    pub due: Option<Day>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkState {
    pub link: Link<PlanItem>,
    pub removed: bool,
}

/// Changed fields of a cycle. Absent = unchanged; an empty name or goal clears it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CyclePatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts: Option<Day>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends: Option<Day>,
}

/// A subscription as it is added; its fields are those of `SubscriptionRow`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionFields {
    pub name: String,
    #[serde(default)]
    pub provider: String,
    pub kind: SubscriptionKind,
    pub amount_minor: i64,
    pub cadence: Cadence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<Day>,
    pub next: Day,
    #[serde(default)]
    pub auto: bool,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<UserId>,
}

/// A subscription's changed fields only, as `IssuePatch`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<SubscriptionKind>,
    /// In the workspace currency, which the price then has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount_minor: Option<i64>,
    /// The currency `amount_minor` was meant in, when it may have changed since, as in an undo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cadence: Option<Cadence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<Set<Day>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Day>,
    /// The day of the month an undo puts back with the dates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<Assignee>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<SubscriptionState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
}

impl SubscriptionFields {
    /// The new subscription `id` of `project`, priced in `currency`.
    pub fn into_row(
        self,
        id: SubscriptionId,
        project: ProjectId,
        currency: String,
    ) -> SubscriptionRow {
        SubscriptionRow {
            id,
            project,
            name: self.name,
            provider: self.provider,
            kind: self.kind,
            amount_minor: self.amount_minor,
            currency,
            cadence: self.cadence,
            started: self.started,
            next: self.next,
            anchor: renewal_anchor(self.started, self.next),
            renewed: None,
            auto: self.auto,
            state: SubscriptionState::Active,
            url: self.url,
            note: self.note,
            person: self.person,
            archived: false,
        }
    }
}

impl SubscriptionPatch {
    /// Whether its price, if it has one, can be taken as one in `currency`.
    pub fn meant_in(&self, currency: &str) -> bool {
        self.currency
            .as_deref()
            .is_none_or(|meant| meant == currency)
    }

    /// Changes `row`; a new price is in `currency`. Renewals keep to the day of a new date, and
    /// one that was recorded for a later day no longer counts.
    pub fn apply(self, row: &mut SubscriptionRow, currency: &str) {
        let meant = self.meant_in(currency);
        if let Some(amount) = self.amount_minor.filter(|_| meant) {
            row.amount_minor = amount;
            currency.clone_into(&mut row.currency);
        }
        let texts = [
            (self.name, &mut row.name),
            (self.provider, &mut row.provider),
            (self.url, &mut row.url),
            (self.note, &mut row.note),
        ];
        for (text, kept) in texts {
            if let Some(text) = text {
                *kept = text;
            }
        }
        row.kind = self.kind.unwrap_or(row.kind);
        row.cadence = self.cadence.unwrap_or(row.cadence);
        row.auto = self.auto.unwrap_or(row.auto);
        row.state = self.state.unwrap_or(row.state);
        row.archived = self.archived.unwrap_or(row.archived);
        let days = (row.started, row.next);
        if let Some(started) = self.started {
            row.started = started.into_option();
        }
        if let Some(next) = self.next.filter(|next| *next != row.next) {
            row.next = next;
            row.renewed = row.renewed.filter(|renewed| *renewed < next);
        }
        // A start that says no later day of the month says nothing new.
        let same = days.1 == row.next
            && (days.0 == row.started
                || renewal_anchor(row.started, row.next) == renewal_anchor(None, row.next));
        let kept = same.then_some(row.anchor);
        row.anchor = edited_anchor(self.anchor.or(kept), row.started, row.next);
        match self.person {
            Some(Assignee::User(user)) => row.person = Some(user),
            Some(Assignee::Nobody) => row.person = None,
            None => {}
        }
    }
}

/// Changed fields only (per-field last-writer-wins). Absent = unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuePatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_md: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_type: Option<IssueType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee: Option<Assignee>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Set<IssueId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub milestone: Option<Set<MilestoneId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<Set<MilestoneId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<Set<CycleId>>,
    /// The whole set, replacing the old one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<LabelId>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<Set<Day>>,
    /// Minutes after midnight on the workspace's clock. Clearing `due` clears it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_minute: Option<Set<u16>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Set<Day>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<Set<u16>>,
    /// The timeline bar's own colour, `#RRGGBB`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Set<String>>,
}

/// A milestone's or release's changed fields only, as `IssuePatch`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestonePatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Set<Day>>,
    /// The day a release went out; cleared, it is planned again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released: Option<Set<Day>>,
    /// `false` brings it back with the tasks that still name it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
}

/// A project's changed fields only, as `IssuePatch`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<Assignee>,
    /// Cleared, the project shows the health worked out from its dates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<Set<Health>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_moves: Option<LinkedMoves>,
}

/// A new value for an optional field in a patch: `Clear` empties it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Set<T> {
    Clear,
    To(T),
}

impl<T> Set<T> {
    /// `None` becomes `Clear`.
    pub fn from_option(value: Option<T>) -> Self {
        value.map_or(Self::Clear, Self::To)
    }

    pub fn into_option(self) -> Option<T> {
        match self {
            Self::Clear => None,
            Self::To(value) => Some(value),
        }
    }
}

/// New assignee in a patch: `Nobody` clears it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Assignee {
    Nobody,
    User(UserId),
}

/// What happens to an issue on Triage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriageAction {
    /// Into Triage, from anywhere.
    Send,
    /// Into the project's first Todo state, out of Triage.
    Accept,
    /// Archived, still marked for Triage so Undo puts it back there.
    Decline,
    /// An action from a newer client; the server rejects it.
    #[serde(other)]
    Unknown,
}
