//! A colleague at work on a server run by hand, so that a phone beside it has news:
//! `SEED_SERVER=… SEED_WORKSPACE=… SEED_OWNER=… DATABASE_URL=… cargo test -p mobile --test stir -- --ignored`.
#![allow(clippy::unwrap_used, reason = "a hand-run helper")]

#[path = "../../client/tests/common/mod.rs"]
mod common;

use common::{TempCache, engine, member, session, wait_for};
use domain::{
    CommentId, Day, SortKey, StatusCategory, TimeEntryId, UserId, WorkspaceId, week_start,
};
use protocol::Op;
use uuid::Uuid;

#[tokio::test]
#[ignore = "writes to a server run by hand"]
async fn stir() {
    let server = std::env::var("SEED_SERVER").unwrap().parse().unwrap();
    let url = std::env::var("DATABASE_URL").unwrap();
    let pool = sqlx::PgPool::connect(&url).await.unwrap();
    let given = |name: &str| std::env::var(name).unwrap().parse::<Uuid>().unwrap();
    let workspace = WorkspaceId::from_uuid(given("SEED_WORKSPACE"));
    let owner = UserId::from_uuid(given("SEED_OWNER"));
    let zoe = member(&pool, workspace, "zoe", "admin").await;
    let (token, _) = session(&pool, zoe).await;
    let cache = TempCache::new();
    let desk = engine(server, workspace, zoe, &token, &cache);
    wait_for(&desk, "the tasks", |m| {
        m.issues().any(|i| i.assignee == Some(owner))
    })
    .await;
    let (mine, review) = {
        let model = desk.model();
        let open = |i: &&protocol::IssueRow| i.assignee == Some(owner);
        let mine: Vec<_> = model.issues().filter(open).cloned().collect();
        let of = |project, category| {
            let mut states = model.states();
            states
                .find(|s| s.project == project && s.category == category)
                .unwrap()
                .id
        };
        let review = of(mine[1].project, StatusCategory::Done);
        (mine, review)
    };
    let monday = week_start(Day::from_ms(client::now_ms()));
    let ops = [
        Op::CreateComment {
            id: CommentId::from_uuid(Uuid::now_v7()),
            issue: mine[0].id,
            parent: None,
            body_md: "The new copy is in, can you have a look?".into(),
        },
        Op::MoveIssue {
            id: mine[1].id,
            state: review,
            sort_key: SortKey::between(None, None).unwrap(),
        },
        Op::LogTime {
            id: TimeEntryId::from_uuid(Uuid::now_v7()),
            issue: mine[0].id,
            day: monday,
            minutes: 240,
            note: "Copy".into(),
            billable: true,
            started_ms: None,
        },
        Op::SubmitWeek {
            week_start: monday,
            note: String::new(),
        },
    ];
    for op in ops {
        desk.mutate(op).unwrap();
    }
    wait_for(&desk, "it saved", |m| m.waiting() == 0).await;
    println!("task {} {}", mine[0].id, mine[0].number);
}
