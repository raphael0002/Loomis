#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use std::time::Duration;

use common::{Client, member, project_op, scoped_exec, session, start, with_project};
use domain::{
    FILTER_MAX, Filter, Grouping, Layout, Order, Priority, ProjectId, ViewId, Visibility,
    WorkflowStateId,
};
use protocol::{Op, RejectCode, Row, ViewRow};
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

fn save(id: ViewId, project: ProjectId, name: &str) -> Op {
    Op::SaveView {
        id,
        project,
        name: name.into(),
        filter: Filter {
            priorities: vec![Priority::Urgent],
            ..Filter::default()
        },
        grouping: Grouping::Assignee,
        order: Order::Priority,
        layout: Layout::Board,
    }
}

fn new_view() -> ViewId {
    ViewId::from_uuid(Uuid::now_v7())
}

fn views(rows: &[Row]) -> Vec<&ViewRow> {
    rows.iter()
        .filter_map(|row| match row {
            Row::View(view) => Some(view),
            _ => None,
        })
        .collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_owner_saves_replaces_and_archives_a_view_on_every_device(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (mut laptop, project, _) = with_project(&server, &pool, workspace, ada).await;
    let mut desktop = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    desktop.hello(0).await;

    let view = new_view();
    laptop.ack(save(view, project, "  Urgent first ")).await;
    let seen = desktop
        .changes_until(|c| matches!(&c.row, Row::View(v) if v.id == view))
        .await;
    let Some(Row::View(row)) = seen.last().map(|c| &c.row) else {
        panic!("no view row");
    };
    assert_eq!(
        row,
        &ViewRow {
            id: view,
            project,
            owner: ada,
            name: "Urgent first".into(),
            filter: Filter {
                priorities: vec![Priority::Urgent],
                ..Filter::default()
            },
            grouping: Grouping::Assignee,
            order: Order::Priority,
            layout: Layout::Board,
            archived: false,
        }
    );

    laptop.ack(save(view, project, "Renamed")).await;
    laptop
        .ack(Op::ArchiveView {
            id: view,
            archived: true,
        })
        .await;
    let seen = desktop
        .changes_until(|c| matches!(&c.row, Row::View(v) if v.archived))
        .await;
    assert!(
        seen.iter()
            .any(|c| matches!(&c.row, Row::View(v) if v.name == "Renamed")),
        "{seen:?}"
    );
    // Archived views stay out of a fresh device's snapshot; restoring brings it back.
    let mut phone = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    assert_eq!(views(&phone.hello(0).await.rows), Vec::<&ViewRow>::new());
    laptop
        .ack(Op::ArchiveView {
            id: view,
            archived: false,
        })
        .await;
    let mut tablet = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    let restored = tablet.hello(0).await;
    assert_eq!(views(&restored.rows).len(), 1);

    let logged: i64 = {
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_scalar("SELECT count(*) FROM change_log WHERE entity = 'view'")
            .fetch_one(&mut *tx)
            .await
            .unwrap()
    };
    assert_eq!(logged, 4, "save, replace, archive, restore");
}

#[sqlx::test(migrations = "../../migrations")]
async fn nobody_else_receives_a_view(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let (mut a, project, _) = with_project(&server, &pool, workspace, ada).await;
    a.ack(save(new_view(), project, "Mine")).await;

    let mut b = Client::connect(&server, workspace, &session(&pool, bob).await).await;
    let snapshot = b.hello(0).await;
    assert!(views(&snapshot.rows).is_empty(), "{:?}", snapshot.rows);
    a.ack(save(new_view(), project, "Also mine")).await;
    assert!(b.quiet(Duration::from_millis(300)).await, "a view leaked");
    // Catch-up from an old cursor filters the same way.
    let mut late = Client::connect(&server, workspace, &session(&pool, bob).await).await;
    let missed = late.hello(snapshot.up_to).await;
    assert!(!missed.snapshot);
    assert!(
        missed
            .changes
            .iter()
            .all(|c| !matches!(c.row, Row::View(_))),
        "{:?}",
        missed.changes
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_view_goes_with_access_to_its_project(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let mut a = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    a.hello(0).await;
    let private = ProjectId::from_uuid(Uuid::now_v7());
    a.ack(project_op(private, "SEC", Visibility::Private)).await;
    scoped_exec(
        &pool,
        workspace,
        "INSERT INTO project_members (project_id, workspace_id, user_id, role) \
         VALUES ($1, $2, $3, 'member')",
        &[private.as_uuid(), workspace.as_uuid(), bob.as_uuid()],
    )
    .await;

    let mut b = Client::connect(&server, workspace, &session(&pool, bob).await).await;
    b.hello(0).await;
    let view = new_view();
    b.ack(save(view, private, "Secret work")).await;
    let mut fresh = Client::connect(&server, workspace, &session(&pool, bob).await).await;
    assert_eq!(views(&fresh.hello(0).await.rows).len(), 1);

    scoped_exec(
        &pool,
        workspace,
        "DELETE FROM project_members WHERE project_id = $1 AND user_id = $2",
        &[private.as_uuid(), bob.as_uuid()],
    )
    .await;
    let mut again = Client::connect(&server, workspace, &session(&pool, bob).await).await;
    assert_eq!(views(&again.hello(0).await.rows), Vec::<&ViewRow>::new());
    assert_eq!(
        again.reject(save(view, private, "Still mine?")).await,
        RejectCode::NotFound
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn bad_and_foreign_views_are_refused(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let (mut a, project, _) = with_project(&server, &pool, workspace, ada).await;
    a.ack(Op::SetProjectRole {
        project,
        user: bob,
        role: Some(domain::ProjectRole::Member),
    })
    .await;
    let adas = new_view();
    a.ack(save(adas, project, "Ada's")).await;

    let mut b = Client::connect(&server, workspace, &session(&pool, bob).await).await;
    b.hello(0).await;
    assert_eq!(
        b.reject(save(adas, project, "Taken")).await,
        RejectCode::Forbidden
    );
    assert_eq!(
        b.reject(Op::ArchiveView {
            id: adas,
            archived: true
        })
        .await,
        RejectCode::Forbidden
    );
    assert_eq!(
        b.reject(Op::ArchiveView {
            id: new_view(),
            archived: true
        })
        .await,
        RejectCode::NotFound
    );
    for name in ["   ", &"x".repeat(81)] {
        assert_eq!(
            b.reject(save(new_view(), project, name)).await,
            RejectCode::Invalid,
            "{name:?}"
        );
    }
    let huge = Op::SaveView {
        id: new_view(),
        project,
        name: "Huge".into(),
        filter: Filter {
            states: (0..=FILTER_MAX)
                .map(|_| WorkflowStateId::from_uuid(Uuid::now_v7()))
                .collect(),
            ..Filter::default()
        },
        grouping: Grouping::Status,
        order: Order::Manual,
        layout: Layout::List,
    };
    assert_eq!(b.reject(huge).await, RejectCode::Invalid);
    // A view cannot move to another project.
    let mine = new_view();
    b.ack(save(mine, project, "Mine")).await;
    let other = ProjectId::from_uuid(Uuid::now_v7());
    a.ack(project_op(other, "OTH", Visibility::Public)).await;
    a.ack(Op::SetProjectRole {
        project: other,
        user: bob,
        role: Some(domain::ProjectRole::Member),
    })
    .await;
    assert_eq!(
        b.reject(save(mine, other, "Moved")).await,
        RejectCode::Invalid
    );
    // A deleted view is not edited back to life; only its Undo restores it.
    let gone = new_view();
    b.ack(save(gone, project, "Gone")).await;
    b.ack(Op::ArchiveView {
        id: gone,
        archived: true,
    })
    .await;
    assert_eq!(
        b.reject(save(gone, project, "Back?")).await,
        RejectCode::NotFound
    );
    // At most 100 live views per owner and project.
    for n in 1..100 {
        b.ack(save(new_view(), project, &format!("View {n}"))).await;
    }
    assert_eq!(
        b.reject(save(new_view(), project, "One too many")).await,
        RejectCode::Invalid
    );
    b.ack(save(mine, project, "Replacing is fine")).await;
}
