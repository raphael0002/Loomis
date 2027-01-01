//! What the UI reads: confirmed rows from the server with this user's pending writes applied on
//! top. A rejected write is removed and its entity recomputed from the confirmed row, so the UI
//! returns to exactly what it showed before.
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use domain::{
    AttachmentId, ChannelId, CommentId, CycleId, DEFAULT_STATES, Day, ExpenseId, FolderId,
    GitLinkId, InvitationId, IssueId, LabelId, LinkedMoves, MessageId, MilestoneId, NotificationId,
    PlanItem, ProjectId, ProjectRole, RateId, Reaction, RecurringId, RepoId, RingsFrom, RoleId,
    SortKey, SubscriptionId, TemplateId, TimeEntryId, UserId, VIEWS_MAX, ViewId, WebhookId,
    WorkflowStateId,
};
use protocol::{
    Assignee, AttachmentRow, BillingRow, BudgetKind, BudgetRow, CalendarRow, Change, ChannelBanRow,
    ChannelLayout, ChannelRow, ChatNoticeRow, CommentRow, CycleRow, DependencyRow, ExpenseRow,
    FolderRow, GitLinkRow, InvitationRow, IssuePatch, IssueRow, LabelRow, MemberRow, MessageFile,
    MessageRow, MilestoneLinkRow, MilestonePatch, MilestoneRow, Mutation, NotificationRow, Op,
    ProjectCostRow, ProjectMemberRow, ProjectPatch, ProjectProfitRow, ProjectRow, RateRow,
    RecurringRow, ReminderRow, RenewalNoticeRow, RepoRow, RoleRow, Row, SavedMessageRow,
    ScheduledMessageRow, Set, StateRow, SubscriptionRow, TemplateRow, TimeEntryRow, TimeOutRow,
    ViewRow, WebhookRow, WeekApprovalRow, WeekNoticeRow, WorkspaceBanRow, WorkspaceRow,
};
use uuid::Uuid;

use crate::device::Device;

mod chat;
mod folders;
mod github;
mod inbox;
mod insights;
mod later;
mod moderation;
mod money;
mod people;
mod planning;
mod ring;
mod schedule;
mod search;
mod status;
mod subscriptions;
mod thread;
mod time;
mod told;
mod workspace;

use chat::Hears;
pub use chat::{Delivery, Replied, Unread};
pub(crate) use insights::touches;
pub use insights::{Insights, InsightsOf};
pub use later::{Shelf, shelf_of, shelve};
pub use moderation::Moved;
use moderation::Stands;
pub use planning::hook_host;
pub(crate) use ring::Key as RingKey;
pub use search::Hit;
pub use thread::History;
pub(crate) use thread::Page;
pub use told::{MONTHS, date_text, issue_key, points_text, priority_label, type_label};
pub use workspace::Makers;

#[derive(Debug, Clone, Default)]
struct Rows {
    projects: HashMap<ProjectId, ProjectRow>,
    states: HashMap<WorkflowStateId, StateRow>,
    issues: HashMap<IssueId, IssueRow>,
    members: HashMap<UserId, MemberRow>,
    roles: HashMap<RoleId, RoleRow>,
    /// Only for those who may invite.
    invitations: HashMap<InvitationId, InvitationRow>,
    views: HashMap<ViewId, ViewRow>,
    /// Only current roles; a member who left a project has no entry.
    project_roles: HashMap<(ProjectId, UserId), ProjectRole>,
    /// Only for issues whose history is loaded.
    comments: HashMap<CommentId, CommentRow>,
    reactions: HashSet<(CommentId, UserId, Reaction)>,
    /// This user's newest notifications.
    notifications: HashMap<NotificationId, NotificationRow>,
    labels: HashMap<LabelId, LabelRow>,
    milestones: HashMap<MilestoneId, MilestoneRow>,
    cycles: HashMap<CycleId, CycleRow>,
    attachments: HashMap<AttachmentId, AttachmentRow>,
    folders: HashMap<FolderId, FolderRow>,
    /// Your own entries only; the server sends no one else's.
    time_entries: HashMap<TimeEntryId, TimeEntryRow>,
    /// Money reaches finance members only; everyone gets hours budgets.
    rates: HashMap<RateId, RateRow>,
    budgets: HashMap<(ProjectId, BudgetKind), BudgetRow>,
    costs: HashMap<ProjectId, ProjectCostRow>,
    expenses: HashMap<ExpenseId, ExpenseRow>,
    subscriptions: HashMap<SubscriptionId, SubscriptionRow>,
    billing: HashMap<ProjectId, BillingRow>,
    profits: HashMap<ProjectId, ProjectProfitRow>,
    currency: Option<String>,
    /// The workspace's IANA zone; absent from servers before it existed.
    time_zone: Option<String>,
    repos: HashMap<RepoId, RepoRow>,
    git_links: HashMap<GitLinkId, GitLinkRow>,
    /// The links of each issue and repo, by id: the panel and GitHub screen read these, not
    /// every link.
    git_by_issue: HashMap<IssueId, Vec<GitLinkId>>,
    git_by_repo: HashMap<RepoId, Vec<GitLinkId>>,
    /// One per person and week, keyed by the week's Monday.
    week_approvals: HashMap<(UserId, Day), WeekApprovalRow>,
    templates: HashMap<TemplateId, TemplateRow>,
    recurring: HashMap<RecurringId, RecurringRow>,
    /// Keyed by (blocker, blocked); removed ones stay with their flag.
    dependencies: HashMap<(IssueId, IssueId), DependencyRow>,
    webhooks: HashMap<WebhookId, WebhookRow>,
    /// Keyed by milestone and task; removed ones stay with their flag.
    milestone_links: HashMap<(MilestoneId, IssueId), MilestoneLinkRow>,
    /// The usual week until a server says otherwise.
    calendar: CalendarRow,
    /// Absent from servers before it existed.
    workspace: Option<WorkspaceRow>,
    channels: HashMap<ChannelId, ChannelRow>,
    channel_members: HashMap<(ChannelId, UserId), Stands>,
    /// Lifted and ended ones stay with their row.
    channel_bans: HashMap<(ChannelId, UserId), ChannelBanRow>,
    time_outs: HashMap<UserId, TimeOutRow>,
    workspace_bans: HashMap<UserId, WorkspaceBanRow>,
    /// How far this user has read, and the other person of each direct channel.
    channel_reads: HashMap<(ChannelId, UserId), i64>,
    channel_notify: HashMap<ChannelId, Hears>,
    rings_from: RingsFrom,
    /// This person's messages that wait to be sent, and the messages they are told of again.
    scheduled: HashMap<MessageId, ScheduledMessageRow>,
    reminders: HashMap<MessageId, ReminderRow>,
    channel_layout: ChannelLayout,
    /// Each channel's newest messages, and others as they were asked for: see `chat`.
    messages: HashMap<MessageId, MessageRow>,
    saved: HashMap<MessageId, SavedMessageRow>,
    chat_notices: HashMap<NotificationId, ChatNoticeRow>,
    week_notices: HashMap<NotificationId, WeekNoticeRow>,
    renewal_notices: HashMap<NotificationId, RenewalNoticeRow>,
    /// Files this device sent, for messages the server has not answered yet.
    uploads: HashMap<AttachmentId, MessageFile>,
}

impl Rows {
    /// Keeps a GitHub link, filed under its issue and repo.
    fn keep_git_link(&mut self, link: GitLinkRow) {
        let (id, issue, repo) = (link.id, link.issue, link.repo);
        self.git_links.insert(id, link);
        index(&mut self.git_by_issue, issue, id);
        index(&mut self.git_by_repo, repo, id);
    }

    /// Drops everything of a purged issue.
    fn purged(&mut self, issue: IssueId) {
        self.forget(issue);
    }

    fn from_rows(rows: Vec<Row>) -> Self {
        let mut all = Self::default();
        for row in rows {
            all.put(row);
        }
        all
    }

    /// `put` for a project's billing and what the server works out about its money.
    fn put_finance(&mut self, row: Row) -> Option<Entity> {
        match row {
            Row::Billing(billing) => {
                let project = billing.project;
                self.billing.insert(project, billing);
                Some(Entity::Billing(project))
            }
            Row::Subscription(paid) => Some(Entity::Subscription(keep(
                &mut self.subscriptions,
                paid.id,
                paid,
            ))),
            // No write here changes these two.
            Row::ProjectCost(cost) => {
                self.costs.insert(cost.project, cost);
                None
            }
            Row::ProjectProfit(profit) => {
                self.profits.insert(profit.project, profit);
                None
            }
            _ => None,
        }
    }

    /// `put` for the workspace's own settings.
    fn put_setting(&mut self, row: Row) -> Option<Entity> {
        match row {
            Row::Currency(currency) => {
                self.currency = Some(currency.code);
                Some(Entity::Currency)
            }
            Row::TimeZone(zone) => {
                self.time_zone = Some(zone.name);
                Some(Entity::TimeZone)
            }
            Row::Calendar(calendar) => {
                self.calendar = calendar;
                Some(Entity::Calendar)
            }
            Row::Workspace(workspace) => {
                self.workspace = Some(workspace);
                Some(Entity::Workspace)
            }
            _ => None,
        }
    }

    fn put_connection(&mut self, row: Row) -> Option<Entity> {
        match row {
            Row::Repo(repo) => Some(Entity::Repo(keep(&mut self.repos, repo.id, repo))),
            Row::GitLink(link) => {
                let id = link.id;
                self.keep_git_link(link);
                Some(Entity::GitLink(id))
            }
            Row::Webhook(hook) => Some(Entity::Webhook(keep(&mut self.webhooks, hook.id, hook))),
            _ => None,
        }
    }

    fn put(&mut self, row: Row) -> Option<Entity> {
        match row {
            Row::Project(project) => Some(Entity::Project(keep(
                &mut self.projects,
                project.id,
                project,
            ))),
            Row::State(state) => {
                self.states.insert(state.id, state);
                None
            }
            Row::Issue(issue) => Some(Entity::Issue(keep(&mut self.issues, issue.id, issue))),
            Row::Member(_) | Row::Role(_) | Row::Invitation(_) | Row::ProjectMember(_) => {
                self.put_person(row)
            }
            Row::View(view) => Some(Entity::View(keep(&mut self.views, view.id, view))),
            Row::Comment(comment) => Some(Entity::Comment(keep(
                &mut self.comments,
                comment.id,
                comment,
            ))),
            Row::Reaction(reaction) => Some(set_reaction(&mut self.reactions, &reaction)),
            Row::Notification(_) | Row::WeekNotice(_) | Row::RenewalNotice(_) => {
                self.put_notice(row)
            }
            Row::Label(label) => Some(Entity::Label(keep(&mut self.labels, label.id, label))),
            Row::Milestone(milestone) => Some(Entity::Milestone(keep(
                &mut self.milestones,
                milestone.id,
                milestone,
            ))),
            Row::Cycle(cycle) => Some(Entity::Cycle(keep(&mut self.cycles, cycle.id, cycle))),
            Row::Attachment(_) | Row::FilePurged(_) | Row::Folder(_) | Row::FolderPurged(_) => {
                self.put_file(row)
            }
            Row::TimeEntry(entry) => {
                self.time_entries.insert(entry.id, entry);
                Some(Entity::Time)
            }
            Row::Rate(rate) => Some(Entity::Rate(keep(&mut self.rates, rate.id, rate))),
            Row::Budget(budget) => {
                let key = (budget.project, budget.kind);
                self.budgets.insert(key, budget);
                Some(Entity::Budget(key.0, key.1))
            }
            Row::Expense(expense) => Some(Entity::Expense(keep(
                &mut self.expenses,
                expense.id,
                expense,
            ))),
            Row::Billing(_)
            | Row::ProjectCost(_)
            | Row::ProjectProfit(_)
            | Row::Subscription(_) => self.put_finance(row),
            Row::Currency(_) | Row::TimeZone(_) | Row::Calendar(_) | Row::Workspace(_) => {
                self.put_setting(row)
            }
            Row::Repo(_) | Row::GitLink(_) | Row::Webhook(_) => self.put_connection(row),
            Row::WeekApproval(week) => Some(week_entity(&mut self.week_approvals, week)),
            Row::Template(template) => Some(Entity::Template(keep(
                &mut self.templates,
                template.id,
                template,
            ))),
            Row::Dependency(dependency) => {
                Some(dependency_entity(&mut self.dependencies, dependency))
            }
            Row::MilestoneLink(link) => {
                schedule::keep_link(&mut self.milestone_links, link);
                Some(Entity::Plan)
            }
            Row::Recurring(repeat) => Some(Entity::Recurring(keep(
                &mut self.recurring,
                repeat.id,
                repeat,
            ))),
            Row::Purged(purged) => {
                self.purged(purged.issue);
                Some(Entity::Issue(purged.issue))
            }
            Row::Channel(_)
            | Row::ChannelMember(_)
            | Row::ChannelRead(_)
            | Row::ChannelNotify(_)
            | Row::Message(_)
            | Row::SavedMessage(_)
            | Row::ChatNotice(_)
            | Row::RingsFrom(_) => self.put_chat(row),
            Row::ScheduledMessage(_) | Row::Reminder(_) | Row::ChannelLayout(_) => {
                self.put_later(row)
            }
            Row::TimeOut(_) | Row::ChannelBan(_) | Row::WorkspaceBan(_) => self.put_moderation(row),
            Row::Unknown => None,
        }
    }

    fn put_notice(&mut self, row: Row) -> Option<Entity> {
        match row {
            Row::Notification(row) => drop(self.notifications.insert(row.id, row)),
            Row::WeekNotice(row) => drop(self.week_notices.insert(row.id, row)),
            Row::RenewalNotice(row) => drop(self.renewal_notices.insert(row.id, row)),
            _ => return None,
        }
        Some(Entity::Inbox)
    }
}

/// The only entities a pending write can touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Entity {
    Project(ProjectId),
    Issue(IssueId),
    View(ViewId),
    /// A member, with their ban from the workspace.
    Member(UserId),
    Role(RoleId),
    Invitation(InvitationId),
    ProjectMember(ProjectId, UserId),
    Comment(CommentId),
    Reaction((CommentId, UserId, Reaction)),
    /// A read write may name many notifications, so they count as one.
    Inbox,
    Label(LabelId),
    Milestone(MilestoneId),
    Cycle(CycleId),
    Attachment(AttachmentId),
    Folder(FolderId),
    /// A start may stop another timer, so all your entries count as one.
    Time,
    Rate(RateId),
    Budget(ProjectId, BudgetKind),
    Expense(ExpenseId),
    Subscription(SubscriptionId),
    Billing(ProjectId),
    /// One person's week, by its Monday.
    Week(UserId, Day),
    Template(TemplateId),
    Recurring(RecurringId),
    Dependency(IssueId, IssueId),
    /// A move or link may change any date of a project: see `moves_many`.
    Plan,
    Calendar,
    Webhook(WebhookId),
    Currency,
    TimeZone,
    Workspace,
    Repo(RepoId),
    GitLink(GitLinkId),
    TimeOut(UserId),
    /// Whose calls ring for this person.
    RingsFrom,
    /// A channel with its people and bans, and what this user read and hears of it.
    Channel(ChannelId),
    Message(MessageId),
    Saved(MessageId),
    Scheduled(MessageId),
    Reminder(MessageId),
    ChannelLayout,
    /// Marking unread names a message, and only the rows know its channel: see `moves_many`.
    Reading,
}

/// The writes to chat that have an Undo, and `more`.
macro_rules! chat_change {
    ($($more:pat),*) => {
        Op::CreateChannel { .. }
            | Op::UpdateChannel { .. }
            | Op::SetChannelMember { .. }
            | Op::SetChannelNotify { .. }
            | Op::MuteChannel { .. }
            | Op::SetChannelRings { .. }
            | Op::SetChannelWriters { .. }
            | Op::EditMessage { .. }
            | Op::DeleteMessage { .. }
            | Op::PinMessage { .. }
            | Op::DecideMessage { .. }
            | Op::SetMessageCard { .. }
            | Op::ReactToMessage { .. }
            | Op::SaveMessage { .. }
            $(| $more)*
    };
}

/// The writes to files and folders that have an Undo, and `more`.
macro_rules! file_change {
    ($($more:pat),*) => {
        Op::ArchiveAttachment { .. }
            | Op::RenameAttachment { .. }
            | Op::MoveAttachment { .. }
            | Op::CreateFolder { .. }
            | Op::RenameFolder { .. }
            | Op::MoveFolder { .. }
            | Op::ArchiveFolder { .. }
            $(| $more)*
    };
}

#[expect(clippy::too_many_lines, reason = "one line for each change there is")]
fn entity(me: UserId, op: &Op) -> Option<Entity> {
    match op {
        Op::CreateProject { id, .. }
        | Op::UpdateProject { id, .. }
        | Op::ArchiveProject { id, .. } => Some(Entity::Project(*id)),
        Op::SetProjectDates { project, .. } => Some(Entity::Project(*project)),
        Op::CreateIssue { id, .. }
        | Op::UpdateIssue { id, .. }
        | Op::MoveIssue { id, .. }
        | Op::PurgeIssue { id } => Some(Entity::Issue(*id)),
        Op::SaveView { id, .. } | Op::ArchiveView { id, .. } => Some(Entity::View(*id)),
        Op::InviteMember { user, .. }
        | Op::SetMemberRole { user, .. }
        | Op::ArchiveMember { user, .. }
        | Op::AssignRole { user, .. }
        | Op::SetLead { user, .. }
        | Op::SignOutMember { user }
        | Op::ResetSecondStep { user }
        | Op::SetWeekHours { user, .. }
        | Op::BanFromWorkspace { user, .. }
        | Op::SetFinanceAccess { user, .. } => Some(Entity::Member(*user)),
        Op::TimeOut { user, .. } => Some(Entity::TimeOut(*user)),
        Op::BanFromChannel { channel, .. }
        | Op::SetChannelManager { channel, .. }
        | Op::SetCallPlaces { channel, .. } => Some(Entity::Channel(*channel)),
        Op::SetProfile { .. } => Some(Entity::Member(me)),
        Op::SaveRole { id, .. } => Some(Entity::Role(*id)),
        Op::Invite { id, .. } | Op::ResendInvitation { id } | Op::CancelInvitation { id, .. } => {
            Some(Entity::Invitation(*id))
        }
        Op::SetProjectRole { project, user, .. } => Some(Entity::ProjectMember(*project, *user)),
        Op::CreateComment { id, .. }
        | Op::EditComment { id, .. }
        | Op::ArchiveComment { id, .. } => Some(Entity::Comment(*id)),
        Op::React {
            comment, reaction, ..
        } => Some(Entity::Reaction((*comment, me, *reaction))),
        Op::ReadNotifications { .. } => Some(Entity::Inbox),
        Op::CreateLabel { id, .. } => Some(Entity::Label(*id)),
        Op::CreateMilestone { id, .. }
        | Op::SetMilestoneTarget { id, .. }
        | Op::UpdateMilestone { id, .. } => Some(Entity::Milestone(*id)),
        // Completing one moves issues too: see `moves_many`.
        Op::CreateCycle { id, .. }
        | Op::ArchiveCycle { id, .. }
        | Op::UpdateCycle { id, .. }
        | Op::CompleteCycle { id, .. } => Some(Entity::Cycle(*id)),
        file_change!(Op::EraseAttachment { .. }, Op::EraseFolder { .. }) => folders::entity(op),
        Op::StartTimer { .. }
        | Op::StopTimer { .. }
        | Op::LogTime { .. }
        | Op::UpdateTimeEntry { .. } => Some(Entity::Time),
        Op::SetRate { id, .. } | Op::ArchiveRate { id, .. } => Some(Entity::Rate(*id)),
        Op::SetBudget { project, kind, .. } => Some(Entity::Budget(*project, *kind)),
        Op::AddExpense { id, .. } | Op::UpdateExpense { id, .. } => Some(Entity::Expense(*id)),
        Op::AddSubscription { id, .. }
        | Op::UpdateSubscription { id, .. }
        | Op::RenewSubscription { id, .. } => Some(Entity::Subscription(*id)),
        Op::SetBilling { project, .. } => Some(Entity::Billing(*project)),
        Op::SubmitWeek { week_start, .. } | Op::WithdrawWeek { week_start } => {
            Some(Entity::Week(me, domain::week_start(*week_start)))
        }
        Op::DecideWeek {
            user, week_start, ..
        } => Some(Entity::Week(*user, domain::week_start(*week_start))),
        Op::CreateTemplate { id, .. } | Op::ArchiveTemplate { id, .. } => {
            Some(Entity::Template(*id))
        }
        Op::CreateRecurring { id, .. } | Op::ArchiveRecurring { id, .. } => {
            Some(Entity::Recurring(*id))
        }
        Op::AddDependency { blocker, blocked } | Op::RemoveDependency { blocker, blocked } => {
            Some(Entity::Dependency(*blocker, *blocked))
        }
        Op::Reschedule { .. }
        | Op::LinkTasks { .. }
        | Op::UnlinkTasks { .. }
        | Op::RestorePlan { .. } => Some(Entity::Plan),
        Op::LockDates { item, .. } => Some(match item {
            PlanItem::Issue(id) => Entity::Issue(*id),
            PlanItem::Milestone(id) => Entity::Milestone(*id),
        }),
        Op::SetWorkWeek { .. } | Op::SetDayOff { .. } => Some(Entity::Calendar),
        Op::ConnectWebhook { id, .. } | Op::ArchiveWebhook { id, .. } => Some(Entity::Webhook(*id)),
        Op::CreateIssueFromTemplate { id, .. } | Op::TriageIssue { id, .. } => {
            Some(Entity::Issue(*id))
        }
        Op::SetCurrency { .. } => Some(Entity::Currency),
        Op::SetTimeZone { .. } => Some(Entity::TimeZone),
        Op::RenameWorkspace { .. }
        | Op::SetSecurity { .. }
        | Op::SetEntryRules { .. }
        | Op::SignEverybodyOut => Some(Entity::Workspace),
        Op::ConnectRepo { id, .. } | Op::ArchiveRepo { id, .. } => Some(Entity::Repo(*id)),
        Op::LinkGit { id, .. } | Op::ArchiveGitLink { id, .. } => Some(Entity::GitLink(*id)),
        chat_change!(
            Op::UnreadFrom { .. },
            Op::OpenDirect { .. },
            Op::ReadChannel { .. },
            Op::PostMessage { .. }
        ) => chat::entity(me, op),
        Op::PostVoice { .. }
        | Op::PostPoll { .. }
        | Op::Vote { .. }
        | Op::ClosePoll { .. }
        | Op::ScheduleMessage { .. }
        | Op::UnscheduleMessage { .. }
        | Op::RemindOfMessage { .. }
        | Op::SortChannels { .. } => later::entity(op),
        Op::SetRingsFrom { .. } => Some(Entity::RingsFrom),
        // The server alone knows what it deletes and brings back.
        Op::WipeMessages { .. } | Op::Unknown => None,
    }
}

/// Whether `op` changes rows beyond its `entity`, which only the rows themselves can name.
const fn moves_many(op: &Op) -> bool {
    matches!(
        op,
        Op::CompleteCycle { .. }
            | Op::Reschedule { .. }
            | Op::LinkTasks { .. }
            | Op::UnlinkTasks { .. }
            | Op::RestorePlan { .. }
            | Op::UnreadFrom { .. }
    )
}

#[derive(Debug)]
struct Pending {
    mutation: Mutation,
    /// Set by `Ack`; the write is dropped once the cursor reaches it.
    acked: Option<i64>,
}

#[derive(Debug)]
pub struct Model {
    me: UserId,
    cursor: i64,
    confirmed: Rows,
    // ponytail: a full second copy of the rows; keep only overlaid entities if memory matters.
    shown: Rows,
    pending: Vec<Pending>,
    histories: HashMap<IssueId, History>,
    /// Who else has which issue open; never stored.
    presence: HashMap<UserId, IssueId>,
    statuses: status::Statuses,
    chat: chat::Chat,
    /// Shared with the engine, so that writing a message never waits for the rows.
    device: Arc<Mutex<Device>>,
    /// The watched Insights that came; `None` inside while the server said there are none.
    insights: Vec<(InsightsOf, Option<protocol::Report>)>,
}

impl Model {
    #[cfg(test)]
    pub(crate) fn new(me: UserId, rows: Vec<Row>, cursor: i64) -> Self {
        Self::on(Arc::default(), me, rows, cursor)
    }

    pub(crate) fn on(device: Arc<Mutex<Device>>, me: UserId, rows: Vec<Row>, cursor: i64) -> Self {
        let confirmed = Rows::from_rows(rows);
        Self {
            me,
            cursor,
            shown: confirmed.clone(),
            chat: chat::Chat::of(&confirmed),
            statuses: status::Statuses::default(),
            device,
            confirmed,
            pending: Vec::new(),
            histories: HashMap::new(),
            presence: HashMap::new(),
            insights: Vec::new(),
        }
    }

    /// This user, whose rows these are.
    pub fn me(&self) -> UserId {
        self.me
    }

    pub fn projects(&self) -> impl Iterator<Item = &ProjectRow> {
        self.shown.projects.values()
    }

    pub fn states(&self) -> impl Iterator<Item = &StateRow> {
        self.shown.states.values()
    }

    pub fn issues(&self) -> impl Iterator<Item = &IssueRow> {
        self.shown.issues.values()
    }

    /// Live issues assigned to this user, in every open project they see.
    pub fn mine(&self) -> impl Iterator<Item = &IssueRow> {
        self.issues().filter(|issue| {
            issue.assignee == Some(self.me) && !issue.archived && self.is_open(issue.project)
        })
    }

    pub fn project(&self, id: ProjectId) -> Option<&ProjectRow> {
        self.shown.projects.get(&id)
    }

    /// Whether `id` is a project here that is not archived. An archived one refuses writes to
    /// its tasks.
    pub fn is_open(&self, id: ProjectId) -> bool {
        self.project(id).is_some_and(|project| !project.archived)
    }

    pub fn issue(&self, id: IssueId) -> Option<&IssueRow> {
        self.shown.issues.get(&id)
    }

    /// The IANA zone the workspace counts its days in; UTC until a server says otherwise.
    pub fn time_zone(&self) -> &str {
        self.shown.time_zone.as_deref().unwrap_or("UTC")
    }

    /// The day it is on the workspace's clock, as everyone in it counts days.
    pub fn today(&self) -> Day {
        self.day_and_minute().0
    }

    /// [`Self::today`] and the minutes since its midnight.
    pub fn day_and_minute(&self) -> (Day, u16) {
        self.moment_at(crate::now_ms())
    }

    /// The workspace's day at `ms` since 1970, and the minutes since its midnight.
    pub(crate) fn moment_at(&self, ms: i64) -> (Day, u16) {
        let local = jiff::Timestamp::from_millisecond(ms)
            .and_then(|at| at.in_tz(self.time_zone()))
            .ok()
            .and_then(|at| {
                let day = Day::from_ymd(
                    at.year().into(),
                    u32::try_from(at.month()).ok()?,
                    u32::try_from(at.day()).ok()?,
                )?;
                let minute = u16::from(at.hour().unsigned_abs()) * 60;
                Some((day, minute + u16::from(at.minute().unsigned_abs())))
            });
        local.unwrap_or_else(|| (Day::from_ms(ms), 0))
    }

    /// The workspace's name and sign-in rules; `None` until a server that sends them did.
    pub fn workspace(&self) -> Option<&WorkspaceRow> {
        self.shown.workspace.as_ref()
    }

    /// The op that undoes `op`, read from the rows as shown now, so call it before applying
    /// `op`. Only the fields `op` changes are put back; `None` for absent rows and for creates,
    /// save a cycle's, which undo archives so its days are free again.
    #[expect(clippy::too_many_lines, reason = "one line for each change there is")]
    pub fn inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::UpdateIssue { id, patch } => self.issue_inverse(*id, patch),
            Op::MoveIssue { id, .. } => {
                let was = self.issue(*id)?;
                Some(Op::MoveIssue {
                    id: *id,
                    state: was.state,
                    sort_key: was.sort_key.clone(),
                })
            }
            Op::SaveView { .. } | Op::ArchiveView { .. } => self.view_inverse(op),
            Op::SetMemberRole { .. }
            | Op::ArchiveMember { .. }
            | Op::AssignRole { .. }
            | Op::SetLead { .. }
            | Op::SaveRole { .. }
            | Op::Invite { .. }
            | Op::CancelInvitation { .. }
            | Op::SetProfile { .. }
            | Op::SetWeekHours { .. }
            | Op::SetProjectRole { .. } => self.people_inverse(op),
            Op::SetProjectDates { .. } | Op::UpdateProject { .. } | Op::ArchiveProject { .. } => {
                self.project_inverse(op)
            }
            Op::SetMilestoneTarget { id, .. } => self.target_inverse(*id),
            Op::UpdateMilestone { id, patch } => self.milestone_inverse(*id, patch),
            Op::EditComment { .. } | Op::ArchiveComment { .. } | Op::React { .. } => {
                self.comment_inverse(op)
            }
            Op::CreateCycle { .. }
            | Op::ArchiveCycle { .. }
            | Op::UpdateCycle { .. }
            | Op::CompleteCycle { .. } => self.cycle_inverse(op),
            file_change!() => self.file_inverse(op),
            Op::UpdateTimeEntry { .. } | Op::WithdrawWeek { .. } => self.time_inverse(op),
            Op::CreateTemplate { .. }
            | Op::ArchiveTemplate { .. }
            | Op::CreateRecurring { .. }
            | Op::ArchiveRecurring { .. }
            | Op::TriageIssue { .. }
            | Op::AddDependency { .. }
            | Op::RemoveDependency { .. } => self.planning_inverse(op),
            Op::Reschedule { .. }
            | Op::LinkTasks { .. }
            | Op::UnlinkTasks { .. }
            | Op::RestorePlan { .. }
            | Op::LockDates { .. }
            | Op::SetWorkWeek { .. }
            | Op::SetDayOff { .. } => self.schedule_inverse(op),
            Op::ArchiveRate { .. }
            | Op::SetRate { .. }
            | Op::SetBudget { .. }
            | Op::SetFinanceAccess { .. }
            | Op::AddExpense { .. }
            | Op::UpdateExpense { .. }
            | Op::SetBilling { .. }
            | Op::ConnectWebhook { .. }
            | Op::ArchiveWebhook { .. }
            | Op::SetCurrency { .. } => self.money_inverse(op),
            Op::AddSubscription { .. }
            | Op::UpdateSubscription { .. }
            | Op::RenewSubscription { .. } => self.subscription_inverse(op),
            Op::ConnectRepo { .. }
            | Op::ArchiveRepo { .. }
            | Op::LinkGit { .. }
            | Op::ArchiveGitLink { .. } => self.repo_inverse(op),
            Op::SetTimeZone { .. } => Some(Op::SetTimeZone {
                name: self.shown.time_zone.clone()?,
            }),
            Op::RenameWorkspace { .. } | Op::SetSecurity { .. } | Op::SetEntryRules { .. } | Op::SignEverybodyOut => self.workspace_inverse(op),
            chat_change!() => self.chat_inverse(op),
            Op::PostVoice { .. }
            | Op::PostPoll { .. }
            | Op::Vote { .. }
            | Op::ClosePoll { .. }
            | Op::ScheduleMessage { .. }
            | Op::UnscheduleMessage { .. }
            | Op::RemindOfMessage { .. }
            | Op::SortChannels { .. } => self.later_inverse(op),
            Op::SetRingsFrom { .. }
            | Op::WipeMessages { .. }
            | Op::TimeOut { .. }
            | Op::BanFromChannel { .. }
            | Op::BanFromWorkspace { .. }
            | Op::SetChannelManager { .. }
            | Op::SetCallPlaces { .. } => self.moderation_inverse(op),
            Op::CreateProject { .. }
            | Op::CreateIssue { .. }
            // An empty conversation is in nobody's way, and what was sent or read stays so.
            | Op::OpenDirect { .. }
            | Op::ReadChannel { .. }
            | Op::UnreadFrom { .. }
            | Op::PostMessage { .. }
            | Op::InviteMember { .. }
            | Op::ResendInvitation { .. }
            | Op::SignOutMember { .. }
            | Op::ResetSecondStep { .. }
            | Op::CreateComment { .. }
            | Op::CreateLabel { .. }
            | Op::CreateMilestone { .. }
            // Purging is for good.
            | Op::PurgeIssue { .. }
            | Op::EraseAttachment { .. }
            | Op::EraseFolder { .. }
            | Op::StartTimer { .. }
            | Op::StopTimer { .. }
            | Op::LogTime { .. }
            // Read state is no undo step: U toggles it back.
            | Op::ReadNotifications { .. }
            // A decision is not undone by the app: an admin decides again from submitted.
            | Op::SubmitWeek { .. }
            | Op::DecideWeek { .. }
            | Op::CreateIssueFromTemplate { .. }
            | Op::Unknown => None,
        }
    }

    /// `inverse` for a saved view.
    fn view_inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::SaveView { id, .. } => {
                let was = self.view(*id)?;
                Some(Op::SaveView {
                    id: *id,
                    project: was.project,
                    name: was.name.clone(),
                    filter: was.filter.clone(),
                    grouping: was.grouping,
                    order: was.order,
                    layout: was.layout,
                })
            }
            Op::ArchiveView { id, .. } => {
                let was = self.view(*id)?;
                Some(Op::ArchiveView {
                    id: *id,
                    archived: was.archived,
                })
            }
            _ => None,
        }
    }

    /// `inverse` for templates, repeats and Triage.
    fn planning_inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::CreateTemplate { id, .. } => Some(Op::ArchiveTemplate {
                id: *id,
                archived: true,
            }),
            Op::ArchiveTemplate { id, .. } => Some(Op::ArchiveTemplate {
                id: *id,
                archived: self.shown.templates.get(id)?.archived,
            }),
            Op::CreateRecurring { id, .. } => Some(Op::ArchiveRecurring {
                id: *id,
                archived: true,
            }),
            Op::ArchiveRecurring { id, .. } => Some(Op::ArchiveRecurring {
                id: *id,
                archived: self.shown.recurring.get(id)?.archived,
            }),
            // Undo of a decline: the issue comes back, still on Triage.
            Op::TriageIssue {
                id,
                action: protocol::TriageAction::Decline,
            } => Some(Op::UpdateIssue {
                id: *id,
                patch: IssuePatch {
                    archived: Some(false),
                    ..IssuePatch::default()
                },
            }),
            Op::AddDependency { blocker, blocked } => Some(Op::RemoveDependency {
                blocker: *blocker,
                blocked: *blocked,
            }),
            Op::RemoveDependency { blocker, blocked } => Some(Op::AddDependency {
                blocker: *blocker,
                blocked: *blocked,
            }),
            _ => None,
        }
    }

    /// `inverse` for a comment's text, its archived state or a reaction on it.
    fn comment_inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::EditComment { id, .. } => Some(Op::EditComment {
                id: *id,
                body_md: self.comment(*id)?.body_md.clone(),
            }),
            Op::ArchiveComment { id, .. } => Some(Op::ArchiveComment {
                id: *id,
                archived: self.comment(*id)?.archived,
            }),
            Op::React {
                comment, reaction, ..
            } => Some(Op::React {
                comment: *comment,
                reaction: *reaction,
                on: self
                    .shown
                    .reactions
                    .contains(&(*comment, self.me, *reaction)),
            }),
            _ => None,
        }
    }

    /// `inverse` for an issue edit: the patched fields as they are now.
    fn issue_inverse(&self, id: IssueId, patch: &IssuePatch) -> Option<Op> {
        let was = self.issue(id)?;
        // Setting one date can move the other, as `dated` does.
        let starts = match patch.due {
            Some(Set::To(due)) => domain::start_for(was.start, due, due) != was.start,
            _ => false,
        };
        let ends = match patch.start {
            Some(Set::To(start)) => domain::due_for(start, was.due) != was.due,
            _ => false,
        };
        let patch = IssuePatch {
            title: patch.title.as_ref().map(|_| was.title.clone()),
            description_md: patch
                .description_md
                .as_ref()
                .map(|_| was.description_md.clone()),
            priority: patch.priority.map(|_| was.priority),
            issue_type: patch.issue_type.map(|_| was.issue_type),
            assignee: patch
                .assignee
                .map(|_| was.assignee.map_or(Assignee::Nobody, Assignee::User)),
            archived: patch.archived.map(|_| was.archived),
            parent: patch.parent.map(|_| Set::from_option(was.parent)),
            milestone: patch.milestone.map(|_| Set::from_option(was.milestone)),
            release: patch.release.map(|_| Set::from_option(was.release)),
            labels: patch.labels.as_ref().map(|_| was.labels.clone()),
            due: (ends || patch.due.is_some()).then(|| Set::from_option(was.due)),
            // Clearing the date took the time with it.
            due_minute: (patch.due_minute.is_some()
                || (patch.due == Some(Set::Clear) && was.due_minute.is_some()))
            .then(|| Set::from_option(was.due_minute)),
            start: (starts || patch.start.is_some()).then(|| Set::from_option(was.start)),
            estimate: patch.estimate.map(|_| Set::from_option(was.estimate)),
            cycle: patch.cycle.map(|_| Set::from_option(was.cycle)),
            color: patch
                .color
                .as_ref()
                .map(|_| Set::from_option(was.color.clone())),
        };
        Some(Op::UpdateIssue { id, patch })
    }

    /// `inverse` for a milestone's target date.
    fn target_inverse(&self, id: MilestoneId) -> Option<Op> {
        let target = self.milestone(id)?.target;
        Some(Op::SetMilestoneTarget { id, target })
    }

    /// `inverse` for a milestone's or release's patched fields.
    fn milestone_inverse(&self, id: MilestoneId, patch: &MilestonePatch) -> Option<Op> {
        let was = self.milestone(id)?;
        let patch = MilestonePatch {
            name: patch.name.as_ref().map(|_| was.name.clone()),
            description: patch.description.as_ref().map(|_| was.description.clone()),
            target: patch.target.map(|_| Set::from_option(was.target)),
            released: patch.released.map(|_| Set::from_option(was.released)),
            archived: patch.archived.map(|_| was.archived),
        };
        Some(Op::UpdateMilestone { id, patch })
    }

    /// `inverse` for a project's dates, its patched fields or its archived state.
    fn project_inverse(&self, op: &Op) -> Option<Op> {
        match op {
            Op::SetProjectDates { project, .. } => {
                let was = self.project(*project)?;
                Some(Op::SetProjectDates {
                    project: *project,
                    start: was.start,
                    target: was.target,
                })
            }
            Op::UpdateProject { id, patch } => {
                let was = self.project(*id)?;
                let patch = ProjectPatch {
                    name: patch.name.as_ref().map(|_| was.name.clone()),
                    color: patch.color.as_ref().map(|_| was.color.clone()),
                    lead: patch
                        .lead
                        .map(|_| was.lead.map_or(Assignee::Nobody, Assignee::User)),
                    health: patch.health.map(|_| Set::from_option(was.health)),
                    linked_moves: patch.linked_moves.map(|_| was.linked_moves),
                };
                Some(Op::UpdateProject { id: *id, patch })
            }
            Op::ArchiveProject { id, .. } => Some(Op::ArchiveProject {
                id: *id,
                archived: self.project(*id)?.archived,
            }),
            _ => None,
        }
    }

    /// This user's saved views, archived ones included (Undo restores them).
    pub fn views(&self) -> impl Iterator<Item = &ViewRow> {
        self.shown.views.values()
    }

    pub fn view(&self, id: ViewId) -> Option<&ViewRow> {
        self.shown.views.get(&id)
    }

    /// True when this user already keeps `VIEWS_MAX` live views in `project`; the server
    /// refuses one more.
    pub fn views_full(&self, project: ProjectId) -> bool {
        let live = self
            .views()
            .filter(|v| v.project == project && v.owner == self.me && !v.archived)
            .count();
        live >= VIEWS_MAX as usize
    }

    /// The last server change these rows include.
    pub fn cursor(&self) -> i64 {
        self.cursor
    }

    /// Writes not yet confirmed by a change from the server.
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Writes the server has not answered yet: queued offline or on their way.
    pub fn waiting(&self) -> usize {
        self.unacked().count()
    }

    pub(crate) fn unacked(&self) -> impl Iterator<Item = &Mutation> {
        self.pending
            .iter()
            .filter(|pending| pending.acked.is_none())
            .map(|pending| &pending.mutation)
    }

    /// Shows `mutation` at once, before the server answers.
    pub(crate) fn push(&mut self, mutation: Mutation) {
        apply_op(self.me, &mut self.shown, &mutation.op);
        self.pending.push(Pending {
            mutation,
            acked: None,
        });
    }

    pub(crate) fn ack(&mut self, mutation: Uuid, sync_id: i64) {
        if let Some(pending) = self.pending.iter_mut().find(|p| p.mutation.id == mutation) {
            pending.acked = Some(sync_id);
        }
        self.settle();
    }

    /// Drops a refused write; returns false if it was not pending.
    pub(crate) fn reject(&mut self, mutation: Uuid) -> bool {
        let Some(index) = self.pending.iter().position(|p| p.mutation.id == mutation) else {
            return false;
        };
        let op = self.pending.remove(index).mutation.op;
        self.refresh(entity(self.me, &op), moves_many(&op));
        true
    }

    /// Applies server changes after the cursor and moves it to `up_to`.
    pub(crate) fn apply(&mut self, changes: &[Change], up_to: i64) {
        let cursor = self.cursor;
        // Each once at the end: time entries are recomputed all together.
        let mut touched = HashSet::new();
        for change in changes.iter().filter(|change| change.sync_id > cursor) {
            // Before `keeps`: a comment on a task that is not open is not kept, but its mention is.
            if let Row::Comment(comment) = &change.row
                && comment.archived
            {
                for rows in [&mut self.confirmed, &mut self.shown] {
                    let gone = Some(comment.id);
                    rows.notifications.retain(|_, n| n.comment != gone);
                }
            }
            if !self.keeps(&change.row) {
                continue;
            }
            if let Row::Purged(purged) = &change.row {
                self.shown.forget(purged.issue);
                self.histories.remove(&purged.issue);
            }
            if let Row::Message(message) = &change.row {
                self.take_message(message);
            }
            let entity = self.confirmed.put(change.row.clone());
            match entity {
                Some(entity) if self.touches(entity) => {
                    touched.insert(entity);
                }
                _ => {
                    self.shown.put(change.row.clone());
                }
            }
        }
        self.refresh(touched, false);
        self.cursor = self.cursor.max(up_to);
        self.settle();
    }

    /// Replaces every confirmed row with a snapshot taken at `up_to`.
    /// Threads are not in snapshots: each loads again when its issue is opened.
    pub(crate) fn replace(&mut self, rows: Vec<Row>, up_to: i64) {
        let uploads = std::mem::take(&mut self.confirmed.uploads);
        self.confirmed = Rows::from_rows(rows);
        self.confirmed.uploads = uploads;
        self.chat.replaced(&self.confirmed);
        self.histories.clear();
        self.cursor = up_to;
        self.pending
            .retain(|p| p.acked.is_none_or(|sync_id| sync_id > up_to));
        self.rebuild();
    }

    /// Shown rows = confirmed rows with every pending write applied in order.
    fn rebuild(&mut self) {
        self.shown = self.confirmed.clone();
        for pending in &self.pending {
            apply_op(self.me, &mut self.shown, &pending.mutation.op);
        }
    }

    /// Shows `touched` again. While a write that moves many rows is pending, or when `many` says
    /// one just left, that is every row.
    // ponytail: copies all rows, for the moment completing a cycle takes; track its issues if a
    // workspace grows big enough to notice.
    fn refresh(&mut self, touched: impl IntoIterator<Item = Entity>, many: bool) {
        if many || self.pending.iter().any(|p| moves_many(&p.mutation.op)) {
            return self.rebuild();
        }
        for entity in touched {
            self.recompute(entity);
        }
    }

    /// Drops acknowledged writes whose changes the rows now include.
    fn settle(&mut self) {
        let cursor = self.cursor;
        let me = self.me;
        let mut settled = HashSet::new();
        let mut many = false;
        self.pending.retain(|p| match p.acked {
            Some(sync_id) if sync_id <= cursor => {
                settled.extend(entity(me, &p.mutation.op));
                many |= moves_many(&p.mutation.op);
                false
            }
            _ => true,
        });
        if !settled.is_empty() {
            self.refresh(settled, many);
        }
    }

    fn touches(&self, entity: Entity) -> bool {
        self.pending
            .iter()
            .any(|p| self::entity(self.me, &p.mutation.op) == Some(entity))
    }

    /// Shows a project as confirmed, with its statuses and this user's role in it: one still being
    /// sent brings its own, and no other change touches them.
    fn restore_project(&mut self, id: ProjectId) {
        restore_map(&mut self.shown.projects, &self.confirmed.projects, id);
        self.shown.states.retain(|_, state| state.project != id);
        let states = self.confirmed.states.iter();
        let own = states.filter(|(_, state)| state.project == id);
        let own = own.map(|(id, state)| (*id, state.clone()));
        self.shown.states.extend(own);
        let lead = (id, self.me);
        if !self.confirmed.project_roles.contains_key(&lead) {
            self.shown.project_roles.remove(&lead);
        }
    }

    /// Shown row = confirmed row with the pending writes for it applied in order.
    fn recompute(&mut self, entity: Entity) {
        match entity {
            Entity::Project(id) => self.restore_project(id),
            Entity::Issue(id) => {
                restore_map(&mut self.shown.issues, &self.confirmed.issues, id);
            }
            Entity::View(id) => {
                restore_map(&mut self.shown.views, &self.confirmed.views, id);
            }
            Entity::Member(_)
            | Entity::Role(_)
            | Entity::Invitation(_)
            | Entity::ProjectMember(..)
            | Entity::TimeOut(_)
            | Entity::Channel(_)
            | Entity::Message(_)
            | Entity::Saved(_) => {
                self.restore_person(entity);
                self.restore_chat(entity);
                self.restore_moderation(entity);
            }
            Entity::Scheduled(_) | Entity::Reminder(_) | Entity::ChannelLayout => {
                self.restore_later(entity);
            }
            Entity::RingsFrom => self.shown.rings_from = self.confirmed.rings_from,
            Entity::Comment(id) => {
                restore_map(&mut self.shown.comments, &self.confirmed.comments, id);
            }
            Entity::Reaction(key) => {
                let confirmed = self.confirmed.reactions.contains(&key);
                restore_set(&mut self.shown.reactions, key, confirmed);
            }
            Entity::Inbox => self.restore_inbox(),
            Entity::Label(id) => restore_map(&mut self.shown.labels, &self.confirmed.labels, id),
            Entity::Milestone(id) => {
                restore_map(&mut self.shown.milestones, &self.confirmed.milestones, id);
            }
            Entity::Cycle(id) => restore_map(&mut self.shown.cycles, &self.confirmed.cycles, id),
            Entity::Attachment(id) => {
                restore_map(&mut self.shown.attachments, &self.confirmed.attachments, id);
            }
            Entity::Folder(id) => {
                restore_map(&mut self.shown.folders, &self.confirmed.folders, id);
            }
            Entity::Time => self
                .shown
                .time_entries
                .clone_from(&self.confirmed.time_entries),
            Entity::Rate(id) => restore_map(&mut self.shown.rates, &self.confirmed.rates, id),
            Entity::Budget(project, kind) => {
                let confirmed = self.confirmed.budgets.get(&(project, kind)).cloned();
                restore(&mut self.shown.budgets, (project, kind), confirmed);
            }
            Entity::Expense(id) => {
                restore_map(&mut self.shown.expenses, &self.confirmed.expenses, id);
            }
            Entity::Subscription(id) => {
                let confirmed = &self.confirmed.subscriptions;
                restore_map(&mut self.shown.subscriptions, confirmed, id);
            }
            Entity::Billing(project) => {
                restore_map(&mut self.shown.billing, &self.confirmed.billing, project);
            }
            Entity::Week(user, monday) => restore_map(
                &mut self.shown.week_approvals,
                &self.confirmed.week_approvals,
                (user, monday),
            ),
            Entity::Template(id) => {
                restore_map(&mut self.shown.templates, &self.confirmed.templates, id);
            }
            Entity::Recurring(id) => {
                restore_map(&mut self.shown.recurring, &self.confirmed.recurring, id);
            }
            Entity::Dependency(from, to) => {
                let key = (from, to);
                let confirmed = self.confirmed.dependencies.get(&key).cloned();
                restore(&mut self.shown.dependencies, key, confirmed);
            }
            // Only writes that move many touch these, and those show every row again.
            Entity::Plan | Entity::Reading => {}
            Entity::Calendar => self.shown.calendar.clone_from(&self.confirmed.calendar),
            Entity::Webhook(id) => {
                restore_map(&mut self.shown.webhooks, &self.confirmed.webhooks, id);
            }
            Entity::Currency => self.shown.currency.clone_from(&self.confirmed.currency),
            Entity::TimeZone => self.shown.time_zone.clone_from(&self.confirmed.time_zone),
            Entity::Workspace => self.shown.workspace.clone_from(&self.confirmed.workspace),
            Entity::Repo(id) => {
                restore_map(&mut self.shown.repos, &self.confirmed.repos, id);
            }
            Entity::GitLink(id) => {
                restore_map(&mut self.shown.git_links, &self.confirmed.git_links, id);
            }
        }
        for pending in &self.pending {
            if self::entity(self.me, &pending.mutation.op) == Some(entity) {
                apply_op(self.me, &mut self.shown, &pending.mutation.op);
            }
        }
    }

    fn restore_inbox(&mut self) {
        let (shown, confirmed) = (&mut self.shown, &self.confirmed);
        shown.notifications.clone_from(&confirmed.notifications);
        shown.chat_notices.clone_from(&confirmed.chat_notices);
        shown.week_notices.clone_from(&confirmed.week_notices);
        (shown.renewal_notices).clone_from(&confirmed.renewal_notices);
    }
}

/// Stores `row` under `id` and gives the id back.
fn keep<K: Copy + Eq + std::hash::Hash, V>(rows: &mut HashMap<K, V>, id: K, row: V) -> K {
    rows.insert(id, row);
    id
}

/// Keeps a week approval under its person and Monday, and names it.
/// Adds `id` to a per-key list once.
fn index<K: Eq + std::hash::Hash, V: Copy + PartialEq>(
    map: &mut HashMap<K, Vec<V>>,
    key: K,
    id: V,
) {
    let list = map.entry(key).or_default();
    if !list.contains(&id) {
        list.push(id);
    }
}

fn dependency_entity(
    edges: &mut HashMap<(IssueId, IssueId), DependencyRow>,
    edge: DependencyRow,
) -> Entity {
    let key = keep(edges, (edge.blocker, edge.blocked), edge);
    Entity::Dependency(key.0, key.1)
}

fn week_entity(
    weeks: &mut HashMap<(UserId, Day), WeekApprovalRow>,
    week: WeekApprovalRow,
) -> Entity {
    let (user, monday) = keep(weeks, (week.user, week.week_start), week);
    Entity::Week(user, monday)
}

fn restore_map<K: Copy + Eq + std::hash::Hash, V: Clone>(
    shown: &mut HashMap<K, V>,
    confirmed: &HashMap<K, V>,
    id: K,
) {
    let row = confirmed.get(&id).cloned();
    restore(shown, id, row);
}

fn restore<K: Eq + std::hash::Hash, V>(rows: &mut HashMap<K, V>, id: K, confirmed: Option<V>) {
    match confirmed {
        Some(row) => rows.insert(id, row),
        None => rows.remove(&id),
    };
}

fn set_project_role(
    roles: &mut HashMap<(ProjectId, UserId), ProjectRole>,
    member: &ProjectMemberRow,
) -> Entity {
    restore(roles, (member.project, member.user), member.role);
    Entity::ProjectMember(member.project, member.user)
}

fn set_reaction(
    reactions: &mut HashSet<(CommentId, UserId, Reaction)>,
    reaction: &protocol::ReactionRow,
) -> Entity {
    let key = (reaction.comment, reaction.user, reaction.reaction);
    restore_set(reactions, key, reaction.on);
    Entity::Reaction(key)
}

fn restore_set<K: Eq + std::hash::Hash>(set: &mut HashSet<K>, key: K, present: bool) {
    if present {
        set.insert(key);
    } else {
        set.remove(&key);
    }
}

/// A new project with its statuses and its maker's Lead role, as the server makes them.
fn apply_create_project(me: UserId, rows: &mut Rows, op: &Op) {
    let Op::CreateProject {
        id,
        key,
        name,
        color,
        visibility,
        states,
    } = op
    else {
        return;
    };
    rows.projects.entry(*id).or_insert_with(|| ProjectRow {
        id: *id,
        key: key.clone(),
        name: name.clone(),
        color: color.clone(),
        lead: Some(me),
        visibility: *visibility,
        archived: false,
        start: None,
        target: None,
        health: None,
        linked_moves: LinkedMoves::default(),
    });
    let role = rows.project_roles.entry((*id, me));
    role.or_insert(ProjectRole::Lead);
    // The same rows the server makes for these IDs; they may arrive after the project.
    let keys = SortKey::spread(DEFAULT_STATES.len()).unwrap_or_default();
    for ((state, sort_key), state_id) in DEFAULT_STATES.iter().zip(keys).zip(states) {
        let row = StateRow {
            id: *state_id,
            project: *id,
            name: state.name.into(),
            category: state.category,
            sort_key,
        };
        rows.states.entry(*state_id).or_insert(row);
    }
}

fn move_issue(rows: &mut Rows, id: IssueId, state: WorkflowStateId, sort_key: &SortKey) {
    if let Some(issue) = rows.issues.get_mut(&id) {
        issue.state = state;
        issue.sort_key = sort_key.clone();
    }
}

/// The optimistic effect of `op`. A create never overwrites a row the server already confirmed.
#[expect(clippy::too_many_lines, reason = "one line for each change there is")]
fn apply_op(me: UserId, rows: &mut Rows, op: &Op) {
    match op {
        Op::CreateProject { .. } => apply_create_project(me, rows, op),
        Op::CreateIssue { .. } => apply_create_issue(rows, op),
        Op::UpdateIssue { id, patch } => {
            if let Some(issue) = rows.issues.get_mut(id) {
                patch_issue(issue, patch);
            }
        }
        Op::MoveIssue {
            id,
            state,
            sort_key,
        } => move_issue(rows, *id, *state, sort_key),
        Op::SaveView { .. } | Op::ArchiveView { .. } => apply_view_op(me, rows, op),
        Op::InviteMember { .. }
        | Op::SetMemberRole { .. }
        | Op::ArchiveMember { .. }
        | Op::SaveRole { .. }
        | Op::AssignRole { .. }
        | Op::SetLead { .. }
        | Op::Invite { .. }
        | Op::ResendInvitation { .. }
        | Op::CancelInvitation { .. }
        | Op::SignOutMember { .. }
        | Op::ResetSecondStep { .. }
        | Op::SetProfile { .. }
        | Op::SetWeekHours { .. }
        | Op::SetProjectRole { .. } => rows.apply_people_op(me, op),
        Op::CreateComment { .. }
        | Op::EditComment { .. }
        | Op::ArchiveComment { .. }
        | Op::React { .. } => thread::apply_comment_op(me, rows, op),
        Op::ReadNotifications { ids, read } => inbox::mark(rows, ids, *read),
        Op::CreateLabel { .. }
        | Op::CreateMilestone { .. }
        | Op::SetMilestoneTarget { .. }
        | Op::UpdateMilestone { .. }
        | Op::CreateCycle { .. }
        | Op::ArchiveCycle { .. }
        | Op::UpdateCycle { .. }
        | Op::CompleteCycle { .. }
        | Op::PurgeIssue { .. }
        | Op::AddDependency { .. }
        | Op::RemoveDependency { .. }
        | Op::CreateTemplate { .. }
        | Op::ArchiveTemplate { .. }
        | Op::CreateRecurring { .. }
        | Op::ArchiveRecurring { .. }
        | Op::CreateIssueFromTemplate { .. }
        | Op::TriageIssue { .. }
        | Op::SetProjectDates { .. }
        | Op::UpdateProject { .. }
        | Op::ArchiveProject { .. } => planning::apply_op(rows, op),
        file_change!(Op::EraseAttachment { .. }, Op::EraseFolder { .. }) => {
            folders::apply(rows, op);
        }
        Op::StartTimer { .. }
        | Op::StopTimer { .. }
        | Op::LogTime { .. }
        | Op::UpdateTimeEntry { .. }
        | Op::SubmitWeek { .. }
        | Op::WithdrawWeek { .. }
        | Op::DecideWeek { .. } => time::apply_op(me, rows, op),
        Op::SetRate { .. }
        | Op::ArchiveRate { .. }
        | Op::SetBudget { .. }
        | Op::SetFinanceAccess { .. }
        | Op::AddExpense { .. }
        | Op::UpdateExpense { .. }
        | Op::SetBilling { .. }
        | Op::ConnectWebhook { .. }
        | Op::ArchiveWebhook { .. }
        | Op::SetCurrency { .. } => money::apply_op(rows, op),
        Op::AddSubscription { .. }
        | Op::UpdateSubscription { .. }
        | Op::RenewSubscription { .. } => subscriptions::apply_op(rows, op),
        Op::Reschedule { .. }
        | Op::LinkTasks { .. }
        | Op::UnlinkTasks { .. }
        | Op::RestorePlan { .. }
        | Op::LockDates { .. }
        | Op::SetWorkWeek { .. }
        | Op::SetDayOff { .. } => schedule::apply_op(rows, op),
        Op::ConnectRepo { .. }
        | Op::ArchiveRepo { .. }
        | Op::LinkGit { .. }
        | Op::ArchiveGitLink { .. } => github::apply_op(rows, op),
        Op::SetTimeZone { name } => rows.time_zone = Some(name.clone()),
        Op::RenameWorkspace { .. }
        | Op::SetSecurity { .. }
        | Op::SetEntryRules { .. }
        | Op::SignEverybodyOut => rows.apply_workspace_op(op),
        chat_change!(
            Op::UnreadFrom { .. },
            Op::OpenDirect { .. },
            Op::ReadChannel { .. },
            Op::PostMessage { .. }
        ) => chat::apply_op(me, rows, op),
        Op::TimeOut { .. }
        | Op::BanFromChannel { .. }
        | Op::BanFromWorkspace { .. }
        | Op::SetChannelManager { .. }
        | Op::SetCallPlaces { .. } => moderation::apply_op(me, rows, op),
        Op::PostVoice { .. }
        | Op::PostPoll { .. }
        | Op::Vote { .. }
        | Op::ClosePoll { .. }
        | Op::ScheduleMessage { .. }
        | Op::UnscheduleMessage { .. }
        | Op::RemindOfMessage { .. }
        | Op::SortChannels { .. } => later::apply_op(me, rows, op),
        Op::SetRingsFrom { from } => rows.rings_from = *from,
        Op::WipeMessages { .. } | Op::Unknown => {}
    }
}

/// Shows a new issue at once, under the fields the server will fill in.
fn apply_create_issue(rows: &mut Rows, op: &Op) {
    let Op::CreateIssue {
        id,
        project,
        title,
        description_md,
        state,
        issue_type,
        priority,
        assignee,
        sort_key,
    } = op
    else {
        return;
    };
    rows.issues.entry(*id).or_insert_with(|| IssueRow {
        id: *id,
        project: *project,
        number: 0,
        title: title.clone(),
        description_md: description_md.clone(),
        state: *state,
        issue_type: *issue_type,
        priority: *priority,
        assignee: *assignee,
        sort_key: sort_key.clone(),
        archived: false,
        parent: None,
        milestone: None,
        release: None,
        cycle: None,
        labels: Vec::new(),
        due: None,
        due_minute: None,
        start: None,
        estimate: None,
        logged_minutes: 0,
        triage: false,
        dates_locked: false,
        first_start: None,
        first_due: None,
        color: None,
    });
}

/// Writes the patched fields only.
fn patch_issue(issue: &mut IssueRow, patch: &IssuePatch) {
    if let Some(title) = &patch.title {
        issue.title.clone_from(title);
    }
    if let Some(description) = &patch.description_md {
        issue.description_md.clone_from(description);
    }
    if let Some(priority) = patch.priority {
        issue.priority = priority;
    }
    if let Some(issue_type) = patch.issue_type {
        issue.issue_type = issue_type;
    }
    if let Some(assignee) = patch.assignee {
        issue.assignee = match assignee {
            Assignee::Nobody => None,
            Assignee::User(user) => Some(user),
        };
    }
    if let Some(archived) = patch.archived {
        issue.archived = archived;
    }
    planning::apply_patch(issue, patch);
}

/// A save replaces the whole view but leaves its archived state alone, as the server does.
fn apply_view_op(me: UserId, rows: &mut Rows, op: &Op) {
    match op {
        Op::SaveView {
            id,
            project,
            name,
            filter,
            grouping,
            order,
            layout,
        } => {
            let archived = rows.views.get(id).is_some_and(|view| view.archived);
            rows.views.insert(
                *id,
                ViewRow {
                    id: *id,
                    project: *project,
                    owner: me,
                    name: name.trim().to_owned(),
                    filter: filter.clone(),
                    grouping: *grouping,
                    order: *order,
                    layout: *layout,
                    archived,
                },
            );
        }
        Op::ArchiveView { id, archived } => {
            if let Some(view) = rows.views.get_mut(id) {
                view.archived = *archived;
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
