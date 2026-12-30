//! The public REST API (v1): issues and API tokens over HTTP, under the same `can()` rules as
//! the app: a write becomes the same [`Op`] a client would send.
use std::io;

use axum::{
    Json,
    body::{Body, Bytes},
    extract::{FromRequestParts, Path, Query, RawPathParams, State},
    http::{StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
};
use domain::{
    Day, IssueId, IssueType, LabelId, Priority, ProjectId, SortKey, StatusCategory, UserId,
    WorkflowStateId, WorkspaceId,
};
use futures_util::stream;
use protocol::{
    ApiTokenRow, ImportDone, ImportRequest, MadeApiToken, Mutation, NewApiToken, Op, RejectCode,
    Secret,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    audit::{self, Kind},
    auth::{self, AuthError, Bearer},
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
    limit::IMPORTS,
    mutate,
    view::View,
};

/// How many tasks of an import go in before others may write.
const IMPORT_PART: usize = 200;

/// One issue as JSON.
#[derive(Serialize)]
pub(crate) struct ApiIssue {
    pub id: IssueId,
    /// "WEB-12".
    pub key: String,
    pub title: String,
    pub description: String,
    pub state: String,
    pub state_id: WorkflowStateId,
    pub state_category: StatusCategory,
    #[serde(rename = "type")]
    pub issue_type: IssueType,
    pub priority: Priority,
    pub assignee: Option<UserId>,
    pub labels: Vec<LabelId>,
    /// "2026-12-15".
    pub due: Option<String>,
    pub estimate: Option<u16>,
    pub logged_minutes: u32,
    pub archived: bool,
    pub triage: bool,
}

/// What can go wrong, answered as JSON-ish plain text with a status.
pub(crate) enum ApiError {
    Unauthorized,
    /// Signed in, but not a member of that workspace.
    NotMember,
    /// A member whose role does not allow it.
    Forbidden,
    NotFound,
    Invalid(&'static str),
    Rejected(RejectCode),
    /// As many people are in the voice channel as fit.
    Full,
    /// This server has no voice, or `LiveKit` does not answer.
    NoVoice,
    /// Others have every turn, or hold what it needs.
    Busy,
    Auth(AuthError),
    Db(DbError),
}

impl From<AuthError> for ApiError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::Unauthorized => Self::Unauthorized,
            AuthError::NotMember => Self::NotMember,
            other => Self::Auth(other),
        }
    }
}

impl From<DbError> for ApiError {
    fn from(error: DbError) -> Self {
        match error {
            DbError::Busy => Self::Busy,
            other => Self::Db(other),
        }
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        Self::Db(DbError::from(error))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, text) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized".to_owned()),
            Self::NotMember => (
                StatusCode::FORBIDDEN,
                "not a member of that workspace".to_owned(),
            ),
            Self::Forbidden => (StatusCode::FORBIDDEN, "not allowed".to_owned()),
            Self::NotFound => (StatusCode::NOT_FOUND, "not found".to_owned()),
            Self::Invalid(what) => (StatusCode::BAD_REQUEST, format!("invalid {what}")),
            Self::Rejected(code) => (StatusCode::BAD_REQUEST, format!("rejected: {code:?}")),
            Self::Full => (StatusCode::CONFLICT, "full".to_owned()),
            Self::NoVoice => (
                StatusCode::SERVICE_UNAVAILABLE,
                "voice is not available".to_owned(),
            ),
            Self::Busy => {
                let later = [(header::RETRY_AFTER, "2")];
                let text = "busy, try again in a moment";
                return (StatusCode::SERVICE_UNAVAILABLE, later, text).into_response();
            }
            Self::Auth(error) => {
                tracing::warn!(%error, "api sign-in failed");
                (StatusCode::UNAUTHORIZED, "unauthorized".to_owned())
            }
            Self::Db(error) => {
                tracing::error!(%error, "api request failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal error".to_owned(),
                )
            }
        };
        (status, text).into_response()
    }
}

/// A request carrying a session access token or an API token.
#[derive(Clone)]
pub(crate) struct ApiUser {
    pub(crate) user: UserId,
    /// `None` for an API token.
    session: Option<Uuid>,
}

impl FromRequestParts<AppState> for ApiUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(ApiError::Unauthorized)?;
        let (bearer, user) = auth::api_user(&state.pool, token).await?;
        let session = match bearer {
            Bearer::Session(id) => Some(id),
            // It works in the workspace that lists it, where it can be seen and revoked.
            Bearer::ApiToken(workspace) => {
                let path = RawPathParams::from_request_parts(parts, state)
                    .await
                    .map_err(|_| ApiError::NotFound)?;
                let asked =
                    (path.iter()).find_map(|(name, id)| (name == "workspace").then_some(id));
                if asked.and_then(|id| id.parse().ok()) != Some(workspace) {
                    return Err(ApiError::NotMember);
                }
                None
            }
        };
        Ok(Self { user, session })
    }
}

/// One issue's row as selected.
struct IssueRecord {
    id: Uuid,
    project_id: Uuid,
    key: String,
    number: i32,
    title: String,
    description_md: String,
    state_name: String,
    state_id: Uuid,
    state_category: String,
    issue_type: String,
    priority: i16,
    assignee_id: Option<Uuid>,
    due: Option<i32>,
    estimate: Option<i16>,
    archived: bool,
    triage: bool,
    labels: Vec<Uuid>,
    logged: i64,
}

impl TryFrom<IssueRecord> for ApiIssue {
    type Error = DbError;

    fn try_from(record: IssueRecord) -> Result<Self, DbError> {
        Ok(Self {
            id: IssueId::from_uuid(record.id),
            key: format!("{}-{}", record.key, record.number),
            title: record.title,
            description: record.description_md,
            state: record.state_name,
            state_id: WorkflowStateId::from_uuid(record.state_id),
            state_category: db::category(&record.state_category)?,
            issue_type: db::issue_type(&record.issue_type)?,
            priority: u8::try_from(record.priority)
                .ok()
                .and_then(|p| Priority::try_from(p).ok())
                .ok_or(DbError::Stored("priority"))?,
            assignee: record.assignee_id.map(UserId::from_uuid),
            labels: record.labels.into_iter().map(LabelId::from_uuid).collect(),
            due: record.due.map(|days| Day::from_days(days).to_string()),
            estimate: record
                .estimate
                .map(u16::try_from)
                .transpose()
                .map_err(|_| DbError::Stored("estimate"))?,
            logged_minutes: u32::try_from(record.logged)
                .map_err(|_| DbError::Stored("logged minutes"))?,
            archived: record.archived,
            triage: record.triage,
        })
    }
}

/// Which issues are read together.
#[derive(Clone, Copy)]
enum Which<'a> {
    One(IssueId),
    /// The next ones after a project's key and a number in it.
    After(&'a str, i32),
}

/// So many issues, and so many bytes of descriptions before the last one, are read together.
const PAGE: i64 = 200;
const PAGE_BYTES: i64 = 1024 * 1024;

/// Issues of the transaction's workspace.
async fn issue_rows(tx: &mut Tx, which: Which<'_>) -> Result<Vec<IssueRecord>, DbError> {
    let (one, key, number) = match which {
        Which::One(id) => (Some(id.as_uuid()), "", 0),
        Which::After(key, number) => (None, key, number),
    };
    sqlx::query_as!(
        IssueRecord,
        r#"SELECT id AS "id!", project_id AS "project_id!", key AS "key!", number AS "number!",
               title AS "title!", description_md AS "description_md!",
               state_name AS "state_name!", state_id AS "state_id!",
               state_category AS "state_category!", issue_type AS "issue_type!",
               priority AS "priority!", assignee_id AS "assignee_id?", due AS "due?",
               estimate AS "estimate?", archived AS "archived!", triage AS "triage!",
               labels AS "labels!", logged AS "logged!"
           FROM (SELECT page.*, sum(octet_length(description_md))
                   OVER (ORDER BY key, number) - octet_length(description_md) AS before
               FROM (
               SELECT i.id, i.project_id, p.key, i.number, i.title, i.description_md,
               s.name AS state_name, s.id AS state_id, s.category AS state_category,
               i.type AS issue_type,
               i.priority, i.assignee_id, i.due_date - DATE '1970-01-01' AS due,
               i.estimate_points AS estimate, i.archived_at IS NOT NULL AS archived,
               i.triage,
               ARRAY(SELECT label_id FROM issue_labels WHERE issue_id = i.id
                     ORDER BY label_id) AS labels,
               (SELECT COALESCE(sum(minutes), 0) FROM time_entries
                 WHERE issue_id = i.id AND archived_at IS NULL)::bigint AS logged
           FROM issues i
           JOIN projects p ON p.id = i.project_id
           JOIN workflow_states s ON s.id = i.state_id
           WHERE p.archived_at IS NULL AND ($1::uuid IS NULL OR i.id = $1)
             AND (p.key, i.number) > ($2, $3)
           ORDER BY p.key, i.number
           LIMIT $4) page) counted
           WHERE before < $5
           ORDER BY key, number"#,
        one,
        key,
        number,
        PAGE,
        PAGE_BYTES
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(DbError::from)
}
/// The issues the member may see of `which`, and after which others may follow.
async fn read_issues(
    state: &AppState,
    workspace: WorkspaceId,
    who: &ApiUser,
    which: Which<'_>,
) -> Result<(Vec<ApiIssue>, Option<(String, i32)>), ApiError> {
    let mut tx = db::begin_read(&state.pool, workspace).await?;
    let view = View::load(&mut tx, who.user, who.session)
        .await?
        .ok_or(ApiError::NotMember)?;
    let rows = issue_rows(&mut tx, which).await?;
    tx.commit().await?;
    let last = rows.last().map(|row| (row.key.clone(), row.number));
    let issues = rows
        .into_iter()
        .filter(|row| view.sees_project(ProjectId::from_uuid(row.project_id)))
        .map(|row| ApiIssue::try_from(row).map_err(ApiError::Db))
        .collect::<Result<_, _>>()?;
    Ok((issues, last))
}

async fn read_issue(
    state: &AppState,
    workspace: WorkspaceId,
    who: &ApiUser,
    id: IssueId,
) -> Result<ApiIssue, ApiError> {
    let (found, _) = read_issues(state, workspace, who, Which::One(id)).await?;
    found.into_iter().next().ok_or(ApiError::NotFound)
}

fn rejection(error: crate::MutationError) -> ApiError {
    match error {
        crate::MutationError::Rejected(code) => ApiError::Rejected(code),
        crate::MutationError::Db(error) => ApiError::Db(error),
    }
}

/// The answer to a failed write. After a database error the commit may still have landed, so every
/// open app is told to look again.
fn told(writer: &crate::sync::Writer, error: crate::MutationError) -> ApiError {
    if let crate::MutationError::Db(error) = &error
        && !error.permanent()
    {
        writer.resync();
    }
    rejection(error)
}

/// Applies one write as `who`, under every rule the app's writes follow, and tells every open app.
async fn write(
    state: &AppState,
    workspace: WorkspaceId,
    who: &ApiUser,
    op: Op,
) -> Result<(), ApiError> {
    let mutation = Mutation {
        id: Uuid::now_v7(),
        op,
    };
    let writer = state.hub.writer(workspace).await;
    let (pool, hub) = (&state.pool, &state.hub);
    match mutate::apply_live(hub, pool, workspace, who.user, who.session, mutation).await {
        Ok(applied) => {
            writer.publish(applied.changes);
            Ok(())
        }
        Err(error) => Err(told(&writer, error)),
    }
}

/// Refuses someone who may not open `workspace`.
async fn member(state: &AppState, workspace: WorkspaceId, who: &ApiUser) -> Result<(), ApiError> {
    let mut tx = db::begin_read(&state.pool, workspace).await?;
    let member = db::acting(&mut tx, who.user, who.session).await?;
    tx.commit().await?;
    member.map(drop).ok_or(ApiError::NotMember)
}

pub(crate) async fn import_issues(
    State(state): State<AppState>,
    user: ApiUser,
    Path((workspace, project)): Path<(WorkspaceId, ProjectId)>,
    Json(body): Json<ImportRequest>,
) -> Result<Json<ImportDone>, ApiError> {
    let format = domain::ImportFormat::named(&body.format).ok_or(ApiError::Invalid("format"))?;
    member(&state, workspace, &user).await?;
    let issues =
        domain::import(format, &body.csv).map_err(|_| ApiError::Rejected(RejectCode::Invalid))?;
    let _turn = IMPORTS.take(user.user).await.ok_or(ApiError::Busy)?;
    let mut all = ImportDone { made: 0, kept: 0 };
    // Others write in between. If a part fails the parts before it stay: the same file imports only
    // the rest.
    for part in issues.chunks(IMPORT_PART) {
        let writer = state.hub.writer(workspace).await;
        let done = crate::import(&state.pool, workspace, user.user, project, format, part)
            .await
            .map_err(|error| told(&writer, error))?;
        writer.publish_in_parts(done.changes);
        all.made += done.made;
        all.kept += done.kept;
    }
    Ok(Json(all))
}

/// All issues the caller sees, as one list that is read and sent page by page: a workspace may hold
/// more than fits in memory.
pub(crate) async fn list_issues(
    State(state): State<AppState>,
    user: ApiUser,
    Path(workspace): Path<WorkspaceId>,
) -> Result<Response, ApiError> {
    let first = read_issues(&state, workspace, &user, Which::After("", 0)).await?;
    let pages = stream::try_unfold((Some(first), true), move |(page, mut empty)| {
        let (state, user) = (state.clone(), user.clone());
        async move {
            let Some((issues, last)) = page else {
                return Ok(None);
            };
            let mut text = Vec::new();
            for issue in &issues {
                text.push(if empty { b'[' } else { b',' });
                empty = false;
                serde_json::to_writer(&mut text, issue).map_err(io::Error::other)?;
            }
            let next = match last {
                Some((key, number)) => {
                    let which = Which::After(&key, number);
                    let next = read_issues(&state, workspace, &user, which).await;
                    Some(next.map_err(|_| io::Error::other("the list broke off"))?)
                }
                None => {
                    text.extend(if empty { &b"[]"[..] } else { b"]" });
                    None
                }
            };
            Ok::<_, io::Error>(Some((Bytes::from(text), (next, empty))))
        }
    });
    let kind = [(header::CONTENT_TYPE, "application/json")];
    Ok((kind, Body::from_stream(pages)).into_response())
}

pub(crate) async fn get_issue(
    State(state): State<AppState>,
    user: ApiUser,
    Path((workspace, id)): Path<(WorkspaceId, IssueId)>,
) -> Result<Json<ApiIssue>, ApiError> {
    Ok(Json(read_issue(&state, workspace, &user, id).await?))
}

/// A new issue's fields; the state defaults to the project's first Todo.
#[derive(Deserialize)]
pub(crate) struct NewIssue {
    pub project: ProjectId,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub issue_type: Option<IssueType>,
    #[serde(default)]
    pub priority: Option<Priority>,
    #[serde(default)]
    pub assignee: Option<UserId>,
    #[serde(default)]
    pub state: Option<domain::WorkflowStateId>,
}

/// Where a new issue goes in `project`: the first Todo state and the end of it.
async fn placement(
    tx: &mut Tx,
    project: ProjectId,
) -> Result<(domain::WorkflowStateId, SortKey), ApiError> {
    let found = sqlx::query!(
        r#"SELECT id, (SELECT max(sort_key) FROM issues WHERE state_id = s.id) AS last
           FROM workflow_states s
           WHERE s.project_id = $1 AND s.category = 'todo' AND s.archived_at IS NULL
           ORDER BY s.sort_key LIMIT 1"#,
        project.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?
    // As for a project they may not see.
    .ok_or(ApiError::Rejected(RejectCode::NotFound))?;
    let last = found
        .last
        .map(SortKey::try_from)
        .transpose()
        .map_err(|_| ApiError::Db(DbError::Stored("issue sort key")))?;
    let sort_key = SortKey::after(last.as_ref());
    Ok((domain::WorkflowStateId::from_uuid(found.id), sort_key))
}

pub(crate) async fn create_issue(
    State(state): State<AppState>,
    user: ApiUser,
    Path(workspace): Path<WorkspaceId>,
    Json(body): Json<NewIssue>,
) -> Result<(StatusCode, Json<ApiIssue>), ApiError> {
    member(&state, workspace, &user).await?;
    let mut tx = db::begin_read(&state.pool, workspace).await?;
    let (default_state, sort_key) = placement(&mut tx, body.project).await?;
    tx.commit().await?;
    let id = IssueId::from_uuid(Uuid::now_v7());
    write(
        &state,
        workspace,
        &user,
        Op::CreateIssue {
            id,
            project: body.project,
            title: body.title,
            description_md: body.description,
            state: body.state.unwrap_or(default_state),
            issue_type: body.issue_type.unwrap_or(IssueType::Task),
            priority: body.priority.unwrap_or(Priority::None),
            assignee: body.assignee,
            sort_key,
        },
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(read_issue(&state, workspace, &user, id).await?),
    ))
}

/// Changed fields only; absent = unchanged.
#[derive(Deserialize)]
pub(crate) struct IssueChanges {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub priority: Option<Priority>,
    #[serde(default)]
    pub archived: Option<bool>,
    #[serde(default)]
    pub state: Option<domain::WorkflowStateId>,
}

pub(crate) async fn update_issue(
    State(state): State<AppState>,
    user: ApiUser,
    Path((workspace, id)): Path<(WorkspaceId, IssueId)>,
    Json(body): Json<IssueChanges>,
) -> Result<Json<ApiIssue>, ApiError> {
    member(&state, workspace, &user).await?;
    if body.title.is_some()
        || body.description.is_some()
        || body.priority.is_some()
        || body.archived.is_some()
    {
        write(
            &state,
            workspace,
            &user,
            Op::UpdateIssue {
                id,
                patch: protocol::IssuePatch {
                    title: body.title,
                    description_md: body.description,
                    priority: body.priority,
                    archived: body.archived,
                    ..protocol::IssuePatch::default()
                },
            },
        )
        .await?;
    }
    if let Some(target) = body.state {
        let mut tx = db::begin_read(&state.pool, workspace).await?;
        let last = sqlx::query_scalar!(
            "SELECT max(sort_key) FROM issues WHERE state_id = $1",
            target.as_uuid()
        )
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        let last = last
            .map(SortKey::try_from)
            .transpose()
            .map_err(|_| ApiError::Db(DbError::Stored("issue sort key")))?;
        let sort_key = SortKey::after(last.as_ref());
        write(
            &state,
            workspace,
            &user,
            Op::MoveIssue {
                id,
                state: target,
                sort_key,
            },
        )
        .await?;
    }
    Ok(Json(read_issue(&state, workspace, &user, id).await?))
}

#[derive(Deserialize)]
pub(crate) struct WorkspaceQuery {
    pub workspace: WorkspaceId,
}

/// Makes a token for the signed-in person, who must be a member of the workspace.
pub(crate) async fn create_token(
    State(state): State<AppState>,
    session: Authenticated,
    Json(body): Json<NewApiToken>,
) -> Result<Json<MadeApiToken>, ApiError> {
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 60 {
        return Err(ApiError::Invalid("name"));
    }
    // Under the workspace's row-level security, so the membership is the one asked about.
    let who = ApiUser {
        user: session.user,
        session: Some(session.id),
    };
    member(&state, body.workspace, &who).await?;
    let token = format!("lm_{}", auth::new_token()?);
    let id = Uuid::now_v7();
    let mut tx = db::begin_write(&state.pool, body.workspace).await?;
    // Again under the lock: signing them out everywhere may have come first.
    let signed_in = sqlx::query_scalar!(
        "SELECT id FROM sessions WHERE id = $1 AND revoked_at IS NULL FOR SHARE",
        session.id
    )
    .fetch_optional(&mut *tx)
    .await?;
    if signed_in.is_none() {
        return Err(ApiError::Forbidden);
    }
    db::acting(&mut tx, session.user, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)?;
    sqlx::query!(
        "INSERT INTO api_tokens (id, workspace_id, user_id, name, token_hash, session_id, \
         provider, expires_at) \
         SELECT $1, $2, $3, $4, $5, id, provider, now() + interval '1 year' \
         FROM sessions WHERE id = $6",
        id,
        body.workspace.as_uuid(),
        session.user.as_uuid(),
        name,
        auth::hash_token(&token),
        session.id
    )
    .execute(&mut *tx)
    .await?;
    let what = format!("Made the API token {name}");
    audit::record(&mut tx, body.workspace, session.by(), Kind::Security, &what).await?;
    tx.commit().await?;
    Ok(Json(MadeApiToken {
        id,
        name: name.to_owned(),
        token: Secret::new(token),
    }))
}

pub(crate) async fn list_tokens(
    State(state): State<AppState>,
    session: Authenticated,
    Query(query): Query<WorkspaceQuery>,
) -> Result<Json<Vec<ApiTokenRow>>, ApiError> {
    let rows = sqlx::query!(
        r#"SELECT id, name,
               (extract(epoch FROM last_used_at) * 1000)::bigint AS last_used_ms,
               revoked_at IS NOT NULL OR coalesce(expires_at <= now(), false) AS "revoked!",
               (extract(epoch FROM expires_at) * 1000)::bigint AS expires_ms
           FROM api_tokens
           WHERE workspace_id = $1 AND user_id = $2 ORDER BY created_at"#,
        query.workspace.as_uuid(),
        session.user.as_uuid()
    )
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| ApiTokenRow {
                id: row.id,
                name: row.name,
                last_used_ms: row.last_used_ms,
                revoked: row.revoked,
                expires_ms: row.expires_ms,
            })
            .collect(),
    ))
}

/// Revokes your own token; a revoked token signs nothing.
pub(crate) async fn revoke_token(
    State(state): State<AppState>,
    session: Authenticated,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let done = sqlx::query!(
        "UPDATE api_tokens SET revoked_at = now() \
         WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL RETURNING workspace_id, name",
        id,
        session.user.as_uuid()
    )
    .fetch_optional(&state.pool)
    .await?
    .ok_or(ApiError::NotFound)?;
    let workspace = WorkspaceId::from_uuid(done.workspace_id);
    let mut tx = db::begin_write(&state.pool, workspace).await?;
    let what = format!("Revoked the API token {}", done.name);
    audit::record(&mut tx, workspace, session.by(), Kind::Security, &what).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
