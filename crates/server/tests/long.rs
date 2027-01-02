#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
//! Hours of people coming, writing, breaking off and leaving, while the memory is watched.
mod common;

use std::{
    process::Command,
    time::{Duration, Instant},
};

use common::{Client, is_issue, issue_op, member, new_ids, project_op, session, start, state_in};
use domain::{CommentId, IssueId, StatusCategory, UserId, Visibility, WorkspaceId};
use protocol::{ClientMessage, IssuePatch, Op, Row, ServerMessage};
use server::bootstrap;
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

/// What this process holds for itself, in MiB. The server runs in it.
fn memory() -> u64 {
    let ask = format!(
        "(Get-Process -Id {}).PrivateMemorySize64",
        std::process::id()
    );
    let told = Command::new("powershell")
        .args(["-NoProfile", "-Command", &ask])
        .output()
        .unwrap();
    let bytes: u64 = String::from_utf8(told.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    bytes >> 20
}

/// One visit: everything is loaded, a few things are written, and the end comes in one of the ways
/// connections end.
async fn visit(
    server: &common::Server,
    pool: &PgPool,
    workspace: WorkspaceId,
    user: UserId,
    issue: IssueId,
    round: u64,
) {
    let token = session(pool, user).await;
    let mut client = Client::connect(server, workspace, &token).await;
    client.hello(0).await;
    for n in 0..10 {
        let patch = IssuePatch {
            title: Some(format!("Round {round}, change {n}")),
            ..IssuePatch::default()
        };
        client.ack(Op::UpdateIssue { id: issue, patch }).await;
        let id = CommentId::from_uuid(Uuid::now_v7());
        client
            .ack(Op::CreateComment {
                id,
                issue,
                parent: None,
                body_md: "word ".repeat(100),
            })
            .await;
        client.ack(Op::ArchiveComment { id, archived: true }).await;
    }
    let before = None;
    let history = ClientMessage::LoadHistory { issue, before };
    client.send(Uuid::now_v7(), history).await;
    while !matches!(client.recv().await, ServerMessage::History { .. }) {}
    match round % 3 {
        0 => {
            client
                .send_raw(Message::Binary(vec![0xc1; 64].into()))
                .await;
        }
        1 => client.send_raw(Message::Close(None)).await,
        // The line is cut.
        _ => drop(client),
    }
}

#[sqlx::test(migrations = "../../migrations")]
#[ignore = "runs for LOOMIS_LONG_MIN minutes"]
async fn memory_stays_level(pool: PgPool) {
    let minutes = std::env::var("LOOMIS_LONG_MIN").map_or(5, |text| text.parse().unwrap());
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let mut owner = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    owner.hello(0).await;
    let (project, issue) = new_ids();
    owner
        .ack(project_op(project, "WEB", Visibility::Public))
        .await;
    let states = owner
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
        )
        .await;
    let todo = state_in(&states, StatusCategory::Todo);
    owner.ack(issue_op(issue, project, todo.id, "Login")).await;
    owner.changes_until(is_issue(issue)).await;
    drop(owner);
    let mut people = vec![ada];
    for name in ["bea", "cal", "dev"] {
        people.push(member(&pool, workspace, name, "admin").await);
    }

    let (start, mut held, mut round) = (Instant::now(), Vec::new(), 0);
    let mut looked = Instant::now();
    while start.elapsed() < Duration::from_mins(minutes) {
        let visits = people.iter().map(|user| {
            round += 1;
            visit(&server, &pool, workspace, *user, issue, round)
        });
        futures_util::future::join_all(visits).await;
        if looked.elapsed() >= Duration::from_secs(30) {
            looked = Instant::now();
            held.push(memory());
            println!(
                "{} min, {round} visits: {} MiB",
                start.elapsed().as_secs() / 60,
                held[held.len() - 1]
            );
        }
        // One address may open two connections a second.
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    // The first of three parts warms up.
    let part = held.len() / 3;
    let mean = |held: &[u64]| held.iter().sum::<u64>() / u64::try_from(held.len()).unwrap().max(1);
    let (then, now) = (mean(&held[part..2 * part]), mean(&held[2 * part..]));
    assert!(now <= then + then / 10 + 8, "{then} MiB, then {now} MiB");
}
