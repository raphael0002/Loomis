//! PostgreSQL access. Every write runs in one transaction that sets the RLS workspace, takes the
//! workspace write lock, changes rows and appends to `change_log`.
use std::{net::IpAddr, sync::LazyLock, time::Duration};

use domain::{
    Actor, AttachmentId, Closed, CommentId, CycleId, Day, EntryRules, Filter, FolderId, GitLinkId,
    Grouping, Health, InvitationId, IssueId, IssueType, LabelId, Layout, Link, LinkRule,
    LinkedMoves, MembershipStatus, MilestoneId, MilestoneKind, NotificationId, Order, Permission,
    PictureId, PlanItem, Priority, ProjectId, ProjectRole, Reaction, RecurringId, RepoId, Rights,
    RoleId, RoleKind, SignIn, SortKey, StatusCategory, TemplateId, TimeEntryId, UserId, ViewId,
    Visibility, WorkflowStateId, WorkspaceId, WorkspaceRole,
};
use protocol::{
    ActivityField, AttachmentRow, CalendarRow, CommentRow, CycleRow, DayOff, FolderRow, GitChecks,
    GitKind, GitLinkRow, GitState, InvitationRow, InvitationState, IssueRow, LinkState, MAX_FRAME,
    MemberRow, MilestoneRow, NotificationKind, NotificationRow, ProjectRow, Provider, RecurringRow,
    RepoRow, RoleRow, Row, TemplateRow, TimeEntryRow, TimeSource, ViewRow, WebhookKind,
    WorkspaceEmoji, WorkspaceRow, encode_row,
};
use sqlx::{PgExecutor, PgPool, Postgres, Transaction, error::ErrorKind, postgres::PgPoolOptions};
use uuid::Uuid;

use crate::limit::Shares;

/// The largest row that is stored: it still has to fit in a message to the apps, with what goes
/// around it.
const STORED_MAX: usize = MAX_FRAME - 16 * 1024;
const POOL_SIZE: u32 = 20;
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a write waits for the others in its workspace, and how long the first of them pauses
/// between tries.
const WRITE_WAIT: Duration = Duration::from_secs(5);
const WRITE_PAUSE: Duration = Duration::from_millis(5);
/// The writes that wait, in order: only the first of a workspace asks for a connection.
static WRITERS: LazyLock<Shares<WorkspaceId>> = LazyLock::new(|| Shares::new(1));
/// `users.name` limit in the schema.
const MAX_NAME: usize = 100;

pub(crate) type Tx = Transaction<'static, Postgres>;

/// Client-caused failures get their own variants so callers can reject instead of failing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DbError {
    #[error("already exists")]
    Conflict,
    #[error("references a row outside this workspace")]
    InvalidReference,
    #[error("value out of range")]
    Invalid,
    /// Others write in the workspace for longer than a write waits.
    #[error("the workspace is busy")]
    Busy,
    #[error("unexpected stored {0}")]
    Stored(&'static str),
    #[error("database: {0}")]
    Sql(sqlx::Error),
    #[error("DATABASE_URL names a role that skips row security; use an ordinary, owning role")]
    Role,
    #[error("migration: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("files folder: {0}")]
    Files(#[source] std::io::Error),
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

impl DbError {
    /// Whether retrying cannot help: Postgres refused the statement for what it is (bad data, a
    /// constraint, a missing column or right, an unsupported feature, a trigger's raise), the row
    /// it needs is gone, or the stored data or payload is bad. Locks, timeouts, I/O and lost
    /// connections may pass on a retry. The transaction was rolled back, so nothing landed.
    pub(crate) fn permanent(&self) -> bool {
        match self {
            Self::Sql(
                sqlx::Error::RowNotFound
                | sqlx::Error::Decode(_)
                | sqlx::Error::ColumnDecode { .. }
                | sqlx::Error::Encode(_),
            )
            | Self::Stored(_)
            | Self::Payload(_) => true,
            Self::Sql(error) => error
                .as_database_error()
                .and_then(sqlx::error::DatabaseError::code)
                .is_some_and(|code| {
                    matches!(
                        code.get(..2),
                        Some("21" | "22" | "23" | "27" | "42" | "44" | "0A" | "P0")
                    )
                }),
            Self::Conflict
            | Self::InvalidReference
            | Self::Invalid
            | Self::Busy
            | Self::Role
            | Self::Migrate(_)
            | Self::Files(_) => false,
        }
    }
}

pub async fn connect(url: &str) -> Result<PgPool, DbError> {
    let pool = PgPoolOptions::new()
        .max_connections(POOL_SIZE)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect(url)
        .await?;
    if elsewhere(pool.connect_options().get_host()) {
        let encrypted: bool =
            sqlx::query_scalar("SELECT ssl FROM pg_stat_ssl WHERE pid = pg_backend_pid()")
                .fetch_one(&pool)
                .await?;
        if !encrypted {
            tracing::warn!(
                "the database is reached over a network without encryption: turn on ssl in \
                 PostgreSQL, and end DATABASE_URL with ?sslmode=verify-full"
            );
        }
    }
    Ok(pool)
}

/// Whether the way to `host` leaves this computer and its private network. A name without a dot is
/// one that a container finds its neighbours by.
fn elsewhere(host: &str) -> bool {
    match host.trim_matches(['[', ']']).parse() {
        Ok(IpAddr::V4(ip)) => !ip.is_loopback() && !ip.is_private(),
        Ok(IpAddr::V6(ip)) => !ip.is_loopback() && !ip.is_unique_local(),
        Err(_) => host.contains('.') && !host.starts_with('/'),
    }
}

/// Refuses a role that Postgres lets past row security, such as the superuser hosting panels hand
/// out: one workspace's rows would be another's to read.
pub async fn check_role(pool: &PgPool) -> Result<(), DbError> {
    let skips: bool = sqlx::query_scalar(
        "SELECT rolsuper OR rolbypassrls FROM pg_roles WHERE rolname = current_user",
    )
    .fetch_one(pool)
    .await?;
    if skips { Err(DbError::Role) } else { Ok(()) }
}

pub async fn migrate(pool: &PgPool) -> Result<(), DbError> {
    sqlx::migrate!("../../migrations").run(pool).await?;
    let workspaces = sqlx::query_scalar!("SELECT workspace_id FROM jobs WHERE kind = 'nightly'")
        .fetch_all(pool)
        .await?;
    for workspace in workspaces {
        tell_roles(pool, WorkspaceId::from_uuid(workspace)).await?;
    }
    Ok(())
}

/// Logs every role without a change since the last migration. A migration may give roles rights
/// and writes no change of its own, so an app that knew the roles before would keep the old ones.
async fn tell_roles(pool: &PgPool, workspace: WorkspaceId) -> Result<(), DbError> {
    let mut tx = begin_write(pool, workspace).await?;
    let told = sqlx::query_scalar!(
        "SELECT entity_id FROM change_log WHERE entity = 'role' \
         AND created_at > (SELECT max(installed_on) FROM _sqlx_migrations)"
    )
    .fetch_all(&mut *tx)
    .await?;
    for role in role_rows(&mut tx, None).await? {
        let id = role.id.as_uuid();
        if !told.contains(&id) {
            let row = Row::Role(role);
            log_change(&mut tx, workspace, None, None, &row, id, "update").await?;
        }
    }
    tx.commit().await?;
    Ok(())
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
    if !create_workspace(&mut tx, workspace, workspace_name, slug, user).await? {
        return Err(DbError::Conflict);
    }
    tx.commit().await?;
    Ok((workspace, user))
}

/// Makes the transaction's workspace, with `owner` in it; false when `slug` is taken.
pub(crate) async fn create_workspace(
    tx: &mut Tx,
    workspace: WorkspaceId,
    name: &str,
    slug: &str,
    owner: UserId,
) -> Result<bool, DbError> {
    let made = sqlx::query!(
        "INSERT INTO workspaces (id, name, slug) VALUES ($1, $2, $3) \
         ON CONFLICT (slug) DO NOTHING",
        workspace.as_uuid(),
        name,
        slug
    )
    .execute(&mut **tx)
    .await?;
    if made.rows_affected() == 0 {
        return Ok(false);
    }
    crate::jobs::schedule_nightly(tx, workspace).await?;
    sqlx::query!(
        "INSERT INTO memberships (workspace_id, user_id, role, can_view_financials) \
         VALUES ($1, $2, 'owner', true)",
        workspace.as_uuid(),
        owner.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    let row = member_row(tx, owner)
        .await?
        .ok_or(DbError::Stored("owner"))?;
    let (row, entity) = (Row::Member(row), owner.as_uuid());
    log_change(tx, workspace, None, Some(owner), &row, entity, "insert").await?;
    Ok(true)
}

/// `user`'s roles in the workspaces they are active in. Holds their account until the transaction
/// ends, so of two workspaces they make at once the second is counted with the first.
pub(crate) async fn roles_everywhere(
    tx: &mut Tx,
    user: UserId,
) -> Result<Vec<WorkspaceRole>, DbError> {
    sqlx::query!(
        "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE",
        user.as_uuid()
    )
    .fetch_one(&mut **tx)
    .await?;
    let see_as = "SELECT set_config('app.user_id', $1, true)";
    // RLS `self` policy: this user's own memberships, across workspaces.
    sqlx::query(see_as)
        .bind(user.to_string())
        .execute(&mut **tx)
        .await?;
    let roles = sqlx::query_scalar!(
        "SELECT role FROM memberships WHERE user_id = $1 AND status = 'active'",
        user.as_uuid()
    )
    .fetch_all(&mut **tx)
    .await?;
    // The rest of the transaction sees its own workspace only.
    sqlx::query(see_as).bind("").execute(&mut **tx).await?;
    roles.iter().map(|role| workspace_role(role)).collect()
}

/// Scopes RLS to `workspace` and serializes its writers, so `sync_id` order is commit order.
/// Every write must start here. Timeouts stop one stuck writer from parking the whole pool.
pub(crate) async fn begin_write(pool: &PgPool, workspace: WorkspaceId) -> Result<Tx, DbError> {
    // One round trip: BEGIN and the settings travel as one simple query. The id is a typed
    // UUID, so formatting it into SQL cannot inject anything.
    let begin = format!(
        "BEGIN; SELECT set_config('lock_timeout', '5s', true), \
         set_config('statement_timeout', '15s', true), \
         set_config('idle_in_transaction_session_timeout', '30s', true), \
         set_config('app.workspace_id', '{workspace}', true)"
    );
    let turns = WRITERS.of(workspace);
    let first = async {
        let _first = turns.acquire().await.map_err(|_| DbError::Busy)?;
        first_write(pool, workspace, &begin).await
    };
    tokio::time::timeout(WRITE_WAIT, first)
        .await
        .unwrap_or(Err(DbError::Busy))
}

/// Tries until no other write runs in `workspace`.
async fn first_write(pool: &PgPool, workspace: WorkspaceId, begin: &str) -> Result<Tx, DbError> {
    loop {
        let mut tx = pool
            .begin_with(sqlx::AssertSqlSafe(begin.to_owned()))
            .await?;
        let mine = sqlx::query_scalar!(
            r#"SELECT pg_try_advisory_xact_lock(hashtextextended($1, 0)) AS "mine!""#,
            workspace.to_string()
        )
        .fetch_one(&mut *tx)
        .await?;
        if mine {
            return Ok(tx);
        }
        // The connection is for everyone; whoever waits holds none.
        tx.rollback().await?;
        tokio::time::sleep(WRITE_PAUSE).await;
    }
}

/// A background job's transaction in `workspace`: scoped like a write, but without the writer
/// lock, so a long job never holds up people's edits; every query sees one instant. Only for
/// what no client is sent.
pub(crate) async fn begin_job(pool: &PgPool, workspace: WorkspaceId) -> Result<Tx, DbError> {
    let begin = format!(
        "BEGIN ISOLATION LEVEL REPEATABLE READ; SELECT set_config('lock_timeout', '2s', true), \
         set_config('statement_timeout', '60s', true), \
         set_config('app.workspace_id', '{workspace}', true)"
    );
    Ok(pool.begin_with(sqlx::AssertSqlSafe(begin)).await?)
}

/// A transaction in `workspace` like [`begin_job`], but each query sees what was committed before
/// it: two that enter the content of the same file, or one that adds to a queue its job is about to
/// leave, wait for each other.
pub(crate) async fn begin_files(pool: &PgPool, workspace: WorkspaceId) -> Result<Tx, DbError> {
    let begin = format!(
        "BEGIN; SELECT set_config('lock_timeout', '10s', true), \
         set_config('statement_timeout', '60s', true), \
         set_config('app.workspace_id', '{workspace}', true)"
    );
    Ok(pool.begin_with(sqlx::AssertSqlSafe(begin)).await?)
}

/// A read-only view of `workspace` at one instant: every query in it sees the same commits.
pub(crate) async fn begin_read(pool: &PgPool, workspace: WorkspaceId) -> Result<Tx, DbError> {
    let begin = format!(
        "BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY; \
         SELECT set_config('statement_timeout', '15s', true), \
         set_config('app.workspace_id', '{workspace}', true)"
    );
    Ok(pool.begin_with(sqlx::AssertSqlSafe(begin)).await?)
}

pub(crate) async fn log_change(
    tx: &mut Tx,
    workspace: WorkspaceId,
    project: Option<ProjectId>,
    actor: Option<UserId>,
    row: &Row,
    entity_id: Uuid,
    op: &str,
) -> Result<i64, DbError> {
    let entity = match row {
        Row::Project(_) => "project",
        Row::State(_) => "workflow_state",
        Row::Issue(_) => "issue",
        Row::Member(_) => "member",
        Row::View(_) => "view",
        Row::ProjectMember(_) => "project_member",
        Row::Comment(_) => "comment",
        Row::Reaction(_) => "reaction",
        Row::Notification(_) => "notification",
        Row::Label(_) => "label",
        Row::Milestone(_) => "milestone",
        Row::Attachment(_) => "attachment",
        Row::Purged(_) | Row::FilePurged(_) | Row::FolderPurged(_) => "purge",
        Row::Folder(_) => "folder",
        Row::TimeEntry(_) => "time_entry",
        Row::Rate(_) => "rate",
        Row::Budget(_) => "budget",
        Row::ProjectCost(_) => "project_cost",
        Row::Expense(_) => "expense",
        Row::Billing(_) => "billing",
        Row::ProjectProfit(_) => "project_profit",
        Row::Currency(_) => "currency",
        Row::Repo(_) => "repo",
        Row::GitLink(_) => "git_link",
        Row::TimeZone(_) => "time_zone",
        Row::Cycle(_) => "cycle",
        Row::WeekApproval(_) => "week_approval",
        Row::Template(_) => "template",
        Row::Recurring(_) => "recurring",
        Row::Dependency(_) => "dependency",
        Row::MilestoneLink(_) => "milestone_link",
        Row::Calendar(_) => "calendar",
        Row::Webhook(_) => "webhook",
        Row::Role(_) => "role",
        Row::Invitation(_) => "invitation",
        Row::Workspace(_) => "workspace",
        Row::Channel(_) => "channel",
        Row::ChannelMember(_) => "channel_member",
        Row::ChannelRead(_) => "channel_read",
        Row::ChannelNotify(_) => "channel_notify",
        Row::Message(_) => "message",
        Row::SavedMessage(_) => "saved_message",
        Row::ChatNotice(_) => "chat_notice",
        Row::WeekNotice(_) => "week_notice",
        Row::Subscription(_) => "subscription",
        Row::RenewalNotice(_) => "renewal_notice",
        Row::TimeOut(_) => "time_out",
        Row::ChannelBan(_) => "channel_ban",
        Row::WorkspaceBan(_) => "workspace_ban",
        Row::RingsFrom(_) => "rings_from",
        Row::ScheduledMessage(_) => "scheduled_message",
        Row::Reminder(_) => "reminder",
        Row::ChannelLayout(_) => "channel_layout",
        Row::Unknown => return Err(protocol::ProtocolError::Malformed.into()),
    };
    let payload = encode_row(row)?;
    if payload.len() > STORED_MAX {
        return Err(DbError::Invalid);
    }
    let sync_id = sqlx::query_scalar!(
        "INSERT INTO change_log (workspace_id, project_id, entity, entity_id, op, payload, actor_id) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING sync_id",
        workspace.as_uuid(),
        project.map(ProjectId::as_uuid),
        entity,
        entity_id,
        op,
        payload,
        actor.map(UserId::as_uuid),
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(sync_id)
}

/// `user`'s membership in the transaction's workspace as it streams; `None` for a non-member.
pub(crate) async fn member_row(tx: &mut Tx, user: UserId) -> Result<Option<MemberRow>, DbError> {
    Ok(member_rows(tx, Some(user)).await?.pop())
}

/// The members of the transaction's workspace as they stream, or `only` one. Invited = no
/// sign-in account yet.
pub(crate) async fn member_rows(
    tx: &mut Tx,
    only: Option<UserId>,
) -> Result<Vec<MemberRow>, DbError> {
    let found = sqlx::query!(
        r#"SELECT m.user_id, u.name, u.email, m.role, m.status, m.can_view_financials, m.lead_id,
               m.title, m.starts_minute, m.ends_minute, m.week_minutes, u.picture_id,
               r.id AS role_id, r.kind, r.levels::text AS "levels!",
               NOT EXISTS (SELECT 1 FROM identities i WHERE i.user_id = u.id) AS "invited!"
           FROM memberships m JOIN users u ON u.id = m.user_id
           JOIN roles r ON r.workspace_id = m.workspace_id
               AND (r.id = m.role_id OR (m.role_id IS NULL AND r.kind = m.role))
           WHERE $1::uuid IS NULL OR m.user_id = $1 ORDER BY m.created_at"#,
        only.map(UserId::as_uuid)
    )
    .fetch_all(&mut **tx)
    .await?;
    found
        .into_iter()
        .map(|member| {
            let kind = role_kind(&member.kind)?;
            let held = rights(&member.levels)?.held(kind, member.can_view_financials);
            Ok(MemberRow {
                user: UserId::from_uuid(member.user_id),
                name: member.name,
                role: workspace_role(&member.role)?,
                status: membership_status(&member.status)?,
                email: member.email,
                invited: member.invited,
                finance: held.has(Permission::SeeBudgets) && held.has(Permission::SeeRates),
                role_id: Some(RoleId::from_uuid(member.role_id)),
                lead: member.lead_id.map(UserId::from_uuid),
                title: member.title,
                starts: member.starts_minute.map(minutes).transpose()?,
                ends: member.ends_minute.map(minutes).transpose()?,
                week_minutes: minutes(member.week_minutes)?,
                picture: member.picture_id.map(PictureId::from_uuid),
            })
        })
        .collect()
}

/// `user` as they may act in the transaction's workspace, outside any project, with the id of
/// their role; `None` for a non-member.
pub(crate) async fn actor(tx: &mut Tx, user: UserId) -> Result<Option<(Actor, RoleId)>, DbError> {
    let Some(found) = sqlx::query!(
        r#"SELECT m.status, m.can_view_financials, r.id AS role_id, r.kind,
               r.levels::text AS "levels!",
               EXISTS (SELECT 1 FROM time_outs t
                       WHERE t.user_id = m.user_id AND t.until > now()) AS "timed_out!"
           FROM memberships m
           JOIN roles r ON r.workspace_id = m.workspace_id
               AND (r.id = m.role_id OR (m.role_id IS NULL AND r.kind = m.role))
           WHERE m.user_id = $1"#,
        user.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?
    else {
        return Ok(None);
    };
    let kind = role_kind(&found.kind)?;
    let actor = Actor {
        user,
        kind,
        rights: rights(&found.levels)?.held(kind, found.can_view_financials),
        project_role: None,
        status: membership_status(&found.status)?,
        timed_out: found.timed_out,
    };
    Ok(Some((actor, RoleId::from_uuid(found.role_id))))
}

fn minutes(stored: i16) -> Result<u16, DbError> {
    u16::try_from(stored).map_err(|_| DbError::Stored("minutes"))
}

/// `user` as they act from the sign-in `session` (an API token has none), with the id of their
/// role; `None` for anyone who is not an active member, or who signed in with a method this
/// workspace does not allow.
pub(crate) async fn acting(
    tx: &mut Tx,
    user: UserId,
    session: Option<Uuid>,
) -> Result<Option<(Actor, RoleId)>, DbError> {
    let member = actor(tx, user)
        .await?
        .filter(|(actor, _)| actor.status == MembershipStatus::Active);
    if member.is_none() {
        return Ok(None);
    }
    let opens = match session {
        Some(session) => {
            let entries = entries(tx, &[session]).await?;
            entries.first().is_some_and(|entry| entry.closed.is_none())
        }
        // An API token ended with whatever else shuts out its person.
        None => sqlx::query!(
            "SELECT w.email_domains, u.email FROM workspaces w, users u WHERE u.id = $1",
            user.as_uuid()
        )
        .fetch_optional(&mut **tx)
        .await?
        .is_some_and(|found| domain::address_opens(&found.email_domains, &found.email)),
    };
    Ok(member.filter(|_| opens))
}

/// Whether a sign-in opens a workspace.
pub(crate) struct Entry {
    pub(crate) session: Uuid,
    pub(crate) workspace: Uuid,
    pub(crate) closed: Option<Closed>,
}

/// What each of `sessions` finds in the workspaces the transaction sees and its person is a member
/// of: the one it is for, or all of one person's.
pub(crate) async fn entries(tx: &mut Tx, sessions: &[Uuid]) -> Result<Vec<Entry>, DbError> {
    let found = sqlx::query!(
        r#"SELECT s.id, w.id AS workspace, s.provider, u.email, w.providers, w.email_domains,
                  w.session_days, w.second_step, s.second_step_at IS NOT NULL AS "passed!",
                  extract(epoch FROM now() - s.created_at)::bigint AS "age!",
                  s.created_at <= greatest(w.signed_out_at, m.signed_out_at) AS "signed_out"
           FROM sessions s
           JOIN users u ON u.id = s.user_id
           JOIN memberships m ON m.user_id = s.user_id
           JOIN workspaces w ON w.id = m.workspace_id
           WHERE s.id = ANY($1)"#,
        sessions
    )
    .fetch_all(&mut **tx)
    .await?;
    found
        .into_iter()
        .map(|found| {
            let rules = EntryRules {
                methods: &found.providers,
                domains: &found.email_domains,
                session_days: found.session_days.map(days).transpose()?,
                second_step: found.second_step,
            };
            let sign_in = SignIn {
                method: found.provider.as_ref(),
                email: &found.email,
                age: found.age,
                // Neither was ever signed out.
                signed_out: found.signed_out.unwrap_or_default(),
                second_step: found.passed,
            };
            Ok(Entry {
                session: found.id,
                workspace: found.workspace,
                closed: domain::closed_to(&rules, &sign_in),
            })
        })
        .collect()
}

fn days(stored: i16) -> Result<u16, DbError> {
    u16::try_from(stored).map_err(|_| DbError::Stored("days"))
}

/// The number of a workspace's look, as stored.
pub(crate) fn look(stored: i16) -> Result<u8, DbError> {
    u8::try_from(stored).map_err(|_| DbError::Stored("look"))
}

/// The workspace as it streams; row-level security leaves only the transaction's.
pub(crate) async fn workspace_row(tx: &mut Tx) -> Result<WorkspaceRow, DbError> {
    let found = sqlx::query!(
        "SELECT name, idle_days, providers, picture_id, look, email_domains, session_days, \
         second_step FROM workspaces"
    )
    .fetch_one(&mut **tx)
    .await?;
    let emoji =
        sqlx::query!("SELECT name, picture_id, added_by FROM workspace_emoji ORDER BY name")
            .fetch_all(&mut **tx)
            .await?;
    let emoji = emoji.into_iter().map(|emoji| WorkspaceEmoji {
        name: emoji.name,
        picture: PictureId::from_uuid(emoji.picture_id),
        by: UserId::from_uuid(emoji.added_by),
    });
    Ok(WorkspaceRow {
        emoji: emoji.collect(),
        name: found.name,
        idle_days: found.idle_days.map(days).transpose()?,
        email_domains: found.email_domains,
        session_days: found.session_days.map(days).transpose()?,
        second_step: found.second_step,
        providers: (found.providers.iter())
            .map(|stored| provider(stored))
            .collect::<Result<_, _>>()?,
        picture: found.picture_id.map(PictureId::from_uuid),
        look: found.look.map(look).transpose()?,
    })
}

pub(crate) fn provider(stored: &str) -> Result<Provider, DbError> {
    match stored {
        "google" => Ok(Provider::Google),
        "microsoft" => Ok(Provider::Microsoft),
        "github" => Ok(Provider::GitHub),
        _ => Err(DbError::Stored("sign-in method")),
    }
}

pub(crate) const fn provider_sql(provider: Provider) -> &'static str {
    match provider {
        Provider::Google => "google",
        Provider::Microsoft => "microsoft",
        Provider::GitHub => "github",
    }
}

/// Whether `user` is in `lead`'s team.
pub(crate) async fn leads(tx: &mut Tx, lead: UserId, user: UserId) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM memberships WHERE user_id = $1 AND lead_id = $2)
               AS "leads!""#,
        user.as_uuid(),
        lead.as_uuid()
    )
    .fetch_one(&mut **tx)
    .await?)
}

/// The roles of the transaction's workspace, or `only` one.
pub(crate) async fn role_rows(tx: &mut Tx, only: Option<RoleId>) -> Result<Vec<RoleRow>, DbError> {
    sqlx::query!(
        r#"SELECT id, kind, name, description, levels::text AS "levels!" FROM roles
           WHERE $1::uuid IS NULL OR id = $1 ORDER BY created_at, id"#,
        only.map(RoleId::as_uuid)
    )
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|role| {
        Ok(RoleRow {
            id: RoleId::from_uuid(role.id),
            kind: role_kind(&role.kind)?,
            name: role.name,
            description: role.description,
            rights: rights(&role.levels)?,
        })
    })
    .collect()
}

/// The invitations of the transaction's workspace that still wait, or `only` one in any state.
pub(crate) async fn invitation_rows(
    tx: &mut Tx,
    only: Option<InvitationId>,
) -> Result<Vec<InvitationRow>, DbError> {
    let found = sqlx::query!(
        r#"SELECT id, email, role_id, projects, invited_by,
               (extract(epoch FROM expires_at) * 1000)::bigint AS "expires_ms!",
               used_at IS NOT NULL AS "used!", cancelled_at IS NOT NULL AS "cancelled!"
           FROM invitations
           WHERE id = $1 OR ($1::uuid IS NULL AND used_at IS NULL AND cancelled_at IS NULL)
           ORDER BY created_at, id"#,
        only.map(InvitationId::as_uuid)
    )
    .fetch_all(&mut **tx)
    .await?;
    Ok(found
        .into_iter()
        .map(|invitation| InvitationRow {
            id: InvitationId::from_uuid(invitation.id),
            email: invitation.email,
            role: RoleId::from_uuid(invitation.role_id),
            projects: invitation
                .projects
                .into_iter()
                .map(ProjectId::from_uuid)
                .collect(),
            by: invitation.invited_by.map(UserId::from_uuid),
            expires_ms: invitation.expires_ms,
            state: match (invitation.used, invitation.cancelled) {
                (true, _) => InvitationState::Accepted,
                (_, true) => InvitationState::Cancelled,
                _ => InvitationState::Waiting,
            },
        })
        .collect())
}

/// An `issues` row as selected by the sync paths (`type AS issue_type`, archived as a flag).
pub(crate) struct IssueRecord {
    pub(crate) id: Uuid,
    pub(crate) project_id: Uuid,
    pub(crate) number: i32,
    pub(crate) title: String,
    pub(crate) description_md: String,
    pub(crate) state_id: Uuid,
    pub(crate) issue_type: String,
    pub(crate) priority: i16,
    pub(crate) assignee_id: Option<Uuid>,
    pub(crate) sort_key: String,
    pub(crate) archived: bool,
    pub(crate) parent_id: Option<Uuid>,
    pub(crate) milestone_id: Option<Uuid>,
    pub(crate) release_id: Option<Uuid>,
    pub(crate) cycle_id: Option<Uuid>,
    pub(crate) labels: Vec<Uuid>,
    /// Days since 1970-01-01.
    pub(crate) due: Option<i32>,
    pub(crate) due_minute: Option<i16>,
    /// Days since 1970-01-01.
    pub(crate) start: Option<i32>,
    pub(crate) estimate: Option<i16>,
    /// Live minutes logged on the issue.
    pub(crate) logged: i64,
    /// Waiting on the Triage page.
    pub(crate) triage: bool,
    pub(crate) dates_locked: bool,
    /// Days since 1970-01-01.
    pub(crate) first_start: Option<i32>,
    /// Days since 1970-01-01.
    pub(crate) first_due: Option<i32>,
    pub(crate) bar_color: Option<String>,
}

impl TryFrom<IssueRecord> for IssueRow {
    type Error = DbError;

    fn try_from(record: IssueRecord) -> Result<Self, DbError> {
        Ok(Self {
            id: IssueId::from_uuid(record.id),
            project: ProjectId::from_uuid(record.project_id),
            number: u32::try_from(record.number).map_err(|_| DbError::Stored("issue number"))?,
            title: record.title,
            description_md: record.description_md,
            state: WorkflowStateId::from_uuid(record.state_id),
            issue_type: issue_type(&record.issue_type)?,
            priority: u8::try_from(record.priority)
                .ok()
                .and_then(|p| Priority::try_from(p).ok())
                .ok_or(DbError::Stored("priority"))?,
            assignee: record.assignee_id.map(UserId::from_uuid),
            sort_key: sort_key(record.sort_key)?,
            archived: record.archived,
            parent: record.parent_id.map(IssueId::from_uuid),
            milestone: record.milestone_id.map(MilestoneId::from_uuid),
            release: record.release_id.map(MilestoneId::from_uuid),
            cycle: record.cycle_id.map(CycleId::from_uuid),
            labels: record.labels.into_iter().map(LabelId::from_uuid).collect(),
            due: record.due.map(Day::from_days),
            due_minute: record
                .due_minute
                .map(u16::try_from)
                .transpose()
                .map_err(|_| DbError::Stored("due minute"))?,
            start: record.start.map(Day::from_days),
            estimate: record
                .estimate
                .map(u16::try_from)
                .transpose()
                .map_err(|_| DbError::Stored("estimate"))?,
            logged_minutes: u32::try_from(record.logged)
                .map_err(|_| DbError::Stored("logged minutes"))?,
            triage: record.triage,
            dates_locked: record.dates_locked,
            first_start: record.first_start.map(Day::from_days),
            first_due: record.first_due.map(Day::from_days),
            color: record.bar_color,
        })
    }
}

/// A `milestones` row; `target` in days since 1970-01-01.
pub(crate) struct MilestoneRecord {
    pub(crate) id: Uuid,
    pub(crate) project_id: Uuid,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) target: Option<i32>,
    pub(crate) sort_key: String,
    pub(crate) archived: bool,
    pub(crate) dates_locked: bool,
    pub(crate) kind: String,
    pub(crate) released: Option<i32>,
}

impl TryFrom<MilestoneRecord> for MilestoneRow {
    type Error = DbError;

    fn try_from(record: MilestoneRecord) -> Result<Self, DbError> {
        Ok(Self {
            id: MilestoneId::from_uuid(record.id),
            project: ProjectId::from_uuid(record.project_id),
            name: record.name,
            description: record.description,
            target: record.target.map(Day::from_days),
            sort_key: sort_key(record.sort_key)?,
            archived: record.archived,
            dates_locked: record.dates_locked,
            kind: match record.kind.as_str() {
                "goal" => MilestoneKind::Goal,
                "release" => MilestoneKind::Release,
                _ => return Err(DbError::Stored("milestone kind")),
            },
            released: record.released.map(Day::from_days),
        })
    }
}

pub(crate) const fn milestone_kind_sql(kind: MilestoneKind) -> &'static str {
    match kind {
        MilestoneKind::Goal => "goal",
        MilestoneKind::Release => "release",
    }
}

/// A `projects` row; days since 1970-01-01.
pub(crate) struct ProjectRecord {
    pub(crate) id: Uuid,
    pub(crate) key: String,
    pub(crate) name: String,
    pub(crate) color: String,
    pub(crate) lead_id: Option<Uuid>,
    pub(crate) visibility: String,
    pub(crate) health: Option<String>,
    pub(crate) archived: bool,
    pub(crate) start: Option<i32>,
    pub(crate) target: Option<i32>,
    pub(crate) linked_moves: String,
}

impl TryFrom<ProjectRecord> for ProjectRow {
    type Error = DbError;

    fn try_from(record: ProjectRecord) -> Result<Self, DbError> {
        Ok(Self {
            id: ProjectId::from_uuid(record.id),
            key: record.key,
            name: record.name,
            color: record.color,
            lead: record.lead_id.map(UserId::from_uuid),
            visibility: visibility(&record.visibility)?,
            archived: record.archived,
            start: record.start.map(Day::from_days),
            target: record.target.map(Day::from_days),
            health: record.health.as_deref().map(health).transpose()?,
            linked_moves: linked_moves(&record.linked_moves)?,
        })
    }
}

/// A `cycles` row; days since 1970-01-01.
pub(crate) struct CycleRecord {
    pub(crate) id: Uuid,
    pub(crate) project_id: Uuid,
    pub(crate) number: i32,
    pub(crate) starts: i32,
    pub(crate) ends: i32,
    pub(crate) archived: bool,
    pub(crate) name: String,
    pub(crate) goal: String,
    pub(crate) completed: Option<i32>,
}

impl TryFrom<CycleRecord> for CycleRow {
    type Error = DbError;

    fn try_from(record: CycleRecord) -> Result<Self, DbError> {
        Ok(Self {
            id: CycleId::from_uuid(record.id),
            project: ProjectId::from_uuid(record.project_id),
            number: u32::try_from(record.number).map_err(|_| DbError::Stored("cycle number"))?,
            starts: Day::from_days(record.starts),
            ends: Day::from_days(record.ends),
            archived: record.archived,
            name: record.name,
            goal: record.goal,
            completed: record.completed.map(Day::from_days),
        })
    }
}

/// An `issue_templates` row.
pub(crate) struct TemplateRecord {
    pub(crate) id: Uuid,
    pub(crate) project_id: Uuid,
    pub(crate) name: String,
    pub(crate) title: String,
    pub(crate) description_md: String,
    pub(crate) issue_type: String,
    pub(crate) priority: i16,
    pub(crate) labels: Vec<Uuid>,
    pub(crate) estimate: Option<i16>,
    pub(crate) archived: bool,
}

impl TryFrom<TemplateRecord> for TemplateRow {
    type Error = DbError;

    fn try_from(record: TemplateRecord) -> Result<Self, DbError> {
        Ok(Self {
            id: TemplateId::from_uuid(record.id),
            project: ProjectId::from_uuid(record.project_id),
            name: record.name,
            title: record.title,
            description_md: record.description_md,
            issue_type: issue_type(&record.issue_type)?,
            priority: u8::try_from(record.priority)
                .ok()
                .and_then(|p| Priority::try_from(p).ok())
                .ok_or(DbError::Stored("priority"))?,
            labels: record.labels.into_iter().map(LabelId::from_uuid).collect(),
            estimate: record
                .estimate
                .map(u16::try_from)
                .transpose()
                .map_err(|_| DbError::Stored("estimate"))?,
            archived: record.archived,
        })
    }
}

/// A `recurring_issues` row; `next_on` in days since 1970-01-01.
pub(crate) struct RecurringRecord {
    pub(crate) id: Uuid,
    pub(crate) project_id: Uuid,
    pub(crate) template_id: Uuid,
    pub(crate) every_days: i32,
    pub(crate) next_on: i32,
    pub(crate) archived: bool,
}

impl TryFrom<RecurringRecord> for RecurringRow {
    type Error = DbError;

    fn try_from(record: RecurringRecord) -> Result<Self, DbError> {
        Ok(Self {
            id: RecurringId::from_uuid(record.id),
            project: ProjectId::from_uuid(record.project_id),
            template: TemplateId::from_uuid(record.template_id),
            every_days: u32::try_from(record.every_days)
                .map_err(|_| DbError::Stored("every days"))?,
            next_on: Day::from_days(record.next_on),
            archived: record.archived,
        })
    }
}

/// An `attachments` row, times in Unix milliseconds.
pub(crate) struct AttachmentRecord {
    pub(crate) id: Uuid,
    pub(crate) issue_id: Option<Uuid>,
    pub(crate) project_id: Uuid,
    pub(crate) filename: String,
    pub(crate) size: i64,
    pub(crate) mime: String,
    pub(crate) uploader_id: Uuid,
    pub(crate) created_ms: i64,
    pub(crate) archived: bool,
    pub(crate) folder_id: Option<Uuid>,
}

impl TryFrom<AttachmentRecord> for AttachmentRow {
    type Error = DbError;

    fn try_from(record: AttachmentRecord) -> Result<Self, DbError> {
        Ok(Self {
            id: AttachmentId::from_uuid(record.id),
            issue: record.issue_id.map(IssueId::from_uuid),
            project: ProjectId::from_uuid(record.project_id),
            name: record.filename,
            size: u64::try_from(record.size).map_err(|_| DbError::Stored("attachment size"))?,
            mime: record.mime,
            uploader: UserId::from_uuid(record.uploader_id),
            created_ms: record.created_ms,
            archived: record.archived,
            folder: record.folder_id.map(FolderId::from_uuid),
        })
    }
}

/// A `folders` row.
pub(crate) struct FolderRecord {
    pub(crate) id: Uuid,
    pub(crate) project_id: Uuid,
    pub(crate) parent_id: Option<Uuid>,
    pub(crate) name: String,
    pub(crate) archived: bool,
}

impl From<FolderRecord> for FolderRow {
    fn from(record: FolderRecord) -> Self {
        Self {
            id: FolderId::from_uuid(record.id),
            project: ProjectId::from_uuid(record.project_id),
            parent: record.parent_id.map(FolderId::from_uuid),
            name: record.name,
            archived: record.archived,
        }
    }
}

/// A `github_repos` row without its secret, times in ms since 1970.
pub(crate) struct RepoRecord {
    pub(crate) id: Uuid,
    pub(crate) project_id: Uuid,
    pub(crate) full_name: String,
    pub(crate) archived: bool,
    pub(crate) last_delivery_ms: Option<i64>,
    pub(crate) last_error: Option<String>,
    pub(crate) last_error_ms: Option<i64>,
}

impl From<RepoRecord> for RepoRow {
    fn from(record: RepoRecord) -> Self {
        Self {
            id: RepoId::from_uuid(record.id),
            project: ProjectId::from_uuid(record.project_id),
            full_name: record.full_name,
            archived: record.archived,
            last_delivery_ms: record.last_delivery_ms,
            last_error: record.last_error,
            last_error_ms: record.last_error_ms,
        }
    }
}

/// A `git_links` row as the sync paths select it (`updated_ms` in ms since 1970).
pub(crate) struct GitLinkRecord {
    pub(crate) id: Uuid,
    pub(crate) issue_id: Uuid,
    pub(crate) project_id: Uuid,
    pub(crate) repo_id: Uuid,
    pub(crate) kind: String,
    pub(crate) external: String,
    pub(crate) title: String,
    pub(crate) url: String,
    pub(crate) state: String,
    pub(crate) updated_ms: i64,
    pub(crate) archived: bool,
    pub(crate) checks: Option<String>,
}

impl TryFrom<GitLinkRecord> for GitLinkRow {
    type Error = DbError;

    fn try_from(record: GitLinkRecord) -> Result<Self, DbError> {
        let kind = match record.kind.as_str() {
            "branch" => GitKind::Branch,
            "pull" => GitKind::Pull,
            "commit" => GitKind::Commit,
            _ => return Err(DbError::Stored("git link kind")),
        };
        Ok(Self {
            id: GitLinkId::from_uuid(record.id),
            issue: IssueId::from_uuid(record.issue_id),
            project: ProjectId::from_uuid(record.project_id),
            repo: RepoId::from_uuid(record.repo_id),
            kind,
            external: record.external,
            title: record.title,
            url: record.url,
            state: git_state(&record.state)?,
            updated_ms: record.updated_ms,
            archived: record.archived,
            checks: record.checks.as_deref().map(git_checks).transpose()?,
        })
    }
}

fn git_checks(checks: &str) -> Result<GitChecks, DbError> {
    match checks {
        "running" => Ok(GitChecks::Running),
        "passed" => Ok(GitChecks::Passed),
        "failed" => Ok(GitChecks::Failed),
        _ => Err(DbError::Stored("git link checks")),
    }
}

/// One link as it is sent.
pub(crate) async fn git_link(db: impl PgExecutor<'_>, id: Uuid) -> Result<GitLinkRow, DbError> {
    let record = sqlx::query_as!(
        GitLinkRecord,
        r#"SELECT id, issue_id, project_id, repo_id, kind, external, title, url, state,
               (extract(epoch FROM updated_at) * 1000)::bigint AS "updated_ms!",
               archived_at IS NOT NULL AS "archived!", checks
           FROM git_links WHERE id = $1"#,
        id
    )
    .fetch_one(db)
    .await?;
    GitLinkRow::try_from(record)
}

pub(crate) fn git_state(state: &str) -> Result<GitState, DbError> {
    match state {
        "open" => Ok(GitState::Open),
        "draft" => Ok(GitState::Draft),
        "merged" => Ok(GitState::Merged),
        "closed" => Ok(GitState::Closed),
        _ => Err(DbError::Stored("git link state")),
    }
}

/// A `time_entries` row as the sync paths select it (day as days since 1970, times in ms).
pub(crate) struct TimeEntryRecord {
    pub(crate) id: Uuid,
    pub(crate) issue_id: Uuid,
    pub(crate) project_id: Uuid,
    pub(crate) user_id: Uuid,
    pub(crate) day: i32,
    pub(crate) started_ms: Option<i64>,
    pub(crate) ended_ms: Option<i64>,
    pub(crate) minutes: i32,
    pub(crate) billable: bool,
    pub(crate) note: String,
    pub(crate) source: String,
    pub(crate) archived: bool,
}

impl TryFrom<TimeEntryRecord> for TimeEntryRow {
    type Error = DbError;

    fn try_from(record: TimeEntryRecord) -> Result<Self, DbError> {
        Ok(Self {
            id: TimeEntryId::from_uuid(record.id),
            issue: IssueId::from_uuid(record.issue_id),
            project: ProjectId::from_uuid(record.project_id),
            user: UserId::from_uuid(record.user_id),
            day: Day::from_days(record.day),
            started_ms: record.started_ms,
            ended_ms: record.ended_ms,
            minutes: u16::try_from(record.minutes).map_err(|_| DbError::Stored("minutes"))?,
            billable: record.billable,
            note: record.note,
            source: match record.source.as_str() {
                "timer" => TimeSource::Timer,
                "manual" => TimeSource::Manual,
                _ => return Err(DbError::Stored("time source")),
            },
            archived: record.archived,
        })
    }
}

/// The issue as it streams, labels included; `None` if it does not exist.
pub(crate) async fn issue(tx: &mut Tx, id: IssueId) -> Result<Option<IssueRow>, DbError> {
    sqlx::query_as!(
        IssueRecord,
        r#"SELECT id, project_id, number, title, description_md, state_id, type AS issue_type,
               priority, assignee_id, sort_key, archived_at IS NOT NULL AS "archived!",
               parent_id, milestone_id, release_id, cycle_id,
               ARRAY(SELECT label_id FROM issue_labels WHERE issue_id = issues.id
                     ORDER BY label_id) AS "labels!",
               due_date - DATE '1970-01-01' AS due, due_minute,
               estimate_points AS estimate,
               start_date - DATE '1970-01-01' AS start,
               (SELECT COALESCE(sum(minutes), 0) FROM time_entries
                 WHERE issue_id = issues.id AND archived_at IS NULL)::bigint AS "logged!",
               triage, dates_locked, first_start_date - DATE '1970-01-01' AS first_start,
               first_due_date - DATE '1970-01-01' AS first_due, bar_color
           FROM issues WHERE id = $1"#,
        id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?
    .map(IssueRow::try_from)
    .transpose()
}

pub(crate) fn sort_key(stored: String) -> Result<SortKey, DbError> {
    SortKey::try_from(stored).map_err(|_| DbError::Stored("sort key"))
}

pub(crate) fn workspace_role(stored: &str) -> Result<WorkspaceRole, DbError> {
    match stored {
        "guest" => Ok(WorkspaceRole::Guest),
        "member" => Ok(WorkspaceRole::Member),
        "admin" => Ok(WorkspaceRole::Admin),
        "owner" => Ok(WorkspaceRole::Owner),
        _ => Err(DbError::Stored("workspace role")),
    }
}

pub(crate) fn role_kind(stored: &str) -> Result<RoleKind, DbError> {
    match stored {
        "owner" => Ok(RoleKind::Owner),
        "admin" => Ok(RoleKind::Admin),
        "team_lead" => Ok(RoleKind::TeamLead),
        "member" => Ok(RoleKind::Member),
        "guest" => Ok(RoleKind::Guest),
        "custom" => Ok(RoleKind::Custom),
        "custom_guest" => Ok(RoleKind::CustomGuest),
        _ => Err(DbError::Stored("role kind")),
    }
}

pub(crate) const fn role_kind_sql(kind: RoleKind) -> &'static str {
    match kind {
        RoleKind::Owner => "owner",
        RoleKind::Admin => "admin",
        RoleKind::TeamLead => "team_lead",
        RoleKind::Member => "member",
        RoleKind::Guest => "guest",
        RoleKind::Custom => "custom",
        RoleKind::CustomGuest => "custom_guest",
    }
}

fn rights(stored: &str) -> Result<Rights, DbError> {
    serde_json::from_str(stored).map_err(|_| DbError::Stored("role levels"))
}

pub(crate) fn rights_sql(rights: &Rights) -> Result<String, DbError> {
    serde_json::to_string(rights).map_err(|_| DbError::Stored("role levels"))
}

pub(crate) fn project_role(stored: &str) -> Result<ProjectRole, DbError> {
    match stored {
        "viewer" => Ok(ProjectRole::Viewer),
        "member" => Ok(ProjectRole::Member),
        "lead" => Ok(ProjectRole::Lead),
        _ => Err(DbError::Stored("project role")),
    }
}

pub(crate) fn membership_status(stored: &str) -> Result<MembershipStatus, DbError> {
    match stored {
        "active" => Ok(MembershipStatus::Active),
        "archived" => Ok(MembershipStatus::Archived),
        _ => Err(DbError::Stored("membership status")),
    }
}

pub(crate) const fn workspace_role_sql(role: WorkspaceRole) -> &'static str {
    match role {
        WorkspaceRole::Guest => "guest",
        WorkspaceRole::Member => "member",
        WorkspaceRole::Admin => "admin",
        WorkspaceRole::Owner => "owner",
    }
}

pub(crate) const fn project_role_sql(role: ProjectRole) -> &'static str {
    match role {
        ProjectRole::Viewer => "viewer",
        ProjectRole::Member => "member",
        ProjectRole::Lead => "lead",
    }
}

pub(crate) fn visibility(stored: &str) -> Result<Visibility, DbError> {
    match stored {
        "public" => Ok(Visibility::Public),
        "private" => Ok(Visibility::Private),
        _ => Err(DbError::Stored("visibility")),
    }
}

pub(crate) const fn visibility_sql(visibility: Visibility) -> &'static str {
    match visibility {
        Visibility::Public => "public",
        Visibility::Private => "private",
    }
}

fn health(stored: &str) -> Result<Health, DbError> {
    match stored {
        "on_track" => Ok(Health::OnTrack),
        "at_risk" => Ok(Health::AtRisk),
        "off_track" => Ok(Health::OffTrack),
        _ => Err(DbError::Stored("project health")),
    }
}

pub(crate) const fn health_sql(health: Health) -> &'static str {
    match health {
        Health::OnTrack => "on_track",
        Health::AtRisk => "at_risk",
        Health::OffTrack => "off_track",
    }
}

pub(crate) fn linked_moves(stored: &str) -> Result<LinkedMoves, DbError> {
    match stored {
        "if_needed" => Ok(LinkedMoves::IfNeeded),
        "together" => Ok(LinkedMoves::Together),
        "leave" => Ok(LinkedMoves::Leave),
        _ => Err(DbError::Stored("linked moves")),
    }
}

pub(crate) const fn linked_moves_sql(moves: LinkedMoves) -> &'static str {
    match moves {
        LinkedMoves::IfNeeded => "if_needed",
        LinkedMoves::Together => "together",
        LinkedMoves::Leave => "leave",
    }
}

pub(crate) fn link_rule(stored: &str) -> Result<LinkRule, DbError> {
    match stored {
        "finish_start" => Ok(LinkRule::FinishStart),
        "start_start" => Ok(LinkRule::StartStart),
        "finish_finish" => Ok(LinkRule::FinishFinish),
        "start_finish" => Ok(LinkRule::StartFinish),
        _ => Err(DbError::Stored("link rule")),
    }
}

pub(crate) const fn link_rule_sql(rule: LinkRule) -> &'static str {
    match rule {
        LinkRule::FinishStart => "finish_start",
        LinkRule::StartStart => "start_start",
        LinkRule::FinishFinish => "finish_finish",
        LinkRule::StartFinish => "start_finish",
    }
}

/// Links between tasks and with milestones, removed ones too, in `project` or everywhere.
pub(crate) async fn plan_links(
    tx: &mut Tx,
    project: Option<ProjectId>,
) -> Result<Vec<(ProjectId, LinkState)>, DbError> {
    let project = project.map(ProjectId::as_uuid);
    let mut links = Vec::new();
    let between = sqlx::query!(
        r#"SELECT project_id, blocker_id, blocked_id, rule, gap_days,
               removed_at IS NOT NULL AS "removed!"
           FROM issue_dependencies WHERE $1::uuid IS NULL OR project_id = $1
           ORDER BY project_id, blocker_id, blocked_id"#,
        project
    )
    .fetch_all(&mut **tx)
    .await?;
    for link in between {
        links.push((
            ProjectId::from_uuid(link.project_id),
            LinkState {
                link: Link {
                    before: PlanItem::Issue(IssueId::from_uuid(link.blocker_id)),
                    after: PlanItem::Issue(IssueId::from_uuid(link.blocked_id)),
                    rule: link_rule(&link.rule)?,
                    gap: link.gap_days,
                },
                removed: link.removed,
            },
        ));
    }
    let milestones = sqlx::query!(
        r#"SELECT project_id, milestone_id, issue_id, milestone_first, rule, gap_days,
               removed_at IS NOT NULL AS "removed!"
           FROM milestone_links WHERE $1::uuid IS NULL OR project_id = $1
           ORDER BY project_id, milestone_id, issue_id"#,
        project
    )
    .fetch_all(&mut **tx)
    .await?;
    for link in milestones {
        let milestone = PlanItem::Milestone(MilestoneId::from_uuid(link.milestone_id));
        let issue = PlanItem::Issue(IssueId::from_uuid(link.issue_id));
        let (before, after) = if link.milestone_first {
            (milestone, issue)
        } else {
            (issue, milestone)
        };
        links.push((
            ProjectId::from_uuid(link.project_id),
            LinkState {
                link: Link {
                    before,
                    after,
                    rule: link_rule(&link.rule)?,
                    gap: link.gap_days,
                },
                removed: link.removed,
            },
        ));
    }
    Ok(links)
}

/// The company calendar; row-level security leaves only the transaction's workspace.
pub(crate) async fn calendar(tx: &mut Tx) -> Result<CalendarRow, DbError> {
    let week = sqlx::query!("SELECT work_week, day_minutes FROM workspaces")
        .fetch_one(&mut **tx)
        .await?;
    let days = sqlx::query!(
        r#"SELECT day - DATE '1970-01-01' AS "day!", name FROM company_days_off ORDER BY day"#
    )
    .fetch_all(&mut **tx)
    .await?;
    Ok(CalendarRow {
        week: week
            .work_week
            .try_into()
            .map_err(|_| DbError::Stored("working week"))?,
        day_minutes: u16::try_from(week.day_minutes)
            .map_err(|_| DbError::Stored("hours in a day"))?,
        days_off: days
            .into_iter()
            .map(|off| DayOff {
                day: Day::from_days(off.day),
                name: off.name,
            })
            .collect(),
    })
}

/// The workspace's IANA time zone; row-level security leaves only the transaction's workspace.
pub(crate) async fn time_zone(tx: &mut Tx) -> Result<String, DbError> {
    Ok(sqlx::query_scalar!("SELECT time_zone FROM workspaces")
        .fetch_one(&mut **tx)
        .await?)
}

pub(crate) fn category(stored: &str) -> Result<StatusCategory, DbError> {
    match stored {
        "backlog" => Ok(StatusCategory::Backlog),
        "todo" => Ok(StatusCategory::Todo),
        "in_progress" => Ok(StatusCategory::InProgress),
        "done" => Ok(StatusCategory::Done),
        "canceled" => Ok(StatusCategory::Canceled),
        _ => Err(DbError::Stored("status category")),
    }
}

pub(crate) const fn category_sql(category: StatusCategory) -> &'static str {
    match category {
        StatusCategory::Backlog => "backlog",
        StatusCategory::Todo => "todo",
        StatusCategory::InProgress => "in_progress",
        StatusCategory::Done => "done",
        StatusCategory::Canceled => "canceled",
    }
}

pub(crate) fn issue_type(stored: &str) -> Result<IssueType, DbError> {
    match stored {
        "task" => Ok(IssueType::Task),
        "bug" => Ok(IssueType::Bug),
        "feature" => Ok(IssueType::Feature),
        "improvement" => Ok(IssueType::Improvement),
        _ => Err(DbError::Stored("issue type")),
    }
}

pub(crate) const fn issue_type_sql(issue_type: IssueType) -> &'static str {
    match issue_type {
        IssueType::Task => "task",
        IssueType::Bug => "bug",
        IssueType::Feature => "feature",
        IssueType::Improvement => "improvement",
    }
}

pub(crate) fn webhook_kind(stored: &str) -> Result<WebhookKind, DbError> {
    match stored {
        "slack" => Ok(WebhookKind::Slack),
        "teams" => Ok(WebhookKind::Teams),
        "generic" => Ok(WebhookKind::Generic),
        _ => Err(DbError::Stored("webhook kind")),
    }
}

pub(crate) const fn webhook_kind_sql(kind: WebhookKind) -> &'static str {
    match kind {
        WebhookKind::Slack => "slack",
        WebhookKind::Teams => "teams",
        WebhookKind::Generic | WebhookKind::Unknown => "generic",
    }
}

/// A `saved_views` row as selected by the sync paths (`filter::text`, archived as a flag).
pub(crate) struct ViewRecord {
    pub(crate) id: Uuid,
    pub(crate) project_id: Uuid,
    pub(crate) owner_id: Uuid,
    pub(crate) name: String,
    pub(crate) filter: String,
    pub(crate) grouping: String,
    pub(crate) ordering: String,
    pub(crate) layout: String,
    pub(crate) archived: bool,
}

impl TryFrom<ViewRecord> for ViewRow {
    type Error = DbError;

    fn try_from(record: ViewRecord) -> Result<Self, DbError> {
        Ok(Self {
            id: ViewId::from_uuid(record.id),
            project: ProjectId::from_uuid(record.project_id),
            owner: UserId::from_uuid(record.owner_id),
            name: record.name,
            filter: serde_json::from_str(&record.filter)
                .map_err(|_| DbError::Stored("view filter"))?,
            grouping: match record.grouping.as_str() {
                "status" => Grouping::Status,
                "assignee" => Grouping::Assignee,
                "priority" => Grouping::Priority,
                "none" => Grouping::None,
                _ => return Err(DbError::Stored("view grouping")),
            },
            order: match record.ordering.as_str() {
                "manual" => Order::Manual,
                "priority" => Order::Priority,
                "newest" => Order::Newest,
                _ => return Err(DbError::Stored("view order")),
            },
            layout: match record.layout.as_str() {
                "list" => Layout::List,
                "board" => Layout::Board,
                _ => return Err(DbError::Stored("view layout")),
            },
            archived: record.archived,
        })
    }
}

pub(crate) fn filter_sql(filter: &Filter) -> Result<String, DbError> {
    serde_json::to_string(filter).map_err(|_| DbError::Invalid)
}

pub(crate) const fn grouping_sql(grouping: Grouping) -> &'static str {
    match grouping {
        Grouping::Status => "status",
        Grouping::Assignee => "assignee",
        Grouping::Priority => "priority",
        Grouping::None => "none",
    }
}

pub(crate) const fn order_sql(order: Order) -> &'static str {
    match order {
        Order::Manual => "manual",
        Order::Priority => "priority",
        Order::Newest => "newest",
    }
}

pub(crate) const fn layout_sql(layout: Layout) -> &'static str {
    match layout {
        Layout::List => "list",
        Layout::Board => "board",
    }
}

/// A `comments` row as selected for clients: times in Unix milliseconds, flags for edited and
/// archived.
pub(crate) struct CommentRecord {
    pub(crate) id: Uuid,
    pub(crate) issue_id: Uuid,
    pub(crate) project_id: Uuid,
    pub(crate) author_id: Uuid,
    pub(crate) parent_id: Option<Uuid>,
    pub(crate) body_md: String,
    pub(crate) created_ms: i64,
    pub(crate) edited: bool,
    pub(crate) archived: bool,
}

impl From<CommentRecord> for CommentRow {
    /// A deleted comment keeps its place in the thread but not its words.
    fn from(record: CommentRecord) -> Self {
        Self {
            id: CommentId::from_uuid(record.id),
            issue: IssueId::from_uuid(record.issue_id),
            project: ProjectId::from_uuid(record.project_id),
            author: UserId::from_uuid(record.author_id),
            parent: record.parent_id.map(CommentId::from_uuid),
            body_md: if record.archived {
                String::new()
            } else {
                record.body_md
            },
            created_ms: record.created_ms,
            edited: record.edited,
            archived: record.archived,
        }
    }
}

pub(crate) fn reaction(stored: &str) -> Result<Reaction, DbError> {
    match stored {
        "thumbs_up" => Ok(Reaction::ThumbsUp),
        "heart" => Ok(Reaction::Heart),
        "party" => Ok(Reaction::Party),
        "laugh" => Ok(Reaction::Laugh),
        "eyes" => Ok(Reaction::Eyes),
        "thanks" => Ok(Reaction::Thanks),
        _ => Err(DbError::Stored("reaction")),
    }
}

pub(crate) const fn reaction_sql(reaction: Reaction) -> &'static str {
    match reaction {
        Reaction::ThumbsUp => "thumbs_up",
        Reaction::Heart => "heart",
        Reaction::Party => "party",
        Reaction::Laugh => "laugh",
        Reaction::Eyes => "eyes",
        Reaction::Thanks => "thanks",
    }
}

/// Unknown stored fields come from a newer server and are skipped by clients.
pub(crate) fn activity_field(stored: &str) -> ActivityField {
    match stored {
        "created" => ActivityField::Created,
        "title" => ActivityField::Title,
        "description" => ActivityField::Description,
        "state" => ActivityField::State,
        "priority" => ActivityField::Priority,
        "type" => ActivityField::Type,
        "assignee" => ActivityField::Assignee,
        "archived" => ActivityField::Archived,
        "labels" => ActivityField::Labels,
        "parent" => ActivityField::Parent,
        "milestone" => ActivityField::Milestone,
        "release" => ActivityField::Release,
        "due" => ActivityField::Due,
        "estimate" => ActivityField::Estimate,
        "cycle" => ActivityField::Cycle,
        _ => ActivityField::Unknown,
    }
}

/// A `notifications` row joined with its issue's project, times in Unix milliseconds.
pub(crate) struct NotificationRecord {
    pub(crate) id: Uuid,
    pub(crate) user_id: Uuid,
    pub(crate) kind: String,
    pub(crate) issue_id: Uuid,
    pub(crate) project_id: Uuid,
    pub(crate) comment_id: Option<Uuid>,
    pub(crate) actor_id: Option<Uuid>,
    pub(crate) created_ms: i64,
    pub(crate) read: bool,
}

impl From<NotificationRecord> for NotificationRow {
    fn from(record: NotificationRecord) -> Self {
        Self {
            id: NotificationId::from_uuid(record.id),
            user: UserId::from_uuid(record.user_id),
            kind: match record.kind.as_str() {
                "mention" => NotificationKind::Mention,
                "assigned" => NotificationKind::Assigned,
                "comment" => NotificationKind::Comment,
                "moved" => NotificationKind::Moved,
                "pull_opened" => NotificationKind::PullOpened,
                "pull_merged" => NotificationKind::PullMerged,
                "pull_closed" => NotificationKind::PullClosed,
                _ => NotificationKind::Unknown,
            },
            issue: IssueId::from_uuid(record.issue_id),
            project: ProjectId::from_uuid(record.project_id),
            comment: record.comment_id.map(CommentId::from_uuid),
            actor: record.actor_id.map(UserId::from_uuid),
            created_ms: record.created_ms,
            read: record.read,
        }
    }
}

#[cfg(test)]
mod tests;
