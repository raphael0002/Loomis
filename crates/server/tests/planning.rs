#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use common::{
    Client, Server, issue_op, member, new_ids, project_op, scoped_exec, session, start, state_in,
};
use domain::{
    AttachmentId, CommentId, Day, Health, IssueId, LabelId, MilestoneId, MilestoneKind, ProjectId,
    ProjectRole, SortKey, StatusCategory, TimeEntryId, UserId, Visibility, WorkflowStateId,
    WorkspaceId,
};
use protocol::{
    Assignee, IssuePatch, IssueRow, MilestonePatch, Op, ProjectPatch, ProjectRow, RejectCode, Row,
    Set,
};
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

/// A workspace with an owner (`ada`), a project and one issue in it.
struct Fixture {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    owner: Client,
    owner_token: String,
    project: ProjectId,
    todo: WorkflowStateId,
    issue: IssueId,
}

async fn fixture(pool: PgPool) -> Fixture {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let owner_token = session(&pool, ada).await;
    let mut owner = Client::connect(&server, workspace, &owner_token).await;
    owner.hello(0).await;
    let (project, issue) = new_ids();
    let todo = new_project(&mut owner, project, "WEB").await;
    owner.ack(issue_op(issue, project, todo, "Login")).await;
    Fixture {
        pool,
        server,
        workspace,
        owner,
        owner_token,
        project,
        todo,
        issue,
    }
}

/// Creates a project and returns its Todo state.
async fn new_project(owner: &mut Client, project: ProjectId, key: &str) -> WorkflowStateId {
    owner
        .ack(project_op(project, key, Visibility::Public))
        .await;
    let states = owner
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled && s.project == project),
        )
        .await;
    state_in(&states, StatusCategory::Todo).id
}

impl Fixture {
    async fn person(
        &mut self,
        name: &str,
        role: &str,
        in_project: Option<ProjectRole>,
    ) -> (UserId, Client) {
        let user = member(&self.pool, self.workspace, name, role).await;
        if let Some(role) = in_project {
            self.owner
                .ack(Op::SetProjectRole {
                    project: self.project,
                    user,
                    role: Some(role),
                })
                .await;
        }
        let token = session(&self.pool, user).await;
        let mut client = Client::connect(&self.server, self.workspace, &token).await;
        client.hello(0).await;
        (user, client)
    }

    async fn new_issue(&mut self, title: &str) -> IssueId {
        let id = IssueId::from_uuid(Uuid::now_v7());
        self.owner
            .ack(issue_op(id, self.project, self.todo, title))
            .await;
        id
    }

    async fn label(&mut self, project: ProjectId, name: &str) -> LabelId {
        let id = LabelId::from_uuid(Uuid::now_v7());
        self.owner
            .ack(Op::CreateLabel {
                id,
                project,
                name: name.into(),
                color: "#5E6AD2".into(),
            })
            .await;
        id
    }

    /// A count inside this workspace, as row-level security sees it.
    async fn count(&self, sql: &'static str, bind: Uuid) -> i64 {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_scalar(sql)
            .bind(bind)
            .fetch_one(&mut *tx)
            .await
            .unwrap()
    }

    async fn upload(
        &self,
        token: &str,
        issue: IssueId,
        name: &str,
        bytes: Vec<u8>,
    ) -> (u16, AttachmentId) {
        self.post_file(token, Some(("issue", issue.to_string())), name, bytes)
            .await
    }

    /// Uploads a document to the project itself, on no issue.
    async fn upload_doc(
        &self,
        token: &str,
        project: ProjectId,
        name: &str,
        bytes: Vec<u8>,
    ) -> (u16, AttachmentId) {
        self.post_file(token, Some(("project", project.to_string())), name, bytes)
            .await
    }

    async fn post_file(
        &self,
        token: &str,
        owner: Option<(&'static str, String)>,
        name: &str,
        bytes: Vec<u8>,
    ) -> (u16, AttachmentId) {
        let id = AttachmentId::from_uuid(Uuid::now_v7());
        let mut params = vec![
            ("workspace", self.workspace.to_string()),
            ("id", id.to_string()),
            ("name", name.to_owned()),
        ];
        params.extend(owner);
        let status = reqwest::Client::new()
            .post(
                reqwest::Url::parse_with_params(
                    &format!("{}/attachments", self.server.http),
                    &params,
                )
                .unwrap(),
            )
            .bearer_auth(token)
            .header("content-type", "text/plain; charset=utf-8")
            .body(bytes)
            .send()
            .await
            .map_or(0, |response| response.status().as_u16());
        (status, id)
    }

    /// The signed path for `id`, or the status that refused it.
    async fn link(&self, token: &str, id: AttachmentId) -> Result<String, u16> {
        let response = reqwest::Client::new()
            .get(format!(
                "{}/attachments/{id}/link?workspace={}",
                self.server.http, self.workspace
            ))
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        if response.status() != 200 {
            return Err(response.status().as_u16());
        }
        let body: serde_json::Value = response.json().await.unwrap();
        Ok(body["path"].as_str().unwrap().to_owned())
    }
}

fn patch(id: IssueId, patch: IssuePatch) -> Op {
    Op::UpdateIssue { id, patch }
}

fn issue_in(rows: &[Row], id: IssueId) -> Option<IssueRow> {
    rows.iter().find_map(|row| match row {
        Row::Issue(issue) if issue.id == id => Some(issue.clone()),
        _ => None,
    })
}

async fn issue_change(client: &mut Client, id: IssueId) -> IssueRow {
    let seen = client
        .changes_until(|c| matches!(&c.row, Row::Issue(i) if i.id == id))
        .await;
    let rows: Vec<Row> = seen.into_iter().map(|c| c.row).collect();
    issue_in(&rows, id).unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn labels_milestone_due_and_estimate_stream_and_leave_history(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (_, mut dana) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let (bug, ui) = (
        f.label(f.project, "bug").await,
        f.label(f.project, "ui").await,
    );
    let duplicate = Op::CreateLabel {
        id: LabelId::from_uuid(Uuid::now_v7()),
        project: f.project,
        name: " BUG ".into(),
        color: "#000000".into(),
    };
    assert_eq!(
        f.owner.reject(duplicate).await,
        RejectCode::Conflict,
        "names are unique per project"
    );
    let (other, _) = new_ids();
    new_project(&mut f.owner, other, "OPS").await;
    let foreign = f.label(other, "bug").await;

    let milestone = MilestoneId::from_uuid(Uuid::now_v7());
    let create_milestone = |id| Op::CreateMilestone {
        id,
        project: f.project,
        name: "Beta".into(),
        target: Some(Day::from_days(20_818)),
        sort_key: SortKey::spread(1).unwrap().pop().unwrap(),
        description: String::new(),
        kind: domain::MilestoneKind::Goal,
    };
    assert_eq!(
        f.owner
            .reject(Op::CreateMilestone {
                id: MilestoneId::from_uuid(Uuid::now_v7()),
                project: f.project,
                name: "Someday".into(),
                target: Some(Day::from_days(i32::MIN)),
                sort_key: SortKey::spread(1).unwrap().pop().unwrap(),
                description: String::new(),
                kind: domain::MilestoneKind::Goal,
            })
            .await,
        RejectCode::Invalid
    );
    assert_eq!(
        dana.reject(create_milestone(MilestoneId::from_uuid(Uuid::now_v7())))
            .await,
        RejectCode::Forbidden,
        "milestones are for project managers"
    );
    f.owner.ack(create_milestone(milestone)).await;

    let due = Day::from_ymd(2026, 12, 31).unwrap();
    f.owner
        .ack(patch(
            f.issue,
            IssuePatch {
                labels: Some(vec![ui, bug, ui]),
                milestone: Some(Set::To(milestone)),
                due: Some(Set::To(due)),
                estimate: Some(Set::To(5)),
                ..IssuePatch::default()
            },
        ))
        .await;
    let seen = issue_change(&mut dana, f.issue).await;
    let mut labels = vec![bug, ui];
    labels.sort_unstable();
    assert_eq!(
        (seen.labels.clone(), seen.milestone, seen.due, seen.estimate),
        (labels.clone(), Some(milestone), Some(due), Some(5))
    );
    let finn = member(&f.pool, f.workspace, "finn", "member").await;
    f.owner
        .ack(Op::SetProjectRole {
            project: f.project,
            user: finn,
            role: Some(domain::ProjectRole::Member),
        })
        .await;
    let token = session(&f.pool, finn).await;
    let mut finn = Client::connect(&f.server, f.workspace, &token).await;
    let snapshot = finn.hello(0).await.rows;
    assert_eq!(
        issue_in(&snapshot, f.issue).unwrap(),
        seen,
        "the snapshot agrees"
    );
    assert!(
        snapshot
            .iter()
            .any(|r| matches!(r, Row::Label(l) if l.id == bug))
    );
    assert!(snapshot.iter().any(|r| matches!(r, Row::Milestone(m) if m.id == milestone && m.target == Some(Day::from_days(20_818)))));

    for refused in [
        IssuePatch {
            labels: Some(vec![foreign]),
            ..IssuePatch::default()
        },
        IssuePatch {
            estimate: Some(Set::To(1001)),
            ..IssuePatch::default()
        },
        // Day is any i32 on the wire; PostgreSQL dates and the app stop well before that.
        IssuePatch {
            due: Some(Set::To(Day::from_days(i32::MAX))),
            ..IssuePatch::default()
        },
        IssuePatch {
            due: Some(Set::To(Day::from_ymd(2999, 12, 31).unwrap().plus(1))),
            ..IssuePatch::default()
        },
        IssuePatch {
            milestone: Some(Set::To(MilestoneId::from_uuid(Uuid::now_v7()))),
            ..IssuePatch::default()
        },
    ] {
        assert_eq!(
            f.owner.reject(patch(f.issue, refused)).await,
            RejectCode::Invalid
        );
    }
    f.owner
        .ack(patch(
            f.issue,
            IssuePatch {
                labels: Some(vec![]),
                due: Some(Set::Clear),
                estimate: Some(Set::Clear),
                milestone: Some(Set::Clear),
                ..IssuePatch::default()
            },
        ))
        .await;
    let cleared = issue_change(&mut dana, f.issue).await;
    assert_eq!(
        (
            cleared.labels,
            cleared.milestone,
            cleared.due,
            cleared.estimate
        ),
        (vec![], None, None, None)
    );
    assert_eq!(
        f.count(
            "SELECT count(*) FROM activity WHERE issue_id = $1 \
             AND field IN ('labels', 'milestone', 'due', 'estimate')",
            f.issue.as_uuid()
        )
        .await,
        8,
        "set then cleared, four fields"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn sub_issues_stay_in_their_project_and_never_loop(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (a, b, c) = (f.issue, f.new_issue("B").await, f.new_issue("C").await);
    let parent = |id, parent| {
        patch(
            id,
            IssuePatch {
                parent: Some(Set::To(parent)),
                ..IssuePatch::default()
            },
        )
    };
    f.owner.ack(parent(b, a)).await;
    f.owner.ack(parent(c, b)).await;
    let seen = f
        .owner
        .changes_until(|ch| matches!(&ch.row, Row::Issue(i) if i.id == c && i.parent.is_some()))
        .await;
    assert!(
        seen.iter()
            .any(|ch| matches!(&ch.row, Row::Issue(i) if i.id == c && i.parent == Some(b)))
    );
    assert_eq!(
        f.owner.reject(parent(a, c)).await,
        RejectCode::Invalid,
        "a grandchild"
    );
    assert_eq!(
        f.owner.reject(parent(a, a)).await,
        RejectCode::Invalid,
        "itself"
    );
    let (other, elsewhere) = new_ids();
    let todo = new_project(&mut f.owner, other, "OPS").await;
    f.owner
        .ack(issue_op(elsewhere, other, todo, "Elsewhere"))
        .await;
    assert_eq!(
        f.owner.reject(parent(a, elsewhere)).await,
        RejectCode::Invalid,
        "another project"
    );
    let d = f.new_issue("D").await;
    f.owner
        .ack(patch(
            d,
            IssuePatch {
                archived: Some(true),
                ..IssuePatch::default()
            },
        ))
        .await;
    assert_eq!(
        f.owner.reject(parent(a, d)).await,
        RejectCode::Invalid,
        "an archived parent"
    );
    f.owner
        .ack(patch(
            c,
            IssuePatch {
                parent: Some(Set::Clear),
                ..IssuePatch::default()
            },
        ))
        .await;
    f.owner.ack(parent(a, c)).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_admins_purge_and_nothing_of_the_issue_is_left(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dana, mut dana_client) = f.person("dana", "member", Some(ProjectRole::Lead)).await;
    let token = session(&f.pool, dana).await;
    let mut laptop = Client::connect(&f.server, f.workspace, &token).await;
    let joined = laptop.hello(0).await.up_to;
    drop(laptop);
    let child = f.new_issue("Child").await;
    f.owner
        .ack(patch(
            child,
            IssuePatch {
                parent: Some(Set::To(f.issue)),
                ..IssuePatch::default()
            },
        ))
        .await;
    let bug = f.label(f.project, "bug").await;
    f.owner
        .ack(patch(
            f.issue,
            IssuePatch {
                labels: Some(vec![bug]),
                ..IssuePatch::default()
            },
        ))
        .await;
    f.owner
        .ack(Op::CreateComment {
            id: CommentId::from_uuid(Uuid::now_v7()),
            issue: f.issue,
            parent: None,
            body_md: "@dana have a look".into(),
        })
        .await;
    let (status, _) = f
        .upload(&f.owner_token, f.issue, "log.txt", b"boom".to_vec())
        .await;
    assert_eq!(status, 201);

    let purge = Op::PurgeIssue { id: f.issue };
    assert_eq!(
        dana_client.reject(purge.clone()).await,
        RejectCode::Forbidden,
        "a lead is not an admin"
    );
    assert_eq!(
        f.owner.reject(purge.clone()).await,
        RejectCode::Invalid,
        "archive first"
    );
    f.owner
        .ack(patch(
            f.issue,
            IssuePatch {
                archived: Some(true),
                ..IssuePatch::default()
            },
        ))
        .await;
    f.owner.ack(purge).await;

    let issue = f.issue;
    let seen = dana_client
        .changes_until(|c| matches!(&c.row, Row::Purged(p) if p.issue == issue))
        .await;
    assert!(
        seen.iter()
            .any(|c| matches!(&c.row, Row::Issue(i) if i.id == child && i.parent.is_none())),
        "the sub-issue loses its parent"
    );
    let id = f.issue.as_uuid();
    for (table, sql) in [
        ("issues", "SELECT count(*) FROM issues WHERE id = $1"),
        (
            "comments",
            "SELECT count(*) FROM comments WHERE issue_id = $1",
        ),
        (
            "notifications",
            "SELECT count(*) FROM notifications WHERE issue_id = $1",
        ),
        (
            "activity",
            "SELECT count(*) FROM activity WHERE issue_id = $1",
        ),
        (
            "attachments",
            "SELECT count(*) FROM attachments WHERE issue_id = $1",
        ),
        (
            "issue_labels",
            "SELECT count(*) FROM issue_labels WHERE issue_id = $1",
        ),
    ] {
        assert_eq!(f.count(sql, id).await, 0, "{table}");
    }
    let mut laptop = Client::connect(&f.server, f.workspace, &token).await;
    let caught_up = laptop.hello(joined).await;
    assert!(!caught_up.snapshot);
    let last = caught_up.changes.iter().rposition(|c| match &c.row {
        Row::Issue(i) => i.id == issue,
        Row::Comment(c) => c.issue == issue,
        Row::Purged(p) => p.issue == issue,
        _ => false,
    });
    assert!(
        matches!(
            last.map(|at| &caught_up.changes[at].row),
            Some(Row::Purged(_))
        ),
        "a replay of the append-only history ends with the issue gone"
    );
    let snapshot = laptop_snapshot(&f, dana).await;
    assert!(issue_in(&snapshot, issue).is_none());
}

async fn laptop_snapshot(f: &Fixture, user: UserId) -> Vec<Row> {
    let token = session(&f.pool, user).await;
    let mut client = Client::connect(&f.server, f.workspace, &token).await;
    client.hello(0).await.rows
}

#[sqlx::test(migrations = "../../migrations")]
async fn project_documents_reach_the_project_and_need_edit_rights(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dana, mut dana_client) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let (status, id) = f
        .upload_doc(
            &f.owner_token,
            f.project,
            "SRS v1.pdf",
            b"%PDF-1.7".to_vec(),
        )
        .await;
    assert_eq!(status, 201);
    let seen = dana_client
        .changes_until(|c| matches!(&c.row, Row::Attachment(a) if a.id == id))
        .await;
    let Some(Row::Attachment(row)) = seen.into_iter().map(|c| c.row).next_back() else {
        panic!("no document row");
    };
    assert_eq!(
        (row.issue, row.project, row.name.as_str()),
        (None, f.project, "SRS v1.pdf")
    );
    let dana_token = session(&f.pool, dana).await;
    assert!(f.link(&dana_token, id).await.is_ok(), "members open it");

    // A viewer of the project reads documents but adds none.
    let (vic, _) = f.person("vic", "member", Some(ProjectRole::Viewer)).await;
    let vic_token = session(&f.pool, vic).await;
    assert!(f.link(&vic_token, id).await.is_ok(), "viewers open it");
    let (status, _) = f
        .upload_doc(&vic_token, f.project, "mine.txt", b"x".to_vec())
        .await;
    assert_eq!(status, 403);

    // An upload names an issue or a project, not neither and not both.
    let (status, _) = f
        .post_file(&f.owner_token, None, "loose.txt", b"x".to_vec())
        .await;
    assert_eq!(status, 400);
    let stray = AttachmentId::from_uuid(Uuid::now_v7());
    let both = reqwest::Client::new()
        .post(
            reqwest::Url::parse_with_params(
                &format!("{}/attachments", f.server.http),
                &[
                    ("workspace", f.workspace.to_string()),
                    ("issue", f.issue.to_string()),
                    ("project", f.project.to_string()),
                    ("id", stray.to_string()),
                    ("name", "both.txt".to_owned()),
                ],
            )
            .unwrap(),
        )
        .bearer_auth(&f.owner_token)
        .body(b"x".to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(both.status(), 400);

    // Any project member may take a document down; the next snapshot has it in the trash.
    dana_client
        .ack(Op::ArchiveAttachment { id, archived: true })
        .await;
    let snapshot = laptop_snapshot(&f, dana).await;
    let row = snapshot.iter().find_map(|row| match row {
        Row::Attachment(a) if a.id == id => Some(a.archived),
        _ => None,
    });
    assert_eq!(row, Some(true));
}

#[sqlx::test(migrations = "../../migrations")]
async fn uploads_need_access_and_links_are_short_lived_downloads(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (_, mut dana) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let (status, id) = f
        .upload(
            &f.owner_token,
            f.issue,
            "C:\\temp\\notes \"v2\".txt",
            "héllo".as_bytes().to_vec(),
        )
        .await;
    assert_eq!(status, 201);
    let seen = dana
        .changes_until(|c| matches!(&c.row, Row::Attachment(a) if a.id == id))
        .await;
    let Some(Row::Attachment(row)) = seen.into_iter().map(|c| c.row).next_back() else {
        panic!("no attachment row");
    };
    assert_eq!(
        (row.issue, row.name.as_str(), row.size, row.mime.as_str()),
        (Some(f.issue), "notes v2.txt", 6, "text/plain")
    );

    let path = f.link(&f.owner_token, id).await.unwrap();
    let response = reqwest::Client::new()
        .get(format!("{}{path}", f.server.http))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let headers = response.headers().clone();
    assert!(
        headers["content-disposition"]
            .to_str()
            .unwrap()
            .starts_with("attachment;")
    );
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(headers["content-security-policy"], "sandbox");
    assert_eq!(response.bytes().await.unwrap().as_ref(), "héllo".as_bytes());

    let tampered = path.replace("&s=", "&s=A");
    let refused = reqwest::Client::new()
        .get(format!("{}{tampered}", f.server.http))
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 403);
    let expired = path.replacen("&e=", "&e=1", 1);
    let refused = reqwest::Client::new()
        .get(format!("{}{expired}", f.server.http))
        .send()
        .await
        .unwrap();
    assert_eq!(
        refused.status(),
        403,
        "an edited expiry breaks the signature"
    );

    let gus = member(&f.pool, f.workspace, "gus", "guest").await;
    let gus_token = session(&f.pool, gus).await;
    assert_eq!(
        f.link(&gus_token, id).await,
        Err(404),
        "a guest outside the project"
    );
    let (status, _) = f.upload(&gus_token, f.issue, "x.txt", b"x".to_vec()).await;
    assert_eq!(status, 404);
    // Signed in but not a member: refused before the workspace's writer is touched.
    let zed = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, email, name) VALUES ($1, 'zed@example.com', 'zed')")
        .bind(zed)
        .execute(&f.pool)
        .await
        .unwrap();
    let zed_token = session(&f.pool, UserId::from_uuid(zed)).await;
    let (status, _) = f.upload(&zed_token, f.issue, "x.txt", b"x".to_vec()).await;
    assert_eq!(status, 403);
    let (status, _) = f
        .upload(
            &f.owner_token,
            f.issue,
            "big.bin",
            vec![0; usize::try_from(domain::DATABASE_FILE_MAX_BYTES).unwrap() + 1],
        )
        .await;
    assert_eq!(status, 413);

    f.owner
        .ack(Op::ArchiveAttachment { id, archived: true })
        .await;
    assert_eq!(
        f.link(&f.owner_token, id).await,
        Err(404),
        "a removed file has no link"
    );
    let response = reqwest::Client::new()
        .get(format!("{}{path}", f.server.http))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 404, "nor do old links work");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_is_renamed_and_erased_by_who_may(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (_, mut dana) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let (vic, mut viewer) = f.person("vic", "member", Some(ProjectRole::Viewer)).await;
    let (status, id) = f
        .upload(&f.owner_token, f.issue, "brief.pdf", b"%PDF-1.4".to_vec())
        .await;
    assert_eq!(status, 201);
    let rename = |name: &str| Op::RenameAttachment {
        id,
        name: name.to_owned(),
    };
    assert_eq!(
        viewer.reject(rename("mine.pdf")).await,
        RejectCode::Forbidden
    );
    for bad in ["", "a/b.pdf", "a.exe", " a.pdf", "a\u{0}.pdf"] {
        assert_eq!(
            dana.reject(rename(bad)).await,
            RejectCode::Invalid,
            "{bad:?}"
        );
    }
    dana.ack(rename("Brief 2027.pdf")).await;
    let changes = f
        .owner
        .changes_until(|c| matches!(&c.row, Row::Attachment(a) if a.name == "Brief 2027.pdf"))
        .await;
    let last = changes.last().map(|change| &change.row);
    assert!(matches!(last, Some(Row::Attachment(a)) if a.id == id && !a.archived));

    let erase = Op::EraseAttachment { id };
    assert_eq!(
        f.owner.reject(erase.clone()).await,
        RejectCode::Invalid,
        "only from the trash"
    );
    dana.ack(Op::ArchiveAttachment { id, archived: true }).await;
    assert_eq!(dana.reject(rename("x.pdf")).await, RejectCode::Conflict);
    assert_eq!(dana.reject(erase.clone()).await, RejectCode::Forbidden);
    f.owner.ack(erase.clone()).await;
    dana.changes_until(|c| matches!(&c.row, Row::FilePurged(file) if file.id == id))
        .await;
    assert_eq!(f.owner.reject(erase).await, RejectCode::NotFound);
    let snapshot = laptop_snapshot(&f, vic).await;
    let there = |row: &Row| matches!(row, Row::Attachment(a) if a.id == id);
    assert!(!snapshot.iter().any(there));
    for table in ["attachments", "attachment_blobs"] {
        let left: i64 =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
                .fetch_one(&f.pool)
                .await
                .unwrap();
        assert_eq!(left, 0, "{table}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn templates_repeat_into_issues_and_triage_is_a_queue(pool: PgPool) {
    use domain::{RecurringId, TemplateId};
    use protocol::TriageAction;

    let mut f = fixture(pool).await;
    let template = TemplateId::from_uuid(Uuid::now_v7());
    let label = LabelId::from_uuid(Uuid::now_v7());
    f.owner
        .ack(Op::CreateLabel {
            id: label,
            project: f.project,
            name: "bug".into(),
            color: "#112233".into(),
        })
        .await;
    f.owner
        .ack(Op::CreateTemplate {
            id: template,
            project: f.project,
            name: "Bug report".into(),
            title: "Something broke".into(),
            description_md: "Steps to reproduce".into(),
            issue_type: domain::IssueType::Bug,
            priority: domain::Priority::High,
            labels: vec![label],
            estimate: Some(3),
        })
        .await;
    f.owner
        .changes_until(|c| matches!(&c.row, Row::Template(t) if t.id == template))
        .await;

    // An issue from the template carries every field.
    let made = IssueId::from_uuid(Uuid::now_v7());
    f.owner
        .ack(Op::CreateIssueFromTemplate {
            id: made,
            template,
            state: f.todo,
            sort_key: SortKey::between(None, None).unwrap(),
        })
        .await;
    let seen = f
        .owner
        .changes_until(|c| {
            matches!(&c.row, Row::Issue(i)
            if i.id == made && i.labels == vec![label])
        })
        .await;
    let row = seen
        .iter()
        .find_map(|c| match &c.row {
            Row::Issue(i) if i.id == made && i.labels == vec![label] => Some(i.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        (
            row.title.as_str(),
            row.issue_type,
            row.priority,
            row.estimate
        ),
        (
            "Something broke",
            domain::IssueType::Bug,
            domain::Priority::High,
            Some(3)
        )
    );

    // Triage: send, accept into Todo, send again, decline (archived, still triaged for Undo).
    let send = Op::TriageIssue {
        id: made,
        action: TriageAction::Send,
    };
    f.owner.ack(send.clone()).await;
    f.owner
        .changes_until(|c| matches!(&c.row, Row::Issue(i) if i.id == made && i.triage))
        .await;
    f.owner
        .ack(Op::TriageIssue {
            id: made,
            action: TriageAction::Accept,
        })
        .await;
    f.owner
        .changes_until(|c| {
            matches!(&c.row, Row::Issue(i)
            if i.id == made && !i.triage && i.state == f.todo)
        })
        .await;
    f.owner.ack(send).await;
    f.owner
        .changes_until(|c| matches!(&c.row, Row::Issue(i) if i.id == made && i.triage))
        .await;
    f.owner
        .ack(Op::TriageIssue {
            id: made,
            action: TriageAction::Decline,
        })
        .await;
    f.owner
        .changes_until(|c| {
            matches!(&c.row, Row::Issue(i)
            if i.id == made && i.archived && i.triage)
        })
        .await;

    // The recurring issue: a due run makes occurrences once, and moves the next day on.
    let repeat = RecurringId::from_uuid(Uuid::now_v7());
    // Three days ago, weekly: exactly one occurrence is due whichever day the test runs.
    let today: i32 =
        sqlx::query_scalar("SELECT (now() AT TIME ZONE 'UTC')::date - DATE '1970-01-01'")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    f.owner
        .ack(Op::CreateRecurring {
            id: repeat,
            project: f.project,
            template,
            starts_on: Day::from_days(today - 3),
            every_days: 7,
        })
        .await;
    // A due nightly job for the fixture's workspace, then one run.
    sqlx::query("INSERT INTO jobs (id, workspace_id, kind, run_at) VALUES ($1, $2, 'nightly', now()) ON CONFLICT (workspace_id, kind) DO UPDATE SET run_at = now()")
        .bind(Uuid::now_v7())
        .bind(f.workspace.as_uuid())
        .execute(&f.pool)
        .await
        .unwrap();
    let ran = server::run_due_jobs(&f.pool).await.unwrap();
    assert_eq!(ran, 1, "the nightly job ran");
    let made_once = scoped_count(
        &f.pool,
        f.workspace,
        repeat.as_uuid(),
        "SELECT count(*) FROM issues WHERE recurring_id = $1",
    )
    .await;
    assert_eq!(made_once, 1, "one issue for the one due day");
    // Again: nothing is made twice, and the next occurrence is ahead.
    sqlx::query("UPDATE jobs SET run_at = now() WHERE workspace_id = $1 AND kind = 'nightly'")
        .bind(f.workspace.as_uuid())
        .execute(&f.pool)
        .await
        .unwrap();
    server::run_due_jobs(&f.pool).await.unwrap();
    let made_twice = scoped_count(
        &f.pool,
        f.workspace,
        repeat.as_uuid(),
        "SELECT count(*) FROM issues WHERE recurring_id = $1",
    )
    .await;
    assert_eq!(made_once, made_twice, "a rerun makes nothing twice");
}

/// Counts rows `sql` (one `$1`, the id) in `workspace`, past row-level security.
async fn scoped_count(pool: &PgPool, workspace: WorkspaceId, id: Uuid, sql: &'static str) -> i64 {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let count = sqlx::query_scalar(sql)
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    count
}

#[sqlx::test(migrations = "../../migrations")]
async fn dependencies_link_two_issues_once_and_never_in_a_loop(pool: PgPool) {
    let mut f = fixture(pool).await;
    let second = IssueId::from_uuid(Uuid::now_v7());
    f.owner
        .ack(issue_op(second, f.project, f.todo, "Docs"))
        .await;
    let add = |blocker, blocked| Op::AddDependency { blocker, blocked };
    f.owner.ack(add(f.issue, second)).await;
    f.owner
        .changes_until(|c| {
            matches!(&c.row, Row::Dependency(d)
            if d.blocker == f.issue && d.blocked == second && !d.removed)
        })
        .await;
    // Once each, and never a loop.
    assert_eq!(
        f.owner.reject(add(f.issue, second)).await,
        RejectCode::Conflict
    );
    assert_eq!(
        f.owner.reject(add(second, f.issue)).await,
        RejectCode::Conflict
    );
    assert_eq!(
        f.owner.reject(add(f.issue, f.issue)).await,
        RejectCode::Invalid
    );
    // Removing keeps the row, flagged; adding it back restores it.
    f.owner
        .ack(Op::RemoveDependency {
            blocker: f.issue,
            blocked: second,
        })
        .await;
    f.owner
        .changes_until(|c| {
            matches!(&c.row, Row::Dependency(d)
            if d.blocker == f.issue && d.blocked == second && d.removed)
        })
        .await;
    f.owner.ack(add(f.issue, second)).await;
    f.owner
        .changes_until(|c| {
            matches!(&c.row, Row::Dependency(d)
            if d.blocker == f.issue && d.blocked == second && !d.removed)
        })
        .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn managers_date_a_milestone_and_members_see_it(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (_, mut dana) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let milestone = MilestoneId::from_uuid(Uuid::now_v7());
    f.owner
        .ack(Op::CreateMilestone {
            id: milestone,
            project: f.project,
            name: "Foundations".into(),
            target: None,
            sort_key: SortKey::spread(1).unwrap().pop().unwrap(),
            description: String::new(),
            kind: domain::MilestoneKind::Goal,
        })
        .await;
    let beta = Day::from_ymd(2026, 12, 18).unwrap();
    let set = |target| Op::SetMilestoneTarget {
        id: milestone,
        target,
    };
    assert_eq!(
        dana.reject(set(Some(beta))).await,
        RejectCode::Forbidden,
        "dates are for project managers"
    );
    assert_eq!(
        f.owner.reject(set(Some(Day::from_days(i32::MIN)))).await,
        RejectCode::Invalid
    );
    assert_eq!(
        f.owner
            .reject(Op::SetMilestoneTarget {
                id: MilestoneId::from_uuid(Uuid::now_v7()),
                target: Some(beta),
            })
            .await,
        RejectCode::NotFound
    );
    f.owner.ack(set(Some(beta))).await;
    let dated = dana
        .changes_until(
            |c| matches!(&c.row, Row::Milestone(m) if m.id == milestone && m.target.is_some()),
        )
        .await;
    assert!(dated.iter().any(
        |c| matches!(&c.row, Row::Milestone(m) if m.target == Some(beta) && m.name == "Foundations")
    ));
    f.owner.ack(set(None)).await;
    dana.changes_until(
        |c| matches!(&c.row, Row::Milestone(m) if m.id == milestone && m.target.is_none()),
    )
    .await;
}

/// A release is a milestone of its own kind: tasks name it beside their milestone, managers ship
/// it, and an archived one comes back whole.
#[sqlx::test(migrations = "../../migrations")]
async fn managers_plan_and_ship_a_release(pool: PgPool) {
    let mut f = fixture(pool.clone()).await;
    let (_, mut dana) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let keys = SortKey::spread(2).unwrap();
    let [goal, release] = [(); 2].map(|()| MilestoneId::from_uuid(Uuid::now_v7()));
    for (id, kind, key) in [
        (goal, MilestoneKind::Goal, &keys[0]),
        (release, MilestoneKind::Release, &keys[1]),
    ] {
        let create = Op::CreateMilestone {
            id,
            project: f.project,
            name: " 1.2 ".into(),
            target: None,
            sort_key: key.clone(),
            description: "Faster\n  lists".into(),
            kind,
        };
        assert_eq!(dana.reject(create.clone()).await, RejectCode::Forbidden);
        f.owner.ack(create).await;
    }
    let seen = dana
        .changes_until(|c| matches!(&c.row, Row::Milestone(m) if m.id == release))
        .await;
    assert!(
        seen.iter().any(|c| matches!(&c.row, Row::Milestone(m)
        if m.kind == MilestoneKind::Release && m.name == "1.2" && m.description == "Faster lists"))
    );

    let issue = f.new_issue("Fix login").await;
    let put = |patch| Op::UpdateIssue { id: issue, patch };
    let wrong = IssuePatch {
        release: Some(Set::To(goal)),
        ..IssuePatch::default()
    };
    assert_eq!(dana.reject(put(wrong)).await, RejectCode::Invalid);
    let wrong = IssuePatch {
        milestone: Some(Set::To(release)),
        ..IssuePatch::default()
    };
    assert_eq!(dana.reject(put(wrong)).await, RejectCode::Invalid);
    dana.ack(put(IssuePatch {
        milestone: Some(Set::To(goal)),
        release: Some(Set::To(release)),
        ..IssuePatch::default()
    }))
    .await;
    dana.changes_until(|c| {
        matches!(&c.row, Row::Issue(row)
        if row.id == issue && (row.milestone, row.release) == (Some(goal), Some(release)))
    })
    .await;
    let told =
        "SELECT count(*) FROM activity WHERE new_value = ($1::uuid)::text AND field = 'release'";
    assert_eq!(f.count(told, release.as_uuid()).await, 1);

    let day = Day::from_ymd(2026, 12, 18).unwrap();
    let change = |id, patch| Op::UpdateMilestone { id, patch };
    let ship = MilestonePatch {
        released: Some(Set::To(day)),
        ..MilestonePatch::default()
    };
    assert_eq!(
        dana.reject(change(release, ship.clone())).await,
        RejectCode::Forbidden
    );
    assert_eq!(
        f.owner.reject(change(goal, ship.clone())).await,
        RejectCode::Invalid
    );
    f.owner.ack(change(release, ship)).await;
    dana.changes_until(|c| matches!(&c.row, Row::Milestone(m) if m.released == Some(day)))
        .await;
    let unnamed = MilestonePatch {
        name: Some("  ".into()),
        ..MilestonePatch::default()
    };
    assert_eq!(
        f.owner.reject(change(release, unnamed)).await,
        RejectCode::Invalid
    );

    let archive = |archived| MilestonePatch {
        archived: Some(archived),
        ..MilestonePatch::default()
    };
    f.owner.ack(change(release, archive(true))).await;
    let renamed = MilestonePatch {
        name: Some("1.3".into()),
        ..MilestonePatch::default()
    };
    assert_eq!(
        f.owner.reject(change(release, renamed)).await,
        RejectCode::NotFound,
        "an archived one only comes back"
    );
    f.owner.ack(change(release, archive(false))).await;
    dana.changes_until(|c| {
        matches!(&c.row, Row::Milestone(m)
        if m.id == release && !m.archived && m.released == Some(day))
    })
    .await;
}

fn change(id: ProjectId, patch: ProjectPatch) -> Op {
    Op::UpdateProject { id, patch }
}

/// Waits for `project`'s next row that passes `is`.
async fn project_row(
    client: &mut Client,
    project: ProjectId,
    is: impl Fn(&ProjectRow) -> bool,
) -> ProjectRow {
    client
        .changes_until(|c| matches!(&c.row, Row::Project(p) if p.id == project && is(p)))
        .await
        .into_iter()
        .rev()
        .find_map(|c| match c.row {
            Row::Project(p) if p.id == project => Some(p),
            _ => None,
        })
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_changed_project_reaches_everyone_and_keeps_its_other_fields(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dana, mut dana_client) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    f.owner
        .ack(change(
            f.project,
            ProjectPatch {
                name: Some("  Shop ".into()),
                ..ProjectPatch::default()
            },
        ))
        .await;
    let row = project_row(&mut dana_client, f.project, |p| p.name == "Shop").await;
    assert_eq!((row.key.as_str(), row.health), ("WEB", None));
    let (color, lead) = (row.color, row.lead);
    f.owner
        .ack(change(
            f.project,
            ProjectPatch {
                color: Some("#0D9488".into()),
                health: Some(Set::To(Health::AtRisk)),
                ..ProjectPatch::default()
            },
        ))
        .await;
    let row = project_row(&mut dana_client, f.project, |p| p.health.is_some()).await;
    assert_ne!(row.color, color);
    assert_eq!(
        (row.name.as_str(), row.health, row.lead),
        ("Shop", Some(Health::AtRisk), lead)
    );

    // Dates leave the health as it was, and a new connection reads all of it.
    f.owner
        .ack(Op::SetProjectDates {
            project: f.project,
            start: None,
            target: Day::from_ymd(2027, 3, 1),
        })
        .await;
    let dated = project_row(&mut dana_client, f.project, |p| p.target.is_some()).await;
    assert_eq!(dated.health, Some(Health::AtRisk));
    let token = session(&f.pool, dana).await;
    let mut again = Client::connect(&f.server, f.workspace, &token).await;
    let caught_up = again.hello(0).await;
    assert!(
        caught_up
            .rows
            .iter()
            .any(|row| matches!(row, Row::Project(p) if *p == dated)),
        "the snapshot has the same row"
    );

    f.owner
        .ack(change(
            f.project,
            ProjectPatch {
                health: Some(Set::Clear),
                ..ProjectPatch::default()
            },
        ))
        .await;
    project_row(&mut dana_client, f.project, |p| p.health.is_none()).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_lead_gets_the_role_and_the_old_one_keeps_theirs(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dana, mut dana_client) = f.person("dana", "member", None).await;
    let lead = |lead| ProjectPatch {
        lead: Some(lead),
        ..ProjectPatch::default()
    };
    f.owner
        .ack(change(f.project, lead(Assignee::User(dana))))
        .await;
    let seen = f
        .owner
        .changes_until(
            |c| matches!(&c.row, Row::Project(p) if p.id == f.project && p.lead == Some(dana)),
        )
        .await;
    assert!(seen.iter().any(|c| matches!(&c.row, Row::ProjectMember(m)
        if m.user == dana && m.project == f.project && m.role == Some(ProjectRole::Lead))));
    let leads = f
        .count(
            "SELECT count(*) FROM project_members WHERE project_id = $1 AND role = 'lead'",
            f.project.as_uuid(),
        )
        .await;
    assert_eq!(leads, 2, "the owner still has the Lead role");

    // The new lead manages the project now, and may leave it without one.
    dana_client
        .ack(change(f.project, lead(Assignee::Nobody)))
        .await;
    project_row(&mut f.owner, f.project, |p| p.lead.is_none()).await;

    // Losing the Lead role, or becoming a guest, ends the lead as well.
    let member = |role| Op::SetProjectRole {
        project: f.project,
        user: dana,
        role,
    };
    let guest = Op::SetMemberRole {
        user: dana,
        role: domain::WorkspaceRole::Guest,
    };
    for end in [member(Some(ProjectRole::Member)), member(None), guest] {
        f.owner
            .ack(change(f.project, lead(Assignee::User(dana))))
            .await;
        project_row(&mut f.owner, f.project, |p| p.lead == Some(dana)).await;
        f.owner.ack(end).await;
        project_row(&mut f.owner, f.project, |p| p.lead.is_none()).await;
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_project_refuses_strangers_and_values_that_do_not_fit(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (_, mut dana) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let (guest, _guest_client) = f.person("gus", "guest", Some(ProjectRole::Member)).await;
    let (gone, _gone_client) = f.person("gil", "member", None).await;
    scoped_exec(
        &f.pool,
        f.workspace,
        "UPDATE memberships SET status = 'archived' WHERE user_id = $1",
        &[gone.as_uuid()],
    )
    .await;
    let name = |name: &str| ProjectPatch {
        name: Some(name.into()),
        ..ProjectPatch::default()
    };
    let archive = |archived| Op::ArchiveProject {
        id: f.project,
        archived,
    };
    assert_eq!(
        dana.reject(change(f.project, name("Mine"))).await,
        RejectCode::Forbidden
    );
    assert_eq!(dana.reject(archive(true)).await, RejectCode::Forbidden);
    let color = |color: &str| ProjectPatch {
        color: Some(color.into()),
        ..ProjectPatch::default()
    };
    let lead = |user| ProjectPatch {
        lead: Some(Assignee::User(user)),
        ..ProjectPatch::default()
    };
    let stranger = UserId::from_uuid(Uuid::now_v7());
    for (what, patch) in [
        ("an empty name", name("   ")),
        ("a long name", name(&"x".repeat(101))),
        ("a colour name", color("red")),
        ("a short colour", color("#FFF")),
        ("a guest as lead", lead(guest)),
        ("a removed member as lead", lead(gone)),
        ("a stranger as lead", lead(stranger)),
        ("nothing to change", ProjectPatch::default()),
    ] {
        assert_eq!(
            f.owner.reject(change(f.project, patch)).await,
            RejectCode::Invalid,
            "{what}"
        );
    }
    assert_eq!(
        f.owner
            .reject(change(ProjectId::from_uuid(Uuid::now_v7()), name("Ghost")))
            .await,
        RejectCode::NotFound
    );
    let left = f
        .count(
            "SELECT count(*) FROM change_log WHERE project_id = $1 AND op = 'update' \
             AND entity = 'project'",
            f.project.as_uuid(),
        )
        .await;
    assert_eq!(left, 0, "a refused change writes nothing");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_archived_project_refuses_writes_until_it_is_restored(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (_, mut dana) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let timer = TimeEntryId::from_uuid(Uuid::now_v7());
    let day = Day::from_ymd(2026, 11, 2).unwrap();
    dana.ack(Op::StartTimer {
        id: timer,
        issue: f.issue,
        day,
    })
    .await;
    let archive = |archived| Op::ArchiveProject {
        id: f.project,
        archived,
    };
    f.owner.ack(archive(true)).await;
    project_row(&mut dana, f.project, |p| p.archived).await;

    let retitle = |title: &str| {
        patch(
            f.issue,
            IssuePatch {
                title: Some(title.into()),
                ..IssuePatch::default()
            },
        )
    };
    let named = ProjectPatch {
        name: Some("Shop".into()),
        ..ProjectPatch::default()
    };
    let refused = [
        ("a task's title", retitle("Late")),
        (
            "a new task",
            issue_op(
                IssueId::from_uuid(Uuid::now_v7()),
                f.project,
                f.todo,
                "Late",
            ),
        ),
        (
            "a comment",
            Op::CreateComment {
                id: CommentId::from_uuid(Uuid::now_v7()),
                issue: f.issue,
                parent: None,
                body_md: "Late".into(),
            },
        ),
        (
            "a timer",
            Op::StartTimer {
                id: TimeEntryId::from_uuid(Uuid::now_v7()),
                issue: f.issue,
                day,
            },
        ),
        ("the project's own name", change(f.project, named)),
    ];
    for (what, op) in refused {
        assert_eq!(f.owner.reject(op).await, RejectCode::NotFound, "{what}");
    }
    // The timer that was running when it closed can still stop, and its time stays.
    dana.ack(Op::StopTimer { id: timer }).await;
    // Twice is once: the second changes nothing.
    f.owner.ack(archive(true)).await;

    f.owner.ack(archive(false)).await;
    project_row(&mut dana, f.project, |p| !p.archived).await;
    f.owner.ack(retitle("Back")).await;
    dana.changes_until(|c| matches!(&c.row, Row::Issue(i) if i.title == "Back" && i.number == 1))
        .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_archived_project_makes_no_recurring_tasks(pool: PgPool) {
    let mut f = fixture(pool).await;
    let template = domain::TemplateId::from_uuid(Uuid::now_v7());
    f.owner
        .ack(Op::CreateTemplate {
            id: template,
            project: f.project,
            name: "Weekly".into(),
            title: String::new(),
            description_md: String::new(),
            issue_type: domain::IssueType::Task,
            priority: domain::Priority::None,
            labels: Vec::new(),
            estimate: None,
        })
        .await;
    let today: i32 =
        sqlx::query_scalar("SELECT (now() AT TIME ZONE 'UTC')::date - DATE '1970-01-01'")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    let repeat = domain::RecurringId::from_uuid(Uuid::now_v7());
    f.owner
        .ack(Op::CreateRecurring {
            id: repeat,
            project: f.project,
            template,
            starts_on: Day::from_days(today),
            every_days: 7,
        })
        .await;
    f.owner
        .ack(Op::ArchiveProject {
            id: f.project,
            archived: true,
        })
        .await;
    sqlx::query("INSERT INTO jobs (id, workspace_id, kind, run_at) VALUES ($1, $2, 'nightly', now()) ON CONFLICT (workspace_id, kind) DO UPDATE SET run_at = now()")
        .bind(Uuid::now_v7())
        .bind(f.workspace.as_uuid())
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(server::run_due_jobs(&f.pool).await.unwrap(), 1);
    let made = f
        .count(
            "SELECT count(*) FROM issues WHERE recurring_id = $1",
            repeat.as_uuid(),
        )
        .await;
    assert_eq!(made, 0);
    let next = f
        .count(
            "SELECT (next_on - DATE '1970-01-01')::bigint FROM recurring_issues WHERE id = $1",
            repeat.as_uuid(),
        )
        .await;
    assert_eq!(next, i64::from(today) + 7, "no pile waits for the restore");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_due_time_needs_a_due_date_and_leaves_with_it(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (_, mut dana) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let due = Day::from_ymd(2026, 12, 31).unwrap();
    let at = |due, minute| {
        patch(
            f.issue,
            IssuePatch {
                due,
                due_minute: minute,
                ..IssuePatch::default()
            },
        )
    };
    let (alone, wrong, both, later, cleared, none, again) = (
        at(None, Some(Set::To(1020))),
        at(Some(Set::To(due)), Some(Set::To(1440))),
        at(Some(Set::To(due)), Some(Set::To(1020))),
        at(None, Some(Set::To(1080))),
        at(None, Some(Set::Clear)),
        at(Some(Set::Clear), None),
        at(Some(Set::To(due)), None),
    );
    assert_eq!(f.owner.reject(alone).await, RejectCode::Invalid);
    assert_eq!(f.owner.reject(wrong).await, RejectCode::Invalid);
    let shown = |row: &protocol::IssueRow| (row.due, row.due_minute);
    f.owner.ack(both).await;
    let seen = issue_change(&mut dana, f.issue).await;
    assert_eq!(shown(&seen), (Some(due), Some(1020)));
    f.owner.ack(later.clone()).await;
    let seen = issue_change(&mut dana, f.issue).await;
    assert_eq!(shown(&seen), (Some(due), Some(1080)));
    f.owner.ack(cleared).await;
    let seen = issue_change(&mut dana, f.issue).await;
    assert_eq!(shown(&seen), (Some(due), None));
    f.owner.ack(later).await;
    f.owner.ack(none).await;
    f.owner.ack(again).await;
    let mut seen = Vec::new();
    for _ in 0..3 {
        seen.push(shown(&issue_change(&mut dana, f.issue).await));
    }
    assert_eq!(
        seen,
        [(Some(due), Some(1080)), (None, None), (Some(due), None)],
        "the date takes its time along"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_template_is_no_longer_than_a_task_may_be(pool: PgPool) {
    let mut f = fixture(pool).await;
    let template = |length: usize| Op::CreateTemplate {
        id: domain::TemplateId::from_uuid(Uuid::now_v7()),
        project: f.project,
        name: format!("Of {length}"),
        title: String::new(),
        description_md: "a".repeat(length),
        issue_type: domain::IssueType::Task,
        priority: domain::Priority::None,
        labels: Vec::new(),
        estimate: None,
    };
    let (longer, longest) = (template(200_001), template(200_000));
    assert_eq!(f.owner.reject(longer).await, RejectCode::Invalid);
    f.owner.ack(longest).await;
}

/// A transaction that row-level security lets see the workspace.
async fn scoped(f: &Fixture) -> sqlx::Transaction<'static, sqlx::Postgres> {
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(f.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx
}

/// The titles of a column in order, and the longest key in it.
async fn column(f: &Fixture, state: domain::WorkflowStateId) -> (Vec<String>, usize) {
    let mut tx = scoped(f).await;
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT title, sort_key FROM issues WHERE state_id = $1 AND title <> 'Login' ORDER BY sort_key, id",
    )
    .bind(state.as_uuid())
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    let longest = rows.iter().map(|(_, key)| key.len()).max().unwrap_or(0);
    (rows.into_iter().map(|(title, _)| title).collect(), longest)
}

fn put(title: &str, f: &Fixture, state: domain::WorkflowStateId, key: SortKey) -> Op {
    Op::CreateIssue {
        id: IssueId::from_uuid(Uuid::now_v7()),
        project: f.project,
        title: title.into(),
        description_md: String::new(),
        state,
        issue_type: domain::IssueType::Task,
        priority: domain::Priority::None,
        assignee: None,
        sort_key: key,
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn no_sort_key_blocks_the_end_of_a_column(pool: PgPool) {
    let mut f = fixture(pool).await;
    let state = f.todo;
    let end: SortKey = "z".repeat(256).parse().unwrap();
    let mut wanted = Vec::new();
    // Each says it stands at the very end.
    for n in 0..4 {
        let title = format!("At the end {n}");
        f.owner.ack(put(&title, &f, state, end.clone())).await;
        wanted.push(title);
    }
    let start = SortKey::after(None);
    f.owner.ack(put("First", &f, state, start)).await;
    wanted.insert(0, "First".into());
    let (titles, longest) = column(&f, state).await;
    assert_eq!(titles.len(), 5);
    assert_eq!(
        titles
            .iter()
            .filter(|t| t.starts_with("At"))
            .collect::<Vec<_>>(),
        wanted[1..].iter().collect::<Vec<_>>()
    );
    assert!(longest <= 64, "{longest}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_crowded_place_gets_room_and_keeps_its_order(pool: PgPool) {
    let mut f = fixture(pool).await;
    let state = f.todo;
    let first = SortKey::after(None);
    f.owner.ack(put("First", &f, state, first.clone())).await;
    // Keys as an older server took them, up to the longest there can be.
    let mut tx = scoped(&f).await;
    for n in 1..=30_usize {
        let key: String = format!("a0{}", "z".repeat(n * 8));
        sqlx::query("INSERT INTO issues (id, workspace_id, project_id, number, title, state_id, type, priority, creator_id, sort_key) \
                     SELECT gen_random_uuid(), workspace_id, project_id, 100 + $1, 'Old ' || $1, state_id, type, priority, creator_id, $2 \
                     FROM issues WHERE title = 'First'")
            .bind(i32::try_from(n).unwrap())
            .bind(key)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
    let last: SortKey = format!("a0{}", "z".repeat(240)).parse().unwrap();
    let next: SortKey = format!("a0{}V", "z".repeat(240)).parse().unwrap();
    assert!(next > last);
    f.owner.ack(put("New", &f, state, next)).await;
    let (titles, _) = column(&f, state).await;
    let old = (1..=30).map(|n| format!("Old {n}"));
    let wanted: Vec<_> = [String::from("First")]
        .into_iter()
        .chain(old)
        .chain([String::from("New")])
        .collect();
    assert_eq!(titles, wanted);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_bad_place_in_a_column_does_not_stop_the_night(pool: PgPool) {
    let mut f = fixture(pool).await;
    let todo = f.todo;
    f.owner
        .ack(put("Old", &f, todo, SortKey::after(None)))
        .await;
    let mut tx = scoped(&f).await;
    let moved = sqlx::query("UPDATE issues SET sort_key = $1 WHERE title = 'Old'")
        .bind("z".repeat(256))
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(moved.rows_affected(), 1);
    tx.commit().await.unwrap();
    let template = domain::TemplateId::from_uuid(Uuid::now_v7());
    f.owner
        .ack(Op::CreateTemplate {
            id: template,
            project: f.project,
            name: "Weekly".into(),
            title: String::new(),
            description_md: "What to do".into(),
            issue_type: domain::IssueType::Task,
            priority: domain::Priority::None,
            labels: Vec::new(),
            estimate: None,
        })
        .await;
    let today: i32 =
        sqlx::query_scalar("SELECT (now() AT TIME ZONE 'UTC')::date - DATE '1970-01-01'")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    f.owner
        .ack(Op::CreateRecurring {
            id: domain::RecurringId::from_uuid(Uuid::now_v7()),
            project: f.project,
            template,
            starts_on: Day::from_days(today),
            every_days: 7,
        })
        .await;
    sqlx::query("INSERT INTO jobs (id, workspace_id, kind, run_at) VALUES ($1, $2, 'nightly', now()) ON CONFLICT (workspace_id, kind) DO UPDATE SET run_at = now()")
        .bind(Uuid::now_v7())
        .bind(f.workspace.as_uuid())
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(server::run_due_jobs(&f.pool).await.unwrap(), 1);
    let failed: Option<String> =
        sqlx::query_scalar("SELECT last_error FROM jobs WHERE kind = 'nightly'")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(failed, None);
    let (titles, longest) = column(&f, todo).await;
    assert_eq!(titles, ["Old", "Weekly"]);
    assert!(longest <= 64, "{longest}");
    let mut tx = scoped(&f).await;
    let text: String =
        sqlx::query_scalar("SELECT description_md FROM issues WHERE title = 'Weekly'")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(text, "What to do");
}
