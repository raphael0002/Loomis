#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use domain::{UserId, WorkspaceRole};
use protocol::Op;
use server::{HookReach, Mailer, bootstrap, run_due_jobs_with};
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrations = "../../migrations")]
async fn an_invite_queues_a_mail_with_a_token_and_the_job_sends_it(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, _project, _states) = common::with_project(&server, &pool, workspace, owner).await;
    let dir = std::env::temp_dir().join(format!("loomis-mail-{}", Uuid::now_v7()));
    std::fs::remove_dir_all(&dir).ok();

    ada.ack(Op::InviteMember {
        user: UserId::from_uuid(Uuid::now_v7()),
        email: "dana@example.com".into(),
        name: "Dana".into(),
        role: WorkspaceRole::Member,
    })
    .await;

    // The job worker sends what the invite queued, to the folder this test reads.
    run_due_jobs_with(&pool, Mailer::local(&dir), HookReach::Public)
        .await
        .unwrap();
    let files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    let message = std::fs::read_to_string(&files[0]).unwrap();
    assert!(message.contains("To: dana@example.com"), "{message}");
    assert!(message.contains("invited you to Acme"), "{message}");
    let token = message
        .split("/auth/invite/")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap()
        .to_owned();

    // The link opens, naming the workspace; it grants nothing itself.
    let http = reqwest::Client::new();
    let page = http
        .get(format!("{}/auth/invite/{token}", server.http))
        .send()
        .await
        .unwrap();
    assert_eq!(page.status(), 200);
    let html = page.text().await.unwrap();
    assert!(
        html.contains("Acme") && html.contains("dana@example.com"),
        "{html}"
    );
    // A token nobody made is not found.
    let unknown = http
        .get(format!("{}/auth/invite/nonsense", server.http))
        .send()
        .await
        .unwrap();
    assert_eq!(unknown.status(), 404);

    std::fs::remove_dir_all(&dir).ok();
}

/// An email queued at the very moment the job looks for its next one used to make the job fail,
/// and everything waited two minutes for it.
#[sqlx::test(migrations = "../../migrations")]
async fn emails_queued_while_the_job_runs_all_leave_at_once(pool: PgPool) {
    const PEOPLE: usize = 25;
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut ada, _project, _states) = common::with_project(&server, &pool, workspace, owner).await;
    let dir = std::env::temp_dir().join(format!("loomis-mail-{}", Uuid::now_v7()));
    let (jobs, mailbox) = (pool.clone(), dir.clone());
    let worker = tokio::spawn(async move {
        loop {
            run_due_jobs_with(&jobs, Mailer::local(&mailbox), HookReach::Public)
                .await
                .unwrap();
        }
    });
    for at in 0..PEOPLE {
        ada.ack(Op::InviteMember {
            user: UserId::from_uuid(Uuid::now_v7()),
            email: format!("person{at}@example.com"),
            name: format!("Person {at}"),
            role: WorkspaceRole::Member,
        })
        .await;
    }
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    worker.abort();
    let failed = sqlx::query_scalar::<_, Option<String>>(
        "SELECT last_error FROM jobs WHERE last_error IS NOT NULL",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(failed, Vec::<Option<String>>::new());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), PEOPLE);
    std::fs::remove_dir_all(&dir).ok();
}
