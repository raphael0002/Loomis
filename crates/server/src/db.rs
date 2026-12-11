//! PostgreSQL access. Every write runs in one transaction that sets the RLS workspace, takes the
//! workspace write lock, changes rows and appends to `change_log`.
use std::time::Duration;

use domain::{
    IssueId, IssueType, MembershipStatus, Priority, ProjectId, SortKey, UserId, WorkflowStateId,
    WorkspaceId, WorkspaceRole,
};
use protocol::{IssueRow, MemberRow, Row, encode_row};
use sqlx::{PgPool, Postgres, Transaction, error::ErrorKind, postgres::PgPoolOptions};
use uuid::Uuid;

const POOL_SIZE: u32 = 20;
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);
/// `users.name` limit in the schema.
const MAX_NAME: usize = 100;

/// Client-caused failures get their own variants so callers can reject instead of failing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DbError {
    #[error("project not found")]
    ProjectNotFound,
    #[error("workflow state not found in this project")]
    StateNotFound,
    #[error("already exists")]
    Conflict,
    #[error("references a row outside this workspace")]
    InvalidReference,
    #[error("value out of range")]
    Invalid,
    #[error("database: {0}")]
    Sql(sqlx::Error),
    #[error("migration: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("change payload: {0}")]
    Payload(#[from] protocol::ProtocolError),
}

impl From<sqlx::Error> for DbError {
    fn from(error: sqlx::Error) -> Self {
        match error
            .as_database_error()
            .map(sqlx::error::DatabaseError::kind)
        {
            Some(ErrorKind::UniqueViolation) => Self::Conflict,
            Some(ErrorKind::ForeignKeyViolation) => Self::InvalidReference,
            Some(ErrorKind::CheckViolation | ErrorKind::NotNullViolation) => Self::Invalid,
            _ => Self::Sql(error),
        }
    }
}

pub async fn connect(url: &str) -> Result<PgPool, DbError> {
    let pool = PgPoolOptions::new()
        .max_connections(POOL_SIZE)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect(url)
        .await?;
    Ok(pool)
}

pub async fn migrate(pool: &PgPool) -> Result<(), DbError> {
    sqlx::migrate!("../../migrations").run(pool).await?;
    Ok(())
}

/// A new issue as requested by a client; the server assigns its number.
pub struct NewIssue {
    pub id: IssueId,
    pub project: ProjectId,
    pub title: String,
    pub description_md: String,
    pub state: WorkflowStateId,
    pub issue_type: IssueType,
    pub priority: Priority,
    pub assignee: Option<UserId>,
    pub sort_key: SortKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreatedIssue {
    pub number: u32,
    pub sync_id: i64,
}

/// Inserts an issue with the project's next number and logs the change, atomically.
pub async fn create_issue(
    pool: &PgPool,
    workspace: WorkspaceId,
    actor: UserId,
    issue: NewIssue,
) -> Result<CreatedIssue, DbError> {
    let mut tx = begin_write(pool, workspace).await?;
    let counter = sqlx::query_scalar!(
        "UPDATE projects SET issue_counter = issue_counter + 1 \
         WHERE id = $1 AND archived_at IS NULL RETURNING issue_counter",
        issue.project.as_uuid()
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(DbError::ProjectNotFound)?;
    // The column's CHECK keeps the counter non-negative, and it was just incremented.
    let number = counter.unsigned_abs();
    sqlx::query_scalar!(
        r#"SELECT 1 AS "found!" FROM workflow_states
           WHERE id = $1 AND project_id = $2 AND archived_at IS NULL"#,
        issue.state.as_uuid(),
        issue.project.as_uuid()
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(DbError::StateNotFound)?;
    sqlx::query!(
        "INSERT INTO issues (id, workspace_id, project_id, number, title, description_md, \
         state_id, type, priority, assignee_id, creator_id, sort_key) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        issue.id.as_uuid(),
        workspace.as_uuid(),
        issue.project.as_uuid(),
        counter,
        issue.title,
        issue.description_md,
        issue.state.as_uuid(),
        issue_type_sql(issue.issue_type),
        i16::from(issue.priority.as_u8()),
        issue.assignee.map(UserId::as_uuid),
        actor.as_uuid(),
        issue.sort_key.as_str(),
    )
    .execute(&mut *tx)
    .await?;
    let row = Row::Issue(IssueRow {
        id: issue.id,
        project: issue.project,
        number,
        title: issue.title,
        description_md: issue.description_md,
        state: issue.state,
        issue_type: issue.issue_type,
        priority: issue.priority,
        assignee: issue.assignee,
        sort_key: issue.sort_key,
        archived: false,
    });
    let sync_id = log_change(
        &mut tx,
        workspace,
        Some(issue.project),
        actor,
        &row,
        issue.id.as_uuid(),
        "insert",
    )
    .await?;
    tx.commit().await?;
    Ok(CreatedIssue { number, sync_id })
}

/// Creates a workspace with its first owner, who can then sign in with that email. Run once per
/// workspace from the server binary.
pub async fn bootstrap(
    pool: &PgPool,
    email: &str,
    slug: &str,
    workspace_name: &str,
) -> Result<(WorkspaceId, UserId), DbError> {
    let email = email.trim().to_lowercase();
    let local_part = email.split('@').next().unwrap_or_default();
    let name: String = local_part.chars().take(MAX_NAME).collect();
    let workspace = WorkspaceId::from_uuid(Uuid::now_v7());
    let mut tx = begin_write(pool, workspace).await?;
    sqlx::query!(
        "INSERT INTO workspaces (id, name, slug) VALUES ($1, $2, $3)",
        workspace.as_uuid(),
        workspace_name,
        slug
    )
    .execute(&mut *tx)
    .await?;
    // The same person may own several workspaces: an existing user is reused, not duplicated.
    let user = sqlx::query_scalar!(
        "INSERT INTO users (id, email, name) VALUES ($1, $2, $3) \
         ON CONFLICT (email) DO UPDATE SET email = EXCLUDED.email RETURNING id",
        Uuid::now_v7(),
        email,
        name
    )
    .fetch_one(&mut *tx)
    .await?;
    let user = UserId::from_uuid(user);
    sqlx::query!(
        "INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, 'owner')",
        workspace.as_uuid(),
        user.as_uuid()
    )
    .execute(&mut *tx)
    .await?;
    let row = Row::Member(MemberRow {
        user,
        name,
        role: WorkspaceRole::Owner,
        status: MembershipStatus::Active,
    });
    log_change(
        &mut tx,
        workspace,
        None,
        user,
        &row,
        user.as_uuid(),
        "insert",
    )
    .await?;
    tx.commit().await?;
    Ok((workspace, user))
}

/// Scopes RLS to `workspace` and serializes its writers, so `sync_id` order is commit order.
/// Every write must start here. Timeouts stop one stuck writer from parking the whole pool.
async fn begin_write(
    pool: &PgPool,
    workspace: WorkspaceId,
) -> Result<Transaction<'static, Postgres>, DbError> {
    let mut tx = pool.begin().await?;
    // Runtime query: `pg_advisory_xact_lock` returns `void`, which the checked macros reject.
    sqlx::query(
        "SELECT set_config('lock_timeout', '5s', true), \
         set_config('statement_timeout', '15s', true), \
         set_config('idle_in_transaction_session_timeout', '30s', true), \
         set_config('app.workspace_id', $1, true), \
         pg_advisory_xact_lock(hashtextextended($1, 0))",
    )
    .bind(workspace.to_string())
    .execute(&mut *tx)
    .await?;
    Ok(tx)
}

async fn log_change(
    tx: &mut Transaction<'static, Postgres>,
    workspace: WorkspaceId,
    project: Option<ProjectId>,
    actor: UserId,
    row: &Row,
    entity_id: Uuid,
    op: &str,
) -> Result<i64, DbError> {
    let entity = match row {
        Row::Project(_) => "project",
        Row::State(_) => "workflow_state",
        Row::Issue(_) => "issue",
        Row::Member(_) => "member",
        Row::Unknown => return Err(protocol::ProtocolError::Malformed.into()),
    };
    let sync_id = sqlx::query_scalar!(
        "INSERT INTO change_log (workspace_id, project_id, entity, entity_id, op, payload, actor_id) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING sync_id",
        workspace.as_uuid(),
        project.map(ProjectId::as_uuid),
        entity,
        entity_id,
        op,
        encode_row(row)?,
        actor.as_uuid(),
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(sync_id)
}

fn issue_type_sql(issue_type: IssueType) -> &'static str {
    match issue_type {
        IssueType::Task => "task",
        IssueType::Bug => "bug",
        IssueType::Feature => "feature",
        IssueType::Improvement => "improvement",
    }
}
