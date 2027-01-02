use std::time::Instant;

use domain::{
    Action, Day, Filter, Grouping, InvitationId, IssueId, IssueType, Layout, Level,
    MembershipStatus, Order, Permission, PlanItem, Priority, ProjectId, ProjectRole, RoleId,
    RoleKind, SortKey, StatusCategory, Target, UserId, ViewId, Visibility, WorkflowStateId,
    WorkspaceRole, can,
};
use proptest::prelude::*;
use protocol::{
    ActivityField, ActivityRow, Assignee, Change, InvitationRow, IssuePatch, IssueRow, MemberRow,
    Mutation, Op, ProjectMemberRow, ProjectRow, RoleRow, Row, Set, StateRow, ViewRow,
};
use uuid::Uuid;

use super::*;
use crate::Hit;

const ME: UserId = UserId::from_uuid(Uuid::from_u128(1));
const PROJECT: ProjectId = ProjectId::from_uuid(Uuid::from_u128(2));

fn state_id(n: u8) -> WorkflowStateId {
    WorkflowStateId::from_uuid(Uuid::from_u128(100 + u128::from(n)))
}

fn issue_id(n: u8) -> IssueId {
    IssueId::from_uuid(Uuid::from_u128(1_000 + u128::from(n)))
}

fn key(n: usize) -> SortKey {
    SortKey::spread(n + 1).unwrap().remove(n)
}

fn issue(n: u8, title: &str) -> IssueRow {
    IssueRow {
        id: issue_id(n),
        project: PROJECT,
        number: u32::from(n),
        title: title.into(),
        description_md: String::new(),
        state: state_id(0),
        issue_type: IssueType::Task,
        priority: Priority::Medium,
        assignee: None,
        sort_key: key(usize::from(n)),
        archived: false,
        parent: None,
        milestone: None,
        cycle: None,
        labels: Vec::new(),
        due: None,
        due_minute: None,
        estimate: None,
        logged_minutes: 0,
        start: None,
        triage: false,
        dates_locked: false,
        first_start: None,
        first_due: None,
        color: None,
        release: None,
    }
}

fn base_rows() -> Vec<Row> {
    let mut rows = vec![Row::Project(ProjectRow {
        id: PROJECT,
        key: "WEB".into(),
        name: "Web".into(),
        color: "#5E6AD2".into(),
        lead: Some(ME),
        visibility: Visibility::Public,
        archived: false,
        start: None,
        target: None,
        health: None,
        linked_moves: domain::LinkedMoves::IfNeeded,
    })];
    for (n, category) in [
        StatusCategory::Todo,
        StatusCategory::InProgress,
        StatusCategory::Done,
    ]
    .into_iter()
    .enumerate()
    {
        let n = u8::try_from(n).unwrap();
        rows.push(Row::State(StateRow {
            id: state_id(n),
            project: PROJECT,
            name: format!("{category:?}"),
            category,
            sort_key: key(usize::from(n)),
        }));
    }
    rows.extend((1..=3).map(|n| Row::Issue(issue(n, &format!("issue {n}")))));
    rows.push(member(1, WorkspaceRole::Owner));
    rows.push(member(3, WorkspaceRole::Member));
    rows.push(Row::ProjectMember(ProjectMemberRow {
        project: PROJECT,
        user: ME,
        role: Some(ProjectRole::Lead),
    }));
    rows
}

fn user(n: u8) -> UserId {
    UserId::from_uuid(Uuid::from_u128(u128::from(n)))
}

fn member(n: u8, role: WorkspaceRole) -> Row {
    Row::Member(MemberRow {
        user: user(n),
        name: format!("user {n}"),
        role,
        status: MembershipStatus::Active,
        email: format!("u{n}@example.com"),
        invited: false,
        // As the server sends it: owners and admins always have it.
        finance: role >= WorkspaceRole::Admin,
        role_id: None,
        lead: None,
        title: String::new(),
        starts: None,
        ends: None,
        week_minutes: 2400,
        picture: None,
    })
}

fn seeded() -> Model {
    Model::new(ME, base_rows(), 10)
}

/// Everything the UI can read, in a stable order.
fn visible(model: &Model) -> Vec<String> {
    let mut rows: Vec<String> = model
        .projects()
        .map(|p| format!("{p:?}"))
        .chain(model.states().map(|s| format!("{s:?}")))
        .chain(model.issues().map(|i| format!("{i:?}")))
        .chain(model.members().map(|m| format!("{m:?}")))
        .chain(model.roles().into_iter().map(|r| format!("{r:?}")))
        .chain(model.invitations().into_iter().map(|i| format!("{i:?}")))
        .chain(model.views().map(|v| format!("{v:?}")))
        .chain(model.shown.project_roles.iter().map(|r| format!("{r:?}")))
        .collect();
    rows.sort();
    rows
}

fn mutation(op: Op) -> Mutation {
    Mutation {
        id: Uuid::now_v7(),
        op,
    }
}

fn rename(n: u8, title: &str) -> Op {
    Op::UpdateIssue {
        id: issue_id(n),
        patch: IssuePatch {
            title: Some(title.into()),
            ..IssuePatch::default()
        },
    }
}

#[test]
fn optimistic_create_shows_until_confirmed() {
    let mut model = seeded();
    let id = issue_id(9);
    let create = mutation(Op::CreateIssue {
        id,
        project: PROJECT,
        title: "new".into(),
        description_md: String::new(),
        state: state_id(0),
        issue_type: IssueType::Bug,
        priority: Priority::High,
        assignee: Some(ME),
        sort_key: key(9),
    });
    let mutation_id = create.id;
    model.push(create);
    let shown = model.issue(id).unwrap();
    assert_eq!(
        (shown.number, shown.title.as_str()),
        (0, "new"),
        "no number until the server assigns one"
    );
    assert_eq!(model.pending(), 1);

    model.ack(mutation_id, 11);
    let confirmed = IssueRow {
        number: 4,
        ..model.issue(id).unwrap().clone()
    };
    model.apply(
        &[Change {
            sync_id: 11,
            row: Row::Issue(confirmed.clone()),
        }],
        11,
    );
    assert_eq!(model.issue(id), Some(&confirmed));
    assert_eq!(model.pending(), 0);
}

#[test]
fn ack_then_delta_has_no_flicker() {
    let mut model = seeded();
    let update = mutation(rename(1, "renamed"));
    let id = update.id;
    model.push(update);
    model.ack(id, 12);
    assert_eq!(
        model.issue(issue_id(1)).unwrap().title,
        "renamed",
        "still shown between ack and delta"
    );
    assert_eq!(model.pending(), 1);
    model.apply(
        &[Change {
            sync_id: 12,
            row: Row::Issue(issue(1, "renamed")),
        }],
        12,
    );
    assert_eq!(model.issue(issue_id(1)).unwrap().title, "renamed");
    assert_eq!(model.pending(), 0);
}

#[test]
fn an_ack_the_cursor_already_passed_settles_at_once() {
    let mut model = seeded();
    let update = mutation(rename(1, "late"));
    let id = update.id;
    model.push(update);
    model.apply(
        &[Change {
            sync_id: 15,
            row: Row::Issue(issue(1, "late")),
        }],
        15,
    );
    model.ack(id, 15);
    assert_eq!(model.pending(), 0);
}

#[test]
fn a_delta_under_a_pending_edit_keeps_the_edit_on_top() {
    let mut model = seeded();
    model.push(mutation(rename(2, "mine")));
    let mut theirs = issue(2, "theirs");
    theirs.priority = Priority::Urgent;
    model.apply(
        &[Change {
            sync_id: 11,
            row: Row::Issue(theirs),
        }],
        11,
    );
    let shown = model.issue(issue_id(2)).unwrap();
    assert_eq!(
        (shown.title.as_str(), shown.priority),
        ("mine", Priority::Urgent)
    );
}

#[test]
fn moves_and_patches_apply_every_field() {
    let mut model = seeded();
    model.push(mutation(Op::MoveIssue {
        id: issue_id(3),
        state: state_id(2),
        sort_key: key(7),
    }));
    model.push(mutation(Op::UpdateIssue {
        id: issue_id(3),
        patch: IssuePatch {
            title: Some("t".into()),
            description_md: Some("d".into()),
            priority: Some(Priority::Low),
            issue_type: Some(IssueType::Feature),
            assignee: Some(Assignee::User(ME)),
            archived: Some(true),
            ..IssuePatch::default()
        },
    }));
    let shown = model.issue(issue_id(3)).unwrap();
    assert_eq!(shown.state, state_id(2));
    assert_eq!(shown.sort_key, key(7));
    assert_eq!(
        (
            shown.title.as_str(),
            shown.description_md.as_str(),
            shown.priority,
            shown.issue_type
        ),
        ("t", "d", Priority::Low, IssueType::Feature)
    );
    assert_eq!((shown.assignee, shown.archived), (Some(ME), true));
    model.push(mutation(Op::UpdateIssue {
        id: issue_id(3),
        patch: IssuePatch {
            assignee: Some(Assignee::Nobody),
            ..IssuePatch::default()
        },
    }));
    assert_eq!(model.issue(issue_id(3)).unwrap().assignee, None);
}

#[test]
fn an_optimistic_project_is_led_by_me() {
    let mut model = seeded();
    let id = ProjectId::from_uuid(Uuid::from_u128(77));
    model.push(mutation(Op::CreateProject {
        id,
        key: "APP".into(),
        name: "App".into(),
        color: "#000000".into(),
        visibility: Visibility::Private,
        states: Vec::new(),
    }));
    let project = model.project(id).unwrap();
    assert_eq!(
        (project.lead, project.visibility),
        (Some(ME), Visibility::Private)
    );
}

#[test]
fn a_project_not_yet_sent_takes_tasks_and_a_refusal_takes_all_of_it_back() {
    let mut model = seeded();
    let before = (visible(&model), model.states().count());
    let project = ProjectId::from_uuid(Uuid::from_u128(77));
    let ids: Vec<WorkflowStateId> = (0..6)
        .map(|n| WorkflowStateId::from_uuid(Uuid::from_u128(700 + n)))
        .collect();
    let create = mutation(Op::CreateProject {
        id: project,
        key: "APP".into(),
        name: "App".into(),
        color: "#000000".into(),
        visibility: Visibility::Private,
        states: ids.clone(),
    });
    let refused = create.id;
    model.push(create.clone());
    let mut own: Vec<StateRow> = model
        .states()
        .filter(|s| s.project == project)
        .cloned()
        .collect();
    own.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));
    let shown: Vec<_> = own.iter().map(|s| (s.id, s.name.as_str())).collect();
    let wanted: Vec<_> = ids
        .iter()
        .copied()
        .zip(domain::DEFAULT_STATES.iter().map(|s| s.name))
        .collect();
    assert_eq!(shown, wanted);
    assert_eq!(model.project_role(project, ME), Some(ProjectRole::Lead));

    // The project's row arrives ahead of its statuses: they stay.
    let row = model.project(project).unwrap().clone();
    model.apply(
        &[Change {
            sync_id: 30,
            row: Row::Project(row),
        }],
        30,
    );
    assert_eq!(model.states().filter(|s| s.project == project).count(), 6);

    let mut model = seeded();
    model.push(create);
    model.reject(refused);
    assert_eq!((visible(&model), model.states().count()), before);
    assert_eq!(model.project_role(project, ME), None);
}

#[test]
fn edits_to_unknown_issues_show_nothing() {
    let mut model = seeded();
    let before = visible(&model);
    model.push(mutation(rename(42, "ghost")));
    assert_eq!(visible(&model), before);
}

#[test]
fn stale_changes_are_ignored() {
    let mut model = seeded();
    model.apply(
        &[Change {
            sync_id: 9,
            row: Row::Issue(issue(1, "old news")),
        }],
        9,
    );
    assert_eq!(model.issue(issue_id(1)).unwrap().title, "issue 1");
    assert_eq!(model.cursor(), 10);
}

#[test]
fn a_snapshot_replaces_rows_and_keeps_pending_edits() {
    let mut model = seeded();
    model.push(mutation(rename(1, "mine")));
    model.replace(
        vec![Row::Issue(issue(1, "server")), Row::Issue(issue(5, "five"))],
        50,
    );
    assert_eq!(model.cursor(), 50);
    assert_eq!(model.issues().count(), 2);
    assert_eq!(model.projects().count(), 0);
    assert_eq!(model.issue(issue_id(1)).unwrap().title, "mine");
}

#[test]
fn a_snapshot_settles_acked_edits_it_covers() {
    let mut model = seeded();
    let update = mutation(rename(1, "mine"));
    let id = update.id;
    model.push(update);
    model.ack(id, 30);
    model.replace(vec![Row::Issue(issue(1, "mine"))], 30);
    assert_eq!(model.pending(), 0);
}

#[test]
fn unacked_mutations_are_listed_in_order() {
    let mut model = seeded();
    let (a, b, c) = (
        mutation(rename(1, "a")),
        mutation(rename(2, "b")),
        mutation(rename(3, "c")),
    );
    let ids = [a.id, b.id, c.id];
    model.push(a);
    model.push(b);
    model.push(c);
    model.ack(ids[1], 20);
    let unacked: Vec<Uuid> = model.unacked().map(|m| m.id).collect();
    assert_eq!(unacked, [ids[0], ids[2]]);
}

fn any_op() -> impl Strategy<Value = Op> {
    let issue = 1..=4u8;
    prop_oneof![
        (issue.clone(), "[a-z]{1,8}").prop_map(|(n, title)| rename(n, &title)),
        (issue.clone(), 0..3u8, 0..20usize).prop_map(|(n, state, k)| Op::MoveIssue {
            id: issue_id(n),
            state: state_id(state),
            sort_key: key(k)
        }),
        (issue.clone(), any::<bool>()).prop_map(|(n, archived)| Op::UpdateIssue {
            id: issue_id(n),
            patch: IssuePatch {
                archived: Some(archived),
                ..IssuePatch::default()
            },
        }),
        (5..=6u8, "[a-z]{1,8}").prop_map(|(n, title)| Op::CreateIssue {
            id: issue_id(n),
            project: PROJECT,
            title,
            description_md: String::new(),
            state: state_id(0),
            issue_type: IssueType::Task,
            priority: Priority::None,
            assignee: None,
            sort_key: key(usize::from(n)),
        }),
        (1..=2u8, "[a-z]{1,8}").prop_map(|(n, name)| save_view(n, &name)),
        (1..=2u8, any::<bool>()).prop_map(|(n, archived)| Op::ArchiveView {
            id: view_id(n),
            archived,
        }),
        (3..=4u8, any_role()).prop_map(|(n, role)| Op::InviteMember {
            user: user(n),
            email: format!("u{n}@example.com"),
            name: format!("user {n}"),
            role,
        }),
        (1..=4u8, any_role()).prop_map(|(n, role)| Op::SetMemberRole {
            user: user(n),
            role
        }),
        (1..=4u8, any::<bool>()).prop_map(|(n, archived)| Op::ArchiveMember {
            user: user(n),
            archived,
            reason: String::new(),
        }),
        (1..=4u8, prop::option::of(any_project_role())).prop_map(|(n, role)| {
            Op::SetProjectRole {
                project: PROJECT,
                user: user(n),
                role,
            }
        }),
    ]
}

fn any_role() -> impl Strategy<Value = WorkspaceRole> {
    prop::sample::select(vec![
        WorkspaceRole::Guest,
        WorkspaceRole::Member,
        WorkspaceRole::Admin,
        WorkspaceRole::Owner,
    ])
}

fn any_project_role() -> impl Strategy<Value = ProjectRole> {
    prop::sample::select(vec![
        ProjectRole::Viewer,
        ProjectRole::Member,
        ProjectRole::Lead,
    ])
}

fn any_change() -> impl Strategy<Value = Row> {
    (1..=4u8, "[a-z]{1,8}", 0..3u8).prop_map(|(n, title, state)| {
        let mut row = issue(n, &title);
        row.state = state_id(state);
        Row::Issue(row)
    })
}

proptest! {
    #[test]
    fn rejecting_any_pending_op_is_as_if_it_was_never_sent(
        ops in prop::collection::vec(any_op(), 1..8),
        pick in any::<prop::sample::Index>(),
    ) {
        let rejected = pick.index(ops.len());
        let mutations: Vec<Mutation> = ops.into_iter().map(mutation).collect();
        let mut model = seeded();
        let mut expected = seeded();
        for (i, m) in mutations.iter().enumerate() {
            model.push(m.clone());
            if i != rejected {
                expected.push(m.clone());
            }
        }
        prop_assert!(model.reject(mutations[rejected].id));
        prop_assert_eq!(visible(&model), visible(&expected));
        prop_assert_eq!(model.pending(), mutations.len() - 1);
    }

    #[test]
    fn applying_a_delta_twice_equals_once(rows in prop::collection::vec(any_change(), 1..12)) {
        let changes: Vec<Change> = (11..).zip(rows).map(|(sync_id, row)| Change { sync_id, row }).collect();
        let up_to = changes.last().unwrap().sync_id;
        let mut once = seeded();
        once.apply(&changes, up_to);
        let mut twice = seeded();
        twice.apply(&changes, up_to);
        twice.apply(&changes, up_to);
        prop_assert_eq!(visible(&once), visible(&twice));
        prop_assert_eq!(once.cursor(), twice.cursor());
    }

    #[test]
    fn the_latest_change_wins_however_it_is_batched(
        rows in prop::collection::vec(any_change(), 1..12),
        cuts in prop::collection::vec(any::<prop::sample::Index>(), 0..4),
        replay in any::<prop::sample::Index>(),
    ) {
        let changes: Vec<Change> = (11..).zip(rows).map(|(sync_id, row)| Change { sync_id, row }).collect();
        let mut bounds: Vec<usize> = cuts.iter().map(|c| c.index(changes.len())).collect();
        bounds.extend([0, changes.len()]);
        bounds.sort_unstable();
        bounds.dedup();
        let mut model = seeded();
        for window in bounds.windows(2) {
            let batch = &changes[window[0]..window[1]];
            model.apply(batch, batch.last().unwrap().sync_id);
        }
        let old = &changes[..=replay.index(changes.len())];
        model.apply(old, old.last().unwrap().sync_id);
        for n in 1..=4u8 {
            let latest = changes.iter().rev().find_map(|c| match &c.row {
                Row::Issue(i) if i.id == issue_id(n) => Some(i.clone()),
                _ => None,
            });
            let seeded = (n <= 3).then(|| issue(n, &format!("issue {n}")));
            let expected = latest.or(seeded);
            prop_assert_eq!(model.issue(issue_id(n)), expected.as_ref());
        }
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "budget is for release builds")]
fn local_apply_on_10k_issues_is_under_2_ms() {
    let rows: Vec<Row> = (0..10_000u32)
        .map(|n| {
            let mut row = issue(1, "an issue with a typical title");
            row.id = IssueId::from_uuid(Uuid::from_u128(10_000 + u128::from(n)));
            row.number = n + 1;
            Row::Issue(row)
        })
        .collect();
    let target = IssueId::from_uuid(Uuid::from_u128(15_000));
    let mut model = Model::new(ME, rows, 1);
    let mut worst = std::time::Duration::ZERO;
    for i in 0..100 {
        let op = Op::UpdateIssue {
            id: target,
            patch: IssuePatch {
                title: Some(format!("edit {i}")),
                ..IssuePatch::default()
            },
        };
        let started = Instant::now();
        model.push(mutation(op));
        worst = worst.max(started.elapsed());
    }
    eprintln!("local apply on 10k issues, worst of 100: {worst:?}");
    assert_eq!(model.issue(target).unwrap().title, "edit 99");
    assert!(worst.as_micros() < 2_000, "{worst:?}");
}

#[test]
fn unknown_acks_and_rejects_change_nothing() {
    let mut model = seeded();
    model.push(mutation(rename(1, "mine")));
    let before = visible(&model);
    model.ack(Uuid::now_v7(), 99);
    assert!(!model.reject(Uuid::now_v7()));
    assert_eq!(
        (visible(&model), model.pending(), model.cursor()),
        (before, 1, 10)
    );
}

#[test]
fn a_snapshot_keeps_acked_edits_it_does_not_cover() {
    let mut model = seeded();
    let update = mutation(rename(1, "mine"));
    let id = update.id;
    model.push(update);
    model.ack(id, 31);
    model.replace(vec![Row::Issue(issue(1, "older"))], 30);
    assert_eq!(model.pending(), 1);
    assert_eq!(model.issue(issue_id(1)).unwrap().title, "mine");
}

fn view_id(n: u8) -> ViewId {
    ViewId::from_uuid(Uuid::from_u128(5_000 + u128::from(n)))
}

fn save_view(n: u8, name: &str) -> Op {
    Op::SaveView {
        id: view_id(n),
        project: PROJECT,
        name: name.into(),
        filter: Filter {
            priorities: vec![Priority::High],
            ..Filter::default()
        },
        grouping: Grouping::Priority,
        order: Order::Newest,
        layout: Layout::List,
    }
}

fn view_row(n: u8, name: &str) -> ViewRow {
    ViewRow {
        id: view_id(n),
        project: PROJECT,
        owner: ME,
        name: name.into(),
        filter: Filter {
            priorities: vec![Priority::High],
            ..Filter::default()
        },
        grouping: Grouping::Priority,
        order: Order::Newest,
        layout: Layout::List,
        archived: false,
    }
}

#[test]
fn a_saved_view_shows_at_once_and_settles_on_its_change() {
    let mut model = seeded();
    let save = mutation(save_view(1, "Hot"));
    model.push(save.clone());
    assert_eq!(model.view(view_id(1)), Some(&view_row(1, "Hot")));
    model.ack(save.id, 11);
    model.apply(
        &[Change {
            sync_id: 11,
            row: Row::View(view_row(1, "Hot")),
        }],
        11,
    );
    assert_eq!(model.pending(), 0);
    assert_eq!(model.views().count(), 1);
}

#[test]
fn a_view_is_replaced_whole_and_archived_in_place() {
    let mut model = Model::new(ME, vec![Row::View(view_row(1, "Old"))], 10);
    model.push(mutation(save_view(1, "New")));
    assert_eq!(model.view(view_id(1)).map(|v| v.name.as_str()), Some("New"));
    let archive = mutation(Op::ArchiveView {
        id: view_id(1),
        archived: true,
    });
    model.push(archive.clone());
    assert_eq!(model.view(view_id(1)).map(|v| v.archived), Some(true));
    assert_eq!(
        model.view(view_id(1)).map(|v| v.name.as_str()),
        Some("New"),
        "archiving keeps the rest of the view"
    );
    assert!(model.reject(archive.id));
    assert_eq!(model.view(view_id(1)).map(|v| v.archived), Some(false));
}

#[test]
fn archiving_an_unknown_view_shows_nothing() {
    let mut model = seeded();
    model.push(mutation(Op::ArchiveView {
        id: view_id(9),
        archived: true,
    }));
    assert_eq!(model.views().count(), 0);
}

proptest! {
    /// Undo is the inverse op: applying it puts back everything the op changed.
    #[test]
    fn an_inverse_puts_everything_back(
        setup in proptest::collection::vec(any_op(), 0..4),
        op in any_op(),
    ) {
        let mut model = seeded();
        for setup in setup {
            model.push(mutation(setup));
        }
        let before = visible(&model);
        let undo = model.inverse(&op);
        model.push(mutation(op.clone()));
        // A save of a view that is not here yet creates it.
        let creates = matches!(
            op,
            Op::CreateIssue { .. }
                | Op::CreateProject { .. }
                | Op::SaveView { .. }
                | Op::InviteMember { .. }
        );
        if let Some(undo) = undo {
            model.push(mutation(undo));
            prop_assert_eq!(visible(&model), before);
        } else {
            // Only creates, and edits of things that do not exist, have no inverse.
            prop_assert!(creates || visible(&model) == before, "{op:?}");
        }
    }
}

#[test]
fn every_edit_of_a_live_row_has_an_inverse() {
    let mut model = seeded();
    model.push(mutation(save_view(1, "Hot")));
    for op in [
        rename(1, "x"),
        Op::MoveIssue {
            id: issue_id(2),
            state: state_id(2),
            sort_key: key(9),
        },
        Op::UpdateIssue {
            id: issue_id(3),
            patch: IssuePatch {
                assignee: Some(Assignee::User(ME)),
                priority: Some(Priority::Urgent),
                ..IssuePatch::default()
            },
        },
        save_view(1, "Renamed"),
        Op::ArchiveView {
            id: view_id(1),
            archived: true,
        },
    ] {
        assert!(model.inverse(&op).is_some(), "{op:?}");
    }
    assert_eq!(model.inverse(&rename(9, "ghost")), None);
}

#[test]
fn an_undo_after_someone_else_edits_only_reverts_my_field() {
    let mut model = seeded();
    let op = Op::UpdateIssue {
        id: issue_id(1),
        patch: IssuePatch {
            priority: Some(Priority::Urgent),
            ..IssuePatch::default()
        },
    };
    let undo = model.inverse(&op).unwrap();
    model.push(mutation(op));
    let mut theirs = issue(1, "theirs");
    theirs.priority = Priority::Low;
    model.apply(
        &[Change {
            sync_id: 11,
            row: Row::Issue(theirs),
        }],
        11,
    );
    model.push(mutation(undo));
    let shown = model.issue(issue_id(1)).unwrap();
    assert_eq!(
        (shown.title.as_str(), shown.priority),
        ("theirs", Priority::Medium)
    );
}

fn searchable() -> Model {
    let mut rows = base_rows();
    rows.push(Row::Issue(issue(4, "Fix login redirect")));
    rows.push(Row::Issue(issue(5, "Prefix the cache keys")));
    let mut gone = issue(6, "Fix archived thing");
    gone.archived = true;
    rows.push(Row::Issue(gone));
    rows.push(Row::View(view_row(1, "Hot fixes")));
    Model::new(ME, rows, 10)
}

#[test]
fn an_issue_key_finds_its_issue_first() {
    let model = searchable();
    for query in ["web-2", "WEB-2", " Web-2 "] {
        assert_eq!(
            model.search(query, 5).first(),
            Some(&Hit::Issue(issue_id(2)))
        );
    }
    assert_eq!(model.search("web-99", 5), []);

    let mut rows = base_rows();
    let mut row = issue(7, "Not numbered yet");
    row.number = 0;
    rows.push(Row::Issue(row));
    let pending = Model::new(ME, rows, 10);
    assert_eq!(
        pending.search("web-0", 5),
        [],
        "a pending issue has no key yet"
    );
}

#[test]
fn word_starts_rank_above_matches_inside_words() {
    let model = searchable();
    assert_eq!(
        model.search("fix", 10),
        [
            Hit::View(view_id(1)),
            Hit::Issue(issue_id(4)),
            Hit::Issue(issue_id(5))
        ],
        "archived issues are left out"
    );
    assert_eq!(model.search("fix log", 10), [Hit::Issue(issue_id(4))]);
    assert_eq!(model.search("web", 1), [Hit::Project(PROJECT)]);
    assert_eq!(model.search("   ", 10), []);
    assert_eq!(model.search("issue", 2).len(), 2, "the limit holds");
}

#[test]
fn a_key_and_a_state_name_read_as_a_move() {
    let model = searchable();
    for query in [
        "move web-2 to done",
        "WEB-2 done",
        "web-2 to do",
        "web-2 inprog",
    ] {
        let expected = match query {
            "web-2 to do" => state_id(0),
            "web-2 inprog" => state_id(1),
            _ => state_id(2),
        };
        assert_eq!(
            model.move_intent(query),
            [(issue_id(2), expected)],
            "{query}"
        );
    }
    for query in ["web-2", "web-2 nowhere", "web-99 done", "done"] {
        assert_eq!(model.move_intent(query), [], "{query}");
    }
}

/// "d" may mean Done or Doing: both are offered, in the workflow's order.
#[test]
fn a_move_that_could_mean_two_states_offers_both() {
    let mut rows = base_rows();
    for row in &mut rows {
        if let Row::State(state) = row
            && state.id == state_id(1)
        {
            state.name = "Doing".to_owned();
        }
    }
    let model = Model::new(ME, rows, 10);
    let both = [(issue_id(2), state_id(1)), (issue_id(2), state_id(2))];
    assert_eq!(model.move_intent("web-2 d"), both);
    assert_eq!(model.move_intent("move web-2 to d"), both);
    assert_eq!(model.move_intent("web-2 done"), both[1..]);
}

#[test]
fn views_are_full_at_the_limit_counting_only_my_live_ones() {
    let at = |live: u8, extra: Vec<ViewRow>| {
        let mut rows = base_rows();
        rows.extend((0..live).map(|n| Row::View(view_row(n, "View"))));
        rows.extend(extra.into_iter().map(Row::View));
        Model::new(ME, rows, 10).views_full(PROJECT)
    };
    let mut archived = view_row(200, "Old");
    archived.archived = true;
    let mut theirs = view_row(201, "Theirs");
    theirs.owner = UserId::from_uuid(Uuid::from_u128(9));
    assert!(!at(99, vec![archived, theirs]));
    assert!(at(100, Vec::new()));
}

#[test]
fn people_changes_show_at_once_and_roll_back_on_reject() {
    let mut model = seeded();
    let invite = mutation(Op::InviteMember {
        user: user(4),
        email: "dana@example.com".into(),
        name: "Dana".into(),
        role: WorkspaceRole::Guest,
    });
    let promote = mutation(Op::SetMemberRole {
        user: user(3),
        role: WorkspaceRole::Admin,
    });
    let join = mutation(Op::SetProjectRole {
        project: PROJECT,
        user: user(4),
        role: Some(ProjectRole::Viewer),
    });
    let before = visible(&model);
    for m in [&invite, &promote, &join] {
        model.push(m.clone());
    }
    let dana = model.member(user(4)).unwrap();
    assert!(dana.invited && dana.email == "dana@example.com" && dana.role == WorkspaceRole::Guest);
    assert_eq!(model.member(user(3)).unwrap().role, WorkspaceRole::Admin);
    assert_eq!(
        model.project_role(PROJECT, user(4)),
        Some(ProjectRole::Viewer)
    );
    for m in [&join, &promote, &invite] {
        assert!(model.reject(m.id));
    }
    assert_eq!(visible(&model), before);
}

fn role(n: u8, kind: RoleKind) -> RoleRow {
    RoleRow {
        id: RoleId::from_uuid(Uuid::from_u128(500 + u128::from(n))),
        kind,
        name: format!("{kind:?}"),
        description: String::new(),
        rights: kind.rights(),
    }
}

/// The seed with its five built-in roles, in `RoleKind::BUILT_IN` order.
fn with_roles() -> (Model, Vec<RoleRow>) {
    let roles: Vec<RoleRow> = (0..)
        .zip(RoleKind::BUILT_IN)
        .map(|(n, kind)| role(n, kind))
        .collect();
    let mut rows = base_rows();
    rows.extend(roles.iter().cloned().map(Row::Role));
    (Model::new(ME, rows, 10), roles)
}

#[test]
fn a_copied_role_is_given_at_once_and_a_refusal_takes_it_all_back() {
    let (mut model, roles) = with_roles();
    let before = visible(&model);
    let id = RoleId::from_uuid(Uuid::now_v7());
    // Copied from Member, with one level more.
    let rights = roles[3].rights.with(Permission::SeeTime, Level::All);
    let save = mutation(Op::SaveRole {
        id,
        copy_of: Some(roles[3].id),
        name: " Producer ".into(),
        description: String::new(),
        rights,
        known: Some(Permission::COUNT),
    });
    let give = Op::AssignRole {
        user: user(3),
        role: id,
    };
    model.push(save.clone());
    // Undo needs a role to go back to, which the built-in kind gives.
    let undo = model.inverse(&give);
    let give = mutation(give);
    model.push(give.clone());

    let made = model.role(id).unwrap();
    assert_eq!(
        (made.name.as_str(), made.kind),
        ("Producer", RoleKind::Custom)
    );
    let person = model.member(user(3)).unwrap();
    assert_eq!(person.role_id, Some(id));
    assert_eq!(
        person.role,
        WorkspaceRole::Member,
        "older apps know the base role"
    );
    assert_eq!(model.role_of(person).unwrap().rights, rights);
    assert_eq!(
        undo,
        Some(Op::AssignRole {
            user: user(3),
            role: roles[3].id
        })
    );

    assert!(model.reject(give.id));
    assert!(model.reject(save.id));
    assert_eq!(visible(&model), before);
}

#[test]
fn a_role_copied_from_guest_stays_a_guest_role() {
    let (mut model, roles) = with_roles();
    let id = RoleId::from_uuid(Uuid::now_v7());
    model.push(mutation(Op::SaveRole {
        id,
        copy_of: Some(roles[4].id),
        name: "Client".into(),
        description: String::new(),
        rights: roles[4].rights,
        known: Some(Permission::COUNT),
    }));
    model.push(mutation(Op::AssignRole {
        user: user(3),
        role: id,
    }));
    assert_eq!(model.role(id).unwrap().kind, RoleKind::CustomGuest);
    assert_eq!(model.member(user(3)).unwrap().role, WorkspaceRole::Guest);
}

#[test]
fn a_role_saved_by_an_older_app_keeps_what_that_did_not_know() {
    let (mut model, roles) = with_roles();
    let id = RoleId::from_uuid(Uuid::now_v7());
    // Copied from Team lead, who may tell everyone.
    let from = &roles[2];
    assert_eq!(from.rights.level(Permission::TellEveryone), Level::All);
    let save = |rights, known| Op::SaveRole {
        id,
        copy_of: Some(from.id),
        name: "Producer".into(),
        description: String::new(),
        rights,
        known,
    };
    let without = from.rights.with(Permission::TellEveryone, Level::No);
    let level = |model: &Model| {
        let role = model.role(id).unwrap();
        role.rights.level(Permission::TellEveryone)
    };
    model.push(mutation(save(without, None)));
    assert_eq!(level(&model), Level::All, "it did not mean to take it");
    let now = save(without, Some(Permission::COUNT));
    let undo = model.inverse(&now).unwrap();
    model.push(mutation(now));
    assert_eq!(level(&model), Level::No);
    model.push(mutation(save(from.rights, None)));
    assert_eq!(level(&model), Level::No, "nor to give it");
    model.push(mutation(undo));
    assert_eq!(level(&model), Level::All);
}

#[test]
fn an_invitation_waits_can_be_cancelled_and_comes_back_with_undo() {
    let (mut model, roles) = with_roles();
    let id = InvitationId::from_uuid(Uuid::now_v7());
    let invite = Op::Invite {
        id,
        email: " Dana@Example.com ".into(),
        role: roles[3].id,
        projects: vec![PROJECT],
    };
    let undo_invite = model.inverse(&invite).unwrap();
    model.push(mutation(invite));
    let people = model.members().count();
    let waiting = model.invitations();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].email, "dana@example.com");
    let days = (waiting[0].expires_ms - crate::now_ms()) / 86_400_000;
    assert!((6..=7).contains(&days), "{days} days left");
    assert_eq!(people, 2, "nobody is a member before they accept");

    let undo_cancel = model.inverse(&undo_invite).unwrap();
    model.push(mutation(undo_invite));
    assert_eq!(model.invitations(), Vec::<&InvitationRow>::new());
    model.push(mutation(undo_cancel));
    assert_eq!(model.invitations().len(), 1);
}

#[test]
fn leaving_a_project_removes_the_role_and_undo_puts_it_back() {
    let mut model = seeded();
    let leave = Op::SetProjectRole {
        project: PROJECT,
        user: ME,
        role: None,
    };
    let undo = model.inverse(&leave).unwrap();
    model.push(mutation(leave));
    assert_eq!(model.project_role(PROJECT, ME), None);
    model.push(mutation(undo));
    assert_eq!(model.project_role(PROJECT, ME), Some(ProjectRole::Lead));
}

#[test]
fn my_actor_in_a_project_decides_what_i_may_edit() {
    let mut rows = base_rows();
    rows.retain(|row| !matches!(row, Row::Member(m) if m.user == ME));
    rows.push(member(1, WorkspaceRole::Guest));
    let model = Model::new(ME, rows, 10);
    let actor = model.actor(Some(PROJECT)).unwrap();
    assert_eq!(actor.kind, domain::RoleKind::Guest);
    assert_eq!(
        actor.project_role,
        Some(ProjectRole::Member),
        "a guest never leads"
    );
    let theirs = Target {
        visibility: Visibility::Public,
        assignee: Some(user(3)),
    };
    let mine = Target {
        assignee: Some(ME),
        ..theirs
    };
    assert!(!can(&actor, Action::EditIssue, &theirs));
    assert!(can(&actor, Action::EditIssue, &mine));
    assert_eq!(Model::new(ME, Vec::new(), 0).actor(Some(PROJECT)), None);
}

#[test]
fn a_lead_made_guest_shows_as_member_until_the_change_is_refused() {
    let mut model = seeded();
    model.push(mutation(Op::SetProjectRole {
        project: PROJECT,
        user: user(3),
        role: Some(ProjectRole::Lead),
    }));
    let demote = mutation(Op::SetMemberRole {
        user: user(3),
        role: WorkspaceRole::Guest,
    });
    model.push(demote.clone());
    assert_eq!(
        model.project_role(PROJECT, user(3)),
        Some(ProjectRole::Member)
    );
    assert!(model.reject(demote.id));
    assert_eq!(
        model.project_role(PROJECT, user(3)),
        Some(ProjectRole::Lead)
    );
}

const OTHER: UserId = UserId::from_uuid(Uuid::from_u128(3));

fn comment_id(n: u8) -> domain::CommentId {
    domain::CommentId::from_uuid(Uuid::from_u128(5_000 + u128::from(n)))
}

fn comment_row(n: u8, issue: u8, created_ms: i64, body: &str) -> protocol::CommentRow {
    protocol::CommentRow {
        id: comment_id(n),
        issue: issue_id(issue),
        project: PROJECT,
        author: OTHER,
        parent: None,
        body_md: body.into(),
        created_ms,
        edited: false,
        archived: false,
    }
}

fn reaction_row(comment: u8, user: UserId, on: bool) -> protocol::ReactionRow {
    protocol::ReactionRow {
        comment: comment_id(comment),
        issue: issue_id(1),
        project: PROJECT,
        user,
        reaction: domain::Reaction::Party,
        on,
    }
}

fn bodies(model: &Model, issue: u8) -> Vec<String> {
    model
        .comments(issue_id(issue))
        .iter()
        .map(|c| c.body_md.clone())
        .collect()
}

fn page(comments: Vec<protocol::CommentRow>) -> super::Page {
    super::Page {
        comments,
        complete: true,
        ..super::Page::default()
    }
}

fn opened(comments: Vec<protocol::CommentRow>) -> Model {
    let mut model = seeded();
    model.load_history(issue_id(1), page(comments));
    model
}

#[test]
fn an_optimistic_comment_shows_at_once_and_a_refusal_takes_it_back() {
    let mut model = opened(Vec::new());
    let write = mutation(Op::CreateComment {
        id: comment_id(1),
        issue: issue_id(1),
        parent: None,
        body_md: "  On it \n".into(),
    });
    let id = write.id;
    model.push(write);
    let shown = model.comments(issue_id(1));
    assert_eq!(shown.len(), 1);
    assert_eq!(
        (shown[0].author, shown[0].body_md.as_str(), shown[0].project),
        (ME, "On it", PROJECT)
    );
    assert!(model.reject(id));
    assert_eq!(model.comments(issue_id(1)).len(), 0);
}

#[test]
fn threads_follow_live_changes_only_once_opened() {
    let mut model = opened(vec![comment_row(1, 1, 20, "second")]);
    let changes = [
        Change {
            sync_id: 11,
            row: Row::Comment(comment_row(2, 1, 10, "first")),
        },
        Change {
            sync_id: 12,
            row: Row::Comment(comment_row(3, 2, 10, "elsewhere")),
        },
    ];
    model.apply(&changes, 12);
    assert_eq!(bodies(&model, 1), ["first", "second"], "oldest first");
    assert!(bodies(&model, 2).is_empty(), "issue 2 was never opened");
    assert!(model.history(issue_id(2)).is_none());
    assert_eq!(model.cursor(), 12);

    let edited = protocol::CommentRow {
        edited: true,
        ..comment_row(1, 1, 20, "second, edited")
    };
    model.apply(
        &[Change {
            sync_id: 13,
            row: Row::Comment(edited),
        }],
        13,
    );
    assert_eq!(bodies(&model, 1), ["first", "second, edited"]);
}

#[test]
fn reactions_count_per_person_and_undo_toggles_them_back() {
    let mut model = opened(vec![comment_row(1, 1, 1, "Shipped")]);
    model.apply(
        &[Change {
            sync_id: 11,
            row: Row::Reaction(reaction_row(1, OTHER, true)),
        }],
        11,
    );
    let react = Op::React {
        comment: comment_id(1),
        reaction: domain::Reaction::Party,
        on: true,
    };
    let undo = model.inverse(&react);
    model.push(mutation(react));
    assert_eq!(
        model.reactions(comment_id(1)),
        [(domain::Reaction::Party, 2, true)]
    );
    assert_eq!(
        undo,
        Some(Op::React {
            comment: comment_id(1),
            reaction: domain::Reaction::Party,
            on: false,
        })
    );
    model.push(mutation(undo.unwrap()));
    assert_eq!(
        model.reactions(comment_id(1)),
        [(domain::Reaction::Party, 1, false)]
    );
    model.apply(
        &[Change {
            sync_id: 12,
            row: Row::Reaction(reaction_row(1, OTHER, false)),
        }],
        12,
    );
    assert_eq!(model.reactions(comment_id(1)), []);
}

#[test]
fn edits_and_deletes_undo_to_what_was_shown() {
    let model = opened(vec![comment_row(1, 1, 1, "Typo")]);
    assert_eq!(
        model.inverse(&Op::EditComment {
            id: comment_id(1),
            body_md: "Fixed".into(),
        }),
        Some(Op::EditComment {
            id: comment_id(1),
            body_md: "Typo".into(),
        })
    );
    assert_eq!(
        model.inverse(&Op::ArchiveComment {
            id: comment_id(1),
            archived: true,
        }),
        Some(Op::ArchiveComment {
            id: comment_id(1),
            archived: false,
        })
    );
}

#[test]
fn a_snapshot_forgets_threads_until_they_load_again() {
    let mut model = opened(vec![comment_row(1, 1, 1, "Old")]);
    model.replace(base_rows(), 20);
    assert!(model.history(issue_id(1)).is_none());
    assert_eq!(model.comments(issue_id(1)).len(), 0);
    model.load_history(
        issue_id(1),
        super::Page {
            reactions: vec![reaction_row(1, OTHER, true)],
            complete: false,
            ..page(vec![comment_row(1, 1, 1, "Old")])
        },
    );
    assert_eq!(bodies(&model, 1), ["Old"]);
    assert!(!model.history(issue_id(1)).unwrap().complete);
    assert_eq!(model.reactions(comment_id(1)).len(), 1);
}

#[test]
fn older_comments_go_before_the_newest_without_a_gap() {
    let newest = || super::Page {
        older: Some(comment_id(5)),
        complete: false,
        ..page(vec![
            comment_row(5, 1, 50, "Five"),
            comment_row(6, 1, 60, "Six"),
        ])
    };
    let mut model = seeded();
    model.load_history(issue_id(1), newest());
    let history = model.history(issue_id(1)).unwrap();
    assert!(history.has_older() && history.complete && !history.asked);

    // A change to one still on the server would leave a gap after it; it comes with its page.
    model.apply(
        &[Change {
            sync_id: 30,
            row: Row::Comment(comment_row(2, 1, 20, "Two, edited")),
        }],
        30,
    );
    assert_eq!(bodies(&model, 1), ["Five", "Six"]);

    assert_eq!(model.ask_older(issue_id(1)), Some(comment_id(5)));
    assert_eq!(model.ask_older(issue_id(1)), None, "one at a time");
    let older = || super::Page {
        before: Some(comment_id(5)),
        older: Some(comment_id(3)),
        reactions: vec![reaction_row(4, OTHER, true)],
        ..page(vec![
            comment_row(3, 1, 30, "Three"),
            comment_row(4, 1, 40, "Four"),
        ])
    };
    let first = || super::Page {
        before: Some(comment_id(3)),
        ..page(vec![comment_row(1, 1, 10, "One")])
    };
    model.load_history(issue_id(1), older());
    assert_eq!(bodies(&model, 1), ["Three", "Four", "Five", "Six"]);
    assert_eq!(model.reactions(comment_id(4)).len(), 1);

    // Asked again as the issue changed: only the activity is new, and the older ones stay.
    model.ask_newer(issue_id(1));
    let told = ActivityRow {
        actor: None,
        field: ActivityField::Title,
        old: None,
        new: Some("Sign in".to_owned()),
        at_ms: 70,
    };
    let mut again = newest();
    again.activity = vec![told.clone()];
    model.load_history(issue_id(1), again);
    assert_eq!(bodies(&model, 1), ["Three", "Four", "Five", "Six"]);
    let history = model.history(issue_id(1)).unwrap();
    assert_eq!(history.activity, [told]);
    assert!(history.has_older());

    // The thread loaded anew meanwhile: a page asked for before that is not put in front of it.
    model.load_history(issue_id(1), newest());
    assert_eq!(bodies(&model, 1), ["Five", "Six"]);
    model.load_history(issue_id(1), first());
    assert_eq!(bodies(&model, 1), ["Five", "Six"]);

    model.load_history(issue_id(1), older());
    model.load_history(issue_id(1), first());
    assert_eq!(bodies(&model, 1)[0], "One");
    assert!(!model.history(issue_id(1)).unwrap().has_older());

    // A reaction on a comment not here yet, taken back while the thread was closed.
    model.load_history(issue_id(1), newest());
    let party = Row::Reaction(reaction_row(4, OTHER, true));
    model.apply(
        &[Change {
            sync_id: 31,
            row: party,
        }],
        31,
    );
    model.load_history(
        issue_id(1),
        super::Page {
            reactions: Vec::new(),
            cut: true,
            complete: false,
            ..older()
        },
    );
    assert_eq!(model.reactions(comment_id(4)), []);
    assert!(
        !model.history(issue_id(1)).unwrap().complete,
        "some was cut"
    );
    model.load_history(issue_id(1), first());
    assert_eq!(model.ask_older(issue_id(1)), None);
    model.apply(
        &[Change {
            sync_id: 32,
            row: Row::Comment(comment_row(1, 1, 10, "One, edited")),
        }],
        32,
    );
    assert_eq!(bodies(&model, 1)[0], "One, edited");
}

#[test]
fn opening_a_thread_drops_the_others_and_counts_reactions_per_comment() {
    let mut model = opened(vec![
        comment_row(1, 1, 1, "One"),
        comment_row(2, 1, 2, "Two"),
    ]);
    model.load_history(
        issue_id(1),
        super::Page {
            reactions: vec![reaction_row(1, OTHER, true), reaction_row(1, ME, true)],
            ..page(vec![
                comment_row(1, 1, 1, "One"),
                comment_row(2, 1, 2, "Two"),
            ])
        },
    );
    let counts = model.reactions_on(issue_id(1));
    assert_eq!(
        counts.get(&comment_id(1)),
        Some(&vec![(domain::Reaction::Party, 2, true)])
    );
    assert!(!counts.contains_key(&comment_id(2)));
    assert_eq!(
        model.reactions(comment_id(1)),
        [(domain::Reaction::Party, 2, true)]
    );

    model.watch(Some(issue_id(1)));
    assert_eq!(bodies(&model, 1), ["One", "Two"], "the open thread stays");
    model.watch(Some(issue_id(2)));
    assert!(model.history(issue_id(1)).is_none());
    assert_eq!(model.comments(issue_id(1)).len(), 0);
    assert_eq!(model.reactions(comment_id(1)), []);
    model.watch(None);
    assert!(model.history(issue_id(2)).is_none());
}

fn notification_row(n: u8, issue: u8, created_ms: i64, read: bool) -> protocol::NotificationRow {
    protocol::NotificationRow {
        id: domain::NotificationId::from_uuid(Uuid::from_u128(6_000 + u128::from(n))),
        user: ME,
        kind: protocol::NotificationKind::Mention,
        issue: issue_id(issue),
        project: PROJECT,
        comment: None,
        actor: Some(OTHER),
        created_ms,
        read,
    }
}

#[test]
fn the_inbox_lists_newest_first_and_reads_optimistically() {
    let mut model = seeded();
    model.apply(
        &[
            Change {
                sync_id: 30,
                row: Row::Notification(notification_row(1, 1, 100, false)),
            },
            Change {
                sync_id: 31,
                row: Row::Notification(notification_row(2, 2, 200, false)),
            },
            Change {
                sync_id: 32,
                row: Row::Notification(protocol::NotificationRow {
                    kind: protocol::NotificationKind::Unknown,
                    ..notification_row(3, 1, 300, false)
                }),
            },
            Change {
                sync_id: 33,
                row: Row::Notification(notification_row(4, 99, 400, false)),
            },
        ],
        33,
    );
    let order: Vec<i64> = model.inbox().iter().map(|n| n.created_ms).collect();
    assert_eq!(
        order,
        [200, 100],
        "unknown kinds and unknown issues are left out"
    );
    assert_eq!(model.unread(), 2);

    let first = model.inbox()[0].id;
    let write = mutation(Op::ReadNotifications {
        ids: vec![first],
        read: true,
    });
    let id = write.id;
    model.push(write);
    assert_eq!(model.unread(), 1);
    assert!(model.notification(first).unwrap().read);
    assert!(model.reject(id));
    assert_eq!(model.unread(), 2, "a refusal takes it back");
}

#[test]
fn presence_lists_others_on_an_issue_until_it_is_forgotten() {
    let mut model = seeded();
    let dana = UserId::from_uuid(Uuid::from_u128(4));
    model.see(OTHER, Some(issue_id(1)));
    model.see(dana, Some(issue_id(1)));
    model.see(ME, Some(issue_id(1)));
    let mut expected = vec![OTHER, dana];
    expected.sort_unstable();
    assert_eq!(model.viewers(issue_id(1)), expected, "never me");
    model.see(dana, Some(issue_id(2)));
    assert_eq!(model.viewers(issue_id(1)), [OTHER]);
    model.see(OTHER, None);
    assert_eq!(model.viewers(issue_id(1)), []);
    model.forget_presence(0);
    assert_eq!(model.viewers(issue_id(2)), []);
}

fn label(n: u8, name: &str) -> protocol::LabelRow {
    protocol::LabelRow {
        id: domain::LabelId::from_uuid(Uuid::from_u128(700 + u128::from(n))),
        project: PROJECT,
        name: name.into(),
        color: "#5E6AD2".into(),
        archived: false,
    }
}

#[test]
fn planning_fields_patch_optimistically_and_undo_restores_them() {
    let mut model = seeded();
    let (bug, ui) = (label(1, "bug"), label(2, "UI"));
    model.apply(
        &[
            Change {
                sync_id: 11,
                row: Row::Label(ui.clone()),
            },
            Change {
                sync_id: 12,
                row: Row::Label(bug.clone()),
            },
        ],
        12,
    );
    assert_eq!(
        model
            .labels(PROJECT)
            .iter()
            .map(|l| l.name.as_str())
            .collect::<Vec<_>>(),
        ["bug", "UI"],
        "by name, case aside"
    );
    let due = domain::Day::from_days(20_818);
    let plan = Op::UpdateIssue {
        id: issue_id(1),
        patch: IssuePatch {
            parent: Some(protocol::Set::To(issue_id(2))),
            labels: Some(vec![ui.id, bug.id, ui.id]),
            due: Some(protocol::Set::To(due)),
            estimate: Some(protocol::Set::To(3)),
            ..IssuePatch::default()
        },
    };
    let undo = model.inverse(&plan).unwrap();
    model.push(mutation(plan));
    let shown = model.issue(issue_id(1)).unwrap();
    let mut labels = vec![bug.id, ui.id];
    labels.sort_unstable();
    assert_eq!(
        (
            shown.parent,
            shown.labels.clone(),
            shown.due,
            shown.estimate
        ),
        (Some(issue_id(2)), labels, Some(due), Some(3))
    );
    assert_eq!(
        model
            .sub_issues(issue_id(2))
            .iter()
            .map(|i| i.id)
            .collect::<Vec<_>>(),
        [issue_id(1)]
    );
    model.push(mutation(undo));
    let back = model.issue(issue_id(1)).unwrap();
    assert_eq!(
        (back.parent, back.labels.clone(), back.due, back.estimate),
        (None, vec![], None, None)
    );
}

#[test]
fn a_purge_drops_the_issue_and_what_hangs_off_it() {
    let mut model = seeded();
    let attachment = protocol::AttachmentRow {
        id: domain::AttachmentId::from_uuid(Uuid::from_u128(800)),
        issue: Some(issue_id(1)),
        project: PROJECT,
        name: "a.txt".into(),
        size: 1,
        mime: "text/plain".into(),
        uploader: ME,
        created_ms: 1,
        archived: false,
        folder: None,
    };
    let notification = protocol::NotificationRow {
        id: domain::NotificationId::from_uuid(Uuid::from_u128(900)),
        user: ME,
        kind: protocol::NotificationKind::Mention,
        issue: issue_id(1),
        project: PROJECT,
        comment: None,
        actor: Some(user(2)),
        created_ms: 1,
        read: false,
    };
    model.apply(
        &[
            Change {
                sync_id: 11,
                row: Row::Attachment(attachment),
            },
            Change {
                sync_id: 12,
                row: Row::Notification(notification),
            },
        ],
        12,
    );
    assert_eq!(model.attachments(issue_id(1)).len(), 1);
    // A pending edit on the issue must not bring it back.
    model.push(mutation(rename(1, "still here?")));
    model.apply(
        &[Change {
            sync_id: 13,
            row: Row::Purged(protocol::PurgedRow {
                issue: issue_id(1),
                project: PROJECT,
            }),
        }],
        13,
    );
    assert!(model.issue(issue_id(1)).is_none());
    assert_eq!(
        model.attachments(issue_id(1)),
        Vec::<&protocol::AttachmentRow>::new()
    );
    assert_eq!(model.unread(), 0, "its notification went with it");
    assert!(model.issue(issue_id(2)).is_some(), "others stay");
}

#[test]
fn a_rejected_purge_brings_the_issue_back_with_its_files() {
    let mut model = seeded();
    model.apply(
        &[Change {
            sync_id: 11,
            row: Row::Attachment(protocol::AttachmentRow {
                id: domain::AttachmentId::from_uuid(Uuid::from_u128(800)),
                issue: Some(issue_id(1)),
                project: PROJECT,
                name: "a.txt".into(),
                size: 1,
                mime: "text/plain".into(),
                uploader: ME,
                created_ms: 1,
                archived: false,
                folder: None,
            }),
        }],
        11,
    );
    let purge = mutation(Op::PurgeIssue { id: issue_id(1) });
    let id = purge.id;
    model.push(purge);
    assert!(model.issue(issue_id(1)).is_none(), "gone at once");
    assert!(model.reject(id));
    assert!(model.issue(issue_id(1)).is_some());
    assert_eq!(model.attachments(issue_id(1)).len(), 1, "its files too");
}

#[test]
fn mine_is_my_live_issues_only() {
    let mut rows = base_rows();
    let mut given = |n: u8, assignee: Option<UserId>, archived: bool| {
        rows.push(Row::Issue(IssueRow {
            assignee,
            archived,
            ..issue(n, "x")
        }));
    };
    given(10, Some(ME), false);
    given(11, Some(ME), true);
    given(12, Some(user(9)), false);
    given(13, None, false);
    let model = Model::new(ME, rows, 10);
    let mine: Vec<IssueId> = model.mine().map(|issue| issue.id).collect();
    assert_eq!(mine, [issue_id(10)]);
}

#[test]
fn a_cycle_shows_at_once_and_every_cycle_write_undoes() {
    let mut model = seeded();
    let cycle = domain::CycleId::from_uuid(Uuid::from_u128(500));
    let create = Op::CreateCycle {
        id: cycle,
        project: PROJECT,
        starts: domain::Day::from_days(20_800),
        ends: domain::Day::from_days(20_813),
    };
    assert_eq!(
        model.inverse(&create),
        Some(Op::ArchiveCycle {
            id: cycle,
            archived: true
        })
    );
    model.push(mutation(create));
    let shown: Vec<_> = model
        .cycles(PROJECT)
        .iter()
        .map(|c| (c.id, c.number))
        .collect();
    assert_eq!(shown, [(cycle, 0)], "numbered once the server answers");

    let join = Op::UpdateIssue {
        id: issue_id(1),
        patch: IssuePatch {
            cycle: Some(Set::To(cycle)),
            ..IssuePatch::default()
        },
    };
    let undo = model.inverse(&join).unwrap();
    assert_eq!(
        undo,
        Op::UpdateIssue {
            id: issue_id(1),
            patch: IssuePatch {
                cycle: Some(Set::Clear),
                ..IssuePatch::default()
            },
        }
    );
    model.push(mutation(join));
    assert_eq!(model.issue(issue_id(1)).unwrap().cycle, Some(cycle));
    model.push(mutation(undo));
    assert_eq!(model.issue(issue_id(1)).unwrap().cycle, None);

    let archive = Op::ArchiveCycle {
        id: cycle,
        archived: true,
    };
    assert_eq!(
        model.inverse(&archive),
        Some(Op::ArchiveCycle {
            id: cycle,
            archived: false
        })
    );
    model.push(mutation(archive));
    assert!(
        model.cycles(PROJECT).is_empty(),
        "archived cycles are not offered"
    );
    assert!(model.cycle(cycle).is_some(), "still known by id");
}

#[test]
fn the_time_zone_shows_at_once_and_undo_puts_the_old_one_back() {
    let zone = |name: &str| {
        Row::TimeZone(protocol::TimeZoneRow {
            name: name.to_owned(),
        })
    };
    assert_eq!(Model::new(user(1), Vec::new(), 0).time_zone(), "UTC");
    let mut model = Model::new(user(1), vec![zone("Europe/Paris")], 10);
    assert_eq!(model.time_zone(), "Europe/Paris");
    let set = Op::SetTimeZone {
        name: "Asia/Karachi".into(),
    };
    assert_eq!(
        model.inverse(&set),
        Some(Op::SetTimeZone {
            name: "Europe/Paris".into()
        })
    );
    let pushed = mutation(set);
    let refused = pushed.id;
    model.push(pushed);
    assert_eq!(model.time_zone(), "Asia/Karachi");
    assert!(model.reject(refused));
    assert_eq!(model.time_zone(), "Europe/Paris");
}

#[test]
fn a_milestone_takes_a_target_at_once_and_undo_clears_it() {
    let mut model = seeded();
    let id = MilestoneId::from_uuid(Uuid::from_u128(70));
    model.push(mutation(Op::CreateMilestone {
        id,
        project: PROJECT,
        name: "Foundations".into(),
        target: None,
        sort_key: key(1),
        description: String::new(),
        kind: domain::MilestoneKind::Goal,
    }));
    let beta = Day::from_ymd(2026, 12, 18).unwrap();
    let op = Op::SetMilestoneTarget {
        id,
        target: Some(beta),
    };
    let undo = model.inverse(&op).unwrap();
    model.push(mutation(op));
    assert_eq!(model.milestone(id).unwrap().target, Some(beta));
    assert_eq!(undo, Op::SetMilestoneTarget { id, target: None });
    model.push(mutation(undo));
    assert_eq!(model.milestone(id).unwrap().target, None);
}

#[test]
fn a_deleted_comments_mention_leaves_the_inbox_even_with_its_task_closed() {
    let mut model = seeded();
    let mention = |n| {
        Row::Notification(protocol::NotificationRow {
            comment: Some(comment_id(n)),
            ..notification_row(n, 1, i64::from(n), false)
        })
    };
    let deleted = Row::Comment(protocol::CommentRow {
        archived: true,
        ..comment_row(1, 1, 1, "")
    });
    let rows = [mention(1), mention(2), deleted, mention(1)];
    let changes: Vec<Change> = rows
        .into_iter()
        .zip(30..)
        .map(|(row, sync_id)| Change { sync_id, row })
        .collect();
    let on = |model: &Model| -> Vec<_> { model.inbox().iter().map(|n| n.comment).collect() };
    model.apply(&changes[..3], 32);
    assert_eq!(on(&model), [Some(comment_id(2))]);
    assert_eq!(model.unread(), 1);
    // Undoing the delete sends the mention again.
    model.apply(&changes[3..], 33);
    assert_eq!(on(&model), [Some(comment_id(2)), Some(comment_id(1))]);
}

fn week_of(model: &Model, day: domain::Day) -> Option<domain::Approval> {
    model
        .week_approval(ME, domain::week_start(day))
        .map(|week| week.status)
}

#[test]
fn a_waiting_week_is_withdrawn_at_once_and_its_undo_sends_it_again() {
    use domain::Approval;
    let mut model = seeded();
    let day = domain::Day::from_days(20_799);
    let withdraw = Op::WithdrawWeek { week_start: day };
    model.push(mutation(withdraw.clone()));
    assert_eq!(
        week_of(&model, day),
        None,
        "never sent: nothing to take back"
    );

    model.push(mutation(Op::SubmitWeek {
        week_start: day,
        note: "All of it".into(),
    }));
    assert!(model.week_locked(day));
    assert!(!model.week_locked(day.plus(7)), "the next week is open");
    let undo = model.inverse(&withdraw).unwrap();
    model.push(mutation(withdraw.clone()));
    assert_eq!(week_of(&model, day), Some(Approval::Withdrawn));
    assert!(!model.week_locked(day));

    assert!(matches!(&undo, Op::SubmitWeek { note, .. } if note == "All of it"));
    model.push(mutation(undo));
    assert_eq!(week_of(&model, day), Some(Approval::Submitted));

    // Decided meanwhile: it stays as decided.
    let mut decided = Model::new(ME, base_rows(), 10);
    let approved = Change {
        sync_id: 11,
        row: Row::WeekApproval(protocol::WeekApprovalRow {
            user: ME,
            week_start: domain::week_start(day),
            status: Approval::Approved,
            note: String::new(),
            decided_by: Some(user(3)),
            minutes: None,
        }),
    };
    decided.apply(&[approved], 11);
    decided.push(mutation(withdraw));
    assert_eq!(week_of(&decided, day), Some(Approval::Approved));
}

#[test]
fn an_entrys_billable_flag_changes_and_comes_back() {
    let mut model = seeded();
    let id = domain::TimeEntryId::from_uuid(Uuid::from_u128(7_000));
    model.push(mutation(Op::LogTime {
        id,
        issue: issue_id(1),
        day: domain::Day::from_days(20_799),
        minutes: 60,
        note: String::new(),
        billable: true,
        started_ms: None,
    }));
    let op = Op::UpdateTimeEntry {
        id,
        billable: Some(false),
        minutes: None,
        archived: None,
        note: None,
        day: None,
        started_ms: None,
    };
    let undo = model.inverse(&op).unwrap();
    model.push(mutation(op));
    let shown = |model: &Model| model.time_entry(id).map(|e| (e.billable, e.minutes));
    assert_eq!(shown(&model), Some((false, 60)));
    model.push(mutation(undo));
    assert_eq!(shown(&model), Some((true, 60)));
}

fn sprint_id(n: u128) -> domain::CycleId {
    domain::CycleId::from_uuid(Uuid::from_u128(500 + n))
}

fn sprint(n: u128, starts: i32, ends: i32) -> protocol::CycleRow {
    protocol::CycleRow {
        id: sprint_id(n),
        project: PROJECT,
        number: u32::try_from(n).unwrap(),
        starts: domain::Day::from_days(starts),
        ends: domain::Day::from_days(ends),
        archived: false,
        name: String::new(),
        goal: String::new(),
        completed: None,
    }
}

/// Issues 1 and 2 open and 3 done, all in sprint 1; sprint 2 is empty.
fn in_sprints() -> Model {
    let mut rows = base_rows();
    for row in &mut rows {
        if let Row::Issue(issue) = row {
            issue.cycle = Some(sprint_id(1));
            if issue.number == 3 {
                issue.state = state_id(2);
            }
        }
    }
    rows.push(Row::Cycle(sprint(1, 20_000, 20_013)));
    rows.push(Row::Cycle(sprint(2, 20_014, 20_027)));
    Model::new(ME, rows, 10)
}

fn sprints_of(model: &Model) -> [Option<domain::CycleId>; 3] {
    [1, 2, 3].map(|n| model.issue(issue_id(n)).unwrap().cycle)
}

fn complete(to: Option<domain::CycleId>) -> Op {
    Op::CompleteCycle {
        id: sprint_id(1),
        to,
        undo: None,
    }
}

#[test]
fn a_changed_sprint_shows_at_once_and_undo_puts_back_only_what_changed() {
    let mut model = in_sprints();
    let change = Op::UpdateCycle {
        id: sprint_id(1),
        patch: protocol::CyclePatch {
            name: Some(" Beta push ".into()),
            ends: Some(domain::Day::from_days(20_010)),
            ..protocol::CyclePatch::default()
        },
    };
    let undo = model.inverse(&change).unwrap();
    model.push(mutation(change));
    let shown = model.cycle(sprint_id(1)).unwrap();
    assert_eq!(shown.name, "Beta push");
    assert_eq!(shown.ends, domain::Day::from_days(20_010));
    model.push(mutation(Op::UpdateCycle {
        id: sprint_id(1),
        patch: protocol::CyclePatch {
            goal: Some("Ship it".into()),
            ..protocol::CyclePatch::default()
        },
    }));
    model.push(mutation(undo));
    let expected = protocol::CycleRow {
        goal: "Ship it".into(),
        ..sprint(1, 20_000, 20_013)
    };
    assert_eq!(model.cycle(sprint_id(1)), Some(&expected));
}

#[test]
fn completing_a_sprint_moves_its_open_issues_and_undo_brings_back_those_still_there() {
    let (one, two) = (Some(sprint_id(1)), Some(sprint_id(2)));
    let mut model = in_sprints();
    let mut open = model.unfinished_in(sprint_id(1));
    open.sort();
    assert_eq!(open, [issue_id(1), issue_id(2)]);
    let undo = model.inverse(&complete(two)).unwrap();
    assert!(
        matches!(&undo, Op::CompleteCycle { undo: Some(back), .. } if back.len() == 2),
        "{undo:?}"
    );
    model.push(mutation(complete(two)));
    assert_eq!(sprints_of(&model), [two, two, one]);
    assert!(model.cycle(sprint_id(1)).unwrap().completed.is_some());
    assert!(model.inverse(&undo).is_none(), "an Undo has none");

    // Somebody takes issue 2 out of the sprint it went to: Undo leaves it there.
    model.push(mutation(Op::UpdateIssue {
        id: issue_id(2),
        patch: IssuePatch {
            cycle: Some(protocol::Set::Clear),
            ..IssuePatch::default()
        },
    }));
    model.push(mutation(undo));
    assert_eq!(sprints_of(&model), [one, None, one]);
    assert_eq!(model.cycle(sprint_id(1)).unwrap().completed, None);
}

#[test]
fn a_refused_completion_puts_every_issue_back() {
    let mut model = in_sprints();
    let before = visible(&model);
    let write = mutation(complete(None));
    model.push(write.clone());
    assert_eq!(sprints_of(&model), [None, None, Some(sprint_id(1))]);
    assert!(model.reject(write.id));
    assert_eq!(visible(&model), before);
    assert_eq!(model.cycle(sprint_id(1)).unwrap().completed, None);
}

#[test]
fn news_about_an_issue_does_not_undo_a_completion_on_its_way() {
    let mut model = in_sprints();
    let write = mutation(complete(None));
    model.push(write.clone());
    let edited = |cycle| {
        Row::Issue(IssueRow {
            cycle,
            ..issue(1, "renamed")
        })
    };
    let row = edited(Some(sprint_id(1)));
    model.apply(&[Change { sync_id: 11, row }], 11);
    let shown = model.issue(issue_id(1)).unwrap();
    assert_eq!((shown.title.as_str(), shown.cycle), ("renamed", None));

    model.ack(write.id, 14);
    let done = protocol::CycleRow {
        completed: Some(domain::Day::from_days(20_005)),
        ..sprint(1, 20_000, 20_013)
    };
    let changes = [
        Change {
            sync_id: 12,
            row: Row::Cycle(done.clone()),
        },
        Change {
            sync_id: 13,
            row: edited(None),
        },
        Change {
            sync_id: 14,
            row: Row::Issue(issue(2, "issue 2")),
        },
    ];
    model.apply(&changes, 14);
    assert_eq!(model.pending(), 0);
    assert_eq!(sprints_of(&model), [None, None, Some(sprint_id(1))]);
    assert_eq!(model.cycle(sprint_id(1)), Some(&done));
}

#[test]
fn a_completed_sprint_leaves_its_last_days_free() {
    let days = |starts, ends| (domain::Day::from_days(starts), domain::Day::from_days(ends));
    let mut model = in_sprints();
    let clash =
        |model: &Model, except, days| model.cycle_on(PROJECT, except, days).map(|c| c.number);
    assert_eq!(clash(&model, None, days(20_005, 20_020)), Some(1));
    assert_eq!(
        clash(&model, Some(sprint_id(1)), days(20_005, 20_013)),
        None
    );
    let done = protocol::CycleRow {
        completed: Some(domain::Day::from_days(20_005)),
        ..sprint(1, 20_000, 20_013)
    };
    let row = Row::Cycle(done);
    model.apply(&[Change { sync_id: 11, row }], 11);
    assert_eq!(clash(&model, None, days(20_005, 20_013)), None);
    assert_eq!(clash(&model, None, days(20_004, 20_013)), Some(1));
}

#[test]
fn a_changed_project_shows_at_once_and_undo_restores_only_those_fields() {
    let mut model = seeded();
    let was = model.project(PROJECT).unwrap().clone();
    let op = Op::UpdateProject {
        id: PROJECT,
        patch: ProjectPatch {
            name: Some(" Shop ".into()),
            color: None,
            lead: Some(Assignee::Nobody),
            health: Some(Set::To(domain::Health::AtRisk)),
            linked_moves: None,
        },
    };
    let undo = model.inverse(&op).unwrap();
    assert_eq!(
        undo,
        Op::UpdateProject {
            id: PROJECT,
            patch: ProjectPatch {
                name: Some("Web".into()),
                color: None,
                lead: Some(Assignee::User(ME)),
                health: Some(Set::Clear),
                linked_moves: None,
            },
        }
    );
    let write = mutation(op);
    let id = write.id;
    model.push(write);
    let now = model.project(PROJECT).unwrap();
    assert_eq!(
        (now.name.as_str(), now.lead, now.health),
        ("Shop", None, Some(domain::Health::AtRisk))
    );
    assert_eq!(now.color, was.color);
    assert!(model.reject(id));
    assert_eq!(model.project(PROJECT), Some(&was), "a refusal restores it");
    model.push(mutation(undo));
    assert_eq!(model.project(PROJECT), Some(&was));
}

#[test]
fn an_archived_projects_work_leaves_my_lists_and_comes_back() {
    let mut rows = base_rows();
    rows.push(Row::Issue(IssueRow {
        assignee: Some(ME),
        ..issue(10, "x")
    }));
    rows.push(Row::Notification(notification_row(1, 1, 100, false)));
    let mut model = Model::new(ME, rows, 10);
    assert_eq!((model.mine().count(), model.unread()), (1, 1));
    let op = Op::ArchiveProject {
        id: PROJECT,
        archived: true,
    };
    let undo = model.inverse(&op).unwrap();
    model.push(mutation(op));
    assert!(!model.is_open(PROJECT));
    assert_eq!((model.mine().count(), model.unread()), (0, 0));
    assert!(model.issue(issue_id(10)).is_some(), "nothing is deleted");
    model.push(mutation(undo));
    assert!(model.is_open(PROJECT));
    assert_eq!((model.mine().count(), model.unread()), (1, 1));
}

#[test]
fn a_move_shows_what_follows_at_once_and_undoes_as_one_step() {
    use domain::{Day, Link, LinkRule, PlanItem, Span};
    let day = |day| Day::from_ymd(2026, 12, day).unwrap();
    let mut rows = vec![Row::Project(ProjectRow {
        id: PROJECT,
        key: "WEB".into(),
        name: "Web".into(),
        color: "#5E6AD2".into(),
        lead: Some(ME),
        visibility: Visibility::Public,
        archived: false,
        start: None,
        target: None,
        health: None,
        linked_moves: domain::LinkedMoves::IfNeeded,
    })];
    for (n, start, due) in [(1, 14, 16), (2, 17, 18), (3, 21, 22)] {
        rows.push(Row::Issue(IssueRow {
            start: Some(day(start)),
            due: Some(day(due)),
            ..issue(n, "Task")
        }));
    }
    let mut model = Model::new(ME, rows, 1);
    let task = |n| PlanItem::Issue(issue_id(n));
    let dates = |model: &Model| {
        [1, 2, 3].map(|n| {
            let issue = model.issue(issue_id(n)).unwrap();
            (issue.start.unwrap(), issue.due.unwrap())
        })
    };
    let run = |model: &mut Model, op: Op| {
        let undo = model.inverse(&op).unwrap();
        model.push(Mutation {
            id: Uuid::now_v7(),
            op,
        });
        undo
    };
    let link = |before, after| Op::LinkTasks {
        link: Link {
            before: task(before),
            after: task(after),
            rule: LinkRule::FinishStart,
            gap: 0,
        },
        skip_days_off: true,
    };
    run(&mut model, link(1, 2));
    run(&mut model, link(2, 3));
    let before = dates(&model);
    let moved = Op::Reschedule {
        item: task(1),
        to: Span {
            start: day(16),
            end: day(18),
        },
        skip_days_off: true,
    };
    let undo = run(&mut model, moved.clone());
    let after = [(day(16), day(18)), (day(21), day(22)), (day(23), day(24))];
    assert_eq!(dates(&model), after);
    let redo = run(&mut model, undo);
    assert_eq!(dates(&model), before);
    run(&mut model, redo);
    assert_eq!(dates(&model), after);
    // A loop changes nothing here either, and has no undo.
    let looped = link(3, 1);
    assert_eq!(model.inverse(&looped), None);
    model.push(Mutation {
        id: Uuid::now_v7(),
        op: looped,
    });
    assert_eq!(dates(&model), after);
    assert_eq!(model.schedule(PROJECT, true).links.len(), 2);
}

#[test]
fn a_refused_move_puts_every_task_back() {
    use domain::{Day, Link, LinkRule, PlanItem, Span};
    let day = Day::from_ymd(2026, 12, 14).unwrap();
    let dated = |n| {
        Row::Issue(IssueRow {
            start: Some(day),
            due: Some(day),
            ..issue(n, "Task")
        })
    };
    let link = Row::plan_link(
        PROJECT,
        protocol::LinkState {
            link: Link {
                before: PlanItem::Issue(issue_id(1)),
                after: PlanItem::Issue(issue_id(2)),
                rule: LinkRule::FinishStart,
                gap: 0,
            },
            removed: false,
        },
    );
    let mut model = Model::new(ME, vec![dated(1), dated(2), link], 1);
    let id = Uuid::now_v7();
    model.push(Mutation {
        id,
        op: Op::Reschedule {
            item: PlanItem::Issue(issue_id(1)),
            to: Span {
                start: day,
                end: day.plus(1),
            },
            skip_days_off: true,
        },
    });
    assert_eq!(model.issue(issue_id(2)).unwrap().start, Some(day.plus(2)));
    assert!(model.reject(id));
    assert_eq!(model.issue(issue_id(2)).unwrap().start, Some(day));
}

#[test]
fn the_workspace_and_profiles_change_at_once_and_undo() {
    use protocol::{Provider, WorkspaceRow};
    assert_eq!(seeded().workspace(), None, "an older server");
    let workspace = Row::Workspace(WorkspaceRow {
        name: "Acme".into(),
        idle_days: None,
        providers: vec![Provider::Google, Provider::GitHub],
        email_domains: Vec::new(),
        session_days: None,
        second_step: false,
        picture: None,
        emoji: Vec::new(),
        look: None,
    });
    let mut rows = base_rows();
    rows.push(workspace);
    let mut model = Model::new(ME, rows, 10);
    let before = (
        model.workspace().unwrap().clone(),
        model.member(ME).unwrap().clone(),
    );
    let ops = [
        Op::RenameWorkspace {
            name: " Beta ".into(),
        },
        Op::SetSecurity {
            idle_days: Some(7),
            providers: vec![Provider::Google],
        },
        Op::SetProfile {
            name: " Me ".into(),
            title: " Lead ".into(),
            starts: Some(540),
            ends: Some(1020),
        },
        Op::SetWeekHours {
            user: ME,
            minutes: 1200,
        },
    ];
    let undo: Vec<Op> = (ops.iter())
        .map(|op| {
            let undo = model.inverse(op).unwrap();
            model.push(mutation(op.clone()));
            undo
        })
        .collect();
    let row = model.workspace().unwrap();
    assert_eq!((row.name.as_str(), row.idle_days), ("Beta", Some(7)));
    assert_eq!(row.providers, [Provider::Google]);
    let me = model.member(ME).unwrap();
    assert_eq!((me.name.as_str(), me.title.as_str()), ("Me", "Lead"));
    assert_eq!((me.starts, me.week_minutes), (Some(540), 1200));
    for op in undo.into_iter().rev() {
        model.push(mutation(op));
    }
    assert_eq!(model.workspace().unwrap(), &before.0);
    assert_eq!(model.member(ME).unwrap(), &before.1);
}

fn dates(start: Option<Set<Day>>, due: Option<Set<Day>>) -> Op {
    Op::UpdateIssue {
        id: issue_id(1),
        patch: IssuePatch {
            start,
            due,
            ..IssuePatch::default()
        },
    }
}

/// Writes `op` as the engine does, and gives back the undo and the dates now.
fn write_dates(model: &mut Model, op: Op, today: Day) -> (Op, (Option<Day>, Option<Day>)) {
    let undo = model.inverse(&op).unwrap();
    let op = model.dated(op, today);
    model.push(mutation(op));
    let shown = model.issue(issue_id(1)).unwrap();
    (undo, (shown.start, shown.due))
}

#[test]
fn a_task_given_a_due_date_runs_from_today_to_it() {
    let mut model = seeded();
    let day = |n| Day::from_days(20_000 + n);
    let today = day(0);
    let (undo, now) = write_dates(&mut model, dates(None, Some(Set::To(day(7)))), today);
    assert_eq!(now, (Some(today), Some(day(7))));
    let plan = model.schedule(PROJECT, false);
    let bar = plan.task(PlanItem::Issue(issue_id(1))).unwrap().span;
    assert_eq!(bar.days(), 8, "the timeline draws every day of it");

    // Later days keep the start, earlier ones never pass it, and a cleared date stays cleared.
    let later = dates(None, Some(Set::To(day(9))));
    assert_eq!(
        write_dates(&mut model, later, day(3)).1,
        (Some(today), Some(day(9)))
    );
    let start = dates(Some(Set::To(day(12))), None);
    assert_eq!(
        write_dates(&mut model, start, today).1,
        (Some(day(12)), Some(day(12)))
    );
    let sooner = dates(None, Some(Set::To(day(5))));
    assert_eq!(
        write_dates(&mut model, sooner, today).1,
        (Some(day(5)), Some(day(5)))
    );
    let clear = dates(Some(Set::Clear), None);
    assert_eq!(
        write_dates(&mut model, clear, today).1,
        (None, Some(day(5)))
    );

    // The first undo takes back both dates it set.
    assert_eq!(write_dates(&mut model, undo, today).1, (None, None));
}

#[test]
fn undoing_one_date_leaves_the_other_as_it_is_now() {
    let mut model = seeded();
    let day = |n| Day::from_days(20_000 + n);
    let both = dates(Some(Set::To(day(0))), Some(Set::To(day(7))));
    write_dates(&mut model, both, day(0));
    // Neither edit touches the other date, so a teammate's change to it stays.
    let later = model.inverse(&dates(None, Some(Set::To(day(9))))).unwrap();
    assert_eq!(later, dates(None, Some(Set::To(day(7)))));
    let sooner = model.inverse(&dates(Some(Set::To(day(3))), None)).unwrap();
    assert_eq!(sooner, dates(Some(Set::To(day(0))), None));
    // These two move it.
    for op in [
        dates(None, Some(Set::To(day(-1)))),
        dates(Some(Set::To(day(8))), None),
    ] {
        let undo = model.inverse(&op).unwrap();
        assert_eq!(undo, dates(Some(Set::To(day(0))), Some(Set::To(day(7)))));
    }
}

#[test]
fn a_task_that_waits_for_another_starts_after_it() {
    let mut model = seeded();
    let day = |n| Day::from_days(20_000 + n);
    let first = Op::UpdateIssue {
        id: issue_id(2),
        patch: IssuePatch {
            start: Some(Set::To(day(0))),
            due: Some(Set::To(day(3))),
            ..IssuePatch::default()
        },
    };
    model.push(mutation(first));
    model.push(mutation(Op::AddDependency {
        blocker: issue_id(2),
        blocked: issue_id(1),
    }));
    let op = dates(None, Some(Set::To(day(7))));
    assert_eq!(
        write_dates(&mut model, op, day(0)).1,
        (Some(day(4)), Some(day(7)))
    );
}

#[test]
fn weeks_count_as_unread_and_are_read_like_the_rest() {
    let mut model = seeded();
    let week = |n: u8, kind| protocol::WeekNoticeRow {
        id: domain::NotificationId::from_uuid(Uuid::from_u128(7_000 + u128::from(n))),
        user: ME,
        kind,
        owner: OTHER,
        week_start: domain::Day::from_ymd(2026, 7, 6).unwrap(),
        actor: OTHER,
        created_ms: 1,
        read: false,
    };
    let known = week(1, protocol::WeekNoticeKind::Submitted);
    let newer = week(2, protocol::WeekNoticeKind::Unknown);
    let change = |sync_id, row| Change {
        sync_id,
        row: Row::WeekNotice(row),
    };
    model.apply(&[change(30, known), change(31, newer)], 31);
    let shown: Vec<_> = model.week_notices().map(|week| week.id).collect();
    assert_eq!(shown, [known.id], "a kind from a newer server is left out");
    assert_eq!(model.unread(), 1);

    let write = mutation(Op::ReadNotifications {
        ids: vec![known.id],
        read: true,
    });
    let id = write.id;
    model.push(write);
    assert_eq!(model.unread(), 0);
    assert!(model.week_notice(known.id).unwrap().read);
    assert!(model.reject(id));
    assert_eq!(model.unread(), 1, "a refusal takes it back");
}

#[test]
fn an_erased_file_leaves_the_task() {
    let mut model = seeded();
    let attachment = protocol::AttachmentRow {
        id: domain::AttachmentId::from_uuid(Uuid::from_u128(800)),
        issue: Some(issue_id(1)),
        project: PROJECT,
        name: "a.txt".into(),
        size: 1,
        mime: "text/plain".into(),
        uploader: ME,
        created_ms: 1,
        archived: false,
        folder: None,
    };
    let purged = Row::FilePurged(protocol::FilePurgedRow {
        id: attachment.id,
        project: PROJECT,
    });
    let change = |sync_id, row| [Change { sync_id, row }];
    model.apply(&change(11, Row::Attachment(attachment)), 11);
    assert_eq!(model.attachments(issue_id(1)).len(), 1);
    model.apply(&change(12, purged), 12);
    assert_eq!(model.attachments(issue_id(1)).len(), 0);
}

#[test]
fn a_file_is_renamed_goes_to_the_trash_and_comes_back() {
    let mut model = seeded();
    let id = domain::AttachmentId::from_uuid(Uuid::from_u128(800));
    let file = Row::Attachment(protocol::AttachmentRow {
        id,
        issue: Some(issue_id(1)),
        project: PROJECT,
        name: "a.txt".into(),
        size: 1,
        mime: "text/plain".into(),
        uploader: ME,
        created_ms: 1,
        archived: false,
        folder: None,
    });
    model.apply(
        &[Change {
            sync_id: 11,
            row: file,
        }],
        11,
    );
    let rename = Op::RenameAttachment {
        id,
        name: "b.txt".into(),
    };
    let back = Op::RenameAttachment {
        id,
        name: "a.txt".into(),
    };
    assert_eq!(model.inverse(&rename), Some(back));
    model.push(mutation(rename));
    assert_eq!(model.attachment(id).unwrap().name, "b.txt");

    model.push(mutation(Op::ArchiveAttachment { id, archived: true }));
    assert_eq!(model.attachments(issue_id(1)).len(), 0);
    let names = |model: &Model, issue| -> Vec<String> {
        let files = model.trashed(PROJECT, issue);
        files.iter().map(|file| file.name.clone()).collect()
    };
    assert_eq!(names(&model, Some(issue_id(1))), ["b.txt"]);
    assert!(names(&model, None).is_empty(), "not among the documents");
    let erase = Op::EraseAttachment { id };
    assert_eq!(model.inverse(&erase), None);
    let write = mutation(erase);
    let refused = write.id;
    model.push(write);
    assert!(model.attachment(id).is_none());
    assert!(model.reject(refused));
    assert!(model.attachment(id).is_some(), "a refusal takes it back");
}

#[test]
fn a_due_time_follows_its_date_and_comes_back_with_undo() {
    let mut model = seeded();
    let day = Day::from_days(20_007);
    let write = |model: &mut Model, patch: IssuePatch| {
        let op = Op::UpdateIssue {
            id: issue_id(1),
            patch,
        };
        let undo = model.inverse(&op).unwrap();
        model.push(mutation(op));
        undo
    };
    let shown = |model: &Model| {
        let issue = model.issue(issue_id(1)).unwrap();
        (issue.due, issue.due_minute)
    };
    let both = IssuePatch {
        due: Some(Set::To(day)),
        due_minute: Some(Set::To(1020)),
        ..IssuePatch::default()
    };
    write(&mut model, both);
    assert_eq!(shown(&model), (Some(day), Some(1020)));
    // Another day keeps the time; no day takes it along.
    let later = IssuePatch {
        due: Some(Set::To(day.plus(1))),
        ..IssuePatch::default()
    };
    write(&mut model, later);
    assert_eq!(shown(&model), (Some(day.plus(1)), Some(1020)));
    let none = IssuePatch {
        due: Some(Set::Clear),
        ..IssuePatch::default()
    };
    let undo = write(&mut model, none);
    assert_eq!(shown(&model), (None, None));
    model.push(mutation(undo));
    assert_eq!(shown(&model), (Some(day.plus(1)), Some(1020)));
}

fn folder_id(n: u128) -> domain::FolderId {
    domain::FolderId::from_uuid(Uuid::from_u128(900 + n))
}

fn document(n: u128, folder: Option<u128>) -> protocol::AttachmentRow {
    protocol::AttachmentRow {
        id: domain::AttachmentId::from_uuid(Uuid::from_u128(800 + n)),
        issue: None,
        project: PROJECT,
        name: format!("{n}.txt"),
        size: 1,
        mime: "text/plain".into(),
        uploader: ME,
        created_ms: i64::try_from(n).unwrap(),
        archived: false,
        folder: folder.map(folder_id),
    }
}

/// Folder 2 in folder 1, folder 3 beside it, and a document in each and at the top.
fn with_folders() -> Model {
    let mut model = seeded();
    let folder = |n, parent: Option<u128>, name: &str| {
        Row::Folder(protocol::FolderRow {
            id: folder_id(n),
            project: PROJECT,
            parent: parent.map(folder_id),
            name: name.into(),
            archived: false,
        })
    };
    let rows = [
        folder(1, None, "Design"),
        folder(2, Some(1), "Screens"),
        folder(3, None, "Contracts"),
        Row::Attachment(document(0, None)),
        Row::Attachment(document(1, Some(1))),
        Row::Attachment(document(2, Some(2))),
        Row::Attachment(document(3, Some(3))),
    ];
    let changes = rows.map(|row| Change { sync_id: 11, row });
    model.apply(&changes, 11);
    model
}

fn listed(model: &Model) -> Vec<&str> {
    let files = model.documents(PROJECT);
    files.iter().map(|file| file.name.as_str()).collect()
}

#[test]
fn a_removed_folder_takes_its_documents_along_and_undo_brings_all_back() {
    let mut model = with_folders();
    assert_eq!(listed(&model), ["3.txt", "2.txt", "1.txt", "0.txt"]);
    let (id, archived) = (folder_id(1), true);
    let op = Op::ArchiveFolder { id, archived };
    let undo = model.inverse(&op).unwrap();
    model.push(mutation(op));
    assert_eq!(listed(&model), ["3.txt", "0.txt"]);
    let trash = |model: &Model| model.trashed_folders(PROJECT).len();
    assert_eq!(trash(&model), 1, "the folder in it is not listed apart");
    assert_eq!(model.trashed(PROJECT, None), Vec::<&AttachmentRow>::new());
    model.push(mutation(undo));
    assert_eq!(listed(&model).len(), 4);
    assert_eq!(model.folder(folder_id(2)).unwrap().parent, Some(id));
    assert_eq!(trash(&model), 0);
}

#[test]
fn folders_and_documents_move_and_undo_puts_them_back() {
    let mut model = with_folders();
    let place = |model: &Model| model.folder(folder_id(2)).unwrap().parent;
    let op = Op::MoveFolder {
        id: folder_id(2),
        parent: Some(folder_id(3)),
    };
    let undo = model.inverse(&op).unwrap();
    model.push(mutation(op));
    assert_eq!(place(&model), Some(folder_id(3)));
    model.push(mutation(undo));
    assert_eq!(place(&model), Some(folder_id(1)));

    let into_itself = Op::MoveFolder {
        id: folder_id(1),
        parent: Some(folder_id(2)),
    };
    model.push(mutation(into_itself));
    assert_eq!(model.folder(folder_id(1)).unwrap().parent, None);

    let (id, folder) = (document(1, None).id, None);
    let op = Op::MoveAttachment { id, folder };
    let undo = model.inverse(&op).unwrap();
    model.push(mutation(op));
    assert_eq!(model.attachment(id).unwrap().folder, None);
    model.push(mutation(undo));
    assert_eq!(model.attachment(id).unwrap().folder, Some(folder_id(1)));
}

#[test]
fn a_new_folder_shows_at_once_and_takes_files_once_the_server_has_it() {
    let mut model = with_folders();
    let id = folder_id(4);
    let write = mutation(Op::CreateFolder {
        id,
        project: PROJECT,
        parent: None,
        name: "design".into(),
    });
    let refused = write.id;
    model.push(write);
    assert_eq!(model.folder(id).unwrap().name, "design (2)");
    assert!(!model.folder_arrived(id));
    assert!(model.folder_arrived(folder_id(1)));
    assert!(model.reject(refused));
    assert!(model.folder(id).is_none());

    let (id, project) = (folder_id(1), PROJECT);
    let row = Row::FolderPurged(protocol::FolderPurgedRow { id, project });
    model.apply(&[Change { sync_id: 12, row }], 12);
    assert!(model.folder(id).is_none());
}

#[test]
fn a_repeat_from_today_makes_its_first_task_at_once() {
    let mut model = seeded();
    let id = domain::TemplateId::from_uuid(Uuid::from_u128(77));
    model.push(mutation(Op::CreateTemplate {
        id,
        project: PROJECT,
        name: "Weekly report".into(),
        title: "Write the report".into(),
        description_md: String::new(),
        issue_type: IssueType::Task,
        priority: Priority::None,
        labels: Vec::new(),
        estimate: None,
    }));
    let template = model.template(id).unwrap().clone();
    let today = Day::from_days(20_000);

    let later = model.repeat(&template, 7, today.plus(1), today);
    let [Op::CreateRecurring { starts_on, .. }] = later[..] else {
        panic!("{later:?}");
    };
    assert_eq!(starts_on, today.plus(1));

    let now = model.repeat(&template, 7, today, today);
    let [
        Op::CreateRecurring { starts_on, .. },
        Op::CreateIssueFromTemplate {
            id: made, state, ..
        },
    ] = now[..]
    else {
        panic!("{now:?}");
    };
    assert_eq!((starts_on, state), (today.plus(7), state_id(0)));
    for op in now {
        model.push(mutation(op));
    }
    assert_eq!(model.issue(made).unwrap().title, "Write the report");
}
