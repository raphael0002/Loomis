#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use common::{Client, Server, issue_op, member, new_ids, project_op, session, start, state_in};
use domain::{
    CommentId, IssueId, Priority, ProjectId, ProjectRole, Reaction, SortKey, StatusCategory,
    UserId, Visibility, WorkspaceId,
};
use protocol::{
    ActivityField, ActivityRow, Assignee, Change, ClientMessage, CommentRow, IssuePatch, Op,
    ReactionRow, RejectCode, Row, ServerMessage,
};
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

fn new_comment() -> CommentId {
    CommentId::from_uuid(Uuid::now_v7())
}

fn comment(id: CommentId, issue: IssueId, parent: Option<CommentId>, body: &str) -> Op {
    Op::CreateComment {
        id,
        issue,
        parent,
        body_md: body.into(),
    }
}

fn join(project: ProjectId, user: UserId, role: ProjectRole) -> Op {
    Op::SetProjectRole {
        project,
        user,
        role: Some(role),
    }
}

#[derive(Debug)]
struct History {
    comments: Vec<CommentRow>,
    reactions: Vec<ReactionRow>,
    activity: Vec<ActivityRow>,
    complete: bool,
    older: Option<CommentId>,
    cut: bool,
}

async fn page(client: &mut Client, issue: IssueId, before: Option<CommentId>) -> History {
    client
        .send(Uuid::now_v7(), ClientMessage::LoadHistory { issue, before })
        .await;
    loop {
        if let ServerMessage::History {
            issue: answered,
            comments,
            reactions,
            activity,
            complete,
            before: asked,
            older,
            cut,
        } = client.recv().await
        {
            assert_eq!((answered, asked), (issue, before));
            assert_eq!(complete, older.is_none() && !cut);
            return History {
                comments,
                reactions,
                activity,
                complete,
                older,
                cut,
            };
        }
    }
}

async fn history(client: &mut Client, issue: IssueId) -> History {
    let whole = page(client, issue, None).await;
    assert!(whole.complete);
    assert_eq!(whole.older, None);
    whole
}

/// A workspace with an owner (`ada`), a project of `visibility` and one issue in it.
struct Fixture {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    ada: UserId,
    owner: Client,
    project: ProjectId,
    issue: IssueId,
    states: Vec<Change>,
}

async fn fixture(pool: PgPool, visibility: Visibility) -> Fixture {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let mut owner = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    owner.hello(0).await;
    let (project, issue) = new_ids();
    owner.ack(project_op(project, "WEB", visibility)).await;
    let states = owner
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
        )
        .await;
    let todo = state_in(&states, StatusCategory::Todo);
    owner.ack(issue_op(issue, project, todo.id, "Login")).await;
    Fixture {
        pool,
        server,
        workspace,
        ada,
        owner,
        project,
        issue,
        states,
    }
}

impl Fixture {
    async fn person(
        &mut self,
        name: &str,
        role: &str,
        project_role: Option<ProjectRole>,
    ) -> (UserId, Client) {
        let user = member(&self.pool, self.workspace, name, role).await;
        if let Some(project_role) = project_role {
            self.owner.ack(join(self.project, user, project_role)).await;
        }
        let token = session(&self.pool, user).await;
        let mut client = Client::connect(&self.server, self.workspace, &token).await;
        client.hello(0).await;
        (user, client)
    }

    async fn notified(&self, user: UserId) -> i64 {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_scalar("SELECT count(*) FROM notifications WHERE user_id = $1")
            .bind(user.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .unwrap()
    }
}

fn comment_row(changes: &[Change], id: CommentId) -> Option<CommentRow> {
    changes.iter().rev().find_map(|c| match &c.row {
        Row::Comment(row) if row.id == id => Some(row.clone()),
        _ => None,
    })
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_comment_and_its_reply_stream_and_replies_nest_one_level(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    let (dana, mut dana_client) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let first = new_comment();
    f.owner
        .ack(comment(first, f.issue, None, "  Ship it?  "))
        .await;
    let seen = dana_client
        .changes_until(|c| matches!(&c.row, Row::Comment(row) if row.id == first))
        .await;
    let row = comment_row(&seen, first).unwrap();
    assert_eq!(row.body_md, "Ship it?");
    assert_eq!(
        (row.author, row.issue, row.project),
        (f.ada, f.issue, f.project)
    );
    assert!(row.created_ms > 0 && !row.edited && !row.archived);

    let reply = new_comment();
    dana_client
        .ack(comment(reply, f.issue, Some(first), "Yes"))
        .await;
    let seen = f
        .owner
        .changes_until(|c| matches!(&c.row, Row::Comment(row) if row.id == reply))
        .await;
    let row = comment_row(&seen, reply).unwrap();
    assert_eq!((row.author, row.parent), (dana, Some(first)));

    let code = dana_client
        .reject(comment(new_comment(), f.issue, Some(reply), "Nested"))
        .await;
    assert_eq!(code, RejectCode::Invalid, "a reply to a reply");
    let (_, other) = new_ids();
    let code = dana_client
        .reject(comment(new_comment(), other, None, "Nowhere"))
        .await;
    assert_eq!(code, RejectCode::NotFound);
    let code = dana_client
        .reject(comment(new_comment(), f.issue, None, " \n "))
        .await;
    assert_eq!(code, RejectCode::Invalid, "an empty body");

    let thread = history(&mut dana_client, f.issue).await;
    let ids: Vec<CommentId> = thread.comments.iter().map(|c| c.id).collect();
    assert_eq!(ids, [first, reply], "oldest first");
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_authors_edit_and_admins_may_also_delete(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    let (_, mut dana) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let (_, mut erin) = f.person("erin", "member", Some(ProjectRole::Member)).await;
    let id = new_comment();
    dana.ack(comment(id, f.issue, None, "Draft")).await;
    let edit = |body: &str| Op::EditComment {
        id,
        body_md: body.into(),
    };
    let archive = |archived| Op::ArchiveComment { id, archived };

    assert_eq!(
        f.owner.reject(edit("Mine now")).await,
        RejectCode::Forbidden
    );
    assert_eq!(erin.reject(archive(true)).await, RejectCode::Forbidden);
    f.owner.ack(archive(true)).await;
    let seen = erin
        .changes_until(|c| matches!(&c.row, Row::Comment(row) if row.id == id && row.archived))
        .await;
    assert_eq!(
        comment_row(&seen, id).unwrap().body_md,
        "",
        "no body once deleted"
    );
    assert_eq!(dana.reject(edit("Again")).await, RejectCode::NotFound);

    assert_eq!(
        dana.reject(archive(false)).await,
        RejectCode::Forbidden,
        "an admin deleted it"
    );
    f.owner.ack(archive(false)).await;
    dana.ack(edit("Final")).await;
    let seen = erin
        .changes_until(
            |c| matches!(&c.row, Row::Comment(row) if row.id == id && row.body_md == "Final"),
        )
        .await;
    let row = comment_row(&seen, id).unwrap();
    assert!(row.edited && !row.archived);
}

#[sqlx::test(migrations = "../../migrations")]
async fn reactions_toggle_once_per_person_and_stream(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    let (dana, mut dana_client) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let id = new_comment();
    f.owner.ack(comment(id, f.issue, None, "Released")).await;
    let react = |on| Op::React {
        comment: id,
        reaction: Reaction::Party,
        on,
    };
    dana_client.ack(react(true)).await;
    dana_client.ack(react(true)).await;
    let seen = f
        .owner
        .changes_until(|c| matches!(&c.row, Row::Reaction(r) if r.user == dana))
        .await;
    assert!(
        seen.iter()
            .any(|c| matches!(&c.row, Row::Reaction(r) if r.on && r.reaction == Reaction::Party))
    );
    let thread = history(&mut f.owner, f.issue).await;
    assert_eq!(thread.reactions.len(), 1);
    assert_eq!(
        (thread.reactions[0].user, thread.reactions[0].comment),
        (dana, id)
    );

    dana_client.ack(react(false)).await;
    f.owner
        .changes_until(|c| matches!(&c.row, Row::Reaction(r) if !r.on))
        .await;
    assert_eq!(history(&mut f.owner, f.issue).await.reactions, []);
}

#[sqlx::test(migrations = "../../migrations")]
async fn mentions_notify_each_member_who_can_see_the_issue_once(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Private).await;
    let (carol, _) = f.person("carol", "member", Some(ProjectRole::Member)).await;
    let (bob, _) = f.person("bob", "member", None).await;
    let id = new_comment();
    f.owner
        .ack(comment(
            id,
            f.issue,
            None,
            "@carol @Bob @ada @carol @nobody dana@carol.dev",
        ))
        .await;
    assert_eq!(f.notified(carol).await, 1);
    assert_eq!(f.notified(bob).await, 0, "cannot see the private project");
    assert_eq!(f.notified(f.ada).await, 0, "never the author");

    f.owner.ack(join(f.project, bob, ProjectRole::Viewer)).await;
    f.owner
        .ack(Op::EditComment {
            id,
            body_md: "@carol and now @bob".into(),
        })
        .await;
    assert_eq!(
        f.notified(bob).await,
        1,
        "an edit notifies the newly mentioned"
    );
    assert_eq!(f.notified(carol).await, 1, "once per comment");
}

#[sqlx::test(migrations = "../../migrations")]
async fn edits_leave_one_activity_row_per_changed_field(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    let title = |title: &str| IssuePatch {
        title: Some(title.into()),
        ..IssuePatch::default()
    };
    f.owner
        .ack(Op::UpdateIssue {
            id: f.issue,
            patch: IssuePatch {
                priority: Some(Priority::Urgent),
                assignee: Some(Assignee::Nobody),
                ..title("Login fails")
            },
        })
        .await;
    f.owner
        .ack(Op::UpdateIssue {
            id: f.issue,
            patch: title("Login fails"),
        })
        .await;
    let doing = state_in(&f.states, StatusCategory::InProgress);
    f.owner
        .ack(Op::MoveIssue {
            id: f.issue,
            state: doing.id,
            sort_key: SortKey::spread(1).unwrap().remove(0),
        })
        .await;
    let todo = state_in(&f.states, StatusCategory::Todo);
    let done = history(&mut f.owner, f.issue).await;
    let fields: Vec<ActivityField> = done.activity.iter().map(|a| a.field).collect();
    assert_eq!(
        fields,
        [
            ActivityField::Created,
            ActivityField::Title,
            ActivityField::Priority,
            ActivityField::State
        ]
    );
    assert!(done.activity.iter().all(|a| a.actor == Some(f.ada)));
    let values = |row: &ActivityRow| (row.old.clone(), row.new.clone());
    assert_eq!(
        values(&done.activity[1]),
        (Some("Login".into()), Some("Login fails".into()))
    );
    assert_eq!(
        values(&done.activity[3]),
        (Some(todo.id.to_string()), Some(doing.id.to_string()))
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn history_stays_out_of_snapshots_and_away_from_outsiders(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Private).await;
    let id = new_comment();
    f.owner.ack(comment(id, f.issue, None, "Secret plan")).await;
    let (_, mut outsider) = f.person("bob", "member", None).await;
    let outside = history(&mut outsider, f.issue).await;
    assert!(outside.comments.is_empty() && outside.activity.is_empty());

    let token = session(&f.pool, f.ada).await;
    let mut again = Client::connect(&f.server, f.workspace, &token).await;
    let caught = again.hello(0).await;
    assert!(caught.snapshot);
    assert!(
        !caught
            .rows
            .iter()
            .any(|row| matches!(row, Row::Comment(_) | Row::Reaction(_))),
        "history loads on open, not with the snapshot"
    );
    assert_eq!(history(&mut again, f.issue).await.comments.len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn people_in_the_project_comment_and_nobody_else(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Private).await;
    let (_, mut outsider) = f.person("bob", "member", None).await;
    let (_, mut viewer) = f.person("vic", "member", Some(ProjectRole::Viewer)).await;
    let (_, mut guest) = f.person("gus", "guest", Some(ProjectRole::Viewer)).await;
    assert_eq!(
        outsider
            .reject(comment(new_comment(), f.issue, None, "Hi"))
            .await,
        RejectCode::NotFound,
        "a private project they cannot see"
    );
    viewer
        .ack(comment(new_comment(), f.issue, None, "Seen"))
        .await;
    guest
        .ack(comment(new_comment(), f.issue, None, "Thanks"))
        .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn members_outside_a_public_project_neither_read_nor_comment(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    f.owner
        .ack(comment(new_comment(), f.issue, None, "Open"))
        .await;
    let (_, mut outsider) = f.person("bob", "member", None).await;
    let read = history(&mut outsider, f.issue).await;
    assert_eq!(read.comments.len(), 0);
    assert_eq!(
        outsider
            .reject(comment(new_comment(), f.issue, None, "Me too"))
            .await,
        RejectCode::NotFound
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn bodies_parents_and_deleted_comments_are_checked(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    let long = "x".repeat(domain::COMMENT_MAX + 1);
    assert_eq!(
        f.owner
            .reject(comment(new_comment(), f.issue, None, &long))
            .await,
        RejectCode::Invalid,
        "over the length limit"
    );
    let first = new_comment();
    f.owner.ack(comment(first, f.issue, None, &long[1..])).await;

    let (_, other) = new_ids();
    let todo = state_in(&f.states, StatusCategory::Todo);
    f.owner
        .ack(issue_op(other, f.project, todo.id, "Other"))
        .await;
    assert_eq!(
        f.owner
            .reject(comment(new_comment(), other, Some(first), "Elsewhere"))
            .await,
        RejectCode::Invalid,
        "a reply on another issue"
    );

    let react = |on| Op::React {
        comment: first,
        reaction: Reaction::Heart,
        on,
    };
    f.owner.ack(react(true)).await;
    f.owner
        .ack(Op::ArchiveComment {
            id: first,
            archived: true,
        })
        .await;
    assert_eq!(f.owner.reject(react(true)).await, RejectCode::NotFound);
    f.owner.ack(react(false)).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn assignee_type_and_archive_changes_are_activity_too(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    let (dana, _) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let patch = |patch: IssuePatch| Op::UpdateIssue { id: f.issue, patch };
    f.owner
        .ack(patch(IssuePatch {
            assignee: Some(Assignee::User(dana)),
            issue_type: Some(domain::IssueType::Bug),
            ..IssuePatch::default()
        }))
        .await;
    f.owner
        .ack(patch(IssuePatch {
            archived: Some(true),
            ..IssuePatch::default()
        }))
        .await;
    let done = history(&mut f.owner, f.issue).await;
    let changes: Vec<(ActivityField, Option<String>, Option<String>)> = done
        .activity
        .iter()
        .map(|a| (a.field, a.old.clone(), a.new.clone()))
        .collect();
    assert_eq!(
        changes,
        [
            (ActivityField::Created, None, None),
            (ActivityField::Type, Some("task".into()), Some("bug".into())),
            (ActivityField::Assignee, None, Some(dana.to_string())),
            (
                ActivityField::Archived,
                Some("false".into()),
                Some("true".into())
            ),
        ]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_database_refusal_is_a_rejection_not_a_dropped_socket(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    // Any refusal Postgres raises itself, beyond the mapped constraints, stands in here.
    sqlx::raw_sql(
        "CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN \
         IF NEW.body_md = 'Refused' THEN RAISE EXCEPTION 'refused'; END IF; RETURN NEW; END $$; \
         CREATE TRIGGER refuse BEFORE INSERT ON comments FOR EACH ROW EXECUTE FUNCTION refuse();",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    let code = f
        .owner
        .reject(comment(new_comment(), f.issue, None, "Refused"))
        .await;
    assert_eq!(code, RejectCode::Invalid);
    // The same socket keeps working: the client is not left retrying it forever.
    let next = new_comment();
    f.owner.ack(comment(next, f.issue, None, "Fine")).await;
}

/// 1,200 comments, several to the same instant, read page by page to the first one.
#[sqlx::test(migrations = "../../migrations")]
async fn a_long_thread_reads_back_to_its_first_comment(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Private).await;
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(f.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO comments (id, workspace_id, project_id, issue_id, author_id, body_md, \
                               created_at) \
         SELECT gen_random_uuid(), $1, $2, $3, $4, 'Comment ' || n, \
                now() - make_interval(secs => (1200 - n) / 7) \
         FROM generate_series(1, 1200) AS n",
    )
    .bind(f.workspace.as_uuid())
    .bind(f.project.as_uuid())
    .bind(f.issue.as_uuid())
    .bind(f.ada.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let newest = page(&mut f.owner, f.issue, None).await;
    assert_eq!(newest.comments.len(), 500);
    assert!(!newest.cut, "only older comments are missing");
    assert!(!newest.complete && !newest.activity.is_empty());
    let mut read: Vec<CommentRow> = newest.comments;
    let mut older = newest.older;
    let mut sizes = Vec::new();
    while let Some(before) = older {
        assert_eq!(before, read[0].id);
        let next = page(&mut f.owner, f.issue, Some(before)).await;
        assert_eq!(next.activity, Vec::new(), "the first page had it");
        assert_eq!(next.complete, next.older.is_none());
        sizes.push(next.comments.len());
        older = next.older;
        read.splice(0..0, next.comments);
    }
    assert_eq!(sizes, [500, 200]);
    assert!(read.is_sorted_by_key(|c| c.created_ms), "oldest first");
    let mut bodies: Vec<&str> = read.iter().map(|c| c.body_md.as_str()).collect();
    bodies.sort_unstable();
    bodies.dedup();
    assert_eq!(bodies.len(), 1200, "no gap and no double");

    // Nothing for people who cannot see the task, or for a comment of another one.
    let (_, mut guest) = f.person("gus", "guest", None).await;
    let hidden = page(&mut guest, f.issue, Some(read[600].id)).await;
    assert!(hidden.comments.is_empty() && hidden.complete);
    let stray = page(&mut f.owner, f.issue, Some(new_comment())).await;
    assert!(stray.comments.is_empty() && stray.complete);
}

async fn logged(f: &Fixture, words: &str) -> i64 {
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(f.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query_scalar(
        "SELECT count(*) FROM change_log WHERE position(convert_to($1, 'UTF8') IN payload) > 0",
    )
    .bind(words)
    .fetch_one(&mut *tx)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_was_taken_back_is_not_sent_to_whoever_was_away(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    let (_, mut dana) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let (slip, gone) = (new_comment(), new_comment());
    dana.ack(comment(slip, f.issue, None, "password-hunter2"))
        .await;
    dana.ack(comment(gone, f.issue, None, "password-hunter3"))
        .await;
    assert_eq!(logged(&f, "password-hunter").await, 2);
    dana.ack(Op::EditComment {
        id: slip,
        body_md: "Never mind".into(),
    })
    .await;
    dana.ack(Op::ArchiveComment {
        id: gone,
        archived: true,
    })
    .await;
    assert_eq!(logged(&f, "password-hunter").await, 0);
    assert_eq!(logged(&f, "Never mind").await, 1);
    f.owner
        .ack(Op::UpdateIssue {
            id: f.issue,
            patch: IssuePatch {
                title: Some("Secret-title".into()),
                ..IssuePatch::default()
            },
        })
        .await;
    f.owner
        .ack(Op::UpdateIssue {
            id: f.issue,
            patch: IssuePatch {
                archived: Some(true),
                ..IssuePatch::default()
            },
        })
        .await;
    f.owner.ack(Op::PurgeIssue { id: f.issue }).await;
    assert_eq!(logged(&f, "Never mind").await, 0);
    assert_eq!(logged(&f, "Secret-title").await, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_who_deleted_a_comment_or_an_admin_brings_it_back(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    let (_, mut dana) = f.person("dana", "member", Some(ProjectRole::Member)).await;
    let id = new_comment();
    dana.ack(comment(id, f.issue, None, "Rude")).await;
    let archive = |archived| Op::ArchiveComment { id, archived };
    dana.ack(archive(true)).await;
    dana.ack(archive(false)).await;
    f.owner.ack(archive(true)).await;
    assert_eq!(dana.reject(archive(false)).await, RejectCode::Forbidden);
    f.owner.ack(archive(false)).await;
}
