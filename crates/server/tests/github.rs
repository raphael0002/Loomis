#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use std::{collections::HashMap, fmt::Write, time::Duration};

use common::{Client, Server, is_issue, issue_op, member, new_ids, project_op, session, start};
use domain::{
    GitLinkId, IssueId, ProjectId, ProjectRole, RepoId, SortKey, StatusCategory, UserId,
    Visibility, WorkflowStateId, WorkspaceId,
};
use hmac::{Hmac, KeyInit, Mac};
use protocol::{
    Assignee, Change, GitChecks, GitKind, GitLinkRow, GitState, IssuePatch, Op, RejectCode, Row,
    Secret,
};
use serde_json::{Value, json};
use server::{bootstrap, run_due_jobs};
use sha2::Sha256;
use sqlx::PgPool;
use uuid::Uuid;

const SECRET: &str = "a-webhook-secret-of-forty-three-characters!";
const QUIET: Duration = Duration::from_millis(300);

struct Fixture {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    owner: Client,
    project: ProjectId,
    /// State name → id.
    states: HashMap<String, WorkflowStateId>,
    /// WEB-1, WEB-2, WEB-3, all in Todo.
    issues: [IssueId; 3],
    repo: RepoId,
    http: reqwest::Client,
}

async fn fixture(pool: PgPool) -> Fixture {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let mut owner = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    owner.hello(0).await;
    let (project, _) = new_ids();
    owner
        .ack(project_op(project, "WEB", Visibility::Public))
        .await;
    let changes = owner
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
        )
        .await;
    let states: HashMap<String, WorkflowStateId> = changes
        .iter()
        .filter_map(|c| match &c.row {
            Row::State(s) => Some((s.name.clone(), s.id)),
            _ => None,
        })
        .collect();
    let issues = [(); 3].map(|()| IssueId::from_uuid(Uuid::now_v7()));
    for (n, issue) in issues.iter().enumerate() {
        let op = issue_op(*issue, project, states["Todo"], &format!("Issue {}", n + 1));
        owner.ack(op).await;
        owner.changes_until(is_issue(*issue)).await;
    }
    let repo = RepoId::from_uuid(Uuid::now_v7());
    owner
        .ack(Op::ConnectRepo {
            id: repo,
            project,
            full_name: "acme/web".into(),
            secret: Secret::new(SECRET.into()),
        })
        .await;
    owner
        .changes_until(|c| matches!(&c.row, Row::Repo(_)))
        .await;
    Fixture {
        pool,
        server,
        workspace,
        owner,
        project,
        states,
        issues,
        repo,
        http: reqwest::Client::new(),
    }
}

fn signature(secret: &str, body: &[u8]) -> String {
    let mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes())
        .unwrap()
        .chain_update(body)
        .finalize()
        .into_bytes();
    let hex = mac.iter().fold(String::new(), |mut hex, b| {
        write!(hex, "{b:02x}").unwrap();
        hex
    });
    format!("sha256={hex}")
}

/// Where `issue` went in `batch`, if it moved.
fn moved(batch: &[Change], issue: IssueId) -> Option<WorkflowStateId> {
    batch.iter().rev().find_map(|c| match &c.row {
        Row::Issue(i) if i.id == issue => Some(i.state),
        _ => None,
    })
}

/// The links of `kind` in `batch`.
fn linked(batch: &[Change], kind: GitKind) -> Vec<GitLinkRow> {
    batch
        .iter()
        .filter_map(|c| match &c.row {
            Row::GitLink(l) if l.kind == kind => Some(l.clone()),
            _ => None,
        })
        .collect()
}

impl Fixture {
    async fn post(
        &self,
        repo: &str,
        event: &str,
        delivery: &str,
        body: &[u8],
        sig: Option<String>,
    ) -> u16 {
        let mut request = self
            .http
            .post(format!("{}/github/{repo}", self.server.http))
            .header("x-github-event", event)
            .header("x-github-delivery", delivery)
            .body(body.to_vec());
        if let Some(sig) = sig {
            request = request.header("x-hub-signature-256", sig);
        }
        request.send().await.unwrap().status().as_u16()
    }

    /// Posts a correctly signed delivery with a fresh id and returns what it changed, as the
    /// owner's client receives it: one batch per delivery.
    async fn deliver(&mut self, event: &str, body: &Value) -> Vec<Change> {
        let body = serde_json::to_vec(body).unwrap();
        let delivery = Uuid::now_v7().to_string();
        let repo = self.repo.to_string();
        let status = self
            .post(
                &repo,
                event,
                &delivery,
                &body,
                Some(signature(SECRET, &body)),
            )
            .await;
        assert_eq!(status, 204);
        self.owner.changes_until(|_| true).await
    }

    async fn count(&self, sql: &str) -> i64 {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        let n = sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        n
    }
}

fn repository() -> Value {
    json!({ "id": 7, "html_url": "https://github.com/acme/web", "default_branch": "main" })
}

fn branch(name: &str) -> Value {
    json!({ "ref": name, "ref_type": "branch", "repository": repository() })
}

fn pull(action: &str, number: u64, text: &str, draft: bool, merged: bool, base: &str) -> Value {
    json!({
        "action": action,
        "pull_request": {
            "number": number,
            "title": format!("Pull {number}"),
            "body": text,
            "html_url": format!("https://github.com/acme/web/pull/{number}"),
            "draft": draft,
            "merged": merged,
            "state": if action == "closed" { "closed" } else { "open" },
            "head": { "ref": format!("topic-{number}"), "repo": { "id": 7 } },
            "base": { "ref": base },
        },
        "repository": repository(),
    })
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_delivery_counts_only_when_signed_by_its_repo_and_only_once(pool: PgPool) {
    let mut f = fixture(pool).await;
    let repo = f.repo.to_string();
    let body = serde_json::to_vec(&branch("web-1-login")).unwrap();
    let good = || Some(signature(SECRET, &body));

    assert_eq!(
        f.post(&repo, "create", "d1", &body, None).await,
        401,
        "unsigned"
    );
    let wrong = Some(signature("some-other-secret-that-is-long-enough", &body));
    assert_eq!(
        f.post(&repo, "create", "d1", &body, wrong).await,
        401,
        "wrong secret"
    );
    let other = Uuid::now_v7().to_string();
    assert_eq!(
        f.post(&other, "create", "d1", &body, good()).await,
        404,
        "unknown repo"
    );
    assert_eq!(
        f.post("nope", "create", "d1", &body, good()).await,
        400,
        "not an id"
    );
    assert_eq!(
        f.post(&repo, "create", "", &body, good()).await,
        400,
        "no delivery id"
    );
    let ping = Some(signature(SECRET, b"{}"));
    assert_eq!(f.post(&repo, "ping", "p1", b"{}", ping).await, 204);
    // Only the repo's own news: the first refusal, then that it works.
    for _ in 0..2 {
        let batch = f.owner.changes_until(|_| true).await;
        assert!(
            batch.iter().all(|c| matches!(c.row, Row::Repo(_))),
            "{batch:?}"
        );
    }
    assert!(f.owner.quiet(QUIET).await, "nothing else written yet");
    assert_eq!(f.count("SELECT count(*) FROM git_links").await, 0);

    assert_eq!(f.post(&repo, "create", "d1", &body, good()).await, 204);
    let batch = f.owner.changes_until(|_| true).await;
    assert_eq!(moved(&batch, f.issues[0]), Some(f.states["In progress"]));
    assert_eq!(
        f.post(&repo, "create", "d1", &body, good()).await,
        204,
        "a repeat"
    );
    assert!(f.owner.quiet(QUIET).await, "applied once");
    assert_eq!(f.count("SELECT count(*) FROM git_links").await, 1);

    // Too large: refused before it is read. The server may close the connection while the body
    // is still going out, so the client sees either the 413 or the aborted send.
    let huge = vec![b' '; 26 * 1024 * 1024];
    let refused = f
        .http
        .post(format!("{}/github/{repo}", f.server.http))
        .header("x-github-event", "push")
        .header("x-github-delivery", "d2")
        .header("x-hub-signature-256", signature(SECRET, &huge))
        .body(huge)
        .send()
        .await
        .map(|response| response.status().as_u16());
    assert!(matches!(refused, Ok(413) | Err(_)), "{refused:?}");

    // An unknown repo is refused without reading what it sent.
    let stranger = f
        .http
        .post(format!("{}/github/{}", f.server.http, uuid::Uuid::now_v7()))
        .header("x-github-event", "push")
        .header("x-github-delivery", "d3")
        .body(vec![b' '; 1024])
        .send()
        .await
        .map(|response| response.status().as_u16());
    assert!(matches!(stranger, Ok(404) | Err(_)), "{stranger:?}");
    let recorded = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM github_deliveries WHERE delivery = 'd2'",
    )
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(recorded, 0, "too large: nothing recorded");

    // Old delivery ids go with the nightly run.
    sqlx::query("UPDATE github_deliveries SET received_at = now() - interval '31 days'")
        .execute(&f.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE jobs SET run_at = now() - interval '1 second'")
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(run_due_jobs(&f.pool).await.unwrap(), 1);
    let left = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM github_deliveries")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(left, 0);

    f.owner
        .ack(Op::ArchiveRepo {
            id: f.repo,
            archived: true,
        })
        .await;
    assert_eq!(
        f.post(&repo, "create", "d3", &body, good()).await,
        404,
        "disconnected"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn branches_and_commits_link_the_issues_they_name(pool: PgPool) {
    let mut f = fixture(pool).await;
    let batch = f.deliver("create", &branch("feature/web-2-api")).await;
    let [link] = linked(&batch, GitKind::Branch).try_into().unwrap();
    assert_eq!(
        (
            link.issue,
            link.external.as_str(),
            link.state,
            link.url.as_str()
        ),
        (
            f.issues[1],
            "feature/web-2-api",
            GitState::Open,
            "https://github.com/acme/web/tree/feature/web-2-api"
        )
    );
    assert_eq!(moved(&batch, f.issues[1]), Some(f.states["In progress"]));
    let moved_by = "SELECT count(*) FROM activity WHERE field = 'state' AND actor_id IS NULL \
                    AND actor_kind = 'integration'";
    assert_eq!(
        f.count(moved_by).await,
        1,
        "History says an integration did it"
    );

    let sha = "ab12".repeat(10);
    // Links point at the connected repo whatever the payload says; short ids are not commits.
    let push = json!({ "commits": [
        { "id": sha, "message": "Fix WEB-1 and web-3\n\nDetails", "url": "https://evil.example/x" },
        { "id": "cd34".repeat(10), "message": "Tidy up", "url": "u" },
        { "id": "ef56".repeat(10), "message": "API-1 is another project's, WEB-99 is nobody's" },
        { "id": "abc123", "message": "WEB-2 from a short id" },
    ]});
    let batch = f.deliver("push", &push).await;
    let commits = linked(&batch, GitKind::Commit);
    let mut on: Vec<IssueId> = commits.iter().map(|l| l.issue).collect();
    on.sort();
    let mut expected = vec![f.issues[0], f.issues[2]];
    expected.sort();
    assert_eq!(on, expected, "WEB-1 and WEB-3 only");
    assert!(
        commits.iter().all(|l| l.title == "Fix WEB-1 and web-3"),
        "first line only"
    );
    assert!(moved(&batch, f.issues[0]).is_none(), "commits move nothing");
    let url = format!("https://github.com/acme/web/commit/{sha}");
    assert!(commits.iter().all(|l| l.url == url), "{commits:?}");

    // Another member's fresh client gets the repo and links, never the secret.
    let bob = member(&f.pool, f.workspace, "bob", "member").await;
    f.owner
        .ack(Op::SetProjectRole {
            project: f.project,
            user: bob,
            role: Some(domain::ProjectRole::Member),
        })
        .await;
    f.owner
        .changes_until(|c| matches!(&c.row, Row::ProjectMember(_)))
        .await;
    let mut other = Client::connect(&f.server, f.workspace, &session(&f.pool, bob).await).await;
    let rows = other.hello(0).await.rows;
    assert!(
        rows.iter()
            .any(|r| matches!(r, Row::Repo(repo) if repo.full_name == "acme/web"))
    );
    let links = rows.iter().filter(|r| matches!(r, Row::GitLink(_)));
    assert_eq!(links.count(), 3);
    let leaked = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM change_log WHERE position(convert_to($1, 'UTF8') IN payload) > 0",
    )
    .bind(SECRET)
    .fetch_one(&f.pool)
    .await
    .unwrap();
    assert_eq!(leaked, 0, "the secret is never streamed");

    let batch = f.deliver("delete", &branch("feature/web-2-api")).await;
    let [gone] = linked(&batch, GitKind::Branch).try_into().unwrap();
    assert_eq!((gone.id, gone.state), (link.id, GitState::Closed));
}

#[sqlx::test(migrations = "../../migrations")]
async fn pull_requests_move_their_issues_and_put_them_back(pool: PgPool) {
    let mut f = fixture(pool).await;
    let [one, two, three] = f.issues;
    let review = f.states["In review"];

    let batch = f
        .deliver(
            "pull_request",
            &pull("opened", 7, "Fixes WEB-1", false, false, "main"),
        )
        .await;
    assert_eq!(moved(&batch, one), Some(review));
    assert_eq!(linked(&batch, GitKind::Pull)[0].state, GitState::Open);
    let batch = f
        .deliver(
            "pull_request",
            &pull("closed", 7, "Fixes WEB-1", false, true, "main"),
        )
        .await;
    assert_eq!(
        moved(&batch, one),
        Some(f.states["Done"]),
        "merged with a closing word"
    );
    assert_eq!(linked(&batch, GitKind::Pull)[0].state, GitState::Merged);

    let batch = f
        .deliver(
            "pull_request",
            &pull("opened", 8, "refs WEB-2", true, false, "main"),
        )
        .await;
    assert_eq!(linked(&batch, GitKind::Pull)[0].state, GitState::Draft);
    assert_eq!(moved(&batch, two), None, "a draft moves nothing");
    let ready = pull("ready_for_review", 8, "refs WEB-2", false, false, "main");
    let batch = f.deliver("pull_request", &ready).await;
    assert_eq!(moved(&batch, two), Some(review));
    let batch = f
        .deliver(
            "pull_request",
            &pull("closed", 8, "refs WEB-2", false, false, "main"),
        )
        .await;
    let back = moved(&batch, two);
    assert_eq!(
        back,
        Some(f.states["Todo"]),
        "closed unmerged: back where it was"
    );

    let batch = f
        .deliver(
            "pull_request",
            &pull("opened", 9, "Fixes WEB-3", false, false, "main"),
        )
        .await;
    assert_eq!(moved(&batch, three), Some(review));
    f.owner
        .ack(Op::MoveIssue {
            id: three,
            state: f.states["In progress"],
            sort_key: SortKey::spread(1).unwrap().remove(0),
        })
        .await;
    f.owner.changes_until(is_issue(three)).await;
    let batch = f
        .deliver(
            "pull_request",
            &pull("closed", 9, "Fixes WEB-3", false, false, "main"),
        )
        .await;
    assert_eq!(moved(&batch, three), None, "moved since: left alone");

    let elsewhere = pull("closed", 10, "fixes WEB-3", false, true, "develop");
    let batch = f.deliver("pull_request", &elsewhere).await;
    assert_eq!(linked(&batch, GitKind::Pull)[0].state, GitState::Merged);
    assert_eq!(
        moved(&batch, three),
        None,
        "merged off the default branch: not done"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_second_open_pull_request_keeps_its_issue_in_review(pool: PgPool) {
    let mut f = fixture(pool).await;
    let one = f.issues[0];
    let opened = |number| pull("opened", number, "WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &opened(7)).await;
    assert_eq!(moved(&batch, one), Some(f.states["In review"]));
    let batch = f.deliver("pull_request", &opened(8)).await;
    assert_eq!(moved(&batch, one), None, "already in review");
    let closed = pull("closed", 7, "WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &closed).await;
    assert_eq!(linked(&batch, GitKind::Pull)[0].state, GitState::Closed);
    assert_eq!(moved(&batch, one), None, "pull 8 still needs a review");
    // The last open one closing puts the issue back, though pull 7 made the move.
    let closed = pull("closed", 8, "WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &closed).await;
    assert_eq!(moved(&batch, one), Some(f.states["Todo"]), "no review left");
    // Reopened, pull 7 moves the issue to review again as a fresh move.
    let batch = f.deliver("pull_request", &opened(7)).await;
    assert_eq!(moved(&batch, one), Some(f.states["In review"]));
}

#[sqlx::test(migrations = "../../migrations")]
async fn deliveries_that_change_nothing_write_nothing(pool: PgPool) {
    let mut f = fixture(pool).await;
    let opened = pull("opened", 7, "WEB-1", false, false, "main");
    f.deliver("pull_request", &opened).await;
    let written = "SELECT count(*) FROM change_log";
    let before = f.count(written).await;
    let long = format!("web-2-{}", "x".repeat(300));
    let quiet = [
        (
            "pull_request",
            pull("edited", 7, "WEB-1", false, false, "main"),
        ),
        (
            "pull_request",
            pull("labeled", 7, "WEB-1", false, false, "main"),
        ),
        ("delete", branch("web-3-never-linked")),
        ("create", branch(&long)),
    ];
    let repo = f.repo.to_string();
    for (event, body) in quiet {
        let body = serde_json::to_vec(&body).unwrap();
        let delivery = Uuid::now_v7().to_string();
        let sig = Some(signature(SECRET, &body));
        assert_eq!(
            f.post(&repo, event, &delivery, &body, sig).await,
            204,
            "{event}"
        );
    }
    assert_eq!(f.count(written).await, before, "no change, no write");
    let state = "SELECT count(*) FROM issues WHERE number = 2 AND state_id IN \
                 (SELECT id FROM workflow_states WHERE category = 'in_progress')";
    assert_eq!(
        f.count(state).await,
        0,
        "an unlinkable branch moves nothing"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn connecting_a_repo_is_for_project_managers_with_a_real_name(pool: PgPool) {
    let mut f = fixture(pool).await;
    let project = f.project;
    let connect = |full_name: &str, secret: &str| Op::ConnectRepo {
        id: RepoId::from_uuid(Uuid::now_v7()),
        project,
        full_name: full_name.into(),
        secret: Secret::new(secret.into()),
    };
    let bob = member(&f.pool, f.workspace, "bob", "member").await;
    f.owner
        .ack(Op::SetProjectRole {
            project: f.project,
            user: bob,
            role: Some(domain::ProjectRole::Member),
        })
        .await;
    f.owner
        .changes_until(|c| matches!(&c.row, Row::ProjectMember(_)))
        .await;
    let mut bob = Client::connect(&f.server, f.workspace, &session(&f.pool, bob).await).await;
    bob.hello(0).await;
    assert_eq!(
        bob.reject(connect("acme/api", SECRET)).await,
        RejectCode::Forbidden
    );

    let refused = [
        (connect("not a repo", SECRET), RejectCode::Invalid),
        (connect("acme/api", "short"), RejectCode::Invalid),
        (connect("ACME/WEB", SECRET), RejectCode::Conflict),
    ];
    for (op, code) in refused {
        assert_eq!(f.owner.reject(op).await, code);
    }

    let id = RepoId::from_uuid(Uuid::now_v7());
    f.owner
        .ack(Op::ConnectRepo {
            id,
            project,
            full_name: "https://github.com/acme/api.git".into(),
            secret: Secret::new(SECRET.into()),
        })
        .await;
    let batch = f
        .owner
        .changes_until(|c| matches!(&c.row, Row::Repo(r) if r.id == id))
        .await;
    let named = |c: &Change| matches!(&c.row, Row::Repo(r) if r.full_name == "acme/api");
    assert!(batch.iter().any(named));

    let off = Op::ArchiveRepo { id, archived: true };
    assert_eq!(bob.reject(off.clone()).await, RejectCode::Forbidden);
    f.owner.ack(off).await;
    f.owner
        .ack(Op::ArchiveRepo {
            id,
            archived: false,
        })
        .await;
    let live =
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM github_repos WHERE archived_at IS NULL")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(live, 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_closed_pull_request_stays_closed_when_edited(pool: PgPool) {
    let mut f = fixture(pool).await;
    let one = f.issues[0];
    f.deliver(
        "pull_request",
        &pull("opened", 7, "WEB-1", false, false, "main"),
    )
    .await;
    f.deliver(
        "pull_request",
        &pull("closed", 7, "WEB-1", false, false, "main"),
    )
    .await;
    // Its title changes after it closed: a new title, still closed, and nothing moves.
    let mut edited = pull("edited", 7, "WEB-1", false, false, "main");
    edited["pull_request"]["state"] = json!("closed");
    edited["pull_request"]["title"] = json!("Renamed");
    let batch = f.deliver("pull_request", &edited).await;
    let link = &linked(&batch, GitKind::Pull)[0];
    assert_eq!(
        (link.title.as_str(), link.state),
        ("Renamed", GitState::Closed)
    );
    assert_eq!(moved(&batch, one), None);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_branch_name_links_but_never_closes(pool: PgPool) {
    let mut f = fixture(pool).await;
    let two = f.issues[1];
    let named = |action: &str, merged: bool, text: &str| {
        let mut body = pull(action, 7, text, false, merged, "main");
        body["pull_request"]["head"]["ref"] = json!("fix/web-2-login");
        body
    };
    let batch = f
        .deliver("pull_request", &named("opened", false, "A small thing"))
        .await;
    assert_eq!(linked(&batch, GitKind::Pull)[0].issue, two);
    assert_eq!(moved(&batch, two), Some(f.states["In review"]));
    let batch = f
        .deliver("pull_request", &named("closed", true, "A small thing"))
        .await;
    assert_eq!(linked(&batch, GitKind::Pull)[0].state, GitState::Merged);
    assert_eq!(moved(&batch, two), None, "nobody wrote a closing word");
}

#[sqlx::test(migrations = "../../migrations")]
async fn naming_an_issue_in_an_open_pull_request_later_puts_it_in_review(pool: PgPool) {
    let mut f = fixture(pool).await;
    let one = f.issues[0];
    f.deliver(
        "pull_request",
        &pull("opened", 7, "WEB-2", false, false, "main"),
    )
    .await;
    let edited = pull("edited", 7, "WEB-2 and WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &edited).await;
    assert_eq!(linked(&batch, GitKind::Pull)[0].issue, one);
    assert_eq!(moved(&batch, one), Some(f.states["In review"]));
    assert_eq!(moved(&batch, f.issues[1]), None, "already linked");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_form_encoded_delivery_counts_too(pool: PgPool) {
    let mut f = fixture(pool).await;
    // "application/x-www-form-urlencoded" is what GitHub's own webhook form picks by default.
    let mut sent = branch("web-1-a+b c");
    sent["padding"] = "x".repeat(3 * 1024 * 1024).into();
    let json = serde_json::to_string(&sent).unwrap();
    let body = json
        .bytes()
        .fold("payload=".to_owned(), |mut out, byte| match byte {
            b' ' => out + "+",
            b if b.is_ascii_alphanumeric() => {
                out.push(char::from(b));
                out
            }
            b => {
                write!(out, "%{b:02X}").unwrap();
                out
            }
        });
    let status = f
        .http
        .post(format!("{}/github/{}", f.server.http, f.repo))
        .header("content-type", "application/x-www-form-urlencoded")
        .header("x-github-event", "create")
        .header("x-github-delivery", "form-1")
        .header("x-hub-signature-256", signature(SECRET, body.as_bytes()))
        .body(body)
        .send()
        .await
        .unwrap()
        .status()
        .as_u16();
    assert_eq!(status, 204);
    let batch = f.owner.changes_until(|_| true).await;
    let link = &linked(&batch, GitKind::Branch)[0];
    assert_eq!(
        (link.issue, link.external.as_str()),
        (f.issues[0], "web-1-a+b c")
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_move_made_by_github_reaches_the_projects_webhooks(pool: PgPool) {
    let mut f = fixture(pool).await;
    f.owner
        .ack(Op::ConnectWebhook {
            id: domain::WebhookId::from_uuid(Uuid::now_v7()),
            project: f.project,
            kind: protocol::WebhookKind::Generic,
            url: "https://hooks.example.com/loomis".into(),
            secret: Secret::new(SECRET.into()),
        })
        .await;
    let queued = "SELECT count(*) FROM webhook_deliveries";
    let before = f.count(queued).await;
    f.deliver("create", &branch("web-1-login")).await;
    assert_eq!(f.count(queued).await, before + 1, "the issue moved");
}

/// Runs `sql` on the workspace's rows.
async fn run(f: &Fixture, sql: &'static str) {
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(f.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(sql).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_pull_request_never_pulls_a_task_back_from_a_later_column(pool: PgPool) {
    let mut f = fixture(pool).await;
    let one = f.issues[0];
    // A column of work in progress that comes after review.
    run(
        &f,
        "UPDATE workflow_states SET name = 'Testing', sort_key = \
             (SELECT max(sort_key) FROM workflow_states) || 'V' WHERE name = 'In progress'",
    )
    .await;
    let testing = f.states["In progress"];
    f.owner
        .ack(Op::MoveIssue {
            id: one,
            state: testing,
            sort_key: domain::SortKey::between(None, None).unwrap(),
        })
        .await;
    f.owner.changes_until(is_issue(one)).await;
    let opened = pull("opened", 7, "WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &opened).await;
    assert_eq!(linked(&batch, GitKind::Pull).len(), 1);
    assert_eq!(moved(&batch, one), None, "testing comes after review");
    // Closing it has no move to undo.
    let closed = pull("closed", 7, "WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &closed).await;
    assert_eq!(moved(&batch, one), None);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_closed_pull_request_does_not_undo_a_task_whose_other_one_merged(pool: PgPool) {
    let mut f = fixture(pool).await;
    let one = f.issues[0];
    let opened = |number| pull("opened", number, "WEB-1", false, false, "main");
    f.deliver("pull_request", &opened(7)).await;
    f.deliver("pull_request", &opened(8)).await;
    // Merged without a closing word: the task stays in review.
    let merged = pull("closed", 7, "WEB-1", false, true, "main");
    let batch = f.deliver("pull_request", &merged).await;
    assert_eq!(moved(&batch, one), None);
    let closed = pull("closed", 8, "WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &closed).await;
    assert_eq!(moved(&batch, one), None, "part of the work is merged");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_large_push_links_every_commit(pool: PgPool) {
    let mut f = fixture(pool).await;
    let commits: Vec<Value> = (0..150)
        .map(|n| {
            json!({
                "id": format!("{n:040x}"),
                "message": format!("WEB-{} part {n}", n % 3 + 1),
                "added": ["x".repeat(20_000)],
            })
        })
        .collect();
    let push = json!({ "ref": "refs/heads/main", "commits": commits, "repository": repository() });
    assert!(serde_json::to_vec(&push).unwrap().len() > 2 * 1024 * 1024);
    let batch = f.deliver("push", &push).await;
    assert_eq!(linked(&batch, GitKind::Commit).len(), 150);
}

impl Fixture {
    /// Moves WEB-1 to `state` by hand.
    async fn place(&mut self, state: &str) {
        let op = Op::MoveIssue {
            id: self.issues[0],
            state: self.states[state],
            sort_key: SortKey::spread(1).unwrap().remove(0),
        };
        self.owner.ack(op).await;
        self.owner.changes_until(is_issue(self.issues[0])).await;
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn work_merged_before_a_task_was_put_back_does_not_hold_it_in_review(pool: PgPool) {
    let mut f = fixture(pool).await;
    let one = f.issues[0];
    let opened = |number| pull("opened", number, "WEB-1", false, false, "main");
    f.deliver("pull_request", &opened(7)).await;
    let merged = pull("closed", 7, "WEB-1", false, true, "main");
    f.deliver("pull_request", &merged).await;
    f.place("Todo").await;
    let batch = f.deliver("pull_request", &opened(8)).await;
    assert_eq!(moved(&batch, one), Some(f.states["In review"]));
    let closed = pull("closed", 8, "WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &closed).await;
    assert_eq!(moved(&batch, one), Some(f.states["Todo"]));
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_the_latest_move_is_undone(pool: PgPool) {
    let mut f = fixture(pool).await;
    let one = f.issues[0];
    let opened = |number| pull("opened", number, "WEB-1", false, false, "main");
    let closed = |number| pull("closed", number, "WEB-1", false, false, "main");
    f.deliver("pull_request", &opened(7)).await;
    f.place("In progress").await;
    f.deliver("pull_request", &opened(8)).await;
    f.deliver("pull_request", &closed(8)).await;
    // Pull 7 once moved it from Todo, but the move that stands was pull 8's.
    let batch = f.deliver("pull_request", &closed(7)).await;
    assert_eq!(moved(&batch, one), Some(f.states["In progress"]));
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_is_not_signed_is_not_read(pool: PgPool) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let f = fixture(pool).await;
    let host = f.server.http.replace("http://", "");
    let mut line = tokio::net::TcpStream::connect(&host).await.unwrap();
    let head = format!(
        "POST /github/{} HTTP/1.1\r\nhost: x\r\ncontent-length: 2000000\r\n\r\n",
        f.repo
    );
    line.write_all(head.as_bytes()).await.unwrap();
    let mut answer = [0; 12];
    let read = line.read_exact(&mut answer);
    tokio::time::timeout(Duration::from_secs(5), read)
        .await
        .expect("it waits for the body")
        .unwrap();
    assert_eq!(&answer, b"HTTP/1.1 401");
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_repo_cannot_take_every_place_for_large_deliveries(pool: PgPool) {
    use tokio::io::AsyncWriteExt;
    let f = fixture(pool).await;
    // A sender that knows the address but not the secret, and never finishes.
    let host = f.server.http.trim_start_matches("http://").to_owned();
    let mut slow = tokio::net::TcpStream::connect(&host).await.unwrap();
    let head = format!(
        "POST /github/{} HTTP/1.1\r\nhost: {host}\r\ncontent-length: 20000000\r\n\r\n{{",
        f.repo
    );
    slow.write_all(head.as_bytes()).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let body = vec![b' '; 3 * 1024 * 1024];
    let started = std::time::Instant::now();
    let sent = f
        .http
        .post(format!("{}/github/{}", f.server.http, f.repo))
        .body(body)
        .send()
        .await
        .map(|response| response.status().as_u16());
    // The connection may close while the body is still going out.
    assert!(matches!(sent, Ok(503) | Err(_)), "{sent:?}");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "no queue"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_old_merged_pull_request_edited_later_still_counts_as_old(pool: PgPool) {
    let mut f = fixture(pool).await;
    let one = f.issues[0];
    let opened = |number| pull("opened", number, "WEB-1", false, false, "main");
    f.deliver("pull_request", &opened(7)).await;
    let mut merged = pull("closed", 7, "WEB-1", false, true, "main");
    merged["pull_request"]["merged_at"] = "2020-01-01T00:00:00Z".into();
    f.deliver("pull_request", &merged).await;
    f.place("Todo").await;
    f.deliver("pull_request", &opened(8)).await;
    merged["action"] = "edited".into();
    merged["pull_request"]["title"] = "A better title".into();
    f.deliver("pull_request", &merged).await;
    let closed = pull("closed", 8, "WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &closed).await;
    assert_eq!(moved(&batch, one), Some(f.states["Todo"]));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_branch_that_moved_the_task_again_is_not_undone_by_an_older_pull_request(pool: PgPool) {
    let mut f = fixture(pool).await;
    let one = f.issues[0];
    // Without a review column both a branch and a pull request lead to "In progress".
    run(
        &f,
        "UPDATE workflow_states SET name = 'Doing', category = 'todo' WHERE name = 'In review'",
    )
    .await;
    let opened = pull("opened", 7, "WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &opened).await;
    assert_eq!(moved(&batch, one), Some(f.states["In progress"]));
    f.place("Todo").await;
    let batch = f.deliver("create", &branch("web-1-again")).await;
    assert_eq!(moved(&batch, one), Some(f.states["In progress"]));
    let closed = pull("closed", 7, "WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &closed).await;
    assert_eq!(moved(&batch, one), None, "the branch's move stands");
}

/// What the repo's row says in `batch`.
fn repo_row(batch: &[Change]) -> protocol::RepoRow {
    batch
        .iter()
        .rev()
        .find_map(|c| match &c.row {
            Row::Repo(repo) => Some(repo.clone()),
            _ => None,
        })
        .unwrap()
}

impl Fixture {
    /// Posts `body` as a ping signed with `secret`; the status.
    async fn ping(&self, secret: &str, body: &[u8]) -> u16 {
        let delivery = Uuid::now_v7().to_string();
        let sig = Some(signature(secret, body));
        self.post(&self.repo.to_string(), "ping", &delivery, body, sig)
            .await
    }

    async fn repo_changes(&self) -> i64 {
        self.count("SELECT count(*) FROM change_log WHERE entity = 'repo'")
            .await
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_repo_shows_its_last_delivery_and_its_last_error(pool: PgPool) {
    let mut f = fixture(pool).await;
    // GitHub's first ping already counts.
    assert_eq!(f.ping(SECRET, b"{}").await, 204);
    let repo = repo_row(&f.owner.changes_until(|_| true).await);
    let delivered = repo.last_delivery_ms.unwrap();
    assert_eq!((repo.last_error, repo.last_error_ms), (None, None));

    let wrong = "some-other-secret-that-is-long-enough";
    assert_eq!(f.ping(wrong, b"{\"private\":1}").await, 401);
    let repo = repo_row(&f.owner.changes_until(|_| true).await);
    assert_eq!(repo.last_delivery_ms, Some(delivered), "not wiped");
    assert_eq!(
        repo.last_error.as_deref(),
        Some("the secret does not match")
    );
    assert!(repo.last_error_ms.unwrap() >= delivered);

    // It works again: said at once, and the error stays as history.
    assert_eq!(f.ping(SECRET, b"{}").await, 204);
    let again = repo_row(&f.owner.changes_until(|_| true).await);
    assert!(again.last_delivery_ms >= repo.last_error_ms);
    assert_eq!(again.last_error, repo.last_error);

    // A fresh client, and a repo disconnected and connected again, say the same.
    let bob = member(&f.pool, f.workspace, "bob", "member").await;
    f.owner
        .ack(Op::SetProjectRole {
            project: f.project,
            user: bob,
            role: Some(domain::ProjectRole::Member),
        })
        .await;
    f.owner
        .changes_until(|c| matches!(&c.row, Row::ProjectMember(_)))
        .await;
    let mut other = Client::connect(&f.server, f.workspace, &session(&f.pool, bob).await).await;
    let rows = other.hello(0).await.rows;
    assert!(rows.contains(&Row::Repo(again.clone())), "{rows:?}");
    for archived in [true, false] {
        let id = f.repo;
        f.owner.ack(Op::ArchiveRepo { id, archived }).await;
        let row = repo_row(&f.owner.changes_until(|_| true).await);
        let expected = protocol::RepoRow {
            archived,
            ..again.clone()
        };
        assert_eq!(row, expected);
    }
    for hidden in [SECRET, wrong, "private", "sha256="] {
        let leaked = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM change_log WHERE position(convert_to($1, 'UTF8') IN payload) > 0",
        )
        .bind(hidden)
        .fetch_one(&f.pool)
        .await
        .unwrap();
        assert_eq!(leaked, 0, "{hidden}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn junk_posted_to_a_hook_writes_once_a_minute(pool: PgPool) {
    let f = fixture(pool).await;
    let before = f.repo_changes().await;
    let junk = (0..8).map(|_| f.ping("not-the-secret-of-this-repo-at-all", b"junk"));
    for status in futures_util::future::join_all(junk).await {
        assert_eq!(status, 401);
    }
    assert_eq!(f.repo_changes().await, before + 1);
    // Deliveries of a repo that works are not all written either.
    for _ in 0..3 {
        assert_eq!(f.ping(SECRET, b"{}").await, 204);
    }
    assert_eq!(f.repo_changes().await, before + 2);
    run(
        &f,
        "UPDATE github_repos SET last_delivery_at = last_delivery_at - interval '2 minutes', \
         last_error_at = last_error_at - interval '2 minutes'",
    )
    .await;
    assert_eq!(
        f.ping("not-the-secret-of-this-repo-at-all", b"x").await,
        401
    );
    assert_eq!(f.repo_changes().await, before + 3, "a minute later");
    // The clock was set back since that failure: the first good delivery still ends it.
    run(
        &f,
        "UPDATE github_repos SET last_error_at = now() + interval '1 hour'",
    )
    .await;
    for _ in 0..3 {
        assert_eq!(f.ping(SECRET, b"{}").await, 204);
    }
    assert_eq!(f.repo_changes().await, before + 4);
    // Nothing is written into an archived project.
    run(
        &f,
        "UPDATE github_repos SET last_error_at = NULL, last_delivery_at = NULL",
    )
    .await;
    run(&f, "UPDATE projects SET archived_at = now()").await;
    f.ping("not-the-secret-of-this-repo-at-all", b"x").await;
    f.ping(SECRET, b"{}").await;
    assert_eq!(f.repo_changes().await, before + 4);
    // A disconnected repo hears nothing.
    run(
        &f,
        "UPDATE github_repos SET archived_at = now(), last_error_at = NULL",
    )
    .await;
    assert_eq!(
        f.ping("not-the-secret-of-this-repo-at-all", b"x").await,
        404
    );
    assert_eq!(f.repo_changes().await, before + 4);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_signed_delivery_that_cannot_be_used_says_why(pool: PgPool) {
    let mut f = fixture(pool).await;
    let repo = f.repo.to_string();
    let sig = Some(signature(SECRET, b"{\"nope\":"));
    let status = f.post(&repo, "push", "d1", b"{\"nope\":", sig).await;
    assert_eq!(status, 400);
    let row = repo_row(&f.owner.changes_until(|_| true).await);
    assert_eq!(
        (row.last_delivery_ms, row.last_error.as_deref()),
        (None, Some("Loomis could not read the delivery"))
    );

    // The server's own failure, on a time GitHub never sends.
    run(&f, "UPDATE github_repos SET last_error_at = NULL").await;
    let mut body = pull("opened", 7, "WEB-1", false, false, "main");
    body["pull_request"]["updated_at"] = "not a time".into();
    let body = serde_json::to_vec(&body).unwrap();
    let sig = Some(signature(SECRET, &body));
    assert_eq!(f.post(&repo, "pull_request", "d2", &body, sig).await, 500);
    let batch = f.owner.changes_until(|_| true).await;
    assert_eq!(
        repo_row(&batch).last_error.as_deref(),
        Some("the server could not save the delivery")
    );
    assert_eq!(f.count("SELECT count(*) FROM git_links").await, 0);
}

/// `pull`, last changed on GitHub at `second` of one minute.
fn pull_at(second: u8, mut body: Value) -> Value {
    body["pull_request"]["updated_at"] = format!("2026-12-01T10:00:{second:02}Z").into();
    body
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_late_delivery_does_not_undo_a_newer_one(pool: PgPool) {
    let mut f = fixture(pool).await;
    let one = f.issues[0];
    let opened = pull("opened", 7, "WEB-1", false, false, "main");
    f.deliver("pull_request", &pull_at(1, opened.clone())).await;
    // Closed at 2 and reopened at 3, which changes nothing here, but "closed" arrives last.
    let mut reopened = opened.clone();
    reopened["action"] = "reopened".into();
    let closed = pull("closed", 7, "WEB-1", false, false, "main");
    let written = f.count("SELECT count(*) FROM change_log").await;
    for body in [pull_at(3, reopened), pull_at(2, closed.clone())] {
        let body = serde_json::to_vec(&body).unwrap();
        let sig = Some(signature(SECRET, &body));
        let (repo, id) = (f.repo.to_string(), Uuid::now_v7().to_string());
        assert_eq!(f.post(&repo, "pull_request", &id, &body, sig).await, 204);
    }
    assert_eq!(f.count("SELECT count(*) FROM change_log").await, written);
    let open = "SELECT count(*) FROM git_links WHERE state = 'open'";
    assert_eq!(f.count(open).await, 1, "still open");

    // A newer one counts, and one without a time does as before.
    let batch = f.deliver("pull_request", &pull_at(4, closed)).await;
    assert_eq!(moved(&batch, one), Some(f.states["Todo"]));
    let batch = f.deliver("pull_request", &opened).await;
    assert_eq!(linked(&batch, GitKind::Pull)[0].state, GitState::Open);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_late_delivery_that_agrees_with_the_newest_still_moves_its_task(pool: PgPool) {
    let mut f = fixture(pool).await;
    let one = f.issues[0];
    let draft = pull("opened", 7, "Fixes WEB-1", true, false, "main");
    f.deliver("pull_request", &pull_at(1, draft)).await;
    // Edited just after it was marked ready, and the edit arrives first.
    let mut edited = pull("edited", 7, "Fixes WEB-1", false, false, "main");
    edited["pull_request"]["title"] = "The new title".into();
    let batch = f.deliver("pull_request", &pull_at(3, edited)).await;
    assert_eq!(linked(&batch, GitKind::Pull)[0].state, GitState::Open);
    let ready = pull("ready_for_review", 7, "Fixes WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &pull_at(2, ready)).await;
    assert_eq!(moved(&batch, one), Some(f.states["In review"]));
    assert_eq!(linked(&batch, GitKind::Pull), [], "the new title stays");
}

/// What `user` was told of pull requests, oldest first.
async fn told(f: &Fixture, user: UserId) -> Vec<String> {
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(f.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query_scalar("SELECT kind FROM notifications WHERE user_id = $1 ORDER BY id")
        .bind(user.as_uuid())
        .fetch_all(&mut *tx)
        .await
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_pull_request_tells_whose_task_it_names(pool: PgPool) {
    let mut f = fixture(pool).await;
    let ben = member(&f.pool, f.workspace, "ben", "member").await;
    let cleo = member(&f.pool, f.workspace, "cleo", "member").await;
    for user in [ben, cleo] {
        f.owner
            .ack(Op::SetProjectRole {
                project: f.project,
                user,
                role: Some(ProjectRole::Member),
            })
            .await;
    }
    let patch = IssuePatch {
        assignee: Some(Assignee::User(ben)),
        ..IssuePatch::default()
    };
    f.owner
        .ack(Op::UpdateIssue {
            id: f.issues[0],
            patch,
        })
        .await;
    let event = |action, merged| pull(action, 7, "Closes WEB-1", false, merged, "main");
    f.deliver("pull_request", &event("opened", false)).await;
    f.deliver("pull_request", &event("edited", false)).await;
    assert_eq!(told(&f, ben).await, ["assigned", "pull_opened"]);
    f.deliver("pull_request", &event("closed", true)).await;
    assert_eq!(
        told(&f, ben).await,
        ["assigned", "pull_opened", "pull_merged"],
        "not of the move it made as well"
    );
    assert!(told(&f, cleo).await.is_empty(), "not theirs");
}

fn at(mut pull: Value, commit: &str) -> Value {
    pull["pull_request"]["head"]["sha"] = json!(commit);
    pull
}

fn run_of(name: &str, commit: &str, conclusion: Option<&str>) -> Value {
    json!({ "action": "created", "check_run": {
        "name": name,
        "status": if conclusion.is_some() { "completed" } else { "in_progress" },
        "conclusion": conclusion,
        "head_sha": commit,
        "pull_requests": [],
    }})
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_link_made_by_hand_follows_github_until_it_is_taken_away(pool: PgPool) {
    let mut f = fixture(pool).await;
    let id = GitLinkId::from_uuid(Uuid::now_v7());
    let (issue, repo) = (f.issues[0], f.repo);
    let link = |kind, external: &str| Op::LinkGit {
        id,
        issue,
        repo,
        kind,
        external: external.into(),
        title: "  ".into(),
        state: GitState::Open,
    };
    for (kind, external) in [
        (GitKind::Pull, "0"),
        (GitKind::Pull, "7/../../evil"),
        (GitKind::Commit, "abc"),
        (GitKind::Branch, "a b"),
        (GitKind::Branch, "../x"),
        (GitKind::Unknown, "7"),
    ] {
        assert_eq!(
            f.owner.reject(link(kind, external)).await,
            RejectCode::Invalid
        );
    }
    let guest = member(&f.pool, f.workspace, "gus", "guest").await;
    let mut guest = Client::connect(&f.server, f.workspace, &session(&f.pool, guest).await).await;
    guest.hello(0).await;
    let refused = guest.reject(link(GitKind::Pull, "7")).await;
    assert!(matches!(
        refused,
        RejectCode::Forbidden | RejectCode::NotFound
    ));

    f.owner.ack(link(GitKind::Pull, "7")).await;
    let made = linked(&f.owner.changes_until(|_| true).await, GitKind::Pull);
    assert_eq!(made[0].url, "https://github.com/acme/web/pull/7");
    assert_eq!((made[0].title.as_str(), made[0].archived), ("7", false));

    // The pull request names no task, and still this one follows it.
    let batch = f
        .deliver("pull_request", &pull("opened", 7, "", false, false, "main"))
        .await;
    assert_eq!(linked(&batch, GitKind::Pull)[0].title, "Pull 7");
    assert_eq!(moved(&batch, issue), Some(f.states["In review"]));

    f.owner.ack(Op::ArchiveGitLink { id, archived: true }).await;
    let gone = linked(&f.owner.changes_until(|_| true).await, GitKind::Pull);
    assert!(gone[0].archived);
    // Named again, it stays away and moves nothing.
    let closed = pull("closed", 7, "WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &closed).await;
    let kept = &linked(&batch, GitKind::Pull)[0];
    assert_eq!((kept.archived, kept.state), (true, GitState::Closed));
    assert_eq!(moved(&batch, issue), None);

    f.owner
        .ack(Op::ArchiveGitLink {
            id,
            archived: false,
        })
        .await;
    let back = linked(&f.owner.changes_until(|_| true).await, GitKind::Pull);
    assert!(!back[0].archived);
    assert_eq!(f.count("SELECT count(*) FROM git_links").await, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_checks_of_a_pull_request_are_those_of_its_newest_commit(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (first, second) = ("a".repeat(40), "b".repeat(40));
    let opened = pull("opened", 7, "WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &at(opened, &first)).await;
    assert_eq!(linked(&batch, GitKind::Pull)[0].checks, None);

    let steps = [
        (run_of("build", &first, None), GitChecks::Running),
        (run_of("build", &first, Some("success")), GitChecks::Passed),
        (run_of("test", &first, Some("failure")), GitChecks::Failed),
        (run_of("test", &first, None), GitChecks::Running),
        (run_of("test", &first, Some("skipped")), GitChecks::Passed),
    ];
    for (run, stands) in steps {
        let batch = f.deliver("check_run", &run).await;
        assert_eq!(linked(&batch, GitKind::Pull)[0].checks, Some(stands));
    }
    let status = json!({ "sha": first, "state": "error", "context": "deploy" });
    let batch = f.deliver("status", &status).await;
    assert_eq!(
        linked(&batch, GitKind::Pull)[0].checks,
        Some(GitChecks::Failed)
    );

    let pushed = pull("synchronize", 7, "WEB-1", false, false, "main");
    let batch = f.deliver("pull_request", &at(pushed, &second)).await;
    assert_eq!(linked(&batch, GitKind::Pull)[0].checks, None);
    // What still arrives for the commit before says nothing any more.
    f.post_ok("check_run", &run_of("test", &first, Some("failure")))
        .await;
    let batch = f
        .deliver("check_run", &run_of("test", &second, Some("success")))
        .await;
    assert_eq!(
        linked(&batch, GitKind::Pull)[0].checks,
        Some(GitChecks::Passed)
    );
}

impl Fixture {
    async fn post_ok(&self, event: &str, body: &Value) {
        let body = serde_json::to_vec(body).unwrap();
        let delivery = Uuid::now_v7().to_string();
        let signed = Some(signature(SECRET, &body));
        let repo = self.repo.to_string();
        let status = self.post(&repo, event, &delivery, &body, signed).await;
        assert_eq!(status, 204);
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_strangers_pull_request_moves_nothing_until_it_is_merged(pool: PgPool) {
    let mut f = fixture(pool).await;
    let issue = f.issues[0];
    let mut asked = pull("opened", 9, "Closes WEB-1", false, false, "main");
    asked["pull_request"]["head"]["repo"]["id"] = json!(666);
    asked["pull_request"]["author_association"] = json!("NONE");
    let changes = f.deliver("pull_request", &asked).await;
    assert_eq!(linked(&changes, GitKind::Pull).len(), 1);
    assert_eq!(
        moved(&changes, issue),
        None,
        "anyone on the internet moved it"
    );
    let mut merged = pull("closed", 9, "Closes WEB-1", false, true, "main");
    merged["pull_request"]["head"]["repo"]["id"] = json!(666);
    merged["pull_request"]["author_association"] = json!("CONTRIBUTOR");
    let changes = f.deliver("pull_request", &merged).await;
    assert_eq!(moved(&changes, issue), Some(f.states["Done"]));
}
