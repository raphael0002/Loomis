//! GitHub webhooks (P1-M22). Each connected repo posts to `/github/{repo}`, signed with its own
//! secret: a delivery is verified before it is parsed, applied at most once, and its links and
//! status moves reach clients like any other change, made by "an integration".
use std::{
    collections::HashSet,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use axum::{
    Form,
    body::{Body, Bytes, to_bytes},
    extract::{DefaultBodyLimit, FromRequest, Path, Request, State},
    http::{
        HeaderMap, HeaderValue, Method, StatusCode,
        header::{CONTENT_LENGTH, CONTENT_TYPE},
    },
};
use domain::{
    GitEvent, HookHealth, IssueId, IssueRef, Move, ProjectId, PullDelivery, PullState, RepoId,
    SortKey, StatusCategory, WorkflowStateId, WorkspaceId, automation, forward, issue_refs,
    pull_event, pull_refs,
};
use hmac::{Hmac, KeyInit, Mac};
use protocol::{Change, Row};
use serde::Deserialize;
use sha2::Sha256;
use sqlx::PgExecutor;
use tokio::{
    sync::{Semaphore, SemaphorePermit},
    time::timeout,
};
use uuid::Uuid;

use crate::{
    db::{self, DbError, RepoRecord, Tx},
    http::AppState,
    mutate::stamp_sql,
    notices::{self, Notice},
    order,
};

/// Largest delivery read at any time: pull requests and most pushes are kilobytes.
const BODY_MAX: usize = 2 * 1024 * 1024;
/// GitHub's own cap: a push listing thousands of changed files. Only `LARGE_AT_ONCE` of these
/// are in memory at a time.
const LARGE_MAX: usize = 25 * 1024 * 1024;
const LARGE_AT_ONCE: usize = 2;
const LARGE_WAIT: Duration = Duration::from_secs(4);
/// How long a delivery may take to arrive: GitHub gives up after 10 s.
const READ_TIME: Duration = Duration::from_secs(10);
static LARGE: Semaphore = Semaphore::const_new(LARGE_AT_ONCE);
/// What all others may hold together until their signature is checked, in KiB.
const HELD_KIB: usize = 128 * 1024;
static HELD: Semaphore = Semaphore::const_new(HELD_KIB);
const FORM: &str = "application/x-www-form-urlencoded";
/// Most links one delivery makes: it runs under the workspace's writer lock.
const LINKS_MAX: usize = 250;
pub(crate) const TITLE_MAX: usize = 300;
pub(crate) const EXTERNAL_MAX: usize = 255;
const URL_MAX: usize = 500;
/// Most bytes kept of how a pull request's checks stand; more checks than that are not counted.
const RUNS_MAX: i32 = 64 * 1024;

#[derive(Debug, thiserror::Error)]
enum HookError {
    #[error("no such repo")]
    Unknown,
    #[error("bad signature")]
    Unsigned,
    #[error("malformed delivery")]
    Malformed,
    #[error("delivery too large")]
    TooLarge,
    #[error("too many large deliveries at once, or one that came too slowly")]
    Busy,
    #[error(transparent)]
    Db(#[from] DbError),
}

impl HookError {
    /// What people read as the repo's last error: never anything the sender wrote. `None` when
    /// there is no repo to tell of.
    const fn reason(&self) -> Option<&'static str> {
        match self {
            Self::Unknown => None,
            Self::Unsigned => Some("the secret does not match"),
            Self::Malformed => Some("Loomis could not read the delivery"),
            Self::TooLarge => Some("the delivery was too large"),
            Self::Busy => Some("the server could not take the delivery in time"),
            Self::Db(_) => Some("the server could not save the delivery"),
        }
    }
}

impl From<sqlx::Error> for HookError {
    fn from(error: sqlx::Error) -> Self {
        Self::Db(error.into())
    }
}

pub(crate) async fn hook(
    State(state): State<AppState>,
    Path(repo): Path<Uuid>,
    headers: HeaderMap,
    body: Body,
) -> StatusCode {
    let repo = RepoId::from_uuid(repo);
    let result = receive(&state, repo, &headers, body).await;
    if let Err(error) = &result
        && let Some(reason) = error.reason()
        && let Err(error) = failed(&state, repo, reason).await
    {
        tracing::error!(%error, "a failed GitHub delivery was not noted");
    }
    match result {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(HookError::Unknown) => StatusCode::NOT_FOUND,
        Err(HookError::Unsigned) => StatusCode::UNAUTHORIZED,
        Err(HookError::Malformed) => StatusCode::BAD_REQUEST,
        Err(HookError::TooLarge) => StatusCode::PAYLOAD_TOO_LARGE,
        Err(HookError::Busy) => StatusCode::SERVICE_UNAVAILABLE,
        Err(HookError::Db(error)) => {
            tracing::error!(%error, "a GitHub delivery failed");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

async fn receive(
    state: &AppState,
    repo: RepoId,
    headers: &HeaderMap,
    body: Body,
) -> Result<(), HookError> {
    // github_repos has no row-level security: the delivery does not know its workspace yet.
    let found = sqlx::query!(
        "SELECT workspace_id, project_id, full_name, secret FROM github_repos \
         WHERE id = $1 AND archived_at IS NULL",
        repo.as_uuid()
    )
    .fetch_optional(&state.pool)
    .await?
    .ok_or(HookError::Unknown)?;
    let workspace = WorkspaceId::from_uuid(found.workspace_id);
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let tag = header("x-hub-signature-256").and_then(signature);
    let tag = tag.ok_or(HookError::Unsigned)?;
    // Read only once the repo is known: an unknown address costs one lookup, not a body.
    let (body, turn) = read(workspace, headers, body).await?;
    if !signed(&found.secret, &body, &tag) {
        return Err(HookError::Unsigned);
    }
    let delivery = header("x-github-delivery")
        .filter(|id| (1..=100).contains(&id.len()))
        .ok_or(HookError::Malformed)?;
    let name = header("x-github-event").ok_or(HookError::Malformed)?;
    let event = if header("content-type").is_some_and(|kind| kind.starts_with(FORM)) {
        parse(name, payload(body.clone()).await?.as_bytes())?
    } else {
        parse(name, &body)?
    };
    // Only what counts is left in `event`; others may have the memory while this waits its turn
    // to write.
    drop((body, turn));
    if matches!(event, Event::Ignored) && noting(&state.pool, repo, true).await?.is_none() {
        return Ok(());
    }
    let writer = state.hub.writer(workspace).await;
    let mut tx = db::begin_write(&state.pool, workspace).await?;
    let fresh = sqlx::query!(
        "INSERT INTO github_deliveries (repo_id, delivery) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        repo.as_uuid(),
        delivery
    )
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    let project = ProjectId::from_uuid(found.project_id);
    let key = sqlx::query_scalar!(
        "SELECT key FROM projects WHERE id = $1 AND archived_at IS NULL",
        project.as_uuid()
    )
    .fetch_optional(&mut *tx)
    .await?;
    let (true, Some(key)) = (fresh, key) else {
        // A repeat, or a project archived since: nothing to do.
        return Ok(());
    };
    let mut apply = Apply {
        tx,
        workspace,
        project,
        repo,
        key,
        home: format!("https://github.com/{}", found.full_name),
        budget: LINKS_MAX,
        changes: Vec::new(),
    };
    apply.event(event).await?;
    let Apply {
        mut tx,
        mut changes,
        ..
    } = apply;
    changes.extend(note(&mut tx, repo, None).await?);
    tx.commit().await?;
    writer.publish(changes);
    Ok(())
}

/// Tells the project that a delivery failed. Most junk stops at one lookup, without a turn to
/// write.
async fn failed(state: &AppState, repo: RepoId, reason: &str) -> Result<(), HookError> {
    let Some(workspace) = noting(&state.pool, repo, false).await? else {
        return Ok(());
    };
    let writer = state.hub.writer(workspace).await;
    let mut tx = db::begin_write(&state.pool, workspace).await?;
    let noted = note(&mut tx, repo, Some(reason)).await?;
    tx.commit().await?;
    writer.publish(noted.into_iter().collect());
    Ok(())
}

/// The workspace of a connected repo whose row is due to say that a delivery arrived (`good`) or
/// failed.
async fn noting(
    db: impl PgExecutor<'_>,
    repo: RepoId,
    good: bool,
) -> Result<Option<WorkspaceId>, HookError> {
    let found = sqlx::query!(
        r#"SELECT workspace_id,
               (extract(epoch FROM last_delivery_at) * 1000)::bigint AS delivered_ms,
               (extract(epoch FROM last_error_at) * 1000)::bigint AS failed_ms,
               (extract(epoch FROM clock_timestamp()) * 1000)::bigint AS "now_ms!"
           FROM github_repos WHERE id = $1 AND archived_at IS NULL"#,
        repo.as_uuid()
    )
    .fetch_optional(db)
    .await?;
    Ok(found
        .filter(|found| {
            let health = HookHealth {
                delivered_ms: found.delivered_ms,
                failed_ms: found.failed_ms,
            };
            health.worth_noting(good, found.now_ms)
        })
        .map(|found| WorkspaceId::from_uuid(found.workspace_id)))
}

/// Writes on the repo's row that a delivery arrived, or failed for `error`, when that is due and its
/// project is open. The other of the two stays as it was, but never later than now: a clock set
/// back would leave a failure newer than every delivery.
async fn note(tx: &mut Tx, repo: RepoId, error: Option<&str>) -> Result<Option<Change>, HookError> {
    let Some(workspace) = noting(&mut **tx, repo, error.is_none()).await? else {
        return Ok(None);
    };
    let record = sqlx::query_as!(
        RepoRecord,
        r#"UPDATE github_repos SET
               last_delivery_at = CASE WHEN $2::text IS NULL THEN clock_timestamp()
                                       ELSE last_delivery_at END,
               last_error_at = CASE WHEN $2::text IS NULL AND last_error_at IS NULL THEN NULL
                                    WHEN $2::text IS NULL
                                    THEN LEAST(last_error_at, clock_timestamp())
                                    ELSE clock_timestamp() END,
               last_error = COALESCE($2, last_error)
           WHERE id = $1 AND EXISTS (SELECT 1 FROM projects p
                                     WHERE p.id = project_id AND p.archived_at IS NULL)
           RETURNING id, project_id, full_name, false AS "archived!",
               (extract(epoch FROM last_delivery_at) * 1000)::bigint AS last_delivery_ms,
               last_error, (extract(epoch FROM last_error_at) * 1000)::bigint AS last_error_ms"#,
        repo.as_uuid(),
        error
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(record) = record else {
        return Ok(None);
    };
    let project = ProjectId::from_uuid(record.project_id);
    let row = Row::Repo(record.into());
    let id = repo.as_uuid();
    let sync_id = db::log_change(tx, workspace, Some(project), None, &row, id, "update").await?;
    Ok(Some(Change { sync_id, row }))
}

/// Marks a workspace as having a large delivery under way until dropped, also when the sender hangs
/// up.
struct Place(WorkspaceId);

/// What a delivery holds until it is read, checked and parsed.
type Turn = (Option<Place>, SemaphorePermit<'static>);

impl Drop for Place {
    fn drop(&mut self) {
        reading().remove(&self.0);
    }
}

/// A large delivery's turn. A workspace has at most one: whoever connects many repos cannot take
/// them all.
async fn turn(workspace: WorkspaceId) -> Option<Turn> {
    if !reading().insert(workspace) {
        return None;
    }
    let place = Place(workspace);
    let permit = timeout(LARGE_WAIT, LARGE.acquire()).await.ok()?.ok()?;
    Some((Some(place), permit))
}

/// The turn of any other, by its size.
async fn small_turn(length: usize) -> Option<Turn> {
    let kib = u32::try_from(length.div_ceil(1024)).ok()?;
    let permit = timeout(LARGE_WAIT, HELD.acquire_many(kib)).await;
    Some((None, permit.ok()?.ok()?))
}

/// The workspaces with a large delivery under way.
fn reading() -> MutexGuard<'static, HashSet<WorkspaceId>> {
    static READING: LazyLock<Mutex<HashSet<WorkspaceId>>> = LazyLock::new(Mutex::default);
    READING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The whole body and its turn.
async fn read(
    workspace: WorkspaceId,
    headers: &HeaderMap,
    body: Body,
) -> Result<(Bytes, Turn), HookError> {
    let length = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok()?.parse::<usize>().ok());
    // One that does not say how long it is may be as long as any.
    let small = length.unwrap_or(BODY_MAX);
    if small <= BODY_MAX {
        let turn = small_turn(small).await.ok_or(HookError::Busy)?;
        return Ok((arrived(body, small).await?, turn));
    }
    if length.is_some_and(|length| length > LARGE_MAX) {
        return Err(HookError::TooLarge);
    }
    let turn = turn(workspace).await.ok_or(HookError::Busy)?;
    Ok((arrived(body, LARGE_MAX).await?, turn))
}

async fn arrived(body: Body, max: usize) -> Result<Bytes, HookError> {
    timeout(READ_TIME, to_bytes(body, max))
        .await
        .map_err(|_| HookError::Busy)?
        .map_err(|_| HookError::TooLarge)
}

/// The JSON in a form-encoded delivery, which GitHub's own webhook form sends by default.
async fn payload(body: Bytes) -> Result<String, HookError> {
    #[derive(Deserialize)]
    struct Sent {
        payload: String,
    }
    let mut request = Request::new(Body::from(body));
    *request.method_mut() = Method::POST;
    request
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(FORM));
    // `read` has already held the body to its limit.
    DefaultBodyLimit::disable().apply(&mut request);
    Form::<Sent>::from_request(request, &())
        .await
        .map(|Form(sent)| sent.payload)
        .map_err(|_| HookError::Malformed)
}

/// What a delivery's header ("sha256=<hex>") says.
fn signature(header: &str) -> Option<[u8; 32]> {
    header.strip_prefix("sha256=").and_then(from_hex)
}

/// Whether `tag` is the HMAC-SHA256 of `body` under `secret`, compared in constant time.
fn signed(secret: &str, body: &[u8], tag: &[u8; 32]) -> bool {
    <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes())
        .is_ok_and(|mac| mac.chain_update(body).verify_slice(tag).is_ok())
}

fn from_hex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0; 32];
    let (pairs, _) = text.as_bytes().as_chunks::<2>();
    for (byte, pair) in out.iter_mut().zip(pairs) {
        let digit = |c: u8| char::from(c).to_digit(16);
        *byte = u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?).ok()?;
    }
    Some(out)
}

#[derive(Deserialize)]
struct Repository {
    default_branch: String,
    #[serde(default)]
    id: u64,
    #[serde(default)]
    private: bool,
}

#[derive(Deserialize)]
struct HeadRepository {
    id: u64,
}

#[derive(Deserialize)]
struct RefEvent {
    #[serde(rename = "ref")]
    name: String,
    ref_type: String,
}

#[derive(Deserialize)]
struct PushEvent {
    #[serde(default)]
    commits: Vec<Commit>,
}

#[derive(Deserialize)]
struct Commit {
    id: String,
    message: String,
}

#[derive(Deserialize)]
struct PullEvent {
    action: String,
    pull_request: Pull,
    repository: Repository,
}

#[derive(Deserialize)]
struct Pull {
    number: u64,
    title: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    merged: bool,
    #[serde(default)]
    merged_at: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    state: String,
    head: Branch,
    base: Branch,
    #[serde(default)]
    author_association: String,
}

impl PullEvent {
    /// Whether anyone could have opened it: in a public repository, from a copy of it, and by
    /// somebody who has no part in it. A branch of the repository itself needs the right to write.
    fn by_stranger(&self) -> bool {
        let pull = &self.pull_request;
        let from = pull.head.repo.as_ref().map(|repo| repo.id);
        let known = ["OWNER", "MEMBER", "COLLABORATOR"];
        !self.repository.private
            && from != Some(self.repository.id)
            && !known.contains(&pull.author_association.as_str())
    }
}

#[derive(Deserialize)]
struct Branch {
    #[serde(rename = "ref")]
    name: String,
    #[serde(default)]
    sha: Option<String>,
    /// The repository of the branch; none once that is deleted.
    #[serde(default)]
    repo: Option<HeadRepository>,
}

#[derive(Deserialize)]
struct RunEvent {
    check_run: Run,
}

#[derive(Deserialize)]
struct Run {
    name: String,
    status: String,
    #[serde(default)]
    conclusion: Option<String>,
    head_sha: String,
    #[serde(default)]
    pull_requests: Vec<RunPull>,
}

#[derive(Deserialize)]
struct RunPull {
    number: u64,
    head: RunHead,
}

#[derive(Deserialize)]
struct RunHead {
    sha: String,
}

#[derive(Deserialize)]
struct StatusEvent {
    sha: String,
    state: String,
    context: String,
}

/// One check on one commit, and how it stands in the database's words.
struct Check {
    name: String,
    commit: String,
    /// The pull requests GitHub says the commit is the newest of.
    pulls: Vec<String>,
    stands: &'static str,
}

impl From<Run> for Check {
    fn from(run: Run) -> Self {
        let stands = match run.conclusion.as_deref() {
            _ if run.status != "completed" => "running",
            Some("success" | "neutral" | "skipped") => "passed",
            _ => "failed",
        };
        let newest = |pull: &RunPull| pull.head.sha == run.head_sha;
        let pulls = run.pull_requests.iter().filter(|pull| newest(pull));
        Self {
            pulls: pulls.map(|pull| pull.number.to_string()).collect(),
            name: run.name,
            commit: run.head_sha,
            stands,
        }
    }
}

impl From<StatusEvent> for Check {
    fn from(status: StatusEvent) -> Self {
        Self {
            name: status.context,
            commit: status.sha,
            pulls: Vec::new(),
            stands: match status.state.as_str() {
                "pending" => "running",
                "success" => "passed",
                _ => "failed",
            },
        }
    }
}

/// A commit whose message names issues.
struct Naming {
    id: String,
    title: String,
    refs: Vec<IssueRef>,
}

enum Event {
    Branch {
        name: String,
        created: bool,
    },
    Push(Vec<Naming>),
    Pull(Box<PullEvent>),
    Check(Check),
    /// `ping`, tags and every event Loomis does not act on.
    Ignored,
}

fn parse(event: &str, body: &[u8]) -> Result<Event, HookError> {
    let json = |_| HookError::Malformed;
    Ok(match event {
        "create" | "delete" => {
            let found: RefEvent = serde_json::from_slice(body).map_err(json)?;
            if found.ref_type != "branch" {
                return Ok(Event::Ignored);
            }
            Event::Branch {
                name: found.name,
                created: event == "create",
            }
        }
        "push" => {
            let found: PushEvent = serde_json::from_slice(body).map_err(json)?;
            Event::Push(found.commits.iter().filter_map(naming).collect())
        }
        "pull_request" => Event::Pull(serde_json::from_slice(body).map_err(json)?),
        "check_run" => {
            let found: RunEvent = serde_json::from_slice(body).map_err(json)?;
            Event::Check(found.check_run.into())
        }
        "status" => {
            let found: StatusEvent = serde_json::from_slice(body).map_err(json)?;
            Event::Check(found.into())
        }
        _ => Event::Ignored,
    })
}

/// `None` for a commit that names no issue, or whose id is none.
fn naming(commit: &Commit) -> Option<Naming> {
    let refs = issue_refs(&commit.message);
    let title = commit.message.lines().next().unwrap_or_default();
    (commit_id(&commit.id) && !refs.is_empty()).then(|| Naming {
        id: commit.id.clone(),
        title: title.chars().take(TITLE_MAX).collect(),
        refs,
    })
}

/// `name` as one path of a URL: unreserved bytes and `/` kept, the rest percent-encoded.
pub(crate) fn url_path(name: &str) -> String {
    name.bytes()
        .fold(String::with_capacity(name.len()), |mut out, byte| {
            if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
                out.push(char::from(byte));
            } else {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                out.push('%');
                out.push(char::from(HEX[usize::from(byte >> 4)]));
                out.push(char::from(HEX[usize::from(byte & 15)]));
            }
            out
        })
}

/// A full commit id: 40 hex digits (SHA-1) or 64 (SHA-256).
pub(crate) fn commit_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn place(sort_key: String) -> Result<SortKey, DbError> {
    SortKey::try_from(sort_key).map_err(|_| DbError::Stored("workflow state sort key"))
}

/// One delivery's writes, in one transaction under the workspace's writer lock.
struct Apply {
    tx: Tx,
    workspace: WorkspaceId,
    project: ProjectId,
    repo: RepoId,
    /// The project's key: refs to other projects' issues are not this repo's business.
    key: String,
    /// `https://github.com/<owner>/<name>`: every link is built from it, never taken from the
    /// payload, so a link always points at the connected repo.
    home: String,
    /// How many more issues this delivery may still touch.
    budget: usize,
    changes: Vec<Change>,
}

/// A live issue of the project, where it stands.
struct Open {
    id: IssueId,
    state: WorkflowStateId,
    category: StatusCategory,
    /// Where the state stands in the project's workflow.
    place: SortKey,
}

struct OpenRecord {
    id: Uuid,
    state_id: Uuid,
    category: String,
    sort_key: String,
}

impl TryFrom<OpenRecord> for Open {
    type Error = DbError;

    fn try_from(record: OpenRecord) -> Result<Self, DbError> {
        Ok(Self {
            id: IssueId::from_uuid(record.id),
            state: WorkflowStateId::from_uuid(record.state_id),
            category: db::category(&record.category)?,
            place: place(record.sort_key)?,
        })
    }
}

/// What a link remembers of the move its pull request made.
struct Moved {
    from: Option<Uuid>,
    to: Option<Uuid>,
    /// The link stands otherwise, as a delivery sent later but received first said.
    outdated: bool,
}

impl Apply {
    async fn event(&mut self, event: Event) -> Result<(), HookError> {
        match event {
            Event::Branch { name, created } => self.branch(&name, created).await,
            Event::Push(commits) => self.push(commits).await,
            Event::Pull(pull) => self.pull(&pull).await,
            Event::Check(check) => self.check(&check).await,
            Event::Ignored => Ok(()),
        }
    }

    /// This project's issues among `refs`, within what is left of the delivery's budget.
    fn ours(&mut self, refs: Vec<IssueRef>) -> Vec<IssueRef> {
        let refs: Vec<IssueRef> = refs
            .into_iter()
            .filter(|found| found.key == self.key)
            .take(self.budget)
            .collect();
        self.budget -= refs.len();
        refs
    }

    /// The live issues a branch or pull request concerns, each with whether it closes the issue:
    /// those `refs` name, then those that carry its link without being named.
    async fn concerned(
        &mut self,
        kind: &str,
        external: &str,
        refs: Vec<IssueRef>,
    ) -> Result<Vec<(Open, bool)>, HookError> {
        let mut issues = Vec::new();
        for found in self.ours(refs) {
            if let Some(issue) = self.issue(found.number).await? {
                issues.push((issue, found.closes));
            }
        }
        let named: Vec<Uuid> = issues.iter().map(|(issue, _)| issue.id.as_uuid()).collect();
        let carrying = sqlx::query_as!(
            OpenRecord,
            "SELECT i.id, i.state_id, s.category, s.sort_key FROM git_links l \
             JOIN issues i ON i.id = l.issue_id JOIN workflow_states s ON s.id = i.state_id \
             WHERE l.repo_id = $1 AND l.kind = $2 AND l.external = $3 \
               AND l.archived_at IS NULL AND i.archived_at IS NULL AND i.id <> ALL ($4) \
             ORDER BY i.id LIMIT $5",
            self.repo.as_uuid(),
            kind,
            external,
            &named,
            i64::try_from(self.budget).unwrap_or(i64::MAX)
        )
        .fetch_all(&mut *self.tx)
        .await?;
        self.budget -= carrying.len();
        for record in carrying {
            issues.push((record.try_into()?, false));
        }
        Ok(issues)
    }

    async fn branch(&mut self, name: &str, created: bool) -> Result<(), HookError> {
        let url = format!("{}/tree/{}", self.home, url_path(name));
        for (issue, _) in self.concerned("branch", name, issue_refs(name)).await? {
            let link = Link {
                kind: "branch",
                external: name,
                title: name,
                url: &url,
                state: if created { "open" } else { "closed" },
                merged_at: None,
                updated_at: None,
            };
            // A deleted branch only closes a link it made; it never makes one.
            if !created && !self.linked(&issue, &link).await? {
                continue;
            }
            if self.link(&issue, &link).await?.is_none() {
                continue;
            }
            if created && automation(GitEvent::BranchCreated, issue.category) == Some(Move::Start) {
                let target = self.state_for(Move::Start, &issue).await?;
                self.move_issue(&issue, target).await?;
            }
        }
        Ok(())
    }

    async fn push(&mut self, commits: Vec<Naming>) -> Result<(), HookError> {
        for commit in commits {
            let url = format!("{}/commit/{}", self.home, commit.id);
            for found in self.ours(commit.refs) {
                let Some(issue) = self.issue(found.number).await? else {
                    continue;
                };
                let link = Link {
                    kind: "commit",
                    external: &commit.id,
                    title: &commit.title,
                    url: &url,
                    state: "open",
                    merged_at: None,
                    updated_at: None,
                };
                self.link(&issue, &link).await?;
            }
        }
        Ok(())
    }

    async fn pull(&mut self, event: &PullEvent) -> Result<(), HookError> {
        let pull = &event.pull_request;
        let stands = if pull.merged {
            PullState::Merged
        } else if event.action == "closed" || pull.state == "closed" {
            PullState::Closed
        } else {
            PullState::Open
        };
        let state = match stands {
            PullState::Merged => "merged",
            PullState::Closed => "closed",
            PullState::Open if pull.draft => "draft",
            PullState::Open => "open",
        };
        let body = pull.body.as_deref().unwrap_or_default();
        let named = pull_refs(&pull.title, body, &pull.head.name);
        let number = pull.number.to_string();
        let url = format!("{}/pull/{number}", self.home);
        let delivery = PullDelivery {
            action: &event.action,
            state: stands,
            draft: pull.draft,
            into_default: pull.base.name == event.repository.default_branch,
        };
        for (issue, closes) in self.concerned("pull", &number, named).await? {
            let link = Link {
                kind: "pull",
                external: &number,
                title: &pull.title,
                url: &url,
                state,
                merged_at: pull.merged_at.as_deref(),
                updated_at: pull.updated_at.as_deref(),
            };
            let new = !self.linked(&issue, &link).await?;
            let Some((id, moved)) = self.link(&issue, &link).await? else {
                continue;
            };
            if let Some(commit) = pull.head.sha.as_deref() {
                self.newest(id, commit, link.updated_at).await?;
            }
            sqlx::query!(
                "UPDATE git_links SET github_updated_at = \
                     GREATEST(github_updated_at, $2::text::timestamptz) WHERE id = $1",
                id,
                link.updated_at
            )
            .execute(&mut *self.tx)
            .await?;
            // A stranger's request is only linked, until somebody merges it.
            if moved.outdated || (event.by_stranger() && !pull.merged) {
                continue;
            }
            let told = match stands {
                PullState::Open if new => Some("pull_opened"),
                PullState::Merged if event.action == "closed" => Some("pull_merged"),
                PullState::Closed if event.action == "closed" => Some("pull_closed"),
                _ => None,
            };
            if let Some(kind) = told {
                self.tell(issue.id, kind).await?;
            }
            let step = pull_event(&delivery, closes, new)
                .and_then(|git_event| automation(git_event, issue.category));
            let Some(step) = step else {
                continue;
            };
            let target = if step == Move::Revert {
                self.revert_to(&issue, id, &moved).await?
            } else {
                self.state_for(step, &issue).await?
            };
            if self.move_issue(&issue, target).await? && step != Move::Revert {
                sqlx::query!(
                    "UPDATE git_links SET moved_from = $2, moved_to = $3 WHERE id = $1",
                    id,
                    issue.state.as_uuid(),
                    target.map(WorkflowStateId::as_uuid)
                )
                .execute(&mut *self.tx)
                .await?;
            }
        }
        Ok(())
    }

    /// Notes the newest commit of a pull request; the checks of the one before no longer count.
    async fn newest(
        &mut self,
        link: Uuid,
        commit: &str,
        updated_at: Option<&str>,
    ) -> Result<(), HookError> {
        if !commit_id(commit) {
            return Ok(());
        }
        let checked = sqlx::query_scalar!(
            r#"UPDATE git_links l SET head = $2, runs = '{}', checks = NULL
               FROM (SELECT id, checks FROM git_links WHERE id = $1) old
               WHERE l.id = old.id AND l.head IS DISTINCT FROM $2
                 AND (l.github_updated_at > $3::text::timestamptz) IS NOT TRUE
               RETURNING old.checks IS NOT NULL AS "checked!""#,
            link,
            commit,
            updated_at
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        if checked == Some(true) {
            self.say(link, "update").await?;
        }
        Ok(())
    }

    /// Notes how one check stands on every pull request whose newest commit it ran on.
    async fn check(&mut self, check: &Check) -> Result<(), HookError> {
        if !commit_id(&check.commit) {
            return Ok(());
        }
        let name: String = check.name.chars().take(EXTERNAL_MAX).collect();
        let changed = sqlx::query_scalar!(
            r#"WITH told AS (
                   SELECT id, checks, runs || jsonb_build_object($3::text, $4::text) AS runs
                   FROM git_links
                   WHERE repo_id = $1 AND kind = 'pull'
                     AND (head = $2 OR (head IS NULL AND external = ANY ($5)))
                     AND pg_column_size(runs) < $6
                   FOR UPDATE)
               UPDATE git_links l SET head = $2, runs = told.runs,
                   checks = CASE
                       WHEN jsonb_path_exists(told.runs, '$.* ? (@ == "failed")') THEN 'failed'
                       WHEN jsonb_path_exists(told.runs, '$.* ? (@ == "running")') THEN 'running'
                       ELSE 'passed'
                   END
               FROM told WHERE l.id = told.id
               RETURNING CASE WHEN l.checks IS DISTINCT FROM told.checks THEN l.id END AS id"#,
            self.repo.as_uuid(),
            check.commit,
            name,
            check.stands,
            &check.pulls,
            RUNS_MAX
        )
        .fetch_all(&mut *self.tx)
        .await?;
        for link in changed.into_iter().flatten() {
            self.say(link, "update").await?;
        }
        Ok(())
    }

    /// Sends a link as it now stands.
    async fn say(&mut self, link: Uuid, op: &str) -> Result<(), HookError> {
        let row = db::git_link(&mut *self.tx, link).await?;
        self.log(Row::GitLink(row), link, op).await
    }

    /// Where a closed pull request puts its issue back: the state the issue's pull requests moved
    /// it from (this one's own move, or a sibling's when this one opened after the move), if
    /// nobody moved the issue since, no other pull request for it is open and none was merged
    /// after the move.
    async fn revert_to(
        &mut self,
        issue: &Open,
        link: Uuid,
        moved: &Moved,
    ) -> Result<Option<WorkflowStateId>, HookError> {
        let own = moved
            .from
            .filter(|_| moved.to == Some(issue.state.as_uuid()));
        let from = match own {
            Some(from) => Some(from),
            None => sqlx::query_scalar!(
                "SELECT moved_from FROM git_links WHERE issue_id = $1 AND kind = 'pull' \
                 AND moved_to = $2 AND moved_from IS NOT NULL \
                 AND archived_at IS NULL LIMIT 1",
                issue.id.as_uuid(),
                issue.state.as_uuid()
            )
            .fetch_optional(&mut *self.tx)
            .await?
            .flatten(),
        };
        let Some(from) = from else {
            return Ok(None);
        };
        let others = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM git_links WHERE issue_id = $1 AND kind = 'pull'
                   AND id <> $2 AND archived_at IS NULL AND (state IN ('open', 'draft') OR (state = 'merged'
                       AND updated_at > (SELECT max(created_at) FROM activity
                                         WHERE issue_id = $1 AND field = 'state')))) AS "holds!""#,
            issue.id.as_uuid(),
            link
        )
        .fetch_one(&mut *self.tx)
        .await?;
        Ok((!others).then(|| WorkflowStateId::from_uuid(from)))
    }

    async fn issue(&mut self, number: u32) -> Result<Option<Open>, HookError> {
        let Ok(number) = i32::try_from(number) else {
            return Ok(None);
        };
        let found = sqlx::query_as!(
            OpenRecord,
            "SELECT i.id, i.state_id, s.category, s.sort_key FROM issues i \
             JOIN workflow_states s ON s.id = i.state_id \
             WHERE i.project_id = $1 AND i.number = $2 AND i.archived_at IS NULL",
            self.project.as_uuid(),
            number
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        Ok(found.map(Open::try_from).transpose()?)
    }

    /// The project's state an automation sends issues to: the first live one of its category,
    /// a state named "In review" first for reviews. `None` when that would send `issue` back.
    async fn state_for(
        &mut self,
        step: Move,
        issue: &Open,
    ) -> Result<Option<WorkflowStateId>, HookError> {
        let (category, prefer) = match step {
            Move::Start => ("in_progress", ""),
            Move::Review => ("in_progress", "in review"),
            Move::Finish => ("done", ""),
            Move::Revert => return Ok(None),
        };
        let found = sqlx::query!(
            "SELECT id, category, sort_key FROM workflow_states \
             WHERE project_id = $1 AND category = $2 AND archived_at IS NULL \
             ORDER BY lower(name) = $3 DESC, sort_key LIMIT 1",
            self.project.as_uuid(),
            category,
            prefer
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        let Some(found) = found else {
            return Ok(None);
        };
        let to = (db::category(&found.category)?, place(found.sort_key)?);
        Ok(forward((issue.category, &issue.place), (to.0, &to.1))
            .then(|| WorkflowStateId::from_uuid(found.id)))
    }

    /// Whether the issue already has this link.
    async fn linked(&mut self, issue: &Open, link: &Link<'_>) -> Result<bool, HookError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM git_links WHERE issue_id = $1 AND repo_id = $2
                   AND kind = $3 AND external = $4) AS "linked!""#,
            issue.id.as_uuid(),
            self.repo.as_uuid(),
            link.kind,
            link.external
        )
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// Creates the link or refreshes what changed; returns its id and the move its pull request
    /// made. `None` for a link a person took away, which stays up to date but moves nothing, and,
    /// with nothing written, for a name or address too long to keep. A delivery older than what
    /// the link already says changes nothing.
    async fn link(
        &mut self,
        issue: &Open,
        link: &Link<'_>,
    ) -> Result<Option<(Uuid, Moved)>, HookError> {
        if !(1..=EXTERNAL_MAX).contains(&link.external.chars().count())
            || link.url.chars().count() > URL_MAX
        {
            return Ok(None);
        }
        let title: String = link.title.chars().take(TITLE_MAX).collect();
        // Only a real change is written and sent: edits, labels and pushes to a pull request's
        // branch arrive as deliveries too.
        let changed = sqlx::query!(
            r#"INSERT INTO git_links (id, workspace_id, project_id, issue_id, repo_id, kind,
                   external, title, url, state, updated_at)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10,
                   COALESCE($11::text::timestamptz, now()))
               ON CONFLICT (issue_id, repo_id, kind, external) DO UPDATE
                   SET title = EXCLUDED.title, url = EXCLUDED.url, state = EXCLUDED.state,
                       updated_at = EXCLUDED.updated_at
                   WHERE (git_links.title, git_links.url, git_links.state)
                       IS DISTINCT FROM (EXCLUDED.title, EXCLUDED.url, EXCLUDED.state)
                     AND (git_links.github_updated_at > $12::text::timestamptz) IS NOT TRUE
               RETURNING id, (xmax = 0) AS "inserted!", moved_from, moved_to,
                   archived_at IS NOT NULL AS "archived!""#,
            Uuid::now_v7(),
            self.workspace.as_uuid(),
            self.project.as_uuid(),
            issue.id.as_uuid(),
            self.repo.as_uuid(),
            link.kind,
            link.external,
            title,
            link.url,
            link.state,
            link.merged_at,
            link.updated_at
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        let Some(found) = changed else {
            let same = sqlx::query!(
                r#"SELECT id, state, moved_from, moved_to, archived_at IS NOT NULL AS "archived!"
                   FROM git_links
                   WHERE issue_id = $1 AND repo_id = $2 AND kind = $3 AND external = $4"#,
                issue.id.as_uuid(),
                self.repo.as_uuid(),
                link.kind,
                link.external
            )
            .fetch_one(&mut *self.tx)
            .await?;
            let moved = Moved {
                from: same.moved_from,
                to: same.moved_to,
                outdated: same.state != link.state,
            };
            return Ok((!same.archived).then_some((same.id, moved)));
        };
        let op = if found.inserted { "insert" } else { "update" };
        self.say(found.id, op).await?;
        let moved = Moved {
            from: found.moved_from,
            to: found.moved_to,
            outdated: false,
        };
        Ok((!found.archived).then_some((found.id, moved)))
    }

    /// Moves `issue` to the end of `target` as an integration; false when there is nowhere to go.
    /// Earlier moves by its pull requests no longer stand, so none of them can be undone.
    async fn move_issue(
        &mut self,
        issue: &Open,
        target: Option<WorkflowStateId>,
    ) -> Result<bool, HookError> {
        let Some(target) = target.filter(|target| *target != issue.state) else {
            return Ok(false);
        };
        let found = sqlx::query!(
            "SELECT category FROM workflow_states WHERE id = $1",
            target.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let lifecycle = db::category(&found.category)?.lifecycle();
        let (tx, changes) = (&mut self.tx, &mut self.changes);
        let sort_key = order::last(tx, self.workspace, target, issue.id, changes).await?;
        sqlx::query!(
            r#"UPDATE issues SET state_id = $2, sort_key = $3,
                   started_at = CASE $4 WHEN 'set' THEN COALESCE(started_at, now())
                                        WHEN 'clear' THEN NULL ELSE started_at END,
                   completed_at = CASE $5 WHEN 'set' THEN COALESCE(completed_at, now())
                                          WHEN 'clear' THEN NULL ELSE completed_at END,
                   canceled_at = CASE $6 WHEN 'set' THEN COALESCE(canceled_at, now())
                                         WHEN 'clear' THEN NULL ELSE canceled_at END
               WHERE id = $1"#,
            issue.id.as_uuid(),
            target.as_uuid(),
            sort_key.as_str(),
            stamp_sql(lifecycle.started),
            stamp_sql(lifecycle.completed),
            stamp_sql(lifecycle.canceled),
        )
        .execute(&mut *self.tx)
        .await?;
        sqlx::query!(
            "UPDATE git_links SET moved_from = NULL, moved_to = NULL \
             WHERE issue_id = $1 AND kind = 'pull'",
            issue.id.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        sqlx::query!(
            "INSERT INTO activity (id, workspace_id, issue_id, actor_kind, field, old_value, \
                 new_value) \
             VALUES ($1, $2, $3, 'integration', 'state', $4, $5)",
            Uuid::now_v7(),
            self.workspace.as_uuid(),
            issue.id.as_uuid(),
            issue.state.to_string(),
            target.to_string()
        )
        .execute(&mut *self.tx)
        .await?;
        let row = db::issue(&mut self.tx, issue.id)
            .await?
            .ok_or(DbError::Stored("moved issue"))?;
        self.log(Row::Issue(row), issue.id.as_uuid(), "update")
            .await?;
        Ok(true)
    }

    /// Tells whose task it is. The move a pull request makes is not told as well, and whose
    /// GitHub account it was is not known here.
    async fn tell(&mut self, issue: IssueId, kind: &str) -> Result<(), HookError> {
        for user in notices::owners(&mut self.tx, issue, false, None, &[]).await? {
            let notice = Notice {
                user,
                kind,
                issue,
                project: self.project,
                comment: None,
                actor: None,
            };
            if let Some(row) = notices::add(&mut self.tx, self.workspace, &notice).await? {
                let id = row.id.as_uuid();
                self.log(Row::Notification(row), id, "insert").await?;
            }
        }
        Ok(())
    }

    async fn log(&mut self, row: Row, entity: Uuid, op: &str) -> Result<(), HookError> {
        let sync_id = db::log_change(
            &mut self.tx,
            self.workspace,
            Some(self.project),
            None,
            &row,
            entity,
            op,
        )
        .await?;
        // As for people's edits: a moved issue is an event for the project's webhooks.
        if let Row::Issue(issue) = &row {
            crate::webhooks::queue_issue(&mut self.tx, self.workspace, issue, "issue.changed")
                .await?;
        }
        self.changes.push(Change { sync_id, row });
        Ok(())
    }
}

/// A link as stored: `kind` and `state` in the database's words.
struct Link<'a> {
    kind: &'static str,
    external: &'a str,
    title: &'a str,
    url: &'a str,
    state: &'static str,
    /// When a merged pull request was merged; it stands for the link's last change, so an edit
    /// long after the merge does not look like new work.
    merged_at: Option<&'a str>,
    /// When GitHub last changed the pull request, which orders its deliveries.
    updated_at: Option<&'a str>,
}

#[cfg(test)]
mod tests;
