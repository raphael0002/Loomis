#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
//! Latency budgets (TESTING.md 7), measured on release builds. Its own binary, so nothing else
//! loads the database while it measures.

mod common;

use std::time::{Duration, Instant};

use common::{Client, issue_op, new_ids, scoped_exec, session, start, state_in, with_project};
use domain::{Day, RateId, StatusCategory};
use protocol::{ClientMessage, Op, ServerMessage};
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    debug_assertions,
    ignore = "budgets are for release builds: cargo test --release --test perf"
)]
async fn mutation_to_ack_p95_is_under_50_ms(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (mut a, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo);
    // Untimed warm-up: connection pool, prepared statements and the new database's WAL settle.
    for i in 0..50 {
        a.ack(issue_op(
            new_ids().1,
            project,
            todo.id,
            &format!("warm {i}"),
        ))
        .await;
        a.inbox.clear();
    }
    let mut latencies = Vec::new();
    for i in 0..1000 {
        let started = Instant::now();
        a.ack(issue_op(
            new_ids().1,
            project,
            todo.id,
            &format!("perf {i}"),
        ))
        .await;
        latencies.push(started.elapsed());
        a.inbox.clear();
    }
    latencies.sort_unstable();
    let (p50, p95) = (latencies[499], latencies[949]);
    eprintln!("mutation→ack over 1000: p50 {p50:?}, p95 {p95:?}");
    assert!(p95 < Duration::from_millis(50), "p95 {p95:?}");
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    debug_assertions,
    ignore = "budgets are for release builds: cargo test --release --test perf"
)]
async fn catch_up_of_10k_changes_is_under_200_ms(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (mut a, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo);
    let cursor = a.ack(issue_op(new_ids().1, project, todo.id, "seed")).await;
    let copies = "INSERT INTO change_log (workspace_id, project_id, entity, entity_id, op, payload, actor_id) \
                  SELECT workspace_id, project_id, entity, entity_id, 'update', payload, actor_id \
                  FROM change_log, generate_series(1, 10000) WHERE sync_id = (SELECT max(sync_id) FROM change_log)";
    scoped_exec(&pool, workspace, copies, &[]).await;

    let mut client = Client::connect(&server, workspace, &session(&pool, owner).await).await;
    let started = Instant::now();
    client
        .send(
            Uuid::now_v7(),
            ClientMessage::Hello {
                last_sync_id: cursor,
                here: None,
            },
        )
        .await;
    let mut received = 0;
    let head = cursor + 10_000;
    loop {
        match client.recv().await {
            ServerMessage::Delta { changes, up_to } => {
                received += changes.len();
                if up_to == head {
                    break;
                }
            }
            other => panic!("expected deltas, got {other:?}"),
        }
    }
    let elapsed = started.elapsed();
    eprintln!("catch-up of {received} changes: {elapsed:?}");
    assert_eq!(received, 10_000);
    assert!(elapsed < Duration::from_millis(200), "{elapsed:?}");
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    debug_assertions,
    ignore = "budgets are for release builds: cargo test --release --test perf"
)]
async fn insights_on_10k_issues_and_10k_entries_p95_is_under_50_ms(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (mut a, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo);
    let done = state_in(&states, StatusCategory::Done);
    a.ack(Op::SetRate {
        id: RateId::from_uuid(Uuid::now_v7()),
        user: owner,
        project: None,
        cost_minor: 7_500,
        bill_minor: None,
        from: Day::from_days(19_000),
    })
    .await;
    // Half the issues done over the last 90 days, each worked on for up to a week.
    let issues = "INSERT INTO issues (id, workspace_id, project_id, number, title, state_id, \
                      creator_id, sort_key, created_at, started_at, completed_at) \
                  SELECT gen_random_uuid(), $1, $2, g, 'perf ' || g, \
                      CASE WHEN g % 2 = 0 THEN $3 ELSE $4 END, $5, 'a0' || lpad(g::text, 5, '0') || 'V', \
                      now() - (g % 120 + 7) * interval '1 day', \
                      CASE WHEN g % 2 = 0 THEN now() - (g % 90 + (g % 7)) * interval '1 day' END, \
                      CASE WHEN g % 2 = 0 THEN now() - (g % 90) * interval '1 day' END \
                  FROM generate_series(1, 10000) g";
    scoped_exec(
        &pool,
        workspace,
        issues,
        &[
            workspace.as_uuid(),
            project.as_uuid(),
            done.id.as_uuid(),
            todo.id.as_uuid(),
            owner.as_uuid(),
        ],
    )
    .await;
    let entries = "INSERT INTO time_entries (id, workspace_id, project_id, issue_id, user_id, \
                       work_date, minutes, source) \
                   SELECT gen_random_uuid(), $1, $2, i.id, $3, current_date - (i.number % 365), \
                       30 + i.number % 60, 'manual' \
                   FROM issues i WHERE i.project_id = $2";
    scoped_exec(
        &pool,
        workspace,
        entries,
        &[workspace.as_uuid(), project.as_uuid(), owner.as_uuid()],
    )
    .await;
    sqlx::query("ANALYZE issues, time_entries")
        .execute(&pool)
        .await
        .unwrap();

    let mut client = Client::connect(&server, workspace, &session(&pool, owner).await).await;
    client.hello(0).await;
    let mut latencies = Vec::new();
    // The server answers one report a second per connection, so samples wait out that pace
    // and time the report itself.
    for round in 0..45 {
        tokio::time::sleep(Duration::from_millis(1_050)).await;
        let started = Instant::now();
        client
            .send(
                Uuid::now_v7(),
                ClientMessage::LoadInsights {
                    project: Some(project),
                },
            )
            .await;
        let report = loop {
            if let ServerMessage::Insights { report, .. } = client.recv().await {
                break report.unwrap();
            }
        };
        if round >= 5 {
            latencies.push(started.elapsed());
        }
        assert_eq!(report.done, 5_000);
        assert!(report.money.is_some());
    }
    latencies.sort_unstable();
    let (p50, p95) = (latencies[19], latencies[37]);
    eprintln!("insights over 40: p50 {p50:?}, p95 {p95:?}");
    assert!(p95 < Duration::from_millis(50), "p95 {p95:?}");
}

/// What GitHub links add to a full sync: 10,000 tasks, each with a pull request and 4 commits.
#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    debug_assertions,
    ignore = "budgets are for release builds: cargo test --release --test perf"
)]
async fn a_snapshot_with_50k_git_links_is_under_2_s(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (_, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo);
    let issues = "INSERT INTO issues (id, workspace_id, project_id, number, title, state_id, \
                      creator_id, sort_key) \
                  SELECT gen_random_uuid(), $1, $2, g, 'perf ' || g, $3, $4, \
                      'a0' || lpad(g::text, 5, '0') || 'V' FROM generate_series(1, 10000) g";
    scoped_exec(
        &pool,
        workspace,
        issues,
        &[
            workspace.as_uuid(),
            project.as_uuid(),
            todo.id.as_uuid(),
            owner.as_uuid(),
        ],
    )
    .await;
    let mut took = Vec::new();
    for links in [false, true] {
        if links {
            let repo = "INSERT INTO github_repos (id, workspace_id, project_id, full_name, \
                            secret, created_by) \
                        VALUES ($1, $2, $3, 'acme/web', repeat('x', 32), $4)";
            let id = Uuid::now_v7();
            scoped_exec(
                &pool,
                workspace,
                repo,
                &[id, workspace.as_uuid(), project.as_uuid(), owner.as_uuid()],
            )
            .await;
            let rows = "INSERT INTO git_links (id, workspace_id, project_id, issue_id, repo_id, \
                            kind, external, title, url, state) \
                        SELECT gen_random_uuid(), $1, $2, i.id, $3, \
                            CASE WHEN g = 1 THEN 'pull' ELSE 'commit' END, md5(i.id::text || g), \
                            'Fix the thing that broke in the last release', \
                            'https://github.com/acme/web/commit/' || md5(i.id::text || g), 'open' \
                        FROM issues i, generate_series(1, 5) g";
            scoped_exec(
                &pool,
                workspace,
                rows,
                &[workspace.as_uuid(), project.as_uuid(), id],
            )
            .await;
        }
        let mut client = Client::connect(&server, workspace, &session(&pool, owner).await).await;
        let started = Instant::now();
        client
            .send(
                Uuid::now_v7(),
                ClientMessage::Hello {
                    last_sync_id: 0,
                    here: None,
                },
            )
            .await;
        let mut count = 0;
        loop {
            if let ServerMessage::Snapshot { rows, last, .. } = client.recv().await {
                count += rows.len();
                if last {
                    break;
                }
            }
        }
        let elapsed = started.elapsed();
        eprintln!("snapshot of {count} rows: {elapsed:?}");
        took.push(elapsed);
    }
    assert!(took[1] < Duration::from_secs(2), "{took:?}");
}
