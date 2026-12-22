//! GitHub webhooks (P1-M22). Each connected repo posts to `/github/{repo}`, signed with its own
//! secret: a delivery is verified before it is parsed, applied at most once, and its links and
//! status moves reach clients like any other change, made by "an integration".
use axum::{
    Form,
    body::{Body, Bytes, to_bytes},
    extract::{FromRequest, Path, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header::CONTENT_TYPE},
};
use domain::{
    GitEvent, IssueId, IssueRef, Move, ProjectId, PullDelivery, PullState, RepoId, SortKey,
    StatusCategory, WorkflowStateId, WorkspaceId, automation, issue_refs, pull_event, pull_refs,
};
use hmac::{Hmac, KeyInit, Mac};
use protocol::{Change, GitLinkRow, Row};
use serde::Deserialize;
use sha2::Sha256;
use uuid::Uuid;

use crate::{
    db::{self, DbError, GitLinkRecord, Tx},
    http::AppState,
    mutate::stamp_sql,
};

/// Largest delivery read: pull requests and pushes are kilobytes; a push listing thousands of
/// changed files is refused rather than held in memory.
pub(crate) const BODY_MAX: usize = 2 * 1024 * 1024;
const FORM: &str = "application/x-www-form-urlencoded";
const COMMITS_MAX: usize = 100;
/// Most issues one delivery links or moves: it runs under the workspace's writer lock.
const LINKS_MAX: usize = 50;
const TITLE_MAX: usize = 300;
const EXTERNAL_MAX: usize = 255;
const URL_MAX: usize = 500;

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
    #[error(transparent)]
    Db(#[from] DbError),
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
    match receive(&state, RepoId::from_uuid(repo), &headers, body).await {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(HookError::Unknown) => StatusCode::NOT_FOUND,
        Err(HookError::Unsigned) => StatusCode::UNAUTHORIZED,
        Err(HookError::Malformed) => StatusCode::BAD_REQUEST,
        Err(HookError::TooLarge) => StatusCode::PAYLOAD_TOO_LARGE,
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
    // Read only once the repo is known: an unknown address costs one lookup, not a body.
    let body = to_bytes(body, BODY_MAX)
        .await
        .map_err(|_| HookError::TooLarge)?;
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    if !signed(&found.secret, &body, header("x-hub-signature-256")) {
        return Err(HookError::Unsigned);
    }
    let delivery = header("x-github-delivery")
        .filter(|id| (1..=100).contains(&id.len()))
        .ok_or(HookError::Malformed)?;
    let name = header("x-github-event").ok_or(HookError::Malformed)?;
    let event = if header("content-type").is_some_and(|kind| kind.starts_with(FORM)) {
        parse(name, payload(body).await?.as_bytes())?
    } else {
        parse(name, &body)?
    };
    if matches!(event, Event::Ignored) {
        return Ok(());
    }
    let workspace = WorkspaceId::from_uuid(found.workspace_id);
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
    let Apply { tx, changes, .. } = apply;
    tx.commit().await?;
    writer.publish(changes);
    Ok(())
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
    Form::<Sent>::from_request(request, &())
        .await
        .map(|Form(sent)| sent.payload)
        .map_err(|_| HookError::Malformed)
}

/// Whether `header` ("sha256=<hex>") is the HMAC-SHA256 of `body` under `secret`, compared in
/// constant time.
fn signed(secret: &str, body: &[u8], header: Option<&str>) -> bool {
    let Some(tag) = header
        .and_then(|value| value.strip_prefix("sha256="))
        .and_then(from_hex)
    else {
        return false;
    };
    <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes())
        .is_ok_and(|mac| mac.chain_update(body).verify_slice(&tag).is_ok())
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
    state: String,
    head: Branch,
    base: Branch,
}

#[derive(Deserialize)]
struct Branch {
    #[serde(rename = "ref")]
    name: String,
}

enum Event {
    Branch {
        name: String,
        created: bool,
    },
    Push(Vec<Commit>),
    Pull(Box<PullEvent>),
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
            Event::Push(found.commits)
        }
        "pull_request" => Event::Pull(serde_json::from_slice(body).map_err(json)?),
        _ => Event::Ignored,
    })
}

/// `name` as one path of a URL: unreserved bytes and `/` kept, the rest percent-encoded.
fn url_path(name: &str) -> String {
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
fn commit_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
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
}

/// What a link remembers of the move its pull request made.
struct Moved {
    from: Option<Uuid>,
    to: Option<Uuid>,
}

impl Apply {
    async fn event(&mut self, event: Event) -> Result<(), HookError> {
        match event {
            Event::Branch { name, created } => self.branch(&name, created).await,
            Event::Push(commits) => self.push(&commits).await,
            Event::Pull(pull) => self.pull(&pull).await,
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

    async fn branch(&mut self, name: &str, created: bool) -> Result<(), HookError> {
        let url = format!("{}/tree/{}", self.home, url_path(name));
        for found in self.ours(issue_refs(name)) {
            let Some(issue) = self.issue(found.number).await? else {
                continue;
            };
            let link = Link {
                kind: "branch",
                external: name,
                title: name,
                url: &url,
                state: if created { "open" } else { "closed" },
            };
            // A deleted branch only closes a link it made; it never makes one.
            if !created && !self.linked(&issue, &link).await? {
                continue;
            }
            if self.link(&issue, &link).await?.is_none() {
                continue;
            }
            if created && automation(GitEvent::BranchCreated, issue.category) == Some(Move::Start) {
                let target = self.state_for(Move::Start).await?;
                self.move_issue(&issue, target).await?;
            }
        }
        Ok(())
    }

    async fn push(&mut self, commits: &[Commit]) -> Result<(), HookError> {
        for commit in commits.iter().take(COMMITS_MAX) {
            if !commit_id(&commit.id) {
                continue;
            }
            let title = commit.message.lines().next().unwrap_or_default();
            let url = format!("{}/commit/{}", self.home, commit.id);
            for found in self.ours(issue_refs(&commit.message)) {
                let Some(issue) = self.issue(found.number).await? else {
                    continue;
                };
                let link = Link {
                    kind: "commit",
                    external: &commit.id,
                    title,
                    url: &url,
                    state: "open",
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
        for found in self.ours(named) {
            let Some(issue) = self.issue(found.number).await? else {
                continue;
            };
            let link = Link {
                kind: "pull",
                external: &number,
                title: &pull.title,
                url: &url,
                state,
            };
            let new = !self.linked(&issue, &link).await?;
            let Some((id, moved)) = self.link(&issue, &link).await? else {
                continue;
            };
            let step = pull_event(&delivery, found.closes, new)
                .and_then(|git_event| automation(git_event, issue.category));
            let Some(step) = step else {
                continue;
            };
            let target = if step == Move::Revert {
                self.revert_to(&issue, id, &moved).await?
            } else {
                self.state_for(step).await?
            };
            if self.move_issue(&issue, target).await? {
                let noted = match step {
                    // Undone: no pull request of this issue may put it back again.
                    Move::Revert => sqlx::query!(
                        "UPDATE git_links SET moved_from = NULL, moved_to = NULL \
                         WHERE issue_id = $1 AND kind = 'pull'",
                        issue.id.as_uuid()
                    )
                    .execute(&mut *self.tx),
                    Move::Start | Move::Review | Move::Finish => sqlx::query!(
                        "UPDATE git_links SET moved_from = $2, moved_to = $3 WHERE id = $1",
                        id,
                        issue.state.as_uuid(),
                        target.map(WorkflowStateId::as_uuid)
                    )
                    .execute(&mut *self.tx),
                };
                noted.await?;
            }
        }
        Ok(())
    }

    /// Where a closed pull request puts its issue back: the state the issue's pull requests moved
    /// it from (this one's own move, or a sibling's when this one opened after the move), if
    /// nobody moved the issue since and no other pull request for it is still open.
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
                 AND moved_to = $2 AND moved_from IS NOT NULL LIMIT 1",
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
                   AND state IN ('open', 'draft') AND id <> $2) AS "open!""#,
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
        let found = sqlx::query!(
            "SELECT i.id, i.state_id, s.category FROM issues i \
             JOIN workflow_states s ON s.id = i.state_id \
             WHERE i.project_id = $1 AND i.number = $2 AND i.archived_at IS NULL",
            self.project.as_uuid(),
            number
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        found
            .map(|row| {
                Ok(Open {
                    id: IssueId::from_uuid(row.id),
                    state: WorkflowStateId::from_uuid(row.state_id),
                    category: db::category(&row.category)?,
                })
            })
            .transpose()
    }

    /// The project's state an automation sends issues to: the first live one of its category,
    /// a state named "In review" first for reviews.
    async fn state_for(&mut self, step: Move) -> Result<Option<WorkflowStateId>, HookError> {
        let (category, prefer) = match step {
            Move::Start => ("in_progress", ""),
            Move::Review => ("in_progress", "in review"),
            Move::Finish => ("done", ""),
            Move::Revert => return Ok(None),
        };
        let found = sqlx::query_scalar!(
            "SELECT id FROM workflow_states \
             WHERE project_id = $1 AND category = $2 AND archived_at IS NULL \
             ORDER BY lower(name) = $3 DESC, sort_key LIMIT 1",
            self.project.as_uuid(),
            category,
            prefer
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        Ok(found.map(WorkflowStateId::from_uuid))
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
    /// made. `None`, and nothing written, for a name or address too long to keep.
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
                   external, title, url, state)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
               ON CONFLICT (issue_id, repo_id, kind, external) DO UPDATE
                   SET title = EXCLUDED.title, url = EXCLUDED.url, state = EXCLUDED.state,
                       updated_at = now()
                   WHERE (git_links.title, git_links.url, git_links.state)
                       IS DISTINCT FROM (EXCLUDED.title, EXCLUDED.url, EXCLUDED.state)
               RETURNING id, (xmax = 0) AS "inserted!", moved_from, moved_to,
                   (extract(epoch FROM updated_at) * 1000)::bigint AS "updated_ms!""#,
            Uuid::now_v7(),
            self.workspace.as_uuid(),
            self.project.as_uuid(),
            issue.id.as_uuid(),
            self.repo.as_uuid(),
            link.kind,
            link.external,
            title,
            link.url,
            link.state
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        let Some(found) = changed else {
            let same = sqlx::query!(
                "SELECT id, moved_from, moved_to FROM git_links \
                 WHERE issue_id = $1 AND repo_id = $2 AND kind = $3 AND external = $4",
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
            };
            return Ok(Some((same.id, moved)));
        };
        let row = GitLinkRow::try_from(GitLinkRecord {
            id: found.id,
            issue_id: issue.id.as_uuid(),
            project_id: self.project.as_uuid(),
            repo_id: self.repo.as_uuid(),
            kind: link.kind.to_owned(),
            external: link.external.to_owned(),
            title,
            url: link.url.to_owned(),
            state: link.state.to_owned(),
            updated_ms: found.updated_ms,
        })?;
        let op = if found.inserted { "insert" } else { "update" };
        self.log(Row::GitLink(row), found.id, op).await?;
        let moved = Moved {
            from: found.moved_from,
            to: found.moved_to,
        };
        Ok(Some((found.id, moved)))
    }

    /// Moves `issue` to the end of `target` as an integration; false when there is nowhere to go.
    async fn move_issue(
        &mut self,
        issue: &Open,
        target: Option<WorkflowStateId>,
    ) -> Result<bool, HookError> {
        let Some(target) = target.filter(|target| *target != issue.state) else {
            return Ok(false);
        };
        let found = sqlx::query!(
            r#"SELECT category,
                   (SELECT max(sort_key) FROM issues WHERE state_id = $1) AS last
               FROM workflow_states WHERE id = $1"#,
            target.as_uuid()
        )
        .fetch_one(&mut *self.tx)
        .await?;
        let lifecycle = db::category(&found.category)?.lifecycle();
        let last = found.last.map(SortKey::try_from).transpose();
        let sort_key = last
            .and_then(|last| SortKey::between(last.as_ref(), None))
            .map_err(|_| DbError::Stored("issue sort key"))?;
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
}

#[cfg(test)]
mod tests;
