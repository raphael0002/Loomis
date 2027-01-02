#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]

mod common;

use std::time::{Duration, Instant};

use common::{
    Client, is_issue, issue_op, member, new_ids, open, project_op, scoped_exec, session, start,
    state_in, with_project,
};
use domain::{IssueId, Priority, SortKey, StatusCategory, UserId, Visibility, WorkflowStateId};
use protocol::{
    Assignee, ClientMessage, IssuePatch, Mutation, Op, PROTOCOL_VERSION, RejectCode, Row,
    ServerMessage,
};
use server::bootstrap;
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

#[sqlx::test(migrations = "../../migrations")]
async fn two_clients_see_each_others_changes(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "admin").await;
    let server = start(pool.clone()).await;
    let mut b = Client::connect(&server, workspace, &session(&pool, bob).await).await;
    b.hello(0).await;
    let (mut a, project, created) = with_project(&server, &pool, workspace, owner).await;

    let seen = b
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
        )
        .await;
    assert!(matches!(&seen[0].row, Row::Project(p) if p.id == project && p.lead == Some(owner)));
    assert_eq!(
        seen.len(),
        8,
        "project, its lead's role and six default states"
    );
    assert_eq!(
        seen.iter().map(|c| c.sync_id).collect::<Vec<_>>(),
        created.iter().map(|c| c.sync_id).collect::<Vec<_>>()
    );

    let todo = state_in(&created, StatusCategory::Todo);
    let (_, issue) = new_ids();
    a.ack(issue_op(issue, project, todo.id, "First")).await;
    let got = b.changes_until(is_issue(issue)).await;
    assert!(matches!(&got[0].row, Row::Issue(i) if i.number == 1 && i.title == "First"));

    let patch = IssuePatch {
        title: Some("Renamed".into()),
        ..IssuePatch::default()
    };
    b.ack(Op::UpdateIssue { id: issue, patch }).await;
    let renamed = a
        .changes_until(|c| matches!(&c.row, Row::Issue(i) if i.title == "Renamed"))
        .await;
    assert!(
        matches!(&renamed.last().unwrap().row, Row::Issue(i) if i.number == 1 && i.state == todo.id)
    );
}

/// Whoever comes back with a full queue must not fall behind the others while it is worked off.
#[sqlx::test(migrations = "../../migrations")]
async fn news_goes_out_before_the_next_queued_write_is_taken(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (mut a, project, created) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&created, StatusCategory::Todo);
    for n in 0..40 {
        let (_, issue) = new_ids();
        let op = issue_op(issue, project, todo.id, &format!("Task {n}"));
        let id = Uuid::now_v7();
        a.send(id, ClientMessage::Mutate(Mutation { id, op })).await;
    }
    let (mut acks, mut acked, mut told) = (0, 0, 0);
    while acks < 40 {
        match a.read().await.unwrap() {
            ServerMessage::Ack { sync_id, .. } => {
                assert!(
                    told >= acked,
                    "write {acks}: told of {told}, not of {acked}"
                );
                (acks, acked) = (acks + 1, sync_id);
            }
            ServerMessage::Delta { up_to, .. } => told = up_to,
            _ => {}
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn private_projects_and_roles_are_enforced(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let gus = member(&pool, workspace, "gus", "guest").await;
    let server = start(pool.clone()).await;
    let mut a = Client::connect(&server, workspace, &session(&pool, owner).await).await;
    a.hello(0).await;
    let (private, issue) = new_ids();
    a.ack(project_op(private, "SEC", Visibility::Private)).await;
    let states = a
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
        )
        .await;
    let todo = state_in(&states, StatusCategory::Todo);
    a.ack(issue_op(issue, private, todo.id, "Secret")).await;

    let mut b = Client::connect(&server, workspace, &session(&pool, bob).await).await;
    let snapshot = b.hello(0).await;
    assert!(snapshot.snapshot);
    assert!(
        snapshot.rows.iter().all(|r| matches!(
            r,
            Row::RingsFrom(_)
                | Row::Member(_)
                | Row::Role(_)
                | Row::TimeZone(_)
                | Row::Calendar(_)
                | Row::Workspace(_)
        )),
        "{:?}",
        snapshot.rows
    );
    let members = snapshot.rows.iter().filter(|r| matches!(r, Row::Member(_)));
    assert_eq!(members.count(), 3, "members are visible to members");

    a.ack(issue_op(
        IssueId::from_uuid(Uuid::now_v7()),
        private,
        todo.id,
        "Another",
    ))
    .await;
    assert!(
        b.quiet(Duration::from_millis(300)).await,
        "private change leaked"
    );
    assert_eq!(
        b.reject(issue_op(
            IssueId::from_uuid(Uuid::now_v7()),
            private,
            todo.id,
            "x"
        ))
        .await,
        RejectCode::NotFound,
        "a private project you cannot view does not exist for you"
    );

    let mut g = Client::connect(&server, workspace, &session(&pool, gus).await).await;
    g.hello(0).await;
    assert_eq!(
        g.reject(project_op(new_ids().0, "GST", Visibility::Public))
            .await,
        RejectCode::Forbidden
    );

    assert_eq!(
        b.reject(project_op(new_ids().0, "BOB", Visibility::Public))
            .await,
        RejectCode::Forbidden
    );
    a.ack(project_op(new_ids().0, "ADA2", Visibility::Public))
        .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_replayed_mutation_returns_the_original_ack(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let mut a = Client::connect(&server, workspace, &session(&pool, owner).await).await;
    a.hello(0).await;
    let id = Uuid::now_v7();
    let op = project_op(new_ids().0, "WEB", Visibility::Public);
    let first = a.mutate_with(id, op.clone()).await;
    let second = a.mutate_with(id, op).await;
    assert!(matches!(first, ServerMessage::Ack { .. }));
    assert_eq!(first, second);
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let projects: i64 = sqlx::query_scalar("SELECT count(*) FROM projects")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(projects, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn catch_up_streams_newer_changes_and_snapshots_when_needed(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (mut a, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo);
    let mut issue_syncs = Vec::new();
    for title in ["one", "two", "three"] {
        issue_syncs.push(a.ack(issue_op(new_ids().1, project, todo.id, title)).await);
    }
    let token = session(&pool, owner).await;

    let fresh = Client::connect(&server, workspace, &token)
        .await
        .hello(0)
        .await;
    assert!(fresh.snapshot);
    assert_eq!(fresh.up_to, issue_syncs[2]);
    let count = |kind: fn(&Row) -> bool| fresh.rows.iter().filter(|r| kind(r)).count();
    assert_eq!(count(|r| matches!(r, Row::Project(_))), 1);
    assert_eq!(count(|r| matches!(r, Row::State(_))), 6);
    assert_eq!(count(|r| matches!(r, Row::Issue(_))), 3);
    assert_eq!(count(|r| matches!(r, Row::Member(_))), 1);

    let behind = Client::connect(&server, workspace, &token)
        .await
        .hello(issue_syncs[0])
        .await;
    assert!(!behind.snapshot);
    assert_eq!(
        behind.changes.iter().map(|c| c.sync_id).collect::<Vec<_>>(),
        issue_syncs[1..]
    );
    assert_eq!(behind.up_to, issue_syncs[2]);

    let bob = member(&pool, workspace, "bob", "member").await;
    let (private, _) = new_ids();
    let private_sync = a.ack(project_op(private, "SEC", Visibility::Private)).await;
    let filtered = Client::connect(&server, workspace, &session(&pool, bob).await)
        .await
        .hello(issue_syncs[2])
        .await;
    assert!(
        filtered
            .changes
            .iter()
            .all(|c| !matches!(&c.row, Row::Project(p) if p.id == private)),
        "private project leaked in catch-up"
    );
    assert!(
        filtered.up_to >= private_sync,
        "cursor passes filtered rows"
    );

    let ahead = Client::connect(&server, workspace, &token)
        .await
        .hello(private_sync + 1_000)
        .await;
    assert!(ahead.snapshot, "a cursor from the future gets a snapshot");
}

#[sqlx::test(migrations = "../../migrations")]
async fn far_behind_or_stale_cursors_get_a_chunked_snapshot(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (mut a, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo);
    let big = "x".repeat(150_000);
    let mut last = 0;
    for _ in 0..6 {
        let mut op = issue_op(new_ids().1, project, todo.id, "big");
        if let Op::CreateIssue { description_md, .. } = &mut op {
            description_md.clone_from(&big);
        }
        last = a.ack(op).await;
    }
    let token = session(&pool, owner).await;
    let snapshot = Client::connect(&server, workspace, &token)
        .await
        .hello(0)
        .await;
    assert!(
        snapshot.frames >= 2,
        "900 KB of issues must arrive in more than one frame"
    );
    assert_eq!(
        snapshot
            .rows
            .iter()
            .filter(|r| matches!(r, Row::Issue(_)))
            .count(),
        6
    );

    let sql = "INSERT INTO change_log (workspace_id, project_id, entity, entity_id, op, payload, actor_id) \
               SELECT workspace_id, project_id, entity, entity_id, 'update', payload, actor_id \
               FROM change_log, generate_series(1, 10001) WHERE sync_id = (SELECT max(sync_id) FROM change_log)";
    scoped_exec(&pool, workspace, sql, &[]).await;
    let far = Client::connect(&server, workspace, &token)
        .await
        .hello(last)
        .await;
    assert!(far.snapshot, "more than 10,000 rows behind");

    let old = "INSERT INTO change_log (workspace_id, project_id, entity, entity_id, op, payload, actor_id, created_at) \
               SELECT workspace_id, project_id, entity, entity_id, 'update', payload, actor_id, now() - interval '8 days' \
               FROM change_log WHERE sync_id = (SELECT max(sync_id) FROM change_log)";
    scoped_exec(&pool, workspace, old, &[]).await;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let stale: i64 = sqlx::query_scalar("SELECT max(sync_id) FROM change_log")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let stale = Client::connect(&server, workspace, &token)
        .await
        .hello(stale)
        .await;
    assert!(stale.snapshot, "cursor older than seven days");
}

#[sqlx::test(migrations = "../../migrations")]
async fn concurrent_writers_are_seen_in_sync_id_order(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (_a, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo);
    let mut observer = Client::connect(&server, workspace, &session(&pool, owner).await).await;
    let start_at = observer.hello(0).await.up_to;

    let mut writers = Vec::new();
    for _ in 0..3 {
        let mut writer = Client::connect(&server, workspace, &session(&pool, owner).await).await;
        writer.hello(start_at).await;
        writers.push(tokio::spawn(async move {
            for i in 0..20 {
                writer
                    .ack(issue_op(new_ids().1, project, todo.id, &format!("w{i}")))
                    .await;
            }
        }));
    }
    for writer in writers {
        writer.await.unwrap();
    }
    let mut seen = Vec::new();
    while seen.len() < 60 {
        if let ServerMessage::Delta { changes, .. } = observer.recv().await {
            seen.extend(changes.into_iter().map(|c| c.sync_id));
        }
    }
    assert!(
        seen.windows(2).all(|w| w[0] < w[1]),
        "out of order: {seen:?}"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn moves_stamp_the_lifecycle_and_patches_validate(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let (mut a, project, states) = with_project(&server, &pool, workspace, owner).await;
    let (_, issue) = new_ids();
    a.ack(issue_op(
        issue,
        project,
        state_in(&states, StatusCategory::Todo).id,
        "Work",
    ))
    .await;

    let stamps = || async {
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        let row: (bool, bool, bool) = sqlx::query_as(
            "SELECT started_at IS NOT NULL, completed_at IS NOT NULL, canceled_at IS NOT NULL FROM issues WHERE id = $1",
        )
        .bind(issue.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        row
    };
    let key = || SortKey::spread(1).unwrap().remove(0);
    for (category, expected) in [
        (StatusCategory::InProgress, (true, false, false)),
        (StatusCategory::Done, (true, true, false)),
        (StatusCategory::Todo, (true, false, false)),
        (StatusCategory::Canceled, (true, false, true)),
    ] {
        a.ack(Op::MoveIssue {
            id: issue,
            state: state_in(&states, category).id,
            sort_key: key(),
        })
        .await;
        assert_eq!(stamps().await, expected, "{category:?}");
    }

    let (other, _) = new_ids();
    a.ack(project_op(other, "APP", Visibility::Public)).await;
    let other_states = a.changes_until(|c| matches!(&c.row, Row::State(s) if s.project == other && s.category == StatusCategory::Canceled)).await;
    let foreign_state = other_states
        .iter()
        .find_map(|c| match &c.row {
            Row::State(s) if s.project == other => Some(s.id),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        a.reject(Op::MoveIssue {
            id: issue,
            state: foreign_state,
            sort_key: key()
        })
        .await,
        RejectCode::NotFound
    );

    let patch = |p: IssuePatch| Op::UpdateIssue {
        id: issue,
        patch: p,
    };
    assert_eq!(
        a.reject(patch(IssuePatch::default())).await,
        RejectCode::Invalid,
        "empty patch"
    );
    assert_eq!(
        a.reject(patch(IssuePatch {
            title: Some(String::new()),
            ..IssuePatch::default()
        }))
        .await,
        RejectCode::Invalid
    );
    let stranger = Assignee::User(UserId::from_uuid(Uuid::now_v7()));
    assert_eq!(
        a.reject(patch(IssuePatch {
            assignee: Some(stranger),
            ..IssuePatch::default()
        }))
        .await,
        RejectCode::Invalid
    );
    let missing = Op::UpdateIssue {
        id: IssueId::from_uuid(Uuid::now_v7()),
        patch: IssuePatch {
            title: Some("x".into()),
            ..IssuePatch::default()
        },
    };
    assert_eq!(a.reject(missing).await, RejectCode::NotFound);
    assert_eq!(
        a.reject(project_op(new_ids().0, "WEB", Visibility::Public))
            .await,
        RejectCode::Conflict
    );

    a.ack(Op::SetProjectRole {
        project,
        user: bob,
        role: Some(domain::ProjectRole::Member),
    })
    .await;
    a.ack(patch(IssuePatch {
        assignee: Some(Assignee::User(bob)),
        priority: Some(Priority::Urgent),
        ..IssuePatch::default()
    }))
    .await;
    let assigned = a
        .changes_until(|c| matches!(&c.row, Row::Issue(i) if i.assignee == Some(bob)))
        .await;
    assert!(
        matches!(&assigned.last().unwrap().row, Row::Issue(i) if i.priority == Priority::Urgent && i.title == "Work")
    );
    a.ack(patch(IssuePatch {
        assignee: Some(Assignee::Nobody),
        archived: Some(true),
        ..IssuePatch::default()
    }))
    .await;
    let archived = a
        .changes_until(|c| matches!(&c.row, Row::Issue(i) if i.archived))
        .await;
    assert!(matches!(&archived.last().unwrap().row, Row::Issue(i) if i.assignee.is_none()));
}

#[sqlx::test(migrations = "../../migrations")]
async fn sockets_need_a_session_and_close_on_sign_out(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (other, outsider) = bootstrap(&pool, "eve@example.com", "evil", "Evil")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    assert_eq!(open(&server, workspace, None).await.err(), Some(401));
    assert_eq!(
        open(&server, workspace, Some("garbage")).await.err(),
        Some(401)
    );
    let eve = session(&pool, outsider).await;
    assert_eq!(open(&server, workspace, Some(&eve)).await.err(), Some(403));
    assert!(open(&server, other, Some(&eve)).await.is_ok());

    let token = session(&pool, owner).await;
    let mut client = Client::connect(&server, workspace, &token).await;
    client.hello(0).await;
    let signed_out = reqwest::Client::new()
        .post(format!("{}/auth/sign-out", server.http))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(signed_out.status(), 204);
    let started = Instant::now();
    assert!(client.read().await.is_none(), "socket must close");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "closed after {:?}",
        started.elapsed()
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn refresh_token_reuse_closes_the_socket(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let token = session(&pool, owner).await;
    let mut client = Client::connect(&server, workspace, &token).await;
    client.hello(0).await;
    let http = reqwest::Client::new();
    let refresh = |refresh_token: String| {
        http.post(format!("{}/auth/refresh", server.http))
            .json(&serde_json::json!({ "refresh_token": refresh_token }))
            .send()
    };
    assert_eq!(
        refresh(format!("{token}-refresh")).await.unwrap().status(),
        200
    );
    assert!(
        client.quiet(Duration::from_millis(200)).await,
        "rotation keeps the socket"
    );
    sqlx::query("UPDATE sessions SET last_used_at = last_used_at - interval '31 seconds'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        refresh(format!("{token}-refresh")).await.unwrap().status(),
        401
    );
    let started = Instant::now();
    assert_eq!(client.close_code().await, Some(1008));
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[sqlx::test(migrations = "../../migrations")]
async fn bad_frames_close_with_the_right_code(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let token = session(&pool, owner).await;

    let mut text = Client::connect(&server, workspace, &token).await;
    text.send_raw(Message::Text("hello".into())).await;
    assert_eq!(text.close_code().await, Some(1003));

    let mut garbage = Client::connect(&server, workspace, &token).await;
    garbage
        .send_raw(Message::Binary(vec![0xc1, 0x00].into()))
        .await;
    assert_eq!(garbage.close_code().await, Some(1002));

    let future = PROTOCOL_VERSION + 1;
    let mut newer = Client::connect(&server, workspace, &token).await;
    let envelope_id = Uuid::now_v7();
    let mutation = Mutation {
        id: Uuid::now_v7(),
        op: project_op(new_ids().0, "WEB", Visibility::Public),
    };
    newer
        .send_raw(Client::envelope(
            future,
            envelope_id,
            ClientMessage::Mutate(mutation),
        ))
        .await;
    assert_eq!(
        newer.recv().await,
        ServerMessage::Reject {
            mutation: envelope_id,
            code: RejectCode::VersionTooOld
        },
        "ADR 0005: the version is read before the body, so the reply names the envelope"
    );
    assert_eq!(newer.close_code().await, Some(1002));

    let mut huge = Client::connect(&server, workspace, &token).await;
    huge.send_raw(Message::Binary(vec![0; (1 << 20) + 1].into()))
        .await;
    assert!(
        huge.read().await.is_none(),
        "frames over 1 MiB end the connection"
    );

    let mut twice = Client::connect(&server, workspace, &token).await;
    twice.hello(0).await;
    twice
        .send(
            Uuid::now_v7(),
            ClientMessage::Hello {
                last_sync_id: 0,
                here: None,
            },
        )
        .await;
    assert_eq!(
        twice.close_code().await,
        Some(1008),
        "one Hello per connection"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn catch_up_edges(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (other, _) = bootstrap(&pool, "eve@example.com", "evil", "Evil")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (mut a, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo);
    let cursor = a.ack(issue_op(new_ids().1, project, todo.id, "one")).await;

    let mut early = Client::connect(&server, workspace, &session(&pool, owner).await).await;
    let (_, issue) = new_ids();
    let sync_id = early
        .ack(issue_op(issue, project, todo.id, "before hello"))
        .await;
    let caught = early.hello(cursor).await;
    assert_eq!(
        caught.changes.iter().map(|c| c.sync_id).collect::<Vec<_>>(),
        [sync_id],
        "a mutation sent before Hello arrives once, in catch-up"
    );
    assert!(early.quiet(Duration::from_millis(300)).await);

    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(other.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let foreign: i64 = sqlx::query_scalar("SELECT max(sync_id) FROM change_log")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(
        foreign < sync_id,
        "the foreign cursor lies inside this workspace's range"
    );
    let mut lost = Client::connect(&server, workspace, &session(&pool, owner).await).await;
    assert!(
        lost.hello(foreign).await.snapshot,
        "a cursor from another workspace gets a snapshot"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn replays_archived_projects_and_assignees(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let (mut a, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo);

    let id = Uuid::now_v7();
    let op = project_op(new_ids().0, "APP", Visibility::Public);
    assert!(matches!(
        a.mutate_with(id, op.clone()).await,
        ServerMessage::Ack { .. }
    ));
    let mut b = Client::connect(&server, workspace, &session(&pool, bob).await).await;
    b.hello(0).await;
    assert!(
        matches!(
            b.mutate_with(id, op).await,
            ServerMessage::Reject {
                code: RejectCode::Conflict,
                ..
            }
        ),
        "another user's mutation id"
    );

    let (private, issue) = new_ids();
    a.ack(project_op(private, "SEC", Visibility::Private)).await;
    let mut private_states = a
        .changes_until(|c| matches!(&c.row, Row::State(s) if s.project == private && s.category == StatusCategory::Canceled))
        .await;
    // The inbox also holds the APP project's states.
    private_states.retain(|c| matches!(&c.row, Row::State(s) if s.project == private));
    let private_todo = state_in(&private_states, StatusCategory::Todo);
    let mut assigned = issue_op(issue, private, private_todo.id, "secret");
    if let Op::CreateIssue { assignee, .. } = &mut assigned {
        *assignee = Some(bob);
    }
    assert_eq!(
        a.reject(assigned.clone()).await,
        RejectCode::Invalid,
        "bob cannot see SEC"
    );
    scoped_exec(
        &pool,
        workspace,
        "INSERT INTO project_members (project_id, workspace_id, user_id, role) VALUES ($1, $2, $3, 'member')",
        &[private.as_uuid(), workspace.as_uuid(), bob.as_uuid()],
    )
    .await;
    a.ack(assigned).await;

    let (_, open) = new_ids();
    a.ack(issue_op(open, project, todo.id, "open")).await;
    scoped_exec(
        &pool,
        workspace,
        "UPDATE projects SET archived_at = now() WHERE id = $1",
        &[project.as_uuid()],
    )
    .await;
    let key = SortKey::spread(1).unwrap().remove(0);
    assert_eq!(
        a.reject(issue_op(new_ids().1, project, todo.id, "x")).await,
        RejectCode::NotFound
    );
    let rename = IssuePatch {
        title: Some("y".into()),
        ..IssuePatch::default()
    };
    assert_eq!(
        a.reject(Op::UpdateIssue {
            id: open,
            patch: rename
        })
        .await,
        RejectCode::NotFound
    );
    assert_eq!(
        a.reject(Op::MoveIssue {
            id: open,
            state: todo.id,
            sort_key: key
        })
        .await,
        RejectCode::NotFound
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_archived_member_is_disconnected(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let mut b = Client::connect(&server, workspace, &session(&pool, bob).await).await;
    b.hello(0).await;
    scoped_exec(
        &pool,
        workspace,
        "UPDATE memberships SET status = 'archived' WHERE user_id = $1",
        &[bob.as_uuid()],
    )
    .await;
    with_project(&server, &pool, workspace, owner).await;
    assert_eq!(b.close_code().await, Some(1008));
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_eleventh_socket_closes_the_oldest(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let token = session(&pool, owner).await;
    let mut clients = Vec::new();
    for _ in 0..11 {
        let mut client = Client::connect(&server, workspace, &token).await;
        client.hello(0).await;
        clients.push(client);
    }
    assert_eq!(clients[0].close_code().await, Some(4029));
    let (project, _) = new_ids();
    clients[10]
        .ack(project_op(project, "WEB", Visibility::Public))
        .await;
    for client in &mut clients[1..] {
        client
            .changes_until(|c| matches!(&c.row, Row::Project(p) if p.id == project))
            .await;
    }
}

/// Statuses named by the app are used as they are, so a task can already be in one; with any other
/// number of them the server makes its own.
#[sqlx::test(migrations = "../../migrations")]
async fn a_project_takes_the_status_ids_it_is_made_with(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let mut owner = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    owner.hello(0).await;
    let create = |id, key: &str, states: &[WorkflowStateId]| Op::CreateProject {
        id,
        key: key.into(),
        name: "Web".into(),
        color: "#5E6AD2".into(),
        visibility: Visibility::Public,
        states: states.to_vec(),
    };
    let ids: Vec<WorkflowStateId> = (0..6)
        .map(|_| WorkflowStateId::from_uuid(Uuid::now_v7()))
        .collect();
    let (project, issue) = new_ids();
    owner.ack(create(project, "WEB", &ids)).await;
    owner.ack(issue_op(issue, project, ids[1], "Login")).await;
    let seen = owner
        .changes_until(|c| matches!(&c.row, Row::Issue(i) if i.id == issue))
        .await;
    let made: Vec<_> = seen
        .iter()
        .filter_map(|c| match &c.row {
            Row::State(s) => Some((s.id, s.name.as_str())),
            _ => None,
        })
        .collect();
    let names = domain::DEFAULT_STATES.iter().map(|s| s.name);
    assert_eq!(made, ids.iter().copied().zip(names).collect::<Vec<_>>());

    let (short, _) = new_ids();
    owner.ack(create(short, "SHO", &ids[..2])).await;
    let seen = owner
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
        )
        .await;
    let own = seen
        .iter()
        .filter(|c| matches!(&c.row, Row::State(s) if s.project == short && !ids.contains(&s.id)));
    assert_eq!(own.count(), 6);

    // IDs that are taken, or named twice, are refused; the connection lives.
    let (taken, _) = new_ids();
    assert_eq!(
        owner.reject(create(taken, "TAK", &ids)).await,
        RejectCode::Conflict
    );
    let twice = [WorkflowStateId::from_uuid(Uuid::now_v7()); 6];
    assert_eq!(
        owner.reject(create(taken, "TWI", &twice)).await,
        RejectCode::Conflict
    );
    owner.ack(create(taken, "TAK", &[])).await;
}

/// The half-minute check may be the first to notice a lost project, before the change that took it
/// arrives. It must say so itself: whoever compares later finds nothing changed.
#[sqlx::test(migrations = "../../migrations")]
async fn a_project_lost_between_changes_leaves_with_the_next_heartbeat(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let mut a = Client::connect(&server, workspace, &session(&pool, owner).await).await;
    a.hello(0).await;
    let (secret, _) = new_ids();
    a.ack(project_op(secret, "SEC", Visibility::Private)).await;
    a.ack(Op::SetProjectRole {
        project: secret,
        user: bob,
        role: Some(domain::ProjectRole::Member),
    })
    .await;
    let mut b = Client::connect(&server, workspace, &session(&pool, bob).await).await;
    let holds = |rows: &[Row]| {
        rows.iter()
            .any(|row| matches!(row, Row::Project(project) if project.id == secret))
    };
    assert!(holds(&b.hello(0).await.rows));

    scoped_exec(
        &pool,
        workspace,
        "DELETE FROM project_members WHERE user_id = $1",
        &[bob.as_uuid()],
    )
    .await;
    let deadline = Instant::now() + Duration::from_secs(45);
    let told = loop {
        match b.read().await {
            Some(ServerMessage::Snapshot { rows, .. }) => break Some(rows),
            _ if Instant::now() > deadline => break None,
            _ => {}
        }
    };
    assert!(!holds(&told.expect("a snapshot without the project")));
}

/// What someone was given or lost while their computer was off arrives or leaves when they are
/// back, though they ask only for what changed since.
#[sqlx::test(migrations = "../../migrations")]
async fn access_changed_while_away_counts_from_the_next_hello(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let mut a = Client::connect(&server, workspace, &session(&pool, owner).await).await;
    a.hello(0).await;
    let (secret, _) = new_ids();
    a.ack(project_op(secret, "SEC", Visibility::Private)).await;
    let seat = |role| Op::SetProjectRole {
        project: secret,
        user: bob,
        role,
    };
    let token = session(&pool, bob).await;
    let holds = |rows: &[Row]| {
        rows.iter()
            .any(|row| matches!(row, Row::Project(project) if project.id == secret))
    };
    let emails = |rows: &[Row]| {
        rows.iter()
            .filter(|row| matches!(row, Row::Member(m) if m.user != bob && !m.email.is_empty()))
            .count()
    };
    let mut b = Client::connect(&server, workspace, &token).await;
    let before = b.hello(0).await;
    assert!(!holds(&before.rows));
    drop(b);

    a.ack(seat(Some(domain::ProjectRole::Member))).await;
    let mut b = Client::connect(&server, workspace, &token).await;
    let first = b.hello(before.up_to).await;
    assert!(first.snapshot, "the project is older than what they missed");
    assert!(holds(&first.rows) && emails(&first.rows) == 1);
    drop(b);

    a.ack(seat(None)).await;
    let mut b = Client::connect(&server, workspace, &token).await;
    let second = b.hello(first.up_to).await;
    assert!(second.snapshot, "a list of changes would leave the project");
    assert!(!holds(&second.rows));
    drop(b);

    a.ack(Op::SetMemberRole {
        user: bob,
        role: domain::WorkspaceRole::Guest,
    })
    .await;
    let mut b = Client::connect(&server, workspace, &token).await;
    let third = b.hello(second.up_to).await;
    assert!(third.snapshot, "a list of changes would leave the emails");
    assert_eq!(emails(&third.rows), 0);
}

/// Few rows can still be more than fits into the server: how far behind is counted in bytes too.
#[sqlx::test(migrations = "../../migrations")]
async fn a_few_large_changes_are_not_all_held_at_once(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (mut a, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo);
    let mut op = issue_op(new_ids().1, project, todo.id, "big");
    if let Op::CreateIssue { description_md, .. } = &mut op {
        *description_md = "x".repeat(150_000);
    }
    let last = a.ack(op).await;
    let sql = "INSERT INTO change_log (workspace_id, project_id, entity, entity_id, op, payload, actor_id) \
               SELECT workspace_id, project_id, entity, entity_id, 'update', payload, actor_id \
               FROM change_log, generate_series(1, 200) WHERE sync_id = (SELECT max(sync_id) FROM change_log)";
    scoped_exec(&pool, workspace, sql, &[]).await;
    let token = session(&pool, owner).await;
    let far = Client::connect(&server, workspace, &token)
        .await
        .hello(last)
        .await;
    assert!(far.snapshot, "30 MB behind in 200 rows");
}

/// Whoever asks for everything and reads nothing gives the place back once it is taken.
#[sqlx::test(migrations = "../../migrations")]
async fn a_socket_that_reads_nothing_is_pushed_out_and_holds_nobody_up(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (mut a, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo);
    for _ in 0..80 {
        let mut op = issue_op(new_ids().1, project, todo.id, "big");
        if let Op::CreateIssue { description_md, .. } = &mut op {
            *description_md = "x".repeat(190_000);
        }
        a.ack(op).await;
    }
    drop(a);
    let token = session(&pool, owner).await;
    let mut deaf = Vec::new();
    for _ in 0..10 {
        let mut client = Client::connect(&server, workspace, &token).await;
        let hello = ClientMessage::Hello {
            last_sync_id: 0,
            here: None,
        };
        client.send(Uuid::now_v7(), hello).await;
        deaf.push(client);
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let begun = Instant::now();
    let mut newer = Vec::new();
    for _ in 0..10 {
        newer.push(Client::connect(&server, workspace, &token).await);
    }
    let back = newer[9].hello(0).await;
    assert!(back.snapshot);
    assert!(
        begun.elapsed() < Duration::from_secs(6),
        "they were waited for: {:?}",
        begun.elapsed()
    );
}
