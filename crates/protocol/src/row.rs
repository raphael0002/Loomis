//! Entity rows streamed to clients. Archive is a field: rows are never deleted.
use domain::{
    Approval, AttachmentId, Cadence, Calendar, CommentId, CycleId, Day, ExpenseId, Filter, Folder,
    FolderId, GitLinkId, Grouping, Health, InvitationId, IssueId, IssueType, LabelId, Layout, Link,
    LinkRule, LinkedMoves, MembershipStatus, MilestoneId, MilestoneKind, NotificationId, Order,
    PictureId, PlanItem, Priority, ProjectId, ProjectRole, RateId, Reaction, RecurringId, RepoId,
    Rights, RoleId, RoleKind, SortKey, StatusCategory, SubscriptionId, SubscriptionKind,
    SubscriptionState, TemplateId, TimeEntryId, UserId, ViewId, Visibility, WebhookId,
    WorkflowStateId, WorkspaceRole,
};
use serde::{Deserialize, Serialize};

use crate::{
    ChannelBanRow, ChannelLayoutRow, ChannelMemberRow, ChannelNotifyRow, ChannelReadRow,
    ChannelRow, ChatNoticeRow, LinkState, MessageRow, Provider, ReminderRow, RingsFromRow,
    SavedMessageRow, ScheduledMessageRow, TimeOutRow, WorkspaceBanRow,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum Row {
    Project(ProjectRow),
    State(StateRow),
    Issue(IssueRow),
    Member(MemberRow),
    /// A saved view; only its owner receives it.
    View(ViewRow),
    /// A member's role in a project; streamed with the project.
    ProjectMember(ProjectMemberRow),
    /// Streamed with its project; clients keep only the threads they opened.
    Comment(CommentRow),
    /// One member's reaction on a comment; `on: false` once removed.
    Reaction(ReactionRow),
    /// An Inbox entry; only the person it is for receives it.
    Notification(NotificationRow),
    /// A project's label; streamed with the project.
    Label(LabelRow),
    /// A project's milestone; streamed with the project.
    Milestone(MilestoneRow),
    /// A file on an issue (metadata only; bytes come through a signed link).
    Attachment(AttachmentRow),
    /// An issue an admin deleted for good: clients drop it and everything hanging off it.
    Purged(PurgedRow),
    /// Time logged on an issue; only the person it belongs to receives it.
    TimeEntry(TimeEntryRow),
    /// A member's cost (and bill) rate from a day on; finance members only.
    Rate(RateRow),
    /// A project's hours or money budget; money ones reach finance members only.
    Budget(BudgetRow),
    /// What a project's logged time cost, worked out by the server; finance members only.
    ProjectCost(ProjectCostRow),
    /// A project expense; finance members only.
    Expense(ExpenseRow),
    /// How a project bills, and its fee; finance members only.
    Billing(BillingRow),
    /// A project's revenue and cost to date, worked out by the server; finance members only.
    ProjectProfit(ProjectProfitRow),
    /// The workspace currency, for typing amounts; finance members only.
    Currency(CurrencyRow),
    /// A GitHub repo linked to a project; streamed with the project. Its webhook secret never is.
    Repo(RepoRow),
    /// A branch, pull request or commit that names an issue; streamed with the project.
    GitLink(GitLinkRow),
    /// A project's cycle; streamed with the project.
    Cycle(CycleRow),
    /// The workspace time zone, whose days the charts count in; every member.
    TimeZone(TimeZoneRow),
    /// A week's timesheet approval; its owner, and admins for deciding it.
    WeekApproval(WeekApprovalRow),
    /// A project's issue template; streamed with the project.
    Template(TemplateRow),
    /// A repeating issue source; streamed with the project.
    Recurring(RecurringRow),
    /// One issue blocking another; streamed with the project.
    Dependency(DependencyRow),
    /// A task and a milestone, one waiting on the other; streamed with the project.
    MilestoneLink(MilestoneLinkRow),
    /// The days the company works; every member.
    Calendar(CalendarRow),
    /// An outgoing webhook; only project managers receive it, as it holds a secret URL.
    Webhook(WebhookRow),
    /// A role and what it allows; every member.
    Role(RoleRow),
    /// Someone asked to join; only those who may invite receive it.
    Invitation(InvitationRow),
    /// The workspace itself; every member.
    Workspace(WorkspaceRow),
    /// A chat channel; whoever may read it.
    Channel(ChannelRow),
    ChannelMember(ChannelMemberRow),
    ChannelRead(ChannelReadRow),
    ChannelNotify(ChannelNotifyRow),
    /// A message; whoever may read its channel.
    Message(MessageRow),
    SavedMessage(SavedMessageRow),
    ChatNotice(ChatNoticeRow),
    WeekNotice(WeekNoticeRow),
    TimeOut(TimeOutRow),
    ChannelBan(ChannelBanRow),
    WorkspaceBan(WorkspaceBanRow),
    RingsFrom(RingsFromRow),
    ScheduledMessage(ScheduledMessageRow),
    Reminder(ReminderRow),
    ChannelLayout(ChannelLayoutRow),
    /// A removed file that was erased for good; streamed with its project.
    FilePurged(FilePurgedRow),
    /// A folder of a project's documents; streamed with its project.
    Folder(FolderRow),
    /// A removed folder that was erased for good.
    FolderPurged(FolderPurgedRow),
    /// What a project pays for again and again; finance members only.
    Subscription(SubscriptionRow),
    /// An Inbox entry about a renewal; its person, while they see the project's money.
    RenewalNotice(RenewalNoticeRow),
    /// A row type from a newer server; clients skip it.
    #[serde(other)]
    Unknown,
}

impl Row {
    /// A stored link as it streams: between two tasks it is a dependency, which older clients
    /// know too.
    pub const fn plan_link(project: ProjectId, state: LinkState) -> Self {
        let LinkState { link, removed } = state;
        if let (PlanItem::Issue(first), PlanItem::Issue(second)) = (link.before, link.after) {
            Self::Dependency(DependencyRow {
                project,
                blocker: first,
                blocked: second,
                removed,
                rule: link.rule,
                gap: link.gap,
            })
        } else {
            Self::MilestoneLink(MilestoneLinkRow {
                project,
                link,
                removed,
            })
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRow {
    pub id: ProjectId,
    pub key: String,
    pub name: String,
    pub color: String,
    pub lead: Option<UserId>,
    pub visibility: Visibility,
    #[serde(default)]
    pub archived: bool,
    /// When the project starts and should finish; the Insights plan line runs between them.
    #[serde(default)]
    pub start: Option<Day>,
    #[serde(default)]
    pub target: Option<Day>,
    /// Set by a person; without it the app works the health out from the dates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<Health>,
    /// What linked tasks do when one moves.
    #[serde(default, skip_serializing_if = "unset")]
    pub linked_moves: LinkedMoves,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateRow {
    pub id: WorkflowStateId,
    pub project: ProjectId,
    pub name: String,
    pub category: StatusCategory,
    pub sort_key: SortKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueRow {
    pub id: IssueId,
    pub project: ProjectId,
    pub number: u32,
    pub title: String,
    pub description_md: String,
    pub state: WorkflowStateId,
    pub issue_type: IssueType,
    pub priority: Priority,
    pub assignee: Option<UserId>,
    pub sort_key: SortKey,
    #[serde(default)]
    pub archived: bool,
    /// The issue this is a sub-issue of, in the same project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<IssueId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub milestone: Option<MilestoneId>,
    /// The milestone of kind release it ships in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<MilestoneId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<CycleId>,
    /// Sorted, each once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<LabelId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<Day>,
    /// Minutes after midnight on `due`, on the workspace's clock; never without `due`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_minute: Option<u16>,
    /// When work starts; the timeline's bar runs from here to due.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Day>,
    /// Story points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<u16>,
    /// Minutes everyone logged on the issue (live entries).
    #[serde(default, skip_serializing_if = "unset")]
    pub logged_minutes: u32,
    /// Waiting on the Triage page: not accepted into the project's work yet.
    #[serde(default)]
    pub triage: bool,
    /// Linked changes never move its dates.
    #[serde(default, skip_serializing_if = "unset")]
    pub dates_locked: bool,
    /// The first dates it was given, once they changed: the original plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_start: Option<Day>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_due: Option<Day>,
    /// The timeline bar's own colour, `#RRGGBB`; without it the bar takes one from the app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberRow {
    pub user: UserId,
    pub name: String,
    pub role: WorkspaceRole,
    pub status: MembershipStatus,
    #[serde(default)]
    pub email: String,
    /// Invited and not signed in yet.
    #[serde(default)]
    pub invited: bool,
    /// May see budgets and rates, from their role or from finance access.
    #[serde(default)]
    pub finance: bool,
    /// Their role; `role` is what older apps take it for. Empty from an older server.
    #[serde(default)]
    pub role_id: Option<RoleId>,
    /// Whose team they are in.
    #[serde(default)]
    pub lead: Option<UserId>,
    /// What they do; empty when they have not said.
    #[serde(default)]
    pub title: String,
    /// Their usual day, in minutes from midnight; both or neither.
    #[serde(default)]
    pub starts: Option<u16>,
    #[serde(default)]
    pub ends: Option<u16>,
    /// The hours they agreed to work a week, in minutes.
    #[serde(default = "usual_week")]
    pub week_minutes: u16,
    /// Their picture; without one they are shown by their initials.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureId>,
}

/// The agreed week of someone nobody set another for: 40 hours.
pub const fn usual_week() -> u16 {
    2_400
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleRow {
    pub id: RoleId,
    pub kind: RoleKind,
    pub name: String,
    pub description: String,
    pub rights: Rights,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvitationRow {
    pub id: InvitationId,
    pub email: String,
    pub role: RoleId,
    pub projects: Vec<ProjectId>,
    /// `None` when they asked for it through the invite link.
    pub by: Option<UserId>,
    pub expires_ms: i64,
    pub state: InvitationState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InvitationState {
    /// Neither accepted nor cancelled; it may have expired.
    Waiting,
    Accepted,
    Cancelled,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectMemberRow {
    pub project: ProjectId,
    pub user: UserId,
    /// `None` once the member left the project; rows are never deleted.
    pub role: Option<ProjectRole>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewRow {
    pub id: ViewId,
    pub project: ProjectId,
    pub owner: UserId,
    pub name: String,
    pub filter: Filter,
    pub grouping: Grouping,
    pub order: Order,
    pub layout: Layout,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentRow {
    pub id: CommentId,
    pub issue: IssueId,
    pub project: ProjectId,
    pub author: UserId,
    pub parent: Option<CommentId>,
    /// Empty once archived.
    pub body_md: String,
    /// Unix time in milliseconds.
    pub created_ms: i64,
    #[serde(default)]
    pub edited: bool,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionRow {
    pub comment: CommentId,
    pub issue: IssueId,
    pub project: ProjectId,
    pub user: UserId,
    pub reaction: Reaction,
    pub on: bool,
}

/// Why someone was notified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationKind {
    /// Named with `@handle` in a comment.
    Mention,
    /// Made an issue's assignee by someone else.
    Assigned,
    /// Someone commented on an issue of theirs, or one they commented on.
    Comment,
    /// An issue of theirs has another status.
    Moved,
    /// A pull request names an issue of theirs.
    PullOpened,
    PullMerged,
    PullClosed,
    /// A kind from a newer server; clients skip it.
    #[serde(other)]
    Unknown,
}

/// Ids only: what it points at is read from rows the person may see, so nothing outlives a
/// deleted comment or a lost project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationRow {
    pub id: NotificationId,
    /// Who is notified; only they ever receive the row.
    pub user: UserId,
    pub kind: NotificationKind,
    pub issue: IssueId,
    /// The issue's project, so visibility checks need no issue lookup.
    pub project: ProjectId,
    /// The comment it is about, if any.
    pub comment: Option<CommentId>,
    /// `None` for an integration.
    pub actor: Option<UserId>,
    /// Server time, milliseconds since 1970.
    pub created_ms: i64,
    pub read: bool,
}

/// What happened to a timesheet week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeekNoticeKind {
    /// Handed in; told to who may decide it.
    Submitted,
    /// Decided; told to its person.
    Approved,
    Rejected,
    /// A kind from a newer server; clients skip it.
    #[serde(other)]
    Unknown,
}

/// An Inbox entry about a timesheet week: read and unread through `Op::ReadNotifications`, like
/// the ones about tasks. Its own row, as older apps know only entries that name a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeekNoticeRow {
    pub id: NotificationId,
    /// Who it is for; only they get it.
    pub user: UserId,
    pub kind: WeekNoticeKind,
    /// Whose week, and its Monday.
    pub owner: UserId,
    pub week_start: Day,
    pub actor: UserId,
    /// Server time, milliseconds since 1970.
    pub created_ms: i64,
    pub read: bool,
}

/// An Inbox entry about a subscription that renews soon: read and unread like a [`WeekNoticeRow`].
/// It names no amount.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenewalNoticeRow {
    pub id: NotificationId,
    /// Who it is for; only they get it.
    pub user: UserId,
    pub subscription: SubscriptionId,
    /// The subscription's project, so visibility checks need no lookup.
    pub project: ProjectId,
    /// The day it renews.
    pub due: Day,
    /// Which of `domain::RENEWAL_REMINDERS` it is.
    pub before: u8,
    /// Server time, milliseconds since 1970.
    pub created_ms: i64,
    pub read: bool,
}

/// What an activity row records. Values are text: ids, numbers or the new title.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityField {
    Created,
    Title,
    /// Old and new descriptions are not kept: only that it changed.
    Description,
    State,
    Priority,
    Type,
    Assignee,
    Archived,
    Labels,
    Parent,
    Milestone,
    Release,
    Due,
    Estimate,
    Cycle,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelRow {
    pub id: LabelId,
    pub project: ProjectId,
    pub name: String,
    /// `#RRGGBB`.
    pub color: String,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneRow {
    pub id: MilestoneId,
    pub project: ProjectId,
    pub name: String,
    /// One line under its name on the list's group row; empty when none.
    #[serde(default)]
    pub description: String,
    pub target: Option<Day>,
    pub sort_key: SortKey,
    #[serde(default)]
    pub archived: bool,
    #[serde(default, skip_serializing_if = "unset")]
    pub dates_locked: bool,
    #[serde(default, skip_serializing_if = "unset")]
    pub kind: MilestoneKind,
    /// The day a release went out; `None` while it is planned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released: Option<Day>,
}

/// A time box in a project, from its first to its last day. `number` is 0 until the server numbers
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CycleRow {
    pub id: CycleId,
    pub project: ProjectId,
    pub number: u32,
    pub starts: Day,
    pub ends: Day,
    #[serde(default)]
    pub archived: bool,
    /// Empty when it goes by its number.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub goal: String,
    /// The workspace day someone completed it on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed: Option<Day>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentRow {
    pub id: AttachmentId,
    /// `None` for a project document, which belongs to the project alone.
    pub issue: Option<IssueId>,
    pub project: ProjectId,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub uploader: UserId,
    /// Server time, milliseconds since 1970.
    pub created_ms: i64,
    #[serde(default)]
    pub archived: bool,
    /// The folder a document lies in; `None` at the top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<FolderId>,
}

/// When it was made is in its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderRow {
    pub id: FolderId,
    pub project: ProjectId,
    /// `None` at the top.
    pub parent: Option<FolderId>,
    pub name: String,
    /// In the trash itself. What lies in it is not marked, though it is in the trash too.
    pub archived: bool,
}

impl FolderRow {
    pub fn folder(&self) -> Folder<'_> {
        Folder {
            id: self.id,
            parent: self.parent,
            name: &self.name,
            archived: self.archived,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderPurgedRow {
    pub id: FolderId,
    pub project: ProjectId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurgedRow {
    pub issue: IssueId,
    pub project: ProjectId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePurgedRow {
    pub id: AttachmentId,
    pub project: ProjectId,
}

/// How time was logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeSource {
    Timer,
    Manual,
    /// A source from a newer server.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeEntryRow {
    pub id: TimeEntryId,
    pub issue: IssueId,
    pub project: ProjectId,
    pub user: UserId,
    /// The local day the work counts for.
    pub day: Day,
    /// Milliseconds since 1970: a timer's start and stop on the server's clock, or when work
    /// logged by hand began, if anyone said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<i64>,
    /// 0 while a timer runs.
    pub minutes: u16,
    pub billable: bool,
    #[serde(default)]
    pub note: String,
    pub source: TimeSource,
    #[serde(default)]
    pub archived: bool,
}

pub(crate) fn unset<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl TimeEntryRow {
    /// A timer still counting.
    pub fn running(&self) -> bool {
        self.source == TimeSource::Timer && self.ended_ms.is_none() && !self.archived
    }
}

/// One field change on an issue; part of its history, never streamed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityRow {
    /// `None` for changes made by an integration.
    pub actor: Option<UserId>,
    pub field: ActivityField,
    pub old: Option<String>,
    pub new: Option<String>,
    /// Unix time in milliseconds.
    pub at_ms: i64,
}

/// Rates and amounts are minor units of `currency` (cents for USD).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateRow {
    pub id: RateId,
    pub user: UserId,
    /// `None` is the member's default; a project's own rate beats it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    pub cost_minor: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bill_minor: Option<i64>,
    pub currency: String,
    /// The rate holds from this day until the next one starts.
    pub from: Day,
    #[serde(default)]
    pub archived: bool,
}

/// A GitHub repo connected to a project. Its webhook secret stays on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoRow {
    pub id: RepoId,
    pub project: ProjectId,
    /// "owner/name" as typed when connected.
    pub full_name: String,
    #[serde(default)]
    pub archived: bool,
    /// When GitHub last delivered something, to the minute, in milliseconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_delivery_ms: Option<i64>,
    /// Why a delivery last failed, in the server's words: "the secret does not match".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error_ms: Option<i64>,
}

/// A branch, pull request or commit on GitHub that names an issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitLinkRow {
    pub id: GitLinkId,
    pub issue: IssueId,
    pub project: ProjectId,
    pub repo: RepoId,
    pub kind: GitKind,
    /// The branch name, pull request number or commit hash.
    pub external: String,
    pub title: String,
    pub url: String,
    pub state: GitState,
    /// Server time of the last event, milliseconds since 1970.
    pub updated_ms: i64,
    /// Taken away from the issue by a person.
    #[serde(default)]
    pub archived: bool,
    /// How the checks on a pull request's newest commit stand; `None` until one is heard of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<GitChecks>,
}

/// How the checks on a pull request stand, all taken together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GitChecks {
    Running,
    Passed,
    Failed,
    /// A state from a newer server.
    #[serde(other)]
    Unknown,
}

/// What a git link points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GitKind {
    Branch,
    Pull,
    Commit,
    /// A kind from a newer server.
    #[serde(other)]
    Unknown,
}

/// Where a linked branch or pull request stands on GitHub; commits are always open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GitState {
    Open,
    Draft,
    Merged,
    /// A closed pull request or a deleted branch.
    Closed,
    /// A state from a newer server.
    #[serde(other)]
    Unknown,
}

/// What a budget counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BudgetKind {
    /// `amount` is minutes.
    Hours,
    /// `amount` is minor units of `currency`.
    Money,
    /// A kind from a newer server.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetRow {
    pub project: ProjectId,
    pub kind: BudgetKind,
    pub amount: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// Percents of the budget worth flagging, lowest first.
    pub thresholds: Vec<u8>,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectCostRow {
    pub project: ProjectId,
    pub cost_minor: i64,
    pub currency: String,
    /// Logged minutes with no rate in force on their day.
    pub unrated_minutes: u32,
}

/// How a project charges for its work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Billing {
    NonBillable,
    TimeMaterials,
    FixedFee,
    /// A billing from a newer server.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BillingRow {
    pub project: ProjectId,
    pub billing: Billing,
    /// Set for a fixed fee.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fee_minor: Option<i64>,
    pub currency: String,
}

/// One cost logged against a project; amounts are minor units of `currency`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpenseRow {
    pub id: ExpenseId,
    pub project: ProjectId,
    pub day: Day,
    pub amount_minor: i64,
    pub currency: String,
    pub category: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub billable: bool,
    #[serde(default)]
    pub archived: bool,
}

/// What a project pays for again and again; `amount_minor` is minor units of `currency`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionRow {
    pub id: SubscriptionId,
    pub project: ProjectId,
    pub name: String,
    /// Who it is paid to; empty when nobody said.
    #[serde(default)]
    pub provider: String,
    pub kind: SubscriptionKind,
    pub amount_minor: i64,
    pub currency: String,
    pub cadence: Cadence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<Day>,
    /// The next renewal, and the day of the month renewals keep to.
    pub next: Day,
    pub anchor: u8,
    /// The last renewal someone recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renewed: Option<Day>,
    /// It renews by itself; else someone has to do it.
    pub auto: bool,
    pub state: SubscriptionState,
    /// `http` or `https`; empty for none.
    #[serde(default)]
    pub url: String,
    /// Which account it is under; never a password.
    #[serde(default)]
    pub note: String,
    /// Who looks after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<UserId>,
    #[serde(default)]
    pub archived: bool,
}

/// A project's revenue and cost to date. The app turns it into profit and a forecast with
/// `domain`; the client cannot work out revenue itself, as it has only its own time entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectProfitRow {
    pub project: ProjectId,
    pub currency: String,
    pub labor_cost_minor: i64,
    pub expenses_minor: i64,
    pub billable_expenses_minor: i64,
    /// Billable time at the bill rates; a fixed fee replaces it in the app.
    pub time_revenue_minor: i64,
    pub minutes: i64,
    pub billable_minutes: i64,
    /// Billable minutes with no bill rate in force.
    pub unrated_minutes: u32,
}

/// The workspace's name, and which sign-ins open it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceRow {
    pub name: String,
    /// Days without use after which its people's sign-ins end; `None` for never.
    #[serde(default)]
    pub idle_days: Option<u16>,
    /// The sign-in methods that open it; never empty.
    pub providers: Vec<Provider>,
    /// The only domains whose addresses get in; none for all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub email_domains: Vec<String>,
    /// Days after which everybody signs in again; `None` for never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_days: Option<u16>,
    /// Whether it asks for a six-digit code besides the sign-in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub second_step: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PictureId>,
    /// The number of its look, which is shown when it has no picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<u8>,
    /// Its own emoji, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emoji: Vec<WorkspaceEmoji>,
}

/// A small picture that messages and reactions carry as ":name:".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceEmoji {
    pub name: String,
    pub picture: PictureId,
    pub by: UserId,
}

/// An IANA name such as `Asia/Karachi`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeZoneRow {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrencyRow {
    pub code: String,
}

/// Where a webhook posts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WebhookKind {
    /// A Slack incoming webhook: a text message.
    Slack,
    /// A Teams incoming webhook: a `MessageCard`.
    Teams,
    /// Anywhere: the event as JSON, signed.
    Generic,
    /// A kind from a newer server.
    #[serde(other)]
    Unknown,
}

/// An outgoing webhook of a project. Its secret never streams.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookRow {
    pub id: WebhookId,
    pub project: ProjectId,
    pub kind: WebhookKind,
    pub url: String,
    #[serde(default)]
    pub archived: bool,
}

/// One issue blocking another, both in project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyRow {
    pub project: ProjectId,
    pub blocker: IssueId,
    pub blocked: IssueId,
    /// Removed dependencies stay as rows, like every archive; `false` restores one.
    #[serde(default)]
    pub removed: bool,
    #[serde(default, skip_serializing_if = "unset")]
    pub rule: LinkRule,
    /// Working days between the two; below zero they overlap.
    #[serde(default, skip_serializing_if = "unset")]
    pub gap: i16,
}

impl DependencyRow {
    pub const fn link(&self) -> Link<PlanItem> {
        Link {
            before: PlanItem::Issue(self.blocker),
            after: PlanItem::Issue(self.blocked),
            rule: self.rule,
            gap: self.gap,
        }
    }
}

/// A task and a milestone, one waiting on the other, both in `project`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneLinkRow {
    pub project: ProjectId,
    pub link: Link<PlanItem>,
    #[serde(default)]
    pub removed: bool,
}

/// The days the company works, and how long one is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarRow {
    /// Monday first.
    pub week: [bool; 7],
    pub day_minutes: u16,
    /// By day, each once.
    #[serde(default)]
    pub days_off: Vec<DayOff>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayOff {
    pub day: Day,
    pub name: String,
}

impl Default for CalendarRow {
    fn default() -> Self {
        Self {
            week: [true, true, true, true, true, false, false],
            day_minutes: 480,
            days_off: Vec::new(),
        }
    }
}

impl CalendarRow {
    pub fn calendar(&self) -> Calendar {
        Calendar::new(self.week, self.days_off.iter().map(|off| off.day))
    }
}

/// A saved shape for new issues in a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateRow {
    pub id: TemplateId,
    pub project: ProjectId,
    pub name: String,
    pub title: String,
    #[serde(default)]
    pub description_md: String,
    pub issue_type: IssueType,
    pub priority: Priority,
    #[serde(default)]
    pub labels: Vec<LabelId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<u16>,
    #[serde(default)]
    pub archived: bool,
}

/// A template made into an issue every `every_days` days.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringRow {
    pub id: RecurringId,
    pub project: ProjectId,
    pub template: TemplateId,
    pub every_days: u32,
    /// The next day an issue is made.
    pub next_on: Day,
    #[serde(default)]
    pub archived: bool,
}

/// One person's timesheet for one week, Monday to Sunday.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "WireWeek", into = "WireWeek")]
pub struct WeekApprovalRow {
    pub user: UserId,
    pub week_start: Day,
    pub status: Approval,
    pub note: String,
    /// Who decided it; absent while submitted or withdrawn.
    pub decided_by: Option<UserId>,
    /// All its time, while it waits to be decided; absent then only from an older server.
    pub minutes: Option<u32>,
}

/// How a week approval travels and is stored. The first desktop versions cannot read a row whose
/// `status` they do not know, so a withdrawn week says `Rejected` there, which is open too, and
/// `withdrawn` beside it, which they skip.
#[derive(Serialize, Deserialize)]
struct WireWeek {
    user: UserId,
    week_start: Day,
    status: String,
    #[serde(default)]
    note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decided_by: Option<UserId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    withdrawn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    minutes: Option<u32>,
}

impl From<WeekApprovalRow> for WireWeek {
    fn from(row: WeekApprovalRow) -> Self {
        let status = match row.status {
            Approval::Submitted => "Submitted",
            Approval::Approved => "Approved",
            Approval::Rejected | Approval::Withdrawn => "Rejected",
        };
        Self {
            user: row.user,
            week_start: row.week_start,
            status: status.to_owned(),
            note: row.note,
            decided_by: row.decided_by,
            withdrawn: row.status == Approval::Withdrawn,
            minutes: row.minutes,
        }
    }
}

impl From<WireWeek> for WeekApprovalRow {
    fn from(wire: WireWeek) -> Self {
        let status = match wire.status.as_str() {
            "Submitted" => Approval::Submitted,
            "Approved" => Approval::Approved,
            "Rejected" if !wire.withdrawn => Approval::Rejected,
            // Withdrawn, or a status from a newer server: shown as open, and the server decides.
            _ => Approval::Withdrawn,
        };
        Self {
            user: wire.user,
            week_start: wire.week_start,
            status,
            note: wire.note,
            decided_by: wire.decided_by,
            minutes: wire.minutes,
        }
    }
}
