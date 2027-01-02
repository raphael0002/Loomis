#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]

use domain::{
    IssueId, IssueType, Priority, ProjectId, SortKey, UserId, WorkflowStateId, WorkspaceId,
};
use protocol::{Mutation, Op, RejectCode, Row, decode_row};
use server::{MutationError, apply};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

#[derive(Clone, Copy)]
struct Fixture {
    workspace: WorkspaceId,
    user: UserId,
    project: ProjectId,
    state: WorkflowStateId,
}

async fn scoped(pool: &PgPool, workspace: Uuid) -> Transaction<'static, Postgres> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx
}

async fn fixture(pool: &PgPool, slug: &str) -> Fixture {
    let (w, u, p, s) = (
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
        Uuid::now_v7(),
    );
    let mut tx = scoped(pool, w).await;
    for (sql, ids) in [
        (
            "INSERT INTO workspaces (id, name, slug) VALUES ($1, 'W', $3)",
            [w, u],
        ),
        (
            "INSERT INTO users (id, email, name) VALUES ($2, $3 || '@example.com', 'U')",
            [w, u],
        ),
        (
            "INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, 'owner')",
            [w, u],
        ),
    ] {
        sqlx::query(sql)
            .bind(ids[0])
            .bind(ids[1])
            .bind(slug)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO projects (id, workspace_id, key, name, color) VALUES ($1, $2, 'WEB', 'Web', '#5E6AD2')")
        .bind(p)
        .bind(w)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO workflow_states (id, workspace_id, project_id, name, category, sort_key) \
         VALUES ($1, $2, $3, 'Todo', 'todo', 'a0')",
    )
    .bind(s)
    .bind(w)
    .bind(p)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    Fixture {
        workspace: WorkspaceId::from_uuid(w),
        user: UserId::from_uuid(u),
        project: ProjectId::from_uuid(p),
        state: WorkflowStateId::from_uuid(s),
    }
}

struct NewIssue {
    id: IssueId,
    project: ProjectId,
    title: String,
    state: WorkflowStateId,
    assignee: Option<UserId>,
    sort_key: SortKey,
}

fn new_issue(f: Fixture, title: &str, sort_key: SortKey) -> NewIssue {
    NewIssue {
        id: IssueId::from_uuid(Uuid::now_v7()),
        project: f.project,
        title: title.into(),
        state: f.state,
        assignee: Some(f.user),
        sort_key,
    }
}

/// Creates an issue through the sync mutation path; returns (number, `sync_id`).
async fn create_issue(
    pool: &PgPool,
    workspace: WorkspaceId,
    actor: UserId,
    issue: NewIssue,
) -> Result<(u32, i64), MutationError> {
    let op = Op::CreateIssue {
        id: issue.id,
        project: issue.project,
        title: issue.title,
        description_md: String::new(),
        state: issue.state,
        issue_type: IssueType::Task,
        priority: Priority::Medium,
        assignee: issue.assignee,
        sort_key: issue.sort_key,
    };
    let applied = apply(
        pool,
        workspace,
        actor,
        None,
        Mutation {
            id: Uuid::now_v7(),
            op,
        },
    )
    .await?;
    let Row::Issue(row) = &applied.changes[0].row else {
        panic!("not an issue row")
    };
    Ok((row.number, applied.sync_id))
}

fn rejected(result: Result<(u32, i64), MutationError>) -> RejectCode {
    match result {
        Err(MutationError::Rejected(code)) => code,
        other => panic!("expected a reject, got {other:?}"),
    }
}

fn key() -> SortKey {
    SortKey::spread(1).unwrap().remove(0)
}

async fn log_count(pool: &PgPool, f: Fixture) -> i64 {
    let mut tx = scoped(pool, f.workspace.as_uuid()).await;
    sqlx::query_scalar("SELECT count(*) FROM change_log")
        .fetch_one(&mut *tx)
        .await
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn rls_isolates_workspaces(pool: PgPool) {
    let a = fixture(&pool, "alpha").await;
    let b = fixture(&pool, "beta").await;

    let mut tx = scoped(&pool, a.workspace.as_uuid()).await;
    let seen: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM projects")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(seen, [a.project.as_uuid()]);
    let workspaces: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM workspaces")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(workspaces, [a.workspace.as_uuid()]);
    let foreign = sqlx::query(
        "INSERT INTO projects (id, workspace_id, key, name, color) VALUES ($1, $2, 'BAD', 'x', '#000000')",
    )
    .bind(Uuid::now_v7())
    .bind(b.workspace.as_uuid())
    .execute(&mut *tx)
    .await;
    assert!(foreign.is_err(), "insert into another workspace must fail");
    tx.rollback().await.unwrap();

    for table in [
        "workspaces",
        "memberships",
        "projects",
        "workflow_states",
        "issues",
        "change_log",
        "mutations",
    ] {
        let count: i64 =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(count, 0, "{table} visible without a workspace");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_user_reads_only_their_own_memberships_across_workspaces(pool: PgPool) {
    let a = fixture(&pool, "alpha").await;
    fixture(&pool, "beta").await;
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.user_id', $1, true)")
        .bind(a.user.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let workspaces: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM workspaces")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(workspaces, [a.workspace.as_uuid()]);
    let members: i64 = sqlx::query_scalar("SELECT count(*) FROM memberships")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(members, 1);
    let projects: i64 = sqlx::query_scalar("SELECT count(*) FROM projects")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(
        projects, 0,
        "user scope reads memberships and workspaces only"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn foreign_projects_and_states_are_not_found(pool: PgPool) {
    let a = fixture(&pool, "alpha").await;
    let b = fixture(&pool, "beta").await;
    let mut wrong_project = new_issue(a, "x", key());
    wrong_project.project = b.project;
    wrong_project.state = b.state;
    assert_eq!(
        rejected(create_issue(&pool, a.workspace, a.user, wrong_project).await),
        RejectCode::NotFound
    );

    let mut wrong_state = new_issue(a, "x", key());
    wrong_state.state = b.state;
    assert_eq!(
        rejected(create_issue(&pool, a.workspace, a.user, wrong_state).await),
        RejectCode::NotFound
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn fifty_concurrent_creates_get_unique_ordered_numbers(pool: PgPool) {
    let f = fixture(&pool, "alpha").await;
    let tasks: Vec<_> = SortKey::spread(50)
        .unwrap()
        .into_iter()
        .enumerate()
        .map(|(i, key)| {
            let pool = pool.clone();
            tokio::spawn(async move {
                create_issue(
                    &pool,
                    f.workspace,
                    f.user,
                    new_issue(f, &format!("Issue {i}"), key),
                )
                .await
            })
        })
        .collect();
    let mut created = Vec::new();
    for task in tasks {
        created.push(task.await.unwrap().unwrap());
    }
    let mut numbers: Vec<u32> = created.iter().map(|c| c.0).collect();
    numbers.sort_unstable();
    assert_eq!(numbers, (1..=50).collect::<Vec<_>>());

    let mut tx = scoped(&pool, f.workspace.as_uuid()).await;
    let counter: i32 = sqlx::query_scalar("SELECT issue_counter FROM projects")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(counter, 50);
    let log: Vec<(i64, Uuid, Vec<u8>)> =
        sqlx::query_as("SELECT sync_id, entity_id, payload FROM change_log ORDER BY sync_id")
            .fetch_all(&mut *tx)
            .await
            .unwrap();
    assert_eq!(log.len(), 50);
    for (expected_number, (sync_id, entity_id, payload)) in (1..).zip(&log) {
        let Row::Issue(issue) = decode_row(payload).unwrap() else {
            panic!("not an issue row")
        };
        assert_eq!(issue.id.as_uuid(), *entity_id);
        assert_eq!(
            issue.number, expected_number,
            "sync_id order must equal commit order"
        );
        assert!(created.contains(&(expected_number, *sync_id)));
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn change_log_is_append_only(pool: PgPool) {
    let f = fixture(&pool, "alpha").await;
    create_issue(&pool, f.workspace, f.user, new_issue(f, "x", key()))
        .await
        .unwrap();
    // Deletes are retention's (0023); rewriting history stays refused.
    for sql in ["UPDATE change_log SET op = 'update'", "TRUNCATE change_log"] {
        let mut tx = scoped(&pool, f.workspace.as_uuid()).await;
        assert!(sqlx::query(sql).execute(&mut *tx).await.is_err(), "{sql}");
    }
    assert_eq!(log_count(&pool, f).await, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn users_must_be_members_of_the_workspace(pool: PgPool) {
    let a = fixture(&pool, "alpha").await;
    let b = fixture(&pool, "beta").await;
    let mut foreign_assignee = new_issue(a, "x", key());
    foreign_assignee.assignee = Some(b.user);
    assert_eq!(
        rejected(create_issue(&pool, a.workspace, a.user, foreign_assignee).await),
        RejectCode::Invalid
    );
    assert_eq!(
        rejected(create_issue(&pool, a.workspace, b.user, new_issue(a, "x", key())).await),
        RejectCode::Forbidden
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn parent_must_be_in_the_same_project(pool: PgPool) {
    let a = fixture(&pool, "alpha").await;
    let b = fixture(&pool, "beta").await;
    let parent = new_issue(b, "parent", key());
    let parent_id = parent.id.as_uuid();
    create_issue(&pool, b.workspace, b.user, parent)
        .await
        .unwrap();
    let child = new_issue(a, "child", key());
    let child_id = child.id.as_uuid();
    create_issue(&pool, a.workspace, a.user, child)
        .await
        .unwrap();
    let mut tx = scoped(&pool, a.workspace.as_uuid()).await;
    for parent in [parent_id, child_id] {
        let result = sqlx::query("UPDATE issues SET parent_id = $1 WHERE id = $2")
            .bind(parent)
            .bind(child_id)
            .execute(&mut *tx)
            .await;
        assert!(result.is_err(), "parent {parent} accepted");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn failures_are_typed_and_leave_nothing_behind(pool: PgPool) {
    let f = fixture(&pool, "alpha").await;
    let issue = new_issue(f, "x", key());
    let mut duplicate = new_issue(f, "y", key());
    duplicate.id = issue.id;
    create_issue(&pool, f.workspace, f.user, issue)
        .await
        .unwrap();
    assert_eq!(
        rejected(create_issue(&pool, f.workspace, f.user, duplicate).await),
        RejectCode::Conflict
    );

    let empty_title = new_issue(f, "", key());
    assert_eq!(
        rejected(create_issue(&pool, f.workspace, f.user, empty_title).await),
        RejectCode::Invalid
    );

    let mut tx = scoped(&pool, f.workspace.as_uuid()).await;
    sqlx::query("UPDATE workflow_states SET archived_at = now()")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let archived_state = new_issue(f, "z", key());
    assert_eq!(
        rejected(create_issue(&pool, f.workspace, f.user, archived_state).await),
        RejectCode::NotFound
    );

    let mut missing_project = new_issue(f, "z", key());
    missing_project.project = ProjectId::from_uuid(Uuid::now_v7());
    assert_eq!(
        rejected(create_issue(&pool, f.workspace, f.user, missing_project).await),
        RejectCode::NotFound
    );

    assert_eq!(log_count(&pool, f).await, 1);
    let mut tx = scoped(&pool, f.workspace.as_uuid()).await;
    let counter: i32 = sqlx::query_scalar("SELECT issue_counter FROM projects")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(counter, 1, "failed creates must not consume numbers");
    let mutations: i64 = sqlx::query_scalar("SELECT count(*) FROM mutations")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(mutations, 1, "rejected mutations are not recorded");
}

#[sqlx::test(migrations = "../../migrations")]
async fn workspace_setting_does_not_leak_across_pooled_connections(pool: PgPool) {
    let f = fixture(&pool, "alpha").await;
    for _ in 0..20 {
        create_issue(&pool, f.workspace, f.user, new_issue(f, "x", key()))
            .await
            .unwrap();
        let visible: i64 = sqlx::query_scalar("SELECT count(*) FROM issues")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(visible, 0);
    }
}

/// Snapshot and permission reads filter by tenant only through RLS. Each must reach its rows by
/// index, or every connect scans all workspaces' rows and slows as the database grows.
#[sqlx::test(migrations = "../../migrations")]
async fn tenant_reads_use_an_index(pool: PgPool) {
    let f = fixture(&pool, "plans").await;
    let reads = [
        "SELECT id, key, name FROM projects ORDER BY created_at",
        "SELECT id, project_id, name FROM workflow_states WHERE archived_at IS NULL ORDER BY project_id, sort_key",
        "SELECT id, project_id, number FROM issues ORDER BY project_id, number",
    ];
    for read in reads {
        let mut tx = scoped(&pool, f.workspace.as_uuid()).await;
        sqlx::query("SET LOCAL enable_seqscan = off")
            .execute(&mut *tx)
            .await
            .unwrap();
        let plan: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("EXPLAIN {read}")))
            .fetch_all(&mut *tx)
            .await
            .unwrap();
        let plan = plan.join("\n");
        let by_tenant = plan
            .lines()
            .any(|line| line.contains("Index Cond") && line.contains("workspace_id ="));
        assert!(by_tenant, "{read}\nreads every workspace:\n{plan}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_ordinary_role_may_serve(pool: PgPool) {
    server::check_role(&pool).await.unwrap();
}

/// A workspace from before 0040 gets the right to tell everyone for its leads, through forced RLS,
/// and a database that has 0040 still takes 0039, which comes from another branch.
#[sqlx::test(migrations = false)]
async fn a_database_from_before_better_messages_catches_up(pool: PgPool) {
    use sqlx::migrate::{Migration, MigrationType, Migrator};
    let of = |migrations: Vec<Migration>| {
        let mut some = Migrator::DEFAULT;
        some.migrations = migrations.into();
        some
    };
    let all: Vec<_> = sqlx::migrate!("../../migrations").iter().cloned().collect();
    let before = all.iter().filter(|m| m.version < 39).cloned().collect();
    of(before).run(&pool).await.unwrap();
    let f = fixture(&pool, "old").await;
    let role = |kind: &'static str| {
        let pool = pool.clone();
        async move {
            let mut tx = scoped(&pool, f.workspace.as_uuid()).await;
            sqlx::query_scalar::<_, Option<String>>(
                "SELECT levels->>'TellEveryone' FROM roles WHERE kind = $1",
            )
            .bind(kind)
            .fetch_one(&mut *tx)
            .await
            .unwrap()
        }
    };
    assert_eq!(role("owner").await, None);
    let without = all.iter().filter(|m| m.version != 39).cloned().collect();
    of(without).run(&pool).await.unwrap();
    for (kind, level) in [
        ("owner", Some("All")),
        ("admin", Some("All")),
        ("team_lead", Some("All")),
        ("member", None),
        ("guest", None),
    ] {
        assert_eq!(role(kind).await.as_deref(), level, "{kind}");
    }

    let mut both = all;
    if !both.iter().any(|m| m.version == 39) {
        let voice = "ALTER TABLE channels \
                     ADD COLUMN voice boolean NOT NULL DEFAULT false, \
                     ADD CONSTRAINT channels_voice_check CHECK (NOT (voice AND kind = 'direct'));";
        let voice = sqlx::SqlSafeStr::into_sql_str(voice);
        let kind = MigrationType::Simple;
        both.push(Migration::new(39, "voice".into(), kind, voice, false));
        both.sort();
    }
    of(both).run(&pool).await.unwrap();
    let voice: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_name = 'channels' AND column_name = 'voice'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(voice, 1);
}

/// New workspaces are seeded by the database, and the domain says the same.
#[sqlx::test(migrations = "../../migrations")]
async fn the_first_roles_are_the_ones_the_domain_knows(pool: PgPool) {
    let f = fixture(&pool, "new").await;
    let mut tx = scoped(&pool, f.workspace.as_uuid()).await;
    let roles: Vec<(String, String)> = sqlx::query_as("SELECT kind, levels::text FROM roles")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    let kinds = [
        ("owner", domain::RoleKind::Owner),
        ("admin", domain::RoleKind::Admin),
        ("team_lead", domain::RoleKind::TeamLead),
        ("member", domain::RoleKind::Member),
        ("guest", domain::RoleKind::Guest),
    ];
    assert_eq!(roles.len(), kinds.len());
    for (name, kind) in kinds {
        let (_, levels) = roles.iter().find(|(stored, _)| stored == name).unwrap();
        let stored: domain::Rights = serde_json::from_str(levels).unwrap();
        assert_eq!(stored, kind.rights(), "{name}");
    }
}

/// A migration changes roles without a line in the change log, so an app that was away would keep
/// the rights it knew.
#[sqlx::test(migrations = false)]
async fn a_migration_tells_every_role_once(pool: PgPool) {
    let mut before = sqlx::migrate::Migrator::DEFAULT;
    before.migrations = sqlx::migrate!("../../migrations")
        .iter()
        .filter(|migration| migration.version < 44)
        .cloned()
        .collect();
    before.run(&pool).await.unwrap();
    let f = fixture(&pool, "old").await;
    // Every workspace that `bootstrap` makes has this job.
    sqlx::query(
        "INSERT INTO jobs (id, workspace_id, kind, run_at) VALUES ($1, $2, 'nightly', now())",
    )
    .bind(Uuid::now_v7())
    .bind(f.workspace.as_uuid())
    .execute(&pool)
    .await
    .unwrap();
    let told = || {
        let pool = pool.clone();
        async move {
            let mut tx = scoped(&pool, f.workspace.as_uuid()).await;
            sqlx::query_scalar::<_, Vec<u8>>(
                "SELECT payload FROM change_log WHERE entity = 'role' ORDER BY sync_id",
            )
            .fetch_all(&mut *tx)
            .await
            .unwrap()
        }
    };
    assert_eq!(told().await.len(), 0);

    server::migrate(&pool).await.unwrap();
    let rows = told().await;
    assert_eq!(rows.len(), 5);
    let calls = rows.iter().filter(|row| {
        let protocol::Row::Role(role) = protocol::decode_row(row).unwrap() else {
            panic!("a role");
        };
        role.rights.level(domain::Permission::CallPeople) == domain::Level::All
    });
    assert_eq!(calls.count(), 4, "every role but a guest's");

    server::migrate(&pool).await.unwrap();
    assert_eq!(told().await.len(), 5, "nothing new to tell");
}
