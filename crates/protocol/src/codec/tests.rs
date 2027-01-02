use std::fmt::Write as _;

use domain::{
    AttachmentId, CommentId, CycleId, Day, Filter, Grouping, Health, IssueId, IssueType, LabelId,
    Layout, Link, LinkRule, MembershipStatus, MilestoneId, NotificationId, Order, PlanItem,
    Priority, ProjectId, ProjectRole, RateId, Reaction, SortKey, Span, StatusCategory, TimeEntryId,
    UserId, ViewId, Visibility, WorkflowStateId, WorkspaceRole,
};
use proptest::prelude::*;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::*;

const MSG: Uuid = Uuid::from_u128(0x0190_0000_0000_7000_8000_0000_0000_00aa);

fn key(n: usize) -> SortKey {
    SortKey::spread(n).unwrap().pop().unwrap()
}

fn uid(n: u128) -> UserId {
    UserId::from_uuid(Uuid::from_u128(n))
}

fn issue_row() -> IssueRow {
    IssueRow {
        id: IssueId::from_uuid(Uuid::from_u128(10)),
        project: ProjectId::from_uuid(Uuid::from_u128(11)),
        number: 123,
        title: "Fix login redirect".into(),
        description_md: "नेपाली **bold** 日本語".into(),
        state: WorkflowStateId::from_uuid(Uuid::from_u128(12)),
        issue_type: IssueType::Bug,
        priority: Priority::High,
        assignee: Some(uid(1)),
        sort_key: key(3),
        archived: false,
        parent: None,
        milestone: None,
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
        release: None,
    }
}

fn label(n: u128) -> LabelId {
    LabelId::from_uuid(Uuid::from_u128(n))
}

fn milestone() -> MilestoneId {
    MilestoneId::from_uuid(Uuid::from_u128(60))
}

fn client_samples() -> Vec<(&'static str, ClientMessage)> {
    let mut samples = vec![
        (
            "mutate_save_view",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(5),
                op: Op::SaveView {
                    id: ViewId::from_uuid(Uuid::from_u128(20)),
                    project: ProjectId::from_uuid(Uuid::from_u128(11)),
                    name: "Urgent bugs".into(),
                    filter: view_filter(),
                    grouping: Grouping::Assignee,
                    order: Order::Priority,
                    layout: Layout::Board,
                },
            }),
        ),
        (
            "mutate_archive_view",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(6),
                op: Op::ArchiveView {
                    id: ViewId::from_uuid(Uuid::from_u128(20)),
                    archived: true,
                },
            }),
        ),
        (
            "mutate_create_project",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(1),
                op: Op::CreateProject {
                    id: ProjectId::from_uuid(Uuid::from_u128(11)),
                    key: "WEB".into(),
                    name: "Website".into(),
                    color: "#5E6AD2".into(),
                    visibility: Visibility::Private,
                    states: Vec::new(),
                },
            }),
        ),
        (
            "mutate_create_issue",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(2),
                op: Op::CreateIssue {
                    id: IssueId::from_uuid(Uuid::from_u128(10)),
                    project: ProjectId::from_uuid(Uuid::from_u128(11)),
                    title: "Fix login redirect".into(),
                    description_md: String::new(),
                    state: WorkflowStateId::from_uuid(Uuid::from_u128(12)),
                    issue_type: IssueType::Task,
                    priority: Priority::None,
                    assignee: None,
                    sort_key: key(1),
                },
            }),
        ),
        (
            "mutate_update_issue",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(3),
                op: Op::UpdateIssue {
                    id: IssueId::from_uuid(Uuid::from_u128(10)),
                    patch: IssuePatch {
                        title: Some("Renamed".into()),
                        assignee: Some(Assignee::Nobody),
                        ..IssuePatch::default()
                    },
                },
            }),
        ),
        (
            "mutate_move_issue",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(4),
                op: Op::MoveIssue {
                    id: IssueId::from_uuid(Uuid::from_u128(10)),
                    state: WorkflowStateId::from_uuid(Uuid::from_u128(13)),
                    sort_key: key(2),
                },
            }),
        ),
    ];
    samples.extend(here_samples());
    samples.extend(people_samples());
    samples.extend(comment_samples());
    samples.extend(planning_samples());
    samples.extend(cycle_samples());
    samples.push(zone_sample());
    samples.extend(time_samples());
    samples.extend(money_samples());
    samples.extend(insights_samples());
    samples.extend(settings_samples());
    samples
}

fn here_samples() -> Vec<(&'static str, ClientMessage)> {
    vec![
        (
            "hello",
            ClientMessage::Hello {
                last_sync_id: 42,
                here: None,
            },
        ),
        (
            "presence",
            ClientMessage::Presence {
                viewing: Some(IssueId::from_uuid(Uuid::from_u128(10))),
            },
        ),
    ]
}

fn people_samples() -> Vec<(&'static str, ClientMessage)> {
    vec![
        (
            "mutate_people",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(7),
                op: Op::InviteMember {
                    user: uid(3),
                    email: "dana@example.com".into(),
                    name: "Dana".into(),
                    role: WorkspaceRole::Guest,
                },
            }),
        ),
        (
            "mutate_project_role",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(8),
                op: Op::SetProjectRole {
                    project: ProjectId::from_uuid(Uuid::from_u128(11)),
                    user: uid(3),
                    role: Some(ProjectRole::Viewer),
                },
            }),
        ),
    ]
}

fn view_filter() -> Filter {
    Filter {
        states: vec![WorkflowStateId::from_uuid(Uuid::from_u128(12))],
        priorities: vec![Priority::Urgent, Priority::High],
        assignees: vec![None, Some(uid(1))],
        types: vec![IssueType::Bug],
        milestones: Vec::new(),
        releases: Vec::new(),
    }
}

fn view_row() -> ViewRow {
    ViewRow {
        id: ViewId::from_uuid(Uuid::from_u128(20)),
        project: ProjectId::from_uuid(Uuid::from_u128(11)),
        owner: uid(1),
        name: "Urgent bugs".into(),
        filter: view_filter(),
        grouping: Grouping::Assignee,
        order: Order::Priority,
        layout: Layout::Board,
        archived: false,
    }
}

fn project_row() -> ProjectRow {
    ProjectRow {
        id: ProjectId::from_uuid(Uuid::from_u128(11)),
        key: "WEB".into(),
        name: "Website".into(),
        color: "#5E6AD2".into(),
        lead: Some(uid(1)),
        visibility: Visibility::Public,
        archived: false,
        start: Some(Day::from_days(20_790)),
        target: None,
        health: None,
        linked_moves: domain::LinkedMoves::IfNeeded,
    }
}

fn plan_samples() -> Vec<(&'static str, ClientMessage)> {
    let task = PlanItem::Issue(IssueId::from_uuid(Uuid::from_u128(10)));
    let beta = PlanItem::Milestone(milestone());
    let day = Day::from_days(20_800);
    let link = Link {
        before: task,
        after: beta,
        rule: LinkRule::FinishFinish,
        gap: -2,
    };
    [
        (
            "mutate_reschedule",
            Op::Reschedule {
                item: task,
                to: Span {
                    start: day,
                    end: day.plus(2),
                },
                skip_days_off: true,
            },
        ),
        (
            "mutate_link_tasks",
            Op::LinkTasks {
                link,
                skip_days_off: false,
            },
        ),
        (
            "mutate_unlink_tasks",
            Op::UnlinkTasks {
                before: task,
                after: beta,
            },
        ),
        (
            "mutate_restore_plan",
            Op::RestorePlan {
                dates: vec![crate::PlanDates {
                    item: task,
                    start: None,
                    due: Some(day),
                }],
                link: Some(crate::LinkState {
                    link,
                    removed: true,
                }),
            },
        ),
        (
            "mutate_lock_dates",
            Op::LockDates {
                item: beta,
                locked: true,
            },
        ),
        (
            "mutate_set_work_week",
            Op::SetWorkWeek {
                week: [true, true, true, true, true, false, false],
                day_minutes: 450,
            },
        ),
        (
            "mutate_set_day_off",
            Op::SetDayOff {
                day,
                name: Some("Christmas".into()),
            },
        ),
    ]
    .into_iter()
    .map(|(name, op)| (name, ClientMessage::Mutate(Mutation { id: MSG, op })))
    .collect()
}

#[test]
fn rows_from_before_linked_plans_decode_with_the_usual_answers() {
    #[derive(Serialize)]
    #[serde(tag = "t")]
    enum OldRow {
        Dependency {
            project: Uuid,
            blocker: Uuid,
            blocked: Uuid,
        },
    }
    let id = Uuid::from_u128(1);
    let old = OldRow::Dependency {
        project: id,
        blocker: id,
        blocked: id,
    };
    let bytes = rmp_serde::to_vec_named(&old).unwrap();
    let Row::Dependency(edge) = rmp_serde::from_slice::<Row>(&bytes).unwrap() else {
        panic!("not a dependency");
    };
    assert_eq!(
        (edge.rule, edge.gap, edge.removed),
        (LinkRule::FinishStart, 0, false)
    );
}

fn member_row() -> MemberRow {
    MemberRow {
        user: uid(1),
        name: "Asha".into(),
        role: WorkspaceRole::Admin,
        status: MembershipStatus::Active,
        email: "asha@example.com".into(),
        invited: false,
        finance: true,
        role_id: Some(domain::RoleId::from_uuid(Uuid::from_u128(70))),
        lead: Some(uid(2)),
        title: "Designer".into(),
        starts: Some(540),
        ends: Some(1020),
        week_minutes: 2400,
        picture: None,
    }
}

fn server_samples() -> Vec<(&'static str, ServerMessage)> {
    let rows = vec![
        Row::Project(project_row()),
        Row::State(StateRow {
            id: WorkflowStateId::from_uuid(Uuid::from_u128(12)),
            project: ProjectId::from_uuid(Uuid::from_u128(11)),
            name: "In review".into(),
            category: StatusCategory::InProgress,
            sort_key: key(4),
        }),
        Row::Issue(issue_row()),
        Row::Member(member_row()),
    ];
    let mut samples = vec![
        (
            "ack",
            ServerMessage::Ack {
                mutation: Uuid::from_u128(1),
                sync_id: 7,
            },
        ),
        (
            "reject",
            ServerMessage::Reject {
                mutation: Uuid::from_u128(2),
                code: RejectCode::Forbidden,
            },
        ),
        (
            "delta_project_member",
            ServerMessage::Delta {
                changes: vec![Change {
                    sync_id: 6,
                    row: Row::ProjectMember(ProjectMemberRow {
                        project: ProjectId::from_uuid(Uuid::from_u128(11)),
                        user: uid(3),
                        role: None,
                    }),
                }],
                up_to: 6,
            },
        ),
        (
            "delta_view",
            ServerMessage::Delta {
                changes: vec![Change {
                    sync_id: 5,
                    row: Row::View(view_row()),
                }],
                up_to: 5,
            },
        ),
        (
            "delta",
            ServerMessage::Delta {
                changes: rows
                    .iter()
                    .cloned()
                    .zip(1..)
                    .map(|(row, sync_id)| Change { sync_id, row })
                    .collect(),
                up_to: 4,
            },
        ),
        (
            "snapshot",
            ServerMessage::Snapshot {
                rows,
                up_to: 4,
                last: true,
            },
        ),
        (
            "presence",
            ServerMessage::Presence {
                user: uid(1),
                viewing: None,
            },
        ),
    ];
    samples.extend(history_samples());
    samples.extend(planning_history());
    samples.extend(cycle_history());
    samples.extend(time_history());
    samples.extend(week_history());
    samples.extend(zone_history());
    samples.extend(money_history());
    samples.extend(insights_history());
    samples.push(workspace_sample());
    samples
}

fn comment_row() -> CommentRow {
    CommentRow {
        id: CommentId::from_uuid(Uuid::from_u128(30)),
        issue: IssueId::from_uuid(Uuid::from_u128(10)),
        project: ProjectId::from_uuid(Uuid::from_u128(11)),
        author: uid(1),
        parent: Some(CommentId::from_uuid(Uuid::from_u128(29))),
        body_md: "Looks good @dana 👍".into(),
        created_ms: 1_765_000_000_000,
        edited: true,
        archived: false,
    }
}

fn reaction_row() -> ReactionRow {
    ReactionRow {
        comment: CommentId::from_uuid(Uuid::from_u128(30)),
        issue: IssueId::from_uuid(Uuid::from_u128(10)),
        project: ProjectId::from_uuid(Uuid::from_u128(11)),
        user: uid(3),
        reaction: Reaction::Party,
        on: true,
    }
}

fn settings_samples() -> Vec<(&'static str, ClientMessage)> {
    let ops = [
        (
            "mutate_set_profile",
            Op::SetProfile {
                name: "Asha".into(),
                title: "Designer".into(),
                starts: Some(540),
                ends: None,
            },
        ),
        (
            "mutate_set_week_hours",
            Op::SetWeekHours {
                user: uid(1),
                minutes: 1920,
            },
        ),
        (
            "mutate_rename_workspace",
            Op::RenameWorkspace {
                name: "Acme".into(),
            },
        ),
        (
            "mutate_set_security",
            Op::SetSecurity {
                idle_days: Some(7),
                providers: vec![Provider::Google, Provider::GitHub],
            },
        ),
    ];
    let mutate = |(name, op)| {
        let id = Uuid::from_u128(41);
        (name, ClientMessage::Mutate(Mutation { id, op }))
    };
    ops.into_iter().map(mutate).collect()
}

fn workspace_sample() -> (&'static str, ServerMessage) {
    (
        "delta_workspace",
        ServerMessage::Delta {
            changes: vec![Change {
                sync_id: 7,
                row: Row::Workspace(WorkspaceRow {
                    name: "Acme".into(),
                    idle_days: Some(30),
                    providers: vec![Provider::Google, Provider::Microsoft],
                    picture: None,
                    emoji: Vec::new(),
                    look: None,
                    email_domains: Vec::new(),
                    session_days: None,
                    second_step: false,
                }),
            }],
            up_to: 7,
        },
    )
}

fn comment_samples() -> Vec<(&'static str, ClientMessage)> {
    vec![
        (
            "mutate_comment",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(9),
                op: Op::CreateComment {
                    id: CommentId::from_uuid(Uuid::from_u128(30)),
                    issue: IssueId::from_uuid(Uuid::from_u128(10)),
                    parent: None,
                    body_md: "Ship it".into(),
                },
            }),
        ),
        (
            "mutate_react",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(10),
                op: Op::React {
                    comment: CommentId::from_uuid(Uuid::from_u128(30)),
                    reaction: Reaction::Heart,
                    on: false,
                },
            }),
        ),
        (
            "load_history",
            ClientMessage::LoadHistory {
                issue: IssueId::from_uuid(Uuid::from_u128(10)),
                before: None,
            },
        ),
        (
            "mutate_read_notifications",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(11),
                op: Op::ReadNotifications {
                    ids: vec![NotificationId::from_uuid(Uuid::from_u128(40))],
                    read: true,
                },
            }),
        ),
    ]
}

fn history_samples() -> Vec<(&'static str, ServerMessage)> {
    vec![
        (
            "delta_comment",
            ServerMessage::Delta {
                changes: vec![
                    Change {
                        sync_id: 8,
                        row: Row::Comment(comment_row()),
                    },
                    Change {
                        sync_id: 9,
                        row: Row::Reaction(reaction_row()),
                    },
                ],
                up_to: 9,
            },
        ),
        (
            "delta_notification",
            ServerMessage::Delta {
                changes: vec![Change {
                    sync_id: 10,
                    row: Row::Notification(NotificationRow {
                        id: NotificationId::from_uuid(Uuid::from_u128(40)),
                        user: uid(2),
                        kind: NotificationKind::Mention,
                        issue: IssueId::from_uuid(Uuid::from_u128(10)),
                        project: ProjectId::from_uuid(Uuid::from_u128(11)),
                        comment: Some(CommentId::from_uuid(Uuid::from_u128(30))),
                        actor: Some(uid(1)),
                        created_ms: 1_765_000_000_002,
                        read: false,
                    }),
                }],
                up_to: 10,
            },
        ),
    ]
}

fn planning_samples() -> Vec<(&'static str, ClientMessage)> {
    vec![
        (
            "mutate_plan_issue",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(12),
                op: Op::UpdateIssue {
                    id: IssueId::from_uuid(Uuid::from_u128(10)),
                    patch: IssuePatch {
                        parent: Some(Set::To(IssueId::from_uuid(Uuid::from_u128(9)))),
                        milestone: Some(Set::Clear),
                        labels: Some(vec![label(50), label(51)]),
                        due: Some(Set::To(Day::from_days(20_818))),
                        estimate: Some(Set::To(5)),
                        ..IssuePatch::default()
                    },
                },
            }),
        ),
        (
            "mutate_create_label",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(13),
                op: Op::CreateLabel {
                    id: label(50),
                    project: ProjectId::from_uuid(Uuid::from_u128(11)),
                    name: "frontend".into(),
                    color: "#5E6AD2".into(),
                },
            }),
        ),
        (
            "mutate_create_milestone",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(14),
                op: Op::CreateMilestone {
                    id: milestone(),
                    project: ProjectId::from_uuid(Uuid::from_u128(11)),
                    name: "Beta".into(),
                    target: Some(Day::from_days(20_818)),
                    sort_key: key(1),
                    description: String::new(),
                    kind: domain::MilestoneKind::Goal,
                },
            }),
        ),
        (
            "mutate_archive_attachment",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(15),
                op: Op::ArchiveAttachment {
                    id: AttachmentId::from_uuid(Uuid::from_u128(70)),
                    archived: true,
                },
            }),
        ),
        (
            "mutate_purge_issue",
            ClientMessage::Mutate(Mutation {
                id: Uuid::from_u128(16),
                op: Op::PurgeIssue {
                    id: IssueId::from_uuid(Uuid::from_u128(10)),
                },
            }),
        ),
    ]
}

fn entry() -> TimeEntryId {
    TimeEntryId::from_uuid(Uuid::from_u128(80))
}

fn time_samples() -> Vec<(&'static str, ClientMessage)> {
    let mutate = |n, op| {
        ClientMessage::Mutate(Mutation {
            id: Uuid::from_u128(n),
            op,
        })
    };
    let issue = IssueId::from_uuid(Uuid::from_u128(10));
    vec![
        (
            "mutate_start_timer",
            mutate(
                17,
                Op::StartTimer {
                    id: entry(),
                    issue,
                    day: Day::from_days(20_818),
                },
            ),
        ),
        (
            "mutate_stop_timer",
            mutate(18, Op::StopTimer { id: entry() }),
        ),
        (
            "mutate_log_time",
            mutate(
                19,
                Op::LogTime {
                    id: entry(),
                    issue,
                    day: Day::from_days(20_818),
                    minutes: 90,
                    note: "review".into(),
                    billable: true,
                    started_ms: None,
                },
            ),
        ),
        (
            "mutate_update_time_entry",
            mutate(
                20,
                Op::UpdateTimeEntry {
                    id: entry(),
                    billable: None,
                    minutes: Some(120),
                    archived: None,
                    note: None,
                    day: None,
                    started_ms: None,
                },
            ),
        ),
        (
            "mutate_update_time_entry_billable",
            mutate(
                21,
                Op::UpdateTimeEntry {
                    id: entry(),
                    billable: Some(false),
                    minutes: None,
                    archived: None,
                    note: None,
                    day: None,
                    started_ms: None,
                },
            ),
        ),
        (
            "mutate_withdraw_week",
            mutate(
                22,
                Op::WithdrawWeek {
                    week_start: Day::from_days(20_801),
                },
            ),
        ),
    ]
}

fn week_row(status: domain::Approval) -> WeekApprovalRow {
    WeekApprovalRow {
        user: uid(1),
        week_start: Day::from_days(20_801),
        status,
        note: String::new(),
        decided_by: None,
        minutes: None,
    }
}

fn week_history() -> Vec<(&'static str, ServerMessage)> {
    let change = |sync_id, status| Change {
        sync_id,
        row: Row::WeekApproval(week_row(status)),
    };
    vec![(
        "delta_week_withdrawn",
        ServerMessage::Delta {
            changes: vec![
                change(17, domain::Approval::Submitted),
                change(18, domain::Approval::Withdrawn),
            ],
            up_to: 18,
        },
    )]
}

fn time_history() -> Vec<(&'static str, ServerMessage)> {
    vec![(
        "delta_time",
        ServerMessage::Delta {
            changes: vec![
                Change {
                    sync_id: 16,
                    row: Row::TimeEntry(TimeEntryRow {
                        id: entry(),
                        issue: IssueId::from_uuid(Uuid::from_u128(10)),
                        project: ProjectId::from_uuid(Uuid::from_u128(11)),
                        user: uid(1),
                        day: Day::from_days(20_818),
                        started_ms: Some(1_765_000_000_000),
                        ended_ms: Some(1_765_005_400_000),
                        minutes: 90,
                        billable: true,
                        note: String::new(),
                        source: TimeSource::Timer,
                        archived: false,
                    }),
                },
                Change {
                    sync_id: 17,
                    row: Row::Issue(IssueRow {
                        logged_minutes: 90,
                        ..issue_row()
                    }),
                },
            ],
            up_to: 17,
        },
    )]
}

fn planning_history() -> Vec<(&'static str, ServerMessage)> {
    vec![
        (
            "delta_planning",
            ServerMessage::Delta {
                changes: vec![
                    Change {
                        sync_id: 11,
                        row: Row::Label(LabelRow {
                            id: label(50),
                            project: ProjectId::from_uuid(Uuid::from_u128(11)),
                            name: "frontend".into(),
                            color: "#5E6AD2".into(),
                            archived: false,
                        }),
                    },
                    Change {
                        sync_id: 12,
                        row: Row::Milestone(MilestoneRow {
                            id: milestone(),
                            project: ProjectId::from_uuid(Uuid::from_u128(11)),
                            name: "Beta".into(),
                            description: "Sign-in, sync and permissions.".into(),
                            target: Some(Day::from_days(20_818)),
                            sort_key: key(1),
                            archived: false,
                            dates_locked: true,
                            kind: domain::MilestoneKind::Goal,
                            released: None,
                        }),
                    },
                    Change {
                        sync_id: 13,
                        row: Row::Issue(IssueRow {
                            parent: Some(IssueId::from_uuid(Uuid::from_u128(9))),
                            milestone: Some(milestone()),
                            labels: vec![label(50), label(51)],
                            due: Some(Day::from_days(20_818)),
                            estimate: Some(5),
                            ..issue_row()
                        }),
                    },
                    Change {
                        sync_id: 14,
                        row: Row::Attachment(AttachmentRow {
                            id: AttachmentId::from_uuid(Uuid::from_u128(70)),
                            issue: Some(IssueId::from_uuid(Uuid::from_u128(10))),
                            project: ProjectId::from_uuid(Uuid::from_u128(11)),
                            name: "screenshot.png".into(),
                            size: 48_213,
                            mime: "image/png".into(),
                            uploader: uid(1),
                            created_ms: 1_765_000_000_003,
                            archived: false,
                            folder: None,
                        }),
                    },
                    Change {
                        sync_id: 15,
                        row: Row::Purged(PurgedRow {
                            issue: IssueId::from_uuid(Uuid::from_u128(9)),
                            project: ProjectId::from_uuid(Uuid::from_u128(11)),
                        }),
                    },
                ],
                up_to: 15,
            },
        ),
        (
            "history",
            ServerMessage::History {
                issue: IssueId::from_uuid(Uuid::from_u128(10)),
                comments: vec![comment_row()],
                reactions: vec![reaction_row()],
                activity: vec![ActivityRow {
                    actor: Some(uid(1)),
                    field: ActivityField::State,
                    old: Some("0190".into()),
                    new: None,
                    at_ms: 1_765_000_000_001,
                }],
                complete: false,
                before: None,
                older: None,
                cut: false,
            },
        ),
    ]
}

fn hex(bytes: &[u8]) -> String {
    bytes.chunks(32).fold(String::new(), |mut out, line| {
        for b in line {
            let _ = write!(out, "{b:02x}");
        }
        out.push('\n');
        out
    })
}

fn envelope<T>(body: T) -> Envelope<T> {
    Envelope {
        v: PROTOCOL_VERSION,
        id: MSG,
        body,
    }
}

#[test]
fn snapshots_and_roundtrip_of_every_variant() {
    for (name, body) in client_samples().into_iter().chain(plan_samples()) {
        let bytes = encode(&envelope(body.clone())).unwrap();
        insta::assert_snapshot!(
            format!("client_{name}"),
            format!("{}\n{body:#?}", hex(&bytes))
        );
        assert_eq!(decode::<ClientMessage>(&bytes).unwrap(), envelope(body));
    }
    for (name, body) in server_samples() {
        let bytes = encode(&envelope(body.clone())).unwrap();
        insta::assert_snapshot!(
            format!("server_{name}"),
            format!("{}\n{body:#?}", hex(&bytes))
        );
        assert_eq!(decode::<ServerMessage>(&bytes).unwrap(), envelope(body));
    }
}

#[test]
fn version_window_is_current_and_previous() {
    assert!(accepts(PROTOCOL_VERSION));
    assert!(accepts(PROTOCOL_VERSION - 1));
    assert!(!accepts(PROTOCOL_VERSION + 1));
}

/// A future peer: extra fields, new variants, new row types.
#[derive(Serialize)]
#[serde(tag = "t")]
enum Future {
    Hello {
        last_sync_id: i64,
        compression: &'static str,
    },
    Teleport {
        to: Vec<Vec<std::collections::BTreeMap<String, Vec<u8>>>>,
    },
    Delta {
        changes: Vec<FutureChange>,
        up_to: i64,
    },
}

#[derive(Serialize)]
struct FutureChange {
    sync_id: i64,
    row: FutureRow,
}

#[derive(Serialize)]
#[serde(tag = "t")]
enum FutureRow {
    Hologram { name: &'static str },
}

fn future(body: Future) -> Vec<u8> {
    rmp_serde::to_vec_named(&envelope(body)).unwrap()
}

#[test]
fn newer_peers_decode() {
    let hello = decode::<ClientMessage>(&future(Future::Hello {
        last_sync_id: 5,
        compression: "zstd",
    }));
    assert_eq!(
        hello.unwrap().body,
        ClientMessage::Hello {
            last_sync_id: 5,
            here: None
        }
    );
    let teleport = decode::<ServerMessage>(&future(Future::Teleport {
        to: vec![vec![std::collections::BTreeMap::from([(
            "k".to_owned(),
            vec![1, 2],
        )])]],
    }));
    assert_eq!(teleport.unwrap().body, ServerMessage::Unknown);
    let delta = decode::<ServerMessage>(&future(Future::Delta {
        changes: vec![FutureChange {
            sync_id: 9,
            row: FutureRow::Hologram { name: "bug" },
        }],
        up_to: 9,
    }));
    let expected = ServerMessage::Delta {
        changes: vec![Change {
            sync_id: 9,
            row: Row::Unknown,
        }],
        up_to: 9,
    };
    assert_eq!(delta.unwrap().body, expected);
}

#[test]
fn patch_distinguishes_absent_clear_and_set() {
    for assignee in [None, Some(Assignee::Nobody), Some(Assignee::User(uid(5)))] {
        let msg = ClientMessage::Mutate(Mutation {
            id: Uuid::from_u128(1),
            op: Op::UpdateIssue {
                id: IssueId::from_uuid(Uuid::from_u128(10)),
                patch: IssuePatch {
                    assignee,
                    ..IssuePatch::default()
                },
            },
        });
        let bytes = encode(&envelope(msg.clone())).unwrap();
        assert_eq!(
            decode::<ClientMessage>(&bytes).unwrap().body,
            msg,
            "{assignee:?}"
        );
    }
}

#[derive(Serialize)]
#[serde(tag = "t")]
enum BadMove {
    Mutate { id: Uuid, op: BadOp },
}

#[derive(Serialize)]
#[serde(tag = "t")]
enum BadOp {
    MoveIssue {
        id: Uuid,
        state: Uuid,
        sort_key: &'static str,
    },
}

#[test]
fn invalid_domain_values_fail_decode() {
    for sort_key in ["a00", "", "b1"] {
        let body = BadMove::Mutate {
            id: Uuid::from_u128(1),
            op: BadOp::MoveIssue {
                id: Uuid::from_u128(2),
                state: Uuid::from_u128(3),
                sort_key,
            },
        };
        let bytes = rmp_serde::to_vec_named(&envelope(body)).unwrap();
        assert!(decode::<ClientMessage>(&bytes).is_err(), "{sort_key}");
    }
}

#[test]
fn frames_over_one_mebibyte_are_refused() {
    assert!(matches!(
        decode::<ClientMessage>(&vec![0; MAX_FRAME + 1]),
        Err(ProtocolError::TooLarge)
    ));
    let huge = ServerMessage::Snapshot {
        rows: (0..12_000).map(|_| Row::Issue(issue_row())).collect(),
        up_to: 1,
        last: false,
    };
    assert!(matches!(
        encode(&envelope(huge)),
        Err(ProtocolError::TooLarge)
    ));
}

#[test]
fn truncated_trailing_and_empty_input_is_an_error() {
    for (_, body) in server_samples() {
        let bytes = encode(&envelope(body)).unwrap();
        for end in 0..bytes.len() {
            assert!(
                decode::<ServerMessage>(&bytes[..end]).is_err(),
                "prefix {end}"
            );
        }
        let mut trailing = bytes.clone();
        trailing.push(0xc0);
        assert!(matches!(
            decode::<ServerMessage>(&trailing),
            Err(ProtocolError::TrailingBytes)
        ));
    }
}

fn arb_uuid() -> impl Strategy<Value = Uuid> {
    any::<u128>().prop_map(Uuid::from_u128)
}

fn arb_key() -> impl Strategy<Value = SortKey> {
    (1_usize..200).prop_map(key)
}

fn arb_priority() -> impl Strategy<Value = Priority> {
    (0_u8..5).prop_map(|n| Priority::try_from(n).unwrap())
}

fn arb_type() -> impl Strategy<Value = IssueType> {
    prop_oneof![
        Just(IssueType::Task),
        Just(IssueType::Bug),
        Just(IssueType::Feature),
        Just(IssueType::Improvement)
    ]
}

fn arb_patch() -> impl Strategy<Value = IssuePatch> {
    (
        proptest::option::of(".{0,30}"),
        proptest::option::of(".{0,60}"),
        proptest::option::of(arb_priority()),
        proptest::option::of(arb_type()),
        proptest::option::of(proptest::option::of(arb_uuid())),
        proptest::option::of(any::<bool>()),
        (
            proptest::option::of(proptest::option::of(arb_uuid())),
            proptest::option::of(proptest::collection::vec(arb_uuid(), 0..4)),
            proptest::option::of(proptest::option::of(any::<i32>())),
            proptest::option::of(proptest::option::of(any::<u16>())),
            proptest::option::of(proptest::option::of(any::<u16>())),
            proptest::option::of(proptest::option::of(arb_uuid())),
        ),
    )
        .prop_map(
            |(
                title,
                description_md,
                priority,
                issue_type,
                assignee,
                archived,
                (parent, labels, due, due_minute, estimate, cycle),
            )| IssuePatch {
                title,
                description_md,
                priority,
                issue_type,
                assignee: assignee
                    .map(|a| a.map_or(Assignee::Nobody, |u| Assignee::User(UserId::from_uuid(u)))),
                archived,
                parent: parent.map(|p| Set::from_option(p.map(IssueId::from_uuid))),
                milestone: None,
                release: cycle.map(|c| Set::from_option(c.map(domain::MilestoneId::from_uuid))),
                cycle: cycle.map(|c| Set::from_option(c.map(CycleId::from_uuid))),
                labels: labels.map(|l| l.into_iter().map(LabelId::from_uuid).collect()),
                due: due.map(|d| Set::from_option(d.map(Day::from_days))),
                due_minute: due_minute.map(Set::from_option),
                start: None,
                estimate: estimate.map(Set::from_option),
                color: None,
            },
        )
}

fn arb_client() -> impl Strategy<Value = ClientMessage> {
    prop_oneof![
        (
            arb_uuid(),
            arb_uuid(),
            ".{0,30}",
            proptest::collection::vec(arb_priority(), 0..5)
        )
            .prop_map(|(m, v, name, priorities)| ClientMessage::Mutate(Mutation {
                id: m,
                op: Op::SaveView {
                    id: ViewId::from_uuid(v),
                    project: ProjectId::from_uuid(Uuid::from_u128(11)),
                    name,
                    filter: Filter {
                        priorities,
                        ..view_filter()
                    },
                    grouping: Grouping::None,
                    order: Order::Newest,
                    layout: Layout::List,
                },
            })),
        any::<i64>().prop_map(|last_sync_id| ClientMessage::Hello {
            last_sync_id,
            here: None
        }),
        proptest::option::of(arb_uuid()).prop_map(|v| ClientMessage::Presence {
            viewing: v.map(IssueId::from_uuid)
        }),
        (arb_uuid(), arb_uuid(), arb_patch()).prop_map(|(m, i, patch)| ClientMessage::Mutate(
            Mutation {
                id: m,
                op: Op::UpdateIssue {
                    id: IssueId::from_uuid(i),
                    patch
                }
            }
        )),
        (arb_uuid(), arb_uuid(), arb_uuid(), arb_key()).prop_map(|(m, i, s, sort_key)| {
            ClientMessage::Mutate(Mutation {
                id: m,
                op: Op::MoveIssue {
                    id: IssueId::from_uuid(i),
                    state: WorkflowStateId::from_uuid(s),
                    sort_key,
                },
            })
        }),
    ]
}

fn arb_issue() -> impl Strategy<Value = IssueRow> {
    (
        arb_uuid(),
        any::<u32>(),
        ".{0,30}",
        ".{0,60}",
        arb_priority(),
        arb_type(),
        arb_key(),
        any::<bool>(),
    )
        .prop_map(
            |(id, number, title, description_md, priority, issue_type, sort_key, archived)| {
                IssueRow {
                    id: IssueId::from_uuid(id),
                    number,
                    title,
                    description_md,
                    priority,
                    issue_type,
                    sort_key,
                    archived,
                    ..issue_row()
                }
            },
        )
}

fn arb_server() -> impl Strategy<Value = ServerMessage> {
    prop_oneof![
        (arb_uuid(), any::<i64>())
            .prop_map(|(mutation, sync_id)| ServerMessage::Ack { mutation, sync_id }),
        (
            proptest::collection::vec(arb_issue(), 0..20),
            any::<i64>(),
            any::<bool>()
        )
            .prop_map(|(issues, up_to, last)| ServerMessage::Snapshot {
                rows: issues.into_iter().map(Row::Issue).collect(),
                up_to,
                last,
            }),
        (
            proptest::collection::vec((any::<i64>(), arb_issue()), 0..20),
            any::<i64>()
        )
            .prop_map(|(changes, up_to)| ServerMessage::Delta {
                changes: changes
                    .into_iter()
                    .map(|(sync_id, i)| Change {
                        sync_id,
                        row: Row::Issue(i)
                    })
                    .collect(),
                up_to,
            }),
        (
            ".{0,200}",
            any::<i64>(),
            any::<bool>(),
            proptest::option::of(arb_uuid())
        )
            .prop_map(
                |(body_md, created_ms, complete, parent)| ServerMessage::History {
                    issue: IssueId::from_uuid(Uuid::from_u128(10)),
                    comments: vec![CommentRow {
                        body_md,
                        created_ms,
                        parent: parent.map(CommentId::from_uuid),
                        ..comment_row()
                    }],
                    reactions: vec![reaction_row()],
                    activity: Vec::new(),
                    complete,
                    before: parent.map(CommentId::from_uuid),
                    older: parent.map(CommentId::from_uuid),
                    cut: !complete,
                }
            ),
    ]
}

proptest! {
    #[test]
    fn client_roundtrip(body in arb_client(), id in arb_uuid(), v in prop_oneof![Just(PROTOCOL_VERSION), Just(PROTOCOL_VERSION - 1)]) {
        let env = Envelope { v, id, body };
        prop_assert_eq!(decode::<ClientMessage>(&encode(&env).unwrap()).unwrap(), env);
    }

    #[test]
    fn server_roundtrip(body in arb_server(), id in arb_uuid(), v in prop_oneof![Just(PROTOCOL_VERSION), Just(PROTOCOL_VERSION - 1)]) {
        let env = Envelope { v, id, body };
        prop_assert_eq!(decode::<ServerMessage>(&encode(&env).unwrap()).unwrap(), env);
    }

    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
        let _ = decode::<ClientMessage>(&bytes);
        let _ = decode::<ServerMessage>(&bytes);
    }
}

proptest! {
    /// Stopgap until coverage-guided fuzzing runs: corrupt valid frames, never panic.
    #[test]
    fn mutated_valid_frames_never_panic(
        pick in any::<prop::sample::Index>(),
        edits in proptest::collection::vec((any::<prop::sample::Index>(), any::<u8>(), 0_u8..3), 1..8),
    ) {
        let client = client_samples().into_iter().map(|(_, m)| encode(&envelope(m)).unwrap());
        let server = server_samples().into_iter().map(|(_, m)| encode(&envelope(m)).unwrap());
        let frames: Vec<Vec<u8>> = client.chain(server).collect();
        let mut bytes = frames[pick.index(frames.len())].clone();
        for (at, byte, kind) in edits {
            let i = at.index(bytes.len().max(1));
            match kind {
                0 if !bytes.is_empty() => bytes[i] = byte,
                1 => bytes.insert(i.min(bytes.len()), byte),
                _ if !bytes.is_empty() => { bytes.remove(i); }
                _ => {}
            }
        }
        if let Ok(env) = decode::<ClientMessage>(&bytes) {
            prop_assert_eq!(decode::<ClientMessage>(&encode(&env).unwrap()).unwrap(), env);
        }
        if let Ok(env) = decode::<ServerMessage>(&bytes) {
            prop_assert_eq!(decode::<ServerMessage>(&encode(&env).unwrap()).unwrap(), env);
        }
    }
}

/// Envelope `{v, id, body}` with `body` = raw bytes appended after the map key.
fn frame_with_body(v: u16, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0x83, 0xa1, b'v', 0xcd];
    out.extend(v.to_be_bytes());
    out.extend([0xa2, b'i', b'd', 0xc4, 16]);
    out.extend(MSG.as_bytes());
    out.extend([0xa4, b'b', b'o', b'd', b'y']);
    out.extend(body);
    out
}

#[test]
fn deep_nesting_is_refused_before_parsing() {
    let mut body = [0xdd, 0xff, 0xff, 0xff, 0xff].repeat(1_000);
    body.push(0xc0);
    let started = std::time::Instant::now();
    assert!(matches!(
        decode::<ClientMessage>(&frame_with_body(1, &body)),
        Err(ProtocolError::Malformed)
    ));
    assert!(started.elapsed() < std::time::Duration::from_millis(50));
    let mut ok_depth = vec![0x91; MAX_DEPTH - 2];
    ok_depth.push(0xc0);
    assert!(!matches!(
        decode::<ClientMessage>(&frame_with_body(1, &ok_depth)),
        Err(ProtocolError::Malformed)
    ));
    let mut too_deep = vec![0x91; MAX_DEPTH];
    too_deep.push(0xc0);
    assert!(matches!(
        decode::<ClientMessage>(&frame_with_body(1, &too_deep)),
        Err(ProtocolError::Malformed)
    ));
}

#[test]
fn length_claims_beyond_the_frame_are_refused() {
    for header in [
        vec![0xdd, 0x00, 0x10, 0x00, 0x00],
        vec![0xdf, 0x00, 0x10, 0x00, 0x00],
        vec![0xdb, 0x00, 0x10, 0x00, 0x00],
        vec![0xc6, 0x00, 0x10, 0x00, 0x00],
        vec![0xc9, 0x00, 0x10, 0x00, 0x00, 0x01],
        vec![0xc1],
    ] {
        let frame = frame_with_body(1, &header);
        assert!(
            matches!(
                decode::<ClientMessage>(&frame),
                Err(ProtocolError::Malformed)
            ),
            "{header:x?}"
        );
    }
}

#[test]
fn unsupported_version_is_reported_with_its_id() {
    let body = [
        0x81, 0xa1, b't', 0xa8, b'H', b'y', b'p', b'e', b'r', b'L', b'o', b'p',
    ];
    match decode::<ClientMessage>(&frame_with_body(PROTOCOL_VERSION + 1, &body)) {
        Err(ProtocolError::UnsupportedVersion { v, id }) => {
            assert_eq!((v, id), (PROTOCOL_VERSION + 1, MSG));
        }
        other => panic!("{other:?}"),
    }
}

#[derive(Serialize)]
struct OldIssue {
    id: Uuid,
    project: Uuid,
    number: u32,
    title: &'static str,
    description_md: &'static str,
    state: Uuid,
    issue_type: &'static str,
    priority: &'static str,
    assignee: Option<Uuid>,
    sort_key: &'static str,
}

/// A milestone row as servers sent it before descriptions (migration 0028).
#[derive(Serialize)]
struct OldMilestone {
    id: Uuid,
    project: Uuid,
    name: &'static str,
    target: Option<i32>,
    sort_key: &'static str,
}

#[derive(Serialize)]
#[serde(tag = "t")]
enum OldRow {
    Issue(OldIssue),
    Milestone(OldMilestone),
}

#[derive(Serialize)]
#[serde(tag = "t")]
enum OldServer {
    Snapshot {
        rows: Vec<OldRow>,
        up_to: i64,
        last: bool,
    },
}

fn old_issue(priority: &'static str) -> Vec<u8> {
    let issue = OldIssue {
        id: Uuid::from_u128(10),
        project: Uuid::from_u128(11),
        number: 1,
        title: "t",
        description_md: "",
        state: Uuid::from_u128(12),
        issue_type: "Bug",
        priority,
        assignee: None,
        sort_key: "a0",
    };
    let body = OldServer::Snapshot {
        rows: vec![OldRow::Issue(issue)],
        up_to: 1,
        last: true,
    };
    rmp_serde::to_vec_named(&envelope(body)).unwrap()
}

#[test]
fn missing_defaulted_fields_decode_and_new_enum_values_need_a_version_bump() {
    let ServerMessage::Snapshot { rows, .. } =
        decode::<ServerMessage>(&old_issue("High")).unwrap().body
    else {
        panic!("not a snapshot");
    };
    assert!(matches!(&rows[0], Row::Issue(i) if !i.archived && i.priority == Priority::High));
    assert!(decode::<ServerMessage>(&old_issue("Critical")).is_err());
}

#[test]
fn a_milestone_from_before_descriptions_decodes_with_none() {
    let milestone = OldMilestone {
        id: Uuid::from_u128(20),
        project: Uuid::from_u128(11),
        name: "Beta",
        target: None,
        sort_key: "a0",
    };
    let body = OldServer::Snapshot {
        rows: vec![OldRow::Milestone(milestone)],
        up_to: 1,
        last: true,
    };
    let bytes = rmp_serde::to_vec_named(&envelope(body)).unwrap();
    let ServerMessage::Snapshot { rows, .. } = decode::<ServerMessage>(&bytes).unwrap().body else {
        panic!("not a snapshot");
    };
    assert!(matches!(&rows[0], Row::Milestone(m) if m.name == "Beta" && m.description.is_empty()));
}

#[test]
fn absent_patch_fields_are_not_sent() {
    let msg = ClientMessage::Mutate(Mutation {
        id: Uuid::from_u128(1),
        op: Op::UpdateIssue {
            id: IssueId::from_uuid(Uuid::from_u128(10)),
            patch: IssuePatch {
                title: Some("x".into()),
                ..IssuePatch::default()
            },
        },
    });
    let bytes = encode(&envelope(msg)).unwrap();
    for absent in [
        "description_md",
        "priority",
        "issue_type",
        "assignee",
        "archived",
    ] {
        assert!(
            !bytes.windows(absent.len()).any(|w| w == absent.as_bytes()),
            "{absent}"
        );
    }
}

#[test]
fn rows_roundtrip_on_their_own() {
    let view = Row::View(view_row());
    assert_eq!(decode_row(&encode_row(&view).unwrap()).unwrap(), view);
    let row = Row::Issue(issue_row());
    let bytes = encode_row(&row).unwrap();
    assert_eq!(decode_row(&bytes).unwrap(), row);
    let mut trailing = bytes;
    trailing.push(0xc0);
    assert!(decode_row(&trailing).is_err());
}

fn rate() -> RateId {
    RateId::from_uuid(Uuid::from_u128(90))
}

fn money_samples() -> Vec<(&'static str, ClientMessage)> {
    let mutate = |n, op| {
        ClientMessage::Mutate(Mutation {
            id: Uuid::from_u128(n),
            op,
        })
    };
    let project = ProjectId::from_uuid(Uuid::from_u128(11));
    vec![
        (
            "mutate_set_rate",
            mutate(
                21,
                Op::SetRate {
                    id: rate(),
                    user: uid(1),
                    project: Some(project),
                    cost_minor: 7_550,
                    bill_minor: Some(12_000),
                    from: Day::from_days(20_818),
                },
            ),
        ),
        (
            "mutate_archive_rate",
            mutate(
                22,
                Op::ArchiveRate {
                    id: rate(),
                    archived: true,
                },
            ),
        ),
        (
            "mutate_set_budget",
            mutate(
                23,
                Op::SetBudget {
                    project,
                    kind: BudgetKind::Money,
                    amount: Some(500_000),
                },
            ),
        ),
        (
            "mutate_set_finance_access",
            mutate(
                24,
                Op::SetFinanceAccess {
                    user: uid(2),
                    on: true,
                },
            ),
        ),
        (
            "mutate_set_currency",
            mutate(25, Op::SetCurrency { code: "INR".into() }),
        ),
    ]
}

fn money_history() -> Vec<(&'static str, ServerMessage)> {
    let project = ProjectId::from_uuid(Uuid::from_u128(11));
    let change = |sync_id, row| Change { sync_id, row };
    vec![(
        "delta_money",
        ServerMessage::Delta {
            changes: vec![
                change(
                    18,
                    Row::Rate(RateRow {
                        id: rate(),
                        user: uid(1),
                        project: None,
                        cost_minor: 7_550,
                        bill_minor: None,
                        currency: "USD".into(),
                        from: Day::from_days(20_818),
                        archived: false,
                    }),
                ),
                change(
                    19,
                    Row::Budget(BudgetRow {
                        project,
                        kind: BudgetKind::Hours,
                        amount: 2_400,
                        currency: None,
                        thresholds: vec![50, 80, 100],
                        archived: false,
                    }),
                ),
                change(
                    20,
                    Row::ProjectCost(ProjectCostRow {
                        project,
                        cost_minor: 11_325,
                        currency: "USD".into(),
                        unrated_minutes: 30,
                    }),
                ),
                change(21, Row::Currency(CurrencyRow { code: "USD".into() })),
            ],
            up_to: 21,
        },
    )]
}

fn insights_samples() -> Vec<(&'static str, ClientMessage)> {
    let project = ProjectId::from_uuid(Uuid::from_u128(11));
    vec![
        (
            "load_insights",
            ClientMessage::LoadInsights {
                project: Some(project),
            },
        ),
        (
            "load_insights_workspace",
            ClientMessage::LoadInsights { project: None },
        ),
        (
            "set_project_dates",
            ClientMessage::Mutate(Mutation {
                id: MSG,
                op: Op::SetProjectDates {
                    project,
                    start: Some(Day::from_days(20_790)),
                    target: Some(Day::from_days(20_880)),
                },
            }),
        ),
        (
            "mutate_update_project",
            ClientMessage::Mutate(Mutation {
                id: MSG,
                op: Op::UpdateProject {
                    id: project,
                    patch: ProjectPatch {
                        name: Some("Shop".into()),
                        color: Some("#0D9488".into()),
                        lead: Some(Assignee::User(uid(1))),
                        health: Some(Set::To(Health::AtRisk)),
                        linked_moves: Some(domain::LinkedMoves::Together),
                    },
                },
            }),
        ),
        (
            "mutate_archive_project",
            ClientMessage::Mutate(Mutation {
                id: MSG,
                op: Op::ArchiveProject {
                    id: project,
                    archived: true,
                },
            }),
        ),
    ]
}

#[test]
fn a_projects_health_is_additive_both_ways() {
    /// The row as the previous release reads and writes it.
    #[derive(Serialize, Deserialize)]
    struct OldRow {
        id: ProjectId,
        key: String,
        name: String,
        color: String,
        lead: Option<UserId>,
        visibility: Visibility,
        archived: bool,
        start: Option<Day>,
        target: Option<Day>,
    }
    let set = ProjectRow {
        health: Some(Health::OffTrack),
        ..project_row()
    };
    let old: OldRow = rmp_serde::from_slice(&rmp_serde::to_vec_named(&set).unwrap()).unwrap();
    assert_eq!(old.name, "Website");
    let bytes = rmp_serde::to_vec_named(&old).unwrap();
    assert_eq!(
        rmp_serde::from_slice::<ProjectRow>(&bytes).unwrap(),
        project_row()
    );
    assert_eq!(
        rmp_serde::to_vec_named(&project_row()).unwrap(),
        bytes,
        "no health, no new bytes"
    );
}

fn insights_history() -> Vec<(&'static str, ServerMessage)> {
    let project = ProjectId::from_uuid(Uuid::from_u128(11));
    let day = Day::from_days(20_800);
    vec![
        (
            "insights",
            ServerMessage::Insights {
                project: Some(project),
                report: Some(Box::new(Report {
                    today: day,
                    hours: Series {
                        daily: vec![(day.plus(-1), 90), (day, 150)],
                        budget: Some(2_400),
                    },
                    open: 3,
                    done: 2,
                    in_progress: 1,
                    throughput: vec![0, 1, 1],
                    cycle: vec![CyclePoint {
                        number: 4,
                        completed: day,
                        hours: 30,
                    }],
                    cycle_median: Some(30),
                    cycle_p85: Some(30),
                    lead_median: Some(52),
                    flow: vec![FlowDay {
                        day,
                        counts: [1, 2, 1, 2, 0],
                    }],
                    by_member: Some(vec![(uid(1), 150)]),
                    money: Some(MoneyReport {
                        currency: "USD".into(),
                        cost: Series {
                            daily: vec![(day, 18_750)],
                            budget: Some(500_000),
                        },
                        burn_rate: 4_688,
                    }),
                    cycles: None,
                    status_time: Vec::new(),
                })),
            },
        ),
        (
            "insights_unreadable",
            ServerMessage::Insights {
                project: Some(project),
                report: None,
            },
        ),
    ]
}

fn cycle() -> CycleId {
    CycleId::from_uuid(Uuid::from_u128(90))
}

fn cycle_samples() -> Vec<(&'static str, ClientMessage)> {
    let project = ProjectId::from_uuid(Uuid::from_u128(11));
    let mutate = |n: u128, op: Op| {
        ClientMessage::Mutate(Mutation {
            id: Uuid::from_u128(n),
            op,
        })
    };
    vec![
        (
            "mutate_create_cycle",
            mutate(
                30,
                Op::CreateCycle {
                    id: cycle(),
                    project,
                    starts: Day::from_days(20_800),
                    ends: Day::from_days(20_813),
                },
            ),
        ),
        (
            "mutate_archive_cycle",
            mutate(
                31,
                Op::ArchiveCycle {
                    id: cycle(),
                    archived: true,
                },
            ),
        ),
        (
            "mutate_update_cycle",
            mutate(
                33,
                Op::UpdateCycle {
                    id: cycle(),
                    patch: CyclePatch {
                        name: Some("Beta push".into()),
                        ends: Some(Day::from_days(20_815)),
                        ..CyclePatch::default()
                    },
                },
            ),
        ),
        (
            "mutate_complete_cycle",
            mutate(
                34,
                Op::CompleteCycle {
                    id: cycle(),
                    to: None,
                    undo: None,
                },
            ),
        ),
        (
            "mutate_reopen_cycle",
            mutate(
                35,
                Op::CompleteCycle {
                    id: cycle(),
                    to: Some(CycleId::from_uuid(Uuid::from_u128(91))),
                    undo: Some(vec![IssueId::from_uuid(Uuid::from_u128(10))]),
                },
            ),
        ),
        (
            "mutate_issue_cycle",
            mutate(
                32,
                Op::UpdateIssue {
                    id: IssueId::from_uuid(Uuid::from_u128(10)),
                    patch: IssuePatch {
                        cycle: Some(Set::To(cycle())),
                        ..IssuePatch::default()
                    },
                },
            ),
        ),
    ]
}

fn cycle_history() -> Vec<(&'static str, ServerMessage)> {
    let project = ProjectId::from_uuid(Uuid::from_u128(11));
    let day = Day::from_days(20_805);
    let report = Report {
        today: day,
        hours: Series::default(),
        open: 2,
        done: 1,
        in_progress: 1,
        throughput: vec![1],
        cycle: Vec::new(),
        cycle_median: None,
        cycle_p85: None,
        lead_median: None,
        flow: Vec::new(),
        by_member: None,
        money: None,
        status_time: Vec::new(),
        cycles: Some(CycleReport {
            shown: Some(CycleProgress {
                id: cycle(),
                number: 2,
                starts: Day::from_days(20_800),
                ends: Day::from_days(20_813),
                days: vec![CycleDay {
                    day,
                    scope_points: 8,
                    done_points: 3,
                    scope_issues: 3,
                    done_issues: 1,
                }],
            }),
            ended: vec![CycleDone {
                number: 1,
                points: 5,
                issues: 2,
            }],
        }),
    };
    vec![
        (
            "delta_cycle",
            ServerMessage::Delta {
                changes: vec![
                    Change {
                        sync_id: 30,
                        row: Row::Cycle(CycleRow {
                            id: cycle(),
                            project,
                            number: 2,
                            starts: Day::from_days(20_800),
                            ends: Day::from_days(20_813),
                            archived: false,
                            name: String::new(),
                            goal: String::new(),
                            completed: None,
                        }),
                    },
                    Change {
                        sync_id: 31,
                        row: Row::Issue(IssueRow {
                            cycle: Some(cycle()),
                            ..issue_row()
                        }),
                    },
                ],
                up_to: 31,
            },
        ),
        (
            "delta_completed_cycle",
            ServerMessage::Delta {
                changes: vec![Change {
                    sync_id: 32,
                    row: Row::Cycle(CycleRow {
                        id: cycle(),
                        project,
                        number: 2,
                        starts: Day::from_days(20_800),
                        ends: Day::from_days(20_813),
                        archived: false,
                        name: "Beta push".into(),
                        goal: "Ship sign-in".into(),
                        completed: Some(Day::from_days(20_810)),
                    }),
                }],
                up_to: 32,
            },
        ),
        (
            "insights_cycles",
            ServerMessage::Insights {
                project: Some(project),
                report: Some(Box::new(report)),
            },
        ),
    ]
}

fn zone_sample() -> (&'static str, ClientMessage) {
    (
        "mutate_set_time_zone",
        ClientMessage::Mutate(Mutation {
            id: Uuid::from_u128(40),
            op: Op::SetTimeZone {
                name: "Asia/Karachi".into(),
            },
        }),
    )
}

fn zone_history() -> Vec<(&'static str, ServerMessage)> {
    let project = ProjectId::from_uuid(Uuid::from_u128(11));
    let state = WorkflowStateId::from_uuid(Uuid::from_u128(12));
    let report = Report {
        today: Day::from_days(20_805),
        hours: Series::default(),
        open: 1,
        done: 0,
        in_progress: 1,
        throughput: vec![0],
        cycle: Vec::new(),
        cycle_median: None,
        cycle_p85: None,
        lead_median: None,
        flow: Vec::new(),
        by_member: None,
        money: None,
        cycles: None,
        status_time: vec![StatusTime {
            state,
            minutes: 2_880,
            issues: 2,
            longest: Vec::new(),
        }],
    };
    vec![
        (
            "delta_time_zone",
            ServerMessage::Delta {
                changes: vec![Change {
                    sync_id: 40,
                    row: Row::TimeZone(TimeZoneRow {
                        name: "Asia/Karachi".into(),
                    }),
                }],
                up_to: 40,
            },
        ),
        (
            "insights_status_time",
            ServerMessage::Insights {
                project: Some(project),
                report: Some(Box::new(report)),
            },
        ),
    ]
}

/// The previous desktop skips the time zone row and the report's time in status.
#[test]
fn a_client_without_time_zones_skips_them() {
    #[derive(serde::Deserialize, Debug)]
    #[serde(tag = "t")]
    enum OldRow {
        Currency {
            code: String,
        },
        #[serde(other)]
        Unknown,
    }
    let row = Row::TimeZone(TimeZoneRow {
        name: "Asia/Karachi".into(),
    });
    let bytes = rmp_serde::to_vec_named(&row).unwrap();
    assert!(matches!(
        rmp_serde::from_slice::<OldRow>(&bytes).unwrap(),
        OldRow::Unknown
    ));
    let known = Row::Currency(CurrencyRow { code: "USD".into() });
    let bytes = rmp_serde::to_vec_named(&known).unwrap();
    assert!(matches!(
        rmp_serde::from_slice::<OldRow>(&bytes).unwrap(),
        OldRow::Currency { code } if code == "USD"
    ));
    let empty = Report {
        status_time: Vec::new(),
        ..*time_report()
    };
    let bytes = rmp_serde::to_vec_named(&empty).unwrap();
    let text = format!("{bytes:?}");
    let named: Vec<u8> = b"status_time".to_vec();
    assert!(
        !bytes.windows(named.len()).any(|w| w == named.as_slice()),
        "an empty list is not sent: {text}"
    );
}

fn time_report() -> Box<Report> {
    match zone_history().pop() {
        Some((
            _,
            ServerMessage::Insights {
                report: Some(report),
                ..
            },
        )) => report,
        _ => unreachable!("zone_history ends with a report"),
    }
}

/// A server from before sprints had names sends rows without the new fields.
#[test]
fn a_cycle_row_without_name_goal_or_completion_decodes() {
    #[derive(serde::Serialize)]
    struct OldCycle {
        t: &'static str,
        id: CycleId,
        project: ProjectId,
        number: u32,
        starts: Day,
        ends: Day,
        archived: bool,
    }
    let project = ProjectId::from_uuid(Uuid::from_u128(11));
    let (starts, ends) = (Day::from_days(20_800), Day::from_days(20_813));
    let old = OldCycle {
        t: "Cycle",
        id: cycle(),
        project,
        number: 1,
        starts,
        ends,
        archived: false,
    };
    let bytes = rmp_serde::to_vec_named(&old).unwrap();
    let row = Row::Cycle(CycleRow {
        id: cycle(),
        project,
        number: 1,
        starts,
        ends,
        archived: false,
        name: String::new(),
        goal: String::new(),
        completed: None,
    });
    assert_eq!(rmp_serde::from_slice::<Row>(&bytes).unwrap(), row);
    // And a plain cycle still crosses the wire as it did.
    assert_eq!(rmp_serde::to_vec_named(&row).unwrap(), bytes);
}

/// The previous desktop knows no cycles: it skips the row and the issue's cycle.
#[test]
fn a_client_without_cycles_skips_them() {
    #[derive(serde::Deserialize, Debug)]
    #[serde(tag = "t")]
    enum OldRow {
        Issue {
            number: u32,
        },
        #[serde(other)]
        Unknown,
    }
    let row = Row::Cycle(CycleRow {
        id: cycle(),
        project: ProjectId::from_uuid(Uuid::from_u128(11)),
        number: 1,
        starts: Day::from_days(20_800),
        ends: Day::from_days(20_813),
        archived: false,
        name: "Beta push".into(),
        goal: String::new(),
        completed: None,
    });
    let bytes = rmp_serde::to_vec_named(&row).unwrap();
    assert!(matches!(
        rmp_serde::from_slice::<OldRow>(&bytes).unwrap(),
        OldRow::Unknown
    ));
    let issue = Row::Issue(IssueRow {
        cycle: Some(cycle()),
        ..issue_row()
    });
    let bytes = rmp_serde::to_vec_named(&issue).unwrap();
    assert!(matches!(
        rmp_serde::from_slice::<OldRow>(&bytes).unwrap(),
        OldRow::Issue { number: 123 }
    ));
}

#[test]
fn a_secret_crosses_the_wire_but_never_prints() {
    let op = Op::ConnectRepo {
        id: domain::RepoId::from_uuid(Uuid::nil()),
        project: ProjectId::from_uuid(Uuid::nil()),
        full_name: "acme/web".into(),
        secret: Secret::new("s3cret-value-that-signs-hooks-0123".into()),
    };
    assert!(!format!("{op:?}").contains("s3cret"), "{op:?}");
    let back: Envelope<Op> = decode(&encode(&envelope(op.clone())).unwrap()).unwrap();
    assert_eq!(back.body, op);
}

/// A repo as builds before its health know it.
#[derive(Debug, PartialEq, Serialize, serde::Deserialize)]
#[serde(tag = "t")]
enum OldRepo {
    Repo {
        id: Uuid,
        project: Uuid,
        full_name: String,
        archived: bool,
    },
}

#[test]
fn a_repos_health_is_optional_both_ways() {
    let old = OldRepo::Repo {
        id: Uuid::from_u128(1),
        project: Uuid::from_u128(2),
        full_name: "acme/web".into(),
        archived: false,
    };
    // An old server's row, or one in an old cache.
    let row = decode_row(&rmp_serde::to_vec_named(&old).unwrap()).unwrap();
    let Row::Repo(mut repo) = row else {
        panic!("{row:?}");
    };
    assert_eq!(
        (repo.last_delivery_ms, &repo.last_error, repo.last_error_ms),
        (None, &None, None)
    );
    // A new server's row in an old app, which knows none of it.
    repo.last_delivery_ms = Some(1);
    repo.last_error = Some("the secret does not match".into());
    repo.last_error_ms = Some(2);
    let bytes = encode_row(&Row::Repo(repo.clone())).unwrap();
    assert_eq!(rmp_serde::from_slice::<OldRepo>(&bytes).unwrap(), old);
    assert_eq!(decode_row(&bytes).unwrap(), Row::Repo(repo));
}

/// The previous desktop knows three states and cannot read a fourth: a withdrawn week reaches it
/// as a rejected one, which is open too.
#[test]
fn a_client_without_withdrawn_weeks_reads_them_as_rejected() {
    #[derive(serde::Deserialize, Debug, PartialEq)]
    enum OldApproval {
        Submitted,
        Approved,
        Rejected,
    }
    #[derive(serde::Deserialize, Debug)]
    #[serde(tag = "t")]
    enum OldRow {
        WeekApproval { status: OldApproval },
    }
    for (now, old) in [
        (domain::Approval::Submitted, OldApproval::Submitted),
        (domain::Approval::Approved, OldApproval::Approved),
        (domain::Approval::Rejected, OldApproval::Rejected),
        (domain::Approval::Withdrawn, OldApproval::Rejected),
    ] {
        let row = Row::WeekApproval(week_row(now));
        let bytes = encode_row(&row).unwrap();
        let OldRow::WeekApproval { status } = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(status, old);
        assert_eq!(decode_row(&bytes).unwrap(), row, "{now:?} comes back whole");
    }
}

/// A waiting week says its hours; without them it is byte for byte the row older apps know.
#[test]
fn a_waiting_week_says_its_hours() {
    let quiet = week_row(domain::Approval::Submitted);
    let told = WeekApprovalRow {
        minutes: Some(2_250),
        ..quiet.clone()
    };
    let bytes = |week: &WeekApprovalRow| encode_row(&Row::WeekApproval(week.clone())).unwrap();
    let says = |bytes: &[u8]| bytes.windows(7).any(|part| part == b"minutes");
    assert!(says(&bytes(&told)) && !says(&bytes(&quiet)));
    for week in [told, quiet] {
        assert_eq!(decode_row(&bytes(&week)).unwrap(), Row::WeekApproval(week));
    }
}

/// A status from a newer server still reads: the week counts as open.
#[test]
fn an_unknown_week_status_does_not_break_the_row() {
    #[derive(serde::Serialize)]
    struct NewRow {
        t: &'static str,
        user: UserId,
        week_start: Day,
        status: &'static str,
    }
    let bytes = rmp_serde::to_vec_named(&NewRow {
        t: "WeekApproval",
        user: uid(1),
        week_start: Day::from_days(20_801),
        status: "Escalated",
    })
    .unwrap();
    assert_eq!(
        decode_row(&bytes).unwrap(),
        Row::WeekApproval(week_row(domain::Approval::Withdrawn))
    );
}

/// The previous desktop sends no `billable`, and one that changes none sends none.
#[test]
fn an_entry_update_without_billable_leaves_it_out() {
    let op = Op::UpdateTimeEntry {
        id: entry(),
        billable: None,
        minutes: Some(5),
        archived: None,
        note: None,
        day: None,
        started_ms: None,
    };
    let bytes = rmp_serde::to_vec_named(&op).unwrap();
    assert!(!bytes.windows(8).any(|w| w == b"billable"));
    assert_eq!(rmp_serde::from_slice::<Op>(&bytes).unwrap(), op);
}

/// The previous desktop knows nothing of starts: it sends none, and none is sent for it to miss.
#[test]
fn time_without_a_start_reads_as_before() {
    let op = Op::LogTime {
        id: entry(),
        issue: IssueId::from_uuid(Uuid::from_u128(3)),
        day: Day::from_days(20_818),
        minutes: 90,
        note: String::new(),
        billable: true,
        started_ms: None,
    };
    let bytes = rmp_serde::to_vec_named(&op).unwrap();
    assert!(!bytes.windows(10).any(|w| w == b"started_ms"));
    assert_eq!(rmp_serde::from_slice::<Op>(&bytes).unwrap(), op);
}

#[test]
fn a_member_from_an_older_server_has_no_profile_and_the_usual_week() {
    #[derive(Serialize)]
    struct OldMember {
        user: UserId,
        name: &'static str,
        role: WorkspaceRole,
        status: MembershipStatus,
        email: &'static str,
    }
    let old = OldMember {
        user: uid(1),
        name: "Asha",
        role: WorkspaceRole::Member,
        status: MembershipStatus::Active,
        email: "",
    };
    let bytes = rmp_serde::to_vec_named(&old).unwrap();
    let row: MemberRow = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!((row.title.as_str(), row.starts, row.ends), ("", None, None));
    assert_eq!(row.week_minutes, usual_week());
}

fn subscription() -> SubscriptionRow {
    SubscriptionRow {
        id: domain::SubscriptionId::from_uuid(Uuid::from_u128(90)),
        project: ProjectId::from_uuid(Uuid::from_u128(11)),
        name: "example.com".into(),
        provider: "Namecheap".into(),
        kind: domain::SubscriptionKind::Domain,
        amount_minor: 1_200,
        currency: "USD".into(),
        cadence: domain::Cadence {
            every: 1,
            unit: domain::CadenceUnit::Year,
        },
        started: Some(Day::from_days(20_000)),
        next: Day::from_days(20_818),
        anchor: 31,
        renewed: None,
        auto: true,
        state: domain::SubscriptionState::Active,
        url: "https://namecheap.com".into(),
        note: String::new(),
        person: Some(uid(1)),
        archived: false,
    }
}

/// A desktop of 0.5.0 knows no subscriptions: it skips the row and the Inbox entry.
#[test]
fn a_client_without_subscriptions_skips_them() {
    #[derive(Deserialize, Debug)]
    #[serde(tag = "t")]
    enum OldRow {
        #[serde(other)]
        Unknown,
    }
    let notice = Row::RenewalNotice(RenewalNoticeRow {
        id: NotificationId::from_uuid(Uuid::from_u128(91)),
        user: uid(1),
        subscription: subscription().id,
        project: subscription().project,
        due: subscription().next,
        before: 14,
        created_ms: 1_765_000_000_000,
        read: false,
    });
    for row in [Row::Subscription(subscription()), notice] {
        let bytes = rmp_serde::to_vec_named(&row).unwrap();
        assert!(matches!(
            rmp_serde::from_slice::<OldRow>(&bytes).unwrap(),
            OldRow::Unknown
        ));
        assert_eq!(rmp_serde::from_slice::<Row>(&bytes).unwrap(), row);
    }
}

/// A patch carries what changed and nothing else, and an undo is the only renewal that says so.
#[test]
fn subscription_writes_cross_the_wire_as_they_are() {
    let id = subscription().id;
    let renew = |undo| Op::RenewSubscription {
        id,
        due: Day::from_days(20_818),
        expense: domain::ExpenseId::from_uuid(Uuid::from_u128(92)),
        day: Day::from_days(20_820),
        undo,
    };
    let patch = |patch| Op::UpdateSubscription { id, patch };
    let ops = [
        renew(false),
        renew(true),
        patch(SubscriptionPatch::default()),
        patch(SubscriptionPatch {
            person: Some(Assignee::Nobody),
            started: Some(Set::Clear),
            state: Some(domain::SubscriptionState::Paused),
            ..SubscriptionPatch::default()
        }),
    ];
    let texts = ops.map(|op| {
        let bytes = rmp_serde::to_vec_named(&op).unwrap();
        assert_eq!(rmp_serde::from_slice::<Op>(&bytes).unwrap(), op);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    assert!(!texts[0].contains("undo") && texts[1].contains("undo"));
    assert!(!texts[2].contains("amount") && !texts[3].contains("amount"));
}

/// A kind from a newer server is "other"; a state from one counts for nothing.
#[test]
fn newer_subscription_kinds_and_states_decode() {
    let kind = rmp_serde::to_vec_named("Telephone").unwrap();
    let kind: domain::SubscriptionKind = rmp_serde::from_slice(&kind).unwrap();
    assert_eq!(kind, domain::SubscriptionKind::Other);
    let state = rmp_serde::to_vec_named("Trial").unwrap();
    let state: domain::SubscriptionState = rmp_serde::from_slice(&state).unwrap();
    assert_eq!(state, domain::SubscriptionState::Cancelled);
    let unit = rmp_serde::to_vec_named("Day").unwrap();
    let unit: domain::CadenceUnit = rmp_serde::from_slice(&unit).unwrap();
    assert_eq!(unit, domain::CadenceUnit::Unknown);
}

/// What both the server and an app that is offline make of a patch.
#[test]
fn a_subscription_patch_changes_what_it_names() {
    let day = |text: &str| text.parse::<Day>().unwrap();
    let was = SubscriptionRow {
        next: day("2027-02-28"),
        renewed: Some(day("2027-01-31")),
        ..subscription()
    };
    let to = |patch: SubscriptionPatch| {
        let mut row = was.clone();
        patch.apply(&mut row, "EUR");
        row
    };
    assert_eq!(to(SubscriptionPatch::default()), was);
    let named = to(SubscriptionPatch {
        name: Some("other.com".into()),
        next: Some(was.next),
        person: Some(Assignee::Nobody),
        started: Some(Set::Clear),
        ..SubscriptionPatch::default()
    });
    let expected = SubscriptionRow {
        name: "other.com".into(),
        person: None,
        started: None,
        ..was.clone()
    };
    assert_eq!(named, expected, "the 31st and the old currency stay");
    let priced = to(SubscriptionPatch {
        amount_minor: Some(5),
        ..SubscriptionPatch::default()
    });
    assert_eq!((priced.amount_minor, priced.currency.as_str()), (5, "EUR"));
    let moved = |next| {
        let row = to(SubscriptionPatch {
            next: Some(day(next)),
            ..SubscriptionPatch::default()
        });
        (row.anchor, row.renewed)
    };
    assert_eq!(moved("2027-04-15"), (15, was.renewed));
    assert_eq!(moved("2027-01-20"), (20, None), "it can be paid again");
    let back = to(SubscriptionPatch {
        next: Some(day("2027-04-30")),
        anchor: Some(31),
        ..SubscriptionPatch::default()
    });
    assert_eq!(back.anchor, 31, "an undo brings the day of the month too");
    let began = to(SubscriptionPatch {
        started: Some(Set::To(day("2026-12-30"))),
        ..SubscriptionPatch::default()
    });
    assert_eq!(began.anchor, 30);
    let meant = to(SubscriptionPatch {
        amount_minor: Some(5),
        currency: Some("USD".into()),
        ..SubscriptionPatch::default()
    });
    assert_eq!(meant, was, "dollars are not euros");
}
