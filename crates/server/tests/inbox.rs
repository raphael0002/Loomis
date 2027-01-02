#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use common::{
    Client, Server, issue_op, member, new_ids, project_op, scoped_exec, session, start, state_in,
};
use domain::{
    CommentId, IssueId, NotificationId, ProjectId, ProjectRole, StatusCategory, UserId, Visibility,
    WorkspaceId,
};
use protocol::{
    Assignee, Change, ClientMessage, IssuePatch, NotificationKind, NotificationRow, Op, RejectCode,
    Row, ServerMessage,
};
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

/// A workspace with an owner (`ada`) and one issue in a project of `visibility`.
struct Fixture {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    ada: UserId,
    owner: Client,
    project: ProjectId,
    issue: IssueId,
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
    }
}

impl Fixture {
    /// A member, in the project as `role` if given, with a caught-up client.
    async fn person(&mut self, name: &str, role: Option<ProjectRole>) -> (UserId, Client) {
        let user = member(&self.pool, self.workspace, name, "member").await;
        if let Some(role) = role {
            self.owner
                .ack(set_role(self.project, user, Some(role)))
                .await;
        }
        let (client, _) = self.connect(user).await;
        (user, client)
    }

    /// A new caught-up client of `user`, with the rows of its snapshot.
    async fn connect(&self, user: UserId) -> (Client, Vec<Row>) {
        let token = session(&self.pool, user).await;
        let mut client = Client::connect(&self.server, self.workspace, &token).await;
        let rows = client.hello(0).await.rows;
        (client, rows)
    }

    async fn mention(&mut self, body: &str) -> CommentId {
        let id = CommentId::from_uuid(Uuid::now_v7());
        self.owner
            .ack(Op::CreateComment {
                id,
                issue: self.issue,
                parent: None,
                body_md: body.into(),
            })
            .await;
        id
    }

    /// `user`'s only notification, deleted comment or not.
    async fn only_notification(&self, user: UserId) -> NotificationId {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        let id = sqlx::query_scalar("SELECT id FROM notifications WHERE user_id = $1")
            .bind(user.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        NotificationId::from_uuid(id)
    }

    /// A count inside this workspace, as row-level security sees it.
    async fn count(&self, sql: &'static str) -> i64 {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_scalar(sql).fetch_one(&mut *tx).await.unwrap()
    }
}

fn set_role(project: ProjectId, user: UserId, role: Option<ProjectRole>) -> Op {
    Op::SetProjectRole {
        project,
        user,
        role,
    }
}

fn notification(change: &Change) -> Option<&NotificationRow> {
    match &change.row {
        Row::Notification(row) => Some(row),
        _ => None,
    }
}

async fn next_notification(client: &mut Client) -> NotificationRow {
    let seen = client.changes_until(|c| notification(c).is_some()).await;
    seen.iter().find_map(notification).cloned().unwrap()
}

fn notifications(rows: &[Row]) -> Vec<NotificationRow> {
    rows.iter()
        .filter_map(|row| match row {
            Row::Notification(n) => Some(n.clone()),
            _ => None,
        })
        .collect()
}

/// The next presence message about `user`.
async fn presence_of(client: &mut Client, user: UserId) -> Option<IssueId> {
    loop {
        if let ServerMessage::Presence {
            user: about,
            viewing,
        } = client.recv().await
            && about == user
        {
            return viewing;
        }
    }
}

/// Everything that arrives until the socket stays quiet for a moment.
async fn drain(client: &mut Client) -> Vec<ServerMessage> {
    let mut got: Vec<ServerMessage> = client.inbox.drain(..).collect();
    while let Ok(Some(message)) =
        tokio::time::timeout(std::time::Duration::from_millis(300), client.read()).await
    {
        got.push(message);
    }
    got
}

fn about(messages: &[ServerMessage], who: UserId) -> bool {
    messages
        .iter()
        .any(|m| matches!(m, ServerMessage::Presence { user, .. } if *user == who))
}

async fn look(client: &mut Client, viewing: Option<IssueId>) {
    client
        .send(Uuid::now_v7(), ClientMessage::Presence { viewing })
        .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_mention_reaches_only_the_person_mentioned(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    let (dana, mut dana_client) = f.person("dana", Some(ProjectRole::Member)).await;
    let (_, mut erin) = f.person("erin", Some(ProjectRole::Member)).await;
    let comment = f.mention("@dana please look").await;
    let got = next_notification(&mut dana_client).await;
    assert_eq!(
        (got.user, got.kind, got.issue, got.project),
        (dana, NotificationKind::Mention, f.issue, f.project)
    );
    assert_eq!((got.comment, got.actor), (Some(comment), Some(f.ada)));
    assert!(!got.read && got.created_ms > 0);

    let marker = f.mention("no one").await;
    let seen = erin
        .changes_until(|c| matches!(&c.row, Row::Comment(row) if row.id == marker))
        .await;
    assert!(seen.iter().all(|c| notification(c).is_none()), "not erin's");
}

#[sqlx::test(migrations = "../../migrations")]
async fn assigning_someone_else_notifies_them_and_self_assigning_does_not(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    let (dana, mut dana_client) = f.person("dana", Some(ProjectRole::Member)).await;
    let issue = f.issue;
    let assign = |user| Op::UpdateIssue {
        id: issue,
        patch: IssuePatch {
            assignee: Some(Assignee::User(user)),
            ..IssuePatch::default()
        },
    };
    f.owner.ack(assign(dana)).await;
    let got = next_notification(&mut dana_client).await;
    assert_eq!(
        (got.kind, got.comment, got.actor),
        (NotificationKind::Assigned, None, Some(f.ada))
    );
    f.owner.ack(assign(dana)).await;
    f.owner.ack(assign(f.ada)).await;
    assert_eq!(
        f.count("SELECT count(*) FROM notifications WHERE kind = 'assigned'")
            .await,
        1,
        "not again for an unchanged assignee, never for yourself"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn people_mark_only_their_own_notifications(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    let (dana, mut dana_client) = f.person("dana", Some(ProjectRole::Member)).await;
    let (mut dana_laptop, _) = f.connect(dana).await;
    f.mention("@dana").await;
    let id = next_notification(&mut dana_client).await.id;
    next_notification(&mut dana_laptop).await;

    let read = |ids: Vec<NotificationId>, read| Op::ReadNotifications { ids, read };
    assert_eq!(
        f.owner.reject(read(vec![id], true)).await,
        RejectCode::NotFound,
        "someone else's"
    );
    assert_eq!(
        dana_client.reject(read(Vec::new(), true)).await,
        RejectCode::Invalid
    );
    let many = (0..=domain::READ_BATCH_MAX)
        .map(|_| NotificationId::from_uuid(Uuid::now_v7()))
        .collect();
    assert_eq!(
        dana_client.reject(read(many, true)).await,
        RejectCode::Invalid
    );

    dana_client.ack(read(vec![id], true)).await;
    let synced = next_notification(&mut dana_laptop).await;
    assert!(synced.read && synced.id == id, "her other device follows");
    dana_client.ack(read(vec![id], false)).await;
    assert!(!next_notification(&mut dana_laptop).await.read);

    let logged = f.count("SELECT count(*) FROM change_log").await;
    dana_client.ack(read(vec![id], false)).await;
    assert_eq!(
        f.count("SELECT count(*) FROM change_log").await,
        logged + 1,
        "a read that changes nothing logs one row, only to acknowledge it"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn snapshots_carry_only_your_notifications_on_projects_you_see(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Private).await;
    let (dana, _) = f.person("dana", Some(ProjectRole::Member)).await;
    let (erin, _) = f.person("erin", Some(ProjectRole::Member)).await;
    f.mention("@dana and @erin").await;

    let shown = notifications(&f.connect(dana).await.1);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].user, dana);

    f.owner.ack(set_role(f.project, dana, None)).await;
    assert_eq!(
        notifications(&f.connect(dana).await.1),
        [],
        "the project is private and she left it"
    );
    assert_eq!(notifications(&f.connect(erin).await.1).len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_projects_notifications_you_no_longer_see_leave_room_for_the_rest(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Private).await;
    let (dana, _) = f.person("dana", None).await;
    let (open, issue) = new_ids();
    f.owner
        .ack(project_op(open, "OPN", Visibility::Public))
        .await;
    f.owner
        .ack(set_role(open, dana, Some(ProjectRole::Member)))
        .await;
    let states = f
        .owner
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
        )
        .await;
    let todo = state_in(&states, StatusCategory::Todo);
    f.owner.ack(issue_op(issue, open, todo.id, "Seen")).await;
    let notify = "INSERT INTO notifications (id, workspace_id, user_id, kind, issue_id, created_at) \
                  SELECT gen_random_uuid(), $1, $2, 'mention', i.id, \
                      now() - CASE WHEN i.id = $3 THEN interval '1 day' ELSE interval '0' END \
                  FROM issues i, generate_series(1, 500) g WHERE i.id <> $3 OR g = 1";
    let binds = [f.workspace.as_uuid(), dana.as_uuid(), issue.as_uuid()];
    scoped_exec(&f.pool, f.workspace, notify, &binds).await;

    let shown = notifications(&f.connect(dana).await.1);
    assert_eq!(
        shown.iter().map(|n| n.issue).collect::<Vec<_>>(),
        [issue],
        "500 newer ones of a private project do not crowd it out"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn presence_is_relayed_masked_and_never_stored(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Private).await;
    let (dana, mut dana_client) = f.person("dana", Some(ProjectRole::Member)).await;
    let (_, mut bob) = f.person("bob", None).await;
    let logged = f.count("SELECT count(*) FROM change_log").await;

    look(&mut f.owner, Some(f.issue)).await;
    assert_eq!(presence_of(&mut dana_client, f.ada).await, Some(f.issue));
    let (mut late, _) = f.connect(dana).await;
    assert_eq!(
        presence_of(&mut late, f.ada).await,
        Some(f.issue),
        "told on catching up"
    );

    look(&mut f.owner, None).await;
    assert_eq!(presence_of(&mut dana_client, f.ada).await, None);
    assert!(
        !about(&drain(&mut bob).await, f.ada),
        "bob cannot see the private project, so not even that ada moved"
    );
    look(&mut dana_client, Some(f.issue)).await;
    assert_eq!(presence_of(&mut f.owner, dana).await, Some(f.issue));
    drop(dana_client);
    assert_eq!(
        presence_of(&mut f.owner, dana).await,
        None,
        "leaving closes it"
    );
    assert_eq!(
        f.count("SELECT count(*) FROM change_log").await,
        logged,
        "presence writes nothing"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn closing_an_issue_on_one_device_keeps_the_other_devices_view(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    let (_, mut dana) = f.person("dana", Some(ProjectRole::Member)).await;
    let (mut laptop, _) = f.connect(f.ada).await;
    look(&mut f.owner, Some(f.issue)).await;
    assert_eq!(presence_of(&mut dana, f.ada).await, Some(f.issue));
    look(&mut laptop, Some(f.issue)).await;
    // Its reply comes after the look is handled: one connection handles messages in order.
    laptop
        .reject(Op::ReadNotifications {
            ids: vec![NotificationId::from_uuid(Uuid::now_v7())],
            read: true,
        })
        .await;
    look(&mut f.owner, None).await;
    assert!(
        !about(&drain(&mut dana).await, f.ada),
        "no flicker while the laptop still has it open"
    );
    drop(laptop);
    assert_eq!(
        presence_of(&mut dana, f.ada).await,
        None,
        "gone once no device has it open"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_mention_goes_with_its_deleted_comment_and_comes_back_with_it(pool: PgPool) {
    let mut f = fixture(pool, Visibility::Public).await;
    let (dana, mut client) = f.person("dana", Some(ProjectRole::Member)).await;
    let comment = f.mention("@dana have a look").await;
    let mentions =
        |c: &Change| matches!(&c.row, Row::Notification(n) if n.comment == Some(comment));
    client.changes_until(mentions).await;
    let archive = |archived| Op::ArchiveComment {
        id: comment,
        archived,
    };

    f.owner.ack(archive(true)).await;
    client
        .changes_until(|c| matches!(&c.row, Row::Comment(row) if row.archived))
        .await;
    assert_eq!(notifications(&f.connect(dana).await.1), []);
    // Marked read before the news arrived: that must not bring it back.
    let id = f.only_notification(dana).await;
    let read = Op::ReadNotifications {
        ids: vec![id],
        read: true,
    };
    assert_eq!(client.reject(read).await, RejectCode::NotFound);

    f.owner.ack(archive(false)).await;
    client.changes_until(mentions).await;
    let shown = notifications(&f.connect(dana).await.1);
    assert_eq!(shown.len(), 1, "back in a fresh copy too");
}
