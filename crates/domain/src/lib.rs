//! Loomis domain: entities, business rules, permissions and metric formulas. No I/O.
#![deny(clippy::float_arithmetic)]

mod access;
mod chat;
mod comment;
mod cycles;
mod day;
mod error;
mod file_search;
mod files;
mod folders;
mod gantt;
mod github;
mod home;
mod id;
mod import;
mod insights;
mod issue;
mod member;
mod moderation;
mod moment;
mod money;
mod notification;
mod people;
mod period;
mod permission;
mod planning;
mod poll;
mod project;
mod ring;
mod role;
mod schedule;
mod sort_key;
mod spoken;
mod status;
mod subscription;
mod time;
mod timeline;
mod update;
mod view;
mod webhook;
mod workspace;

pub use access::{
    Level, Permission, ROLE_NAME_MAX, ROLE_TEXT_MAX, Rights, RoleKind, can_save_role,
};
pub use chat::{
    CHANNEL_NAME_MAX, CHANNEL_START_MAX, CHANNEL_TOPIC_MAX, CHAT_FILE_MAX_BYTES, ChannelKind,
    DECISIONS_SHOWN, DELETED_MESSAGE_DAYS, FILES_PER_MESSAGE_MAX, FORWARD_MAX, FORWARDS_MAX,
    GROUPED_MS, MESSAGE_EMOJI, MESSAGE_MAX, MESSAGE_PAGE, MUTE_MAX_MS, Notify, Online, PINS_MAX,
    PROGRAM_HEAD, REACTIONS_PER_MESSAGE_MAX, RECENT_MESSAGES, Room, SHOUT_ASKS_ABOVE, Shout,
    TYPING_MS, UNSENT_BYTES_MAX, UNSENT_FILE_DAYS, UNSENT_FILES_MAX, VOICE_MAX,
    WORKSPACE_EMOJI_MAX, Writers, can_add_emoji, can_add_people, can_add_to_channel,
    can_create_channel, can_delete_message, can_edit_message, can_have_voice, can_manage_channel,
    can_mark_message, can_mute, can_open_direct, can_post, can_read_channel,
    can_remove_from_channel, can_reply, can_restore_message, can_see_online, can_shout,
    can_start_chats, channel_name, channel_topic, custom_emoji, direct_channel, emoji_name,
    is_direct, is_program, may_wait, message_emoji, message_text, voice_has_room,
};
pub use comment::{
    COMMENT_MAX, MENTIONS_MAX, REACTIONS, Reaction, can_delete_comment, can_edit_comment,
    can_restore_comment, comment_body, mention_at, mention_handle, mention_handles,
};
pub use cycles::{
    BacklogHealth, BacklogOrder, CYCLE_DAYS_MAX, CYCLE_GOAL_MAX, CYCLE_NAME_MAX, CyclePhase,
    SprintPoints, backlog_rank, behind_tenths, can_complete, cycle_dates, cycle_goal, cycle_name,
    held_days, ideal_remaining, ideal_tenths, in_backlog, next_sprint_start, over_capacity,
    overlaps, phase, plan_target, rounded_percent, running_since, sprint_day, sprints_left,
    unfinished, velocity_tenths,
};
pub use day::{Day, parse_day};
pub use error::DomainError;
pub use file_search::{FileWords, file_words};
pub use files::{
    CopySize, DATABASE_FILE_MAX_BYTES, FILE_HEAD, FILE_MAX_BYTES, FILE_TEXT_MAX_BYTES, FileKind,
    FileRefusal, FileRules, FileType, FileUse, PERSON_HOUR_BYTES, PICTURE_PIXELS_MAX, Quality,
    can_change_file_rules, copies_have_room, copy_size, disk_has_room, disk_name, file_name,
    file_rename, file_text, file_type, free_file_name, has_copies, has_words, may_store,
    opens_outside, square_of, text_room,
};
pub use folders::{
    FOLDER_DEPTH_MAX, FOLDER_NAME_MAX, FOLDERS_MAX, Folder, Folders, folder_name,
    folder_name_from_disk,
};
pub use gantt::{Edge, Scale, Span, due_for, start_for, violated, would_cycle};
pub use github::{
    GitEvent, GitPlace, HookHealth, IssueRef, Move, PullDelivery, PullState, automation,
    branch_name, forward, git_address, issue_refs, pull_event, pull_refs, repo_name, valid_secret,
};
pub use home::{
    DAY_TARGET_MINUTES, DueGroup, FocusRange, HomeCounts, SheetRow, Standing, WEEK_TARGET_MINUTES,
    WeekHours, Workload, bar_percent, home_counts, next_milestone, plan_days, planned_on,
    progress_percent, progress_step, standing, task_percent, timesheet, week_hours, week_start,
};
pub use id::{
    AttachmentId, ChannelId, CommentId, CycleId, ExpenseId, FolderId, GitLinkId, InvitationId,
    IssueId, LabelId, MessageId, MilestoneId, NotificationId, PictureId, ProjectId, RateId,
    RecurringId, RepoId, RoleId, SubscriptionId, TemplateId, TimeEntryId, UserId, ViewId,
    WebhookId, WorkflowStateId, WorkspaceId,
};
pub use import::{
    EXPORT_ROWS_MAX, Export, ImportFormat, ImportedIssue, Record, csv_cell, csv_rows, import,
    import_format, import_priority, landing_state, parse_records, read_export, status_category,
};
pub use insights::{
    Change, Dates, Lasts, StageTime, WIP_LIMIT, axis_top, burn_rate, change, cumulative_cost,
    cycle_hours, daily_counts, days_tenths, heat_level, lasts_until, median_between, parse_dates,
    percentile, plan_at, review_is_slowest, stage_shares, stands_out, weekly_flow, weekly_gains,
    weekly_mean_tenths, weekly_medians, weekly_open, weekly_samples, weekly_sums,
    weekly_throughput, weekly_totals,
};
pub use issue::{
    BulkMove, DEFAULT_STATES, DESCRIPTION_MAX, DefaultState, IssueType, Lifecycle, Priority,
    REVIEW_STATE, Stamp, StatusCategory, TITLE_MAX, Urgency, bulk_target, done_toggle, issue_title,
    start_state, urgency,
};
pub use member::{
    INVITE_DAYS, INVITE_PROJECTS_MAX, JOB_TITLE_MAX, NAME_MAX, WEEK_MINUTES_MAX, company_domain,
    invite_email, invitee_name, job_title, may_ask_to_join, member_name, valid_usual_day,
};
pub use moderation::{
    CALL_ABOUT_MAX, CALL_PLACES_MIN, Powers, REASON_MAX, Show, Shows, TIME_OUTS_MS, WIPE_DAYS,
    call_about, call_places, can_ban_until, can_call_people, can_limit_call, can_moderate_channel,
    can_name_manager, can_share_screen, can_time_out, can_time_out_until, moderation_reason,
    powers_over,
};
pub use moment::{Moment, parse_moment};
pub use money::{
    AMOUNT_MAX_MINOR, Billed, Billing, Burn, Cost, Currency, EXPENSE_CATEGORY_MAX,
    EXPENSE_NOTE_MAX, Expense, Forecast, IssueWork, Money, Portfolio, Profit, ProfitInput,
    RATE_MAX_MINOR, Rate, Spend, Used, Work, bill_rate, billable_value, burn, default_rate,
    expense_total, fee_revenue, forecast, grouped, labor_cost, nearest_percent, parse_bill_rate,
    parse_cost_rate, parse_money, parse_spend, portfolio, profitability, project_rate, rate_margin,
    spent_on, spread,
};
pub use notification::{
    INBOX_MAX, MAIL_AFTER_MINUTES, MAIL_EXCERPT_MAX, MAIL_SHOWS_MAX, MailGroup, READ_BATCH_MAX,
    TOAST_WINDOW_MS, excerpt, hearers, notified_assignee, toast_worthy, week_hearers,
};
pub use people::{
    DayLoad, FinishedTask, FinishedWork, OpenTask, PEOPLE_WEEKS, PlannedDay, Stretch, Talk,
    UsualDay, UsualRange, agreed_day, agreed_minutes, clock_grid, day_load, finished_work,
    minutes_by_week, minutes_per_point, percent_of, period_start, planned_days, usual_day,
    usual_range, weekend_minutes, worth_a_talk,
};
pub use period::{CountBy, Dated, Every, Period};
pub use permission::{
    Action, Actor, FinanceDenied, Held, Target, allowed, can, can_change_file, can_change_role,
    can_create_project, can_invite, can_invite_as, can_lead, can_manage_member, can_purge,
    can_run_workspace, can_set_lead, can_set_project_role, can_set_week_hours, can_track_time,
    can_view_emails, can_view_members, finance_denied, project_role_for, reaches,
};
pub use planning::{
    ATTACHMENT_LINK_SECS, ATTACHMENT_MAX_BYTES, ATTACHMENT_NAME_MAX, ESTIMATE_MAX, LABEL_NAME_MAX,
    LABELS_PER_ISSUE_MAX, MILESTONE_NAME_MAX, MilestoneKind, RECURRENCE_EVERY_MAX,
    RECURRENCE_PER_RUN_MAX, Reach, TEMPLATE_NAME_MAX, attachment_mime, attachment_name,
    check_work_week, creates_cycle, day_off_name, estimate, issue_labels, label_color, label_name,
    milestone_about, milestone_name, milestone_reach, recurrence_due, template_name,
};
pub use poll::{
    CHANNEL_GROUP_NAME_MAX, CHANNEL_GROUPS_MAX, LATER_MAX_MS, POLL_OPTION_MAX, POLL_OPTIONS_MAX,
    POLL_OPTIONS_MIN, POLL_QUESTION_MAX, REMINDERS_MAX, SCHEDULED_MAX, SORTED_CHANNELS_MAX,
    can_close_poll, can_vote, can_wait_until, channel_group_name, is_vote, poll_open, poll_options,
    poll_question,
};
pub use project::{
    Health, PROJECT_NAME_MAX, Visibility, health, leaf_progress, project_name, shown_health,
    suggest_key, valid_key,
};
pub use ring::{
    ALONE_ASKS_MS, ALONE_MAX_MS, Alone, Called, Going, JOIN_MS, RING_MS, RINGS_AT_ONCE, RINGS_MAX,
    RINGS_PAUSE_MS, RINGS_WITHIN_MS, Ringing, RingsFrom, SHORT_ANSWER_MAX, SHORT_ANSWERS,
    WAITS_ASKS_MS, WAITS_MAX_MS, alone, can_ring, has_calls, rings_again_at, short_answer,
};
pub use role::{MembershipStatus, ProjectRole, WorkspaceRole};
pub use schedule::{
    Calendar, LINK_GAP_MAX, LINK_OVERLAP_MAX, Link, LinkRule, LinkedMoves, Overrun, PlanItem,
    Planned, Schedule, first_overrun,
};
pub use sort_key::{SortKey, arrange, place};
pub use spoken::{
    VOICE_NOTE_BARS, VOICE_NOTE_MAX_MS, VOICE_NOTE_MIN_MS, VOICE_NOTE_NAME, VOICE_NOTE_RATE,
    is_voice_note, voice_bars, voice_hastened, voice_note_ms, voice_note_samples, voice_note_wav,
};
pub use status::{
    Choice, ChosenStatus, IDLE_AWAY_S, OFFLINE_AFTER_MS, POCKET_GONE_S, Presence, QUICK_STATUS,
    STATUS_MAX_MS, STATUS_TEXT_MAX, Shown, Whereabouts,
};
pub use subscription::{
    CADENCE_MAX, Cadence, CadenceUnit, RENEWAL_REMINDERS, RENEWS_SOON_DAYS, Renewal, Renewed,
    SUBSCRIPTION_CATEGORY, SUBSCRIPTION_NAME_MAX, SUBSCRIPTION_NOTE_MAX, SUBSCRIPTION_URL_MAX,
    SubscriptionCost, SubscriptionKind, SubscriptionState, edited_anchor, renew, renewal,
    renewal_after, renewal_anchor, renewal_hearers, renewal_payable, renewal_reminder,
    subscription_costs, subscription_days, subscription_name, subscription_note,
    subscription_provider, subscription_url, typed_url, unrenew,
};
pub use time::{
    APPROVAL_NOTE_MAX, Approval, AutoTimer, ENTRY_MAX_MINUTES, ENTRY_SNAPSHOT_DAYS, NOTE_MAX,
    Retimed, TIME_STEP, Worklog, auto_timer, can_approve_week, can_edit_entry, clock_text,
    day_clock_text, day_holds, due_as, duration_text, elapsed_minutes, is_late, loggable,
    logged_text, minute_of_day, parse_clock, parse_day_time, parse_hours, parse_worklog,
    parse_worklog_on, paused_seconds, retime, seconds_clock_text, snapped_length, snapped_start,
    start_fits, swept, timer_totals, total_text,
};
pub use timeline::{Facts, IssueNow, Rewind, Was, longest_in_status, rewind, time_in_status};
pub use update::{
    UPDATE_LOOK_EVERY, UPDATE_LOOK_SOON, UpdateStep, Version, asks_about_update, server_matters,
    update_step,
};
pub use view::{
    FILTER_MAX, Facets, Filter, Grouping, Layout, Order, Ranked, VIEW_NAME_MAX, VIEWS_MAX,
    priority_rank, view_name,
};
pub use webhook::{HOOK_URL_MAX, HOOKS_MAX, hook_url};
pub use workspace::{
    Closed, EMAIL_DOMAINS_MAX, EntryRules, IDLE_DAYS, Look, SESSION_DAYS, SignIn,
    WORKSPACE_COLOURS, WORKSPACE_LOOKS, WORKSPACE_NAME_MAX, WORKSPACES_OWNED_MAX, address_opens,
    can_create_workspace, can_keep_only, can_reset_second_step, closed_to, email_domains,
    opens_with, usual_look, valid_idle_days, valid_session_days, workspace_look, workspace_name,
    workspace_slug,
};
