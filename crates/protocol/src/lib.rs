//! Loomis wire protocol: sync and sign-in messages shared by client and server (ADR 0002, 0004, 0005).
//!
//! Adding a variant to any wire-visible enum (here or in `domain`) is a protocol version bump:
//! older clients reject the whole frame, so the server keeps sending them the previous form.

mod auth;
mod chat;
mod codec;
mod envelope;
mod files;
mod insights;
mod message;
mod moderation;
mod mutation;
mod people;
mod ring;
mod row;

pub use auth::{
    ApiTokenRow, AttachTo, AttachmentLink, AuditCount, AuditEntry, AuditKind, AuditPage,
    AuditQuery, AuthConfig, ClosedWorkspace, EmailChoices, ImportDone, ImportRequest, InviteLink,
    InviteLinkChange, MEANT, Made, MadeApiToken, Me, MyWorkspace, NEEDS, Needs, NewApiToken,
    NewWorkspace, PUSH_TOKEN_MAX, Provider, PushDevice, RefreshRequest, SecondStep, SecondStepCode,
    SecondStepCodes, SecondStepSecret, SessionRow, SignInNumber, SignInRequest, StatementRequest,
    Tokens, meant_for,
};
pub use chat::{
    ChannelGroup, ChannelLayout, ChannelLayoutRow, ChannelMemberRow, ChannelNotifyRow,
    ChannelReadRow, ChannelRow, ChatNoticeKind, ChatNoticeRow, JoinVoice, Mark, MessageEvent,
    MessageFile, MessageReaction, MessageRow, MessageScope, MessageSearch, MessagesFound, Poll,
    PollOption, ReminderRow, SavedMessageRow, ScheduledMessageRow, SharedMessage, VoiceNote,
    VoicePass,
};
pub use codec::{
    MAX_DEPTH, MAX_FRAME, ProtocolError, decode, decode_mutation, decode_row, encode,
    encode_mutation, encode_row,
};
pub use envelope::{Envelope, PROTOCOL_VERSION, accepts};
pub use files::{
    FileCopy, FileDetails, FileEntry, FileHit, FileHits, FileListing, FileSearch, FileSettings,
    FileShare, FileSort, FileState, FileTotals, HitPiece, ListedFiles,
};
pub use insights::{
    CycleDay, CycleDone, CyclePoint, CycleProgress, CycleReport, FlowDay, MoneyReport, Report,
    Series, StatusTime,
};
pub use message::{Change, ClientMessage, Here, RejectCode, ServerMessage, StatusOf};
pub use moderation::{
    CallAction, CallNow, ChannelBanRow, InCall, ModerateCall, ShowInCall, TimeOutRow,
    WorkspaceBanRow,
};
pub use mutation::{
    Assignee, CyclePatch, IssuePatch, LinkState, MilestonePatch, Mutation, Op, PlanDates,
    ProjectPatch, Secret, Set, SubscriptionFields, SubscriptionPatch, TriageAction,
};
pub use people::{
    PeopleQuery, PeopleReport, PersonReport, PersonWork, UsualRanges, WorkEvent, WorkEventKind,
    WorkedTask, opened_page,
};
pub use ring::{
    AnswerRing, CallRecord, CallState, NotRung, RingComing, RingGoing, RingPeople, RingState,
    Rings, RingsFromRow, Rung, StopRing, WhyNotRung,
};
pub use row::{
    ActivityField, ActivityRow, AttachmentRow, Billing, BillingRow, BudgetKind, BudgetRow,
    CalendarRow, CommentRow, CurrencyRow, CycleRow, DayOff, DependencyRow, ExpenseRow,
    FilePurgedRow, FolderPurgedRow, FolderRow, GitChecks, GitKind, GitLinkRow, GitState,
    InvitationRow, InvitationState, IssueRow, LabelRow, MemberRow, MilestoneLinkRow, MilestoneRow,
    NotificationKind, NotificationRow, ProjectCostRow, ProjectMemberRow, ProjectProfitRow,
    ProjectRow, PurgedRow, RateRow, ReactionRow, RecurringRow, RenewalNoticeRow, RepoRow, RoleRow,
    Row, StateRow, SubscriptionRow, TemplateRow, TimeEntryRow, TimeSource, TimeZoneRow, ViewRow,
    WebhookKind, WebhookRow, WeekApprovalRow, WeekNoticeKind, WeekNoticeRow, WorkspaceEmoji,
    WorkspaceRow, usual_week,
};
