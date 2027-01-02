#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use common::{
    Client, issue_op, member, new_ids, project_op, session, start, state_in, with_project,
};
use domain::{
    IssueId, MembershipStatus, ProjectId, ProjectRole, StatusCategory, UserId, Visibility,
    WorkspaceRole,
};
use protocol::{Assignee, IssuePatch, MemberRow, Op, RejectCode, Row};
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

fn new_user() -> UserId {
    UserId::from_uuid(Uuid::now_v7())
}

fn invite(user: UserId, email: &str, role: WorkspaceRole) -> Op {
    Op::InviteMember {
        user,
        email: email.into(),
        name: "Dana".into(),
        role,
    }
}

fn set_role(project: ProjectId, user: UserId, role: Option<ProjectRole>) -> Op {
    Op::SetProjectRole {
        project,
        user,
        role,
    }
}

fn member_in(rows: &[Row], user: UserId) -> Option<&MemberRow> {
    rows.iter().find_map(|row| match row {
        Row::Member(m) if m.user == user => Some(m),
        _ => None,
    })
}

fn has_issue(rows: &[Row], id: IssueId) -> bool {
    rows.iter()
        .any(|row| matches!(row, Row::Issue(i) if i.id == id))
}

async fn admin_snapshot(
    server: &common::Server,
    pool: &PgPool,
    workspace: domain::WorkspaceId,
    user: UserId,
) -> Vec<Row> {
    let mut client = Client::connect(server, workspace, &session(pool, user).await).await;
    client.hello(0).await.rows
}

/// Indexes of the clients in `roles_follow_the_rules`.
const OWNER: usize = 0;
const ALAN: usize = 1;
const BOB: usize = 2;

#[sqlx::test(migrations = "../../migrations")]
async fn roles_follow_the_rules(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let admin = member(&pool, workspace, "alan", "admin").await;
    let plain = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let mut owner = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    let mut alan = Client::connect(&server, workspace, &session(&pool, admin).await).await;
    let mut bob = Client::connect(&server, workspace, &session(&pool, plain).await).await;
    for client in [&mut owner, &mut alan, &mut bob] {
        client.hello(0).await;
    }
    let forbidden = [
        (
            BOB,
            invite(new_user(), "x@example.com", WorkspaceRole::Member),
        ),
        (
            ALAN,
            Op::SetMemberRole {
                user: ada,
                role: WorkspaceRole::Member,
            },
        ),
        (
            ALAN,
            invite(new_user(), "y@example.com", WorkspaceRole::Owner),
        ),
        (
            OWNER,
            Op::SetMemberRole {
                user: ada,
                role: WorkspaceRole::Admin,
            },
        ),
        (
            OWNER,
            Op::ArchiveMember {
                user: ada,
                archived: true,
                reason: String::new(),
            },
        ),
    ];
    let mut clients = [owner, alan, bob];
    for (who, op) in forbidden {
        assert_eq!(
            clients[who].reject(op.clone()).await,
            RejectCode::Forbidden,
            "{op:?}"
        );
    }
    let [mut owner, mut alan, _] = clients;
    alan.ack(Op::SetMemberRole {
        user: plain,
        role: WorkspaceRole::Guest,
    })
    .await;
    owner
        .ack(Op::SetMemberRole {
            user: admin,
            role: WorkspaceRole::Owner,
        })
        .await;
    assert_eq!(
        owner
            .reject(Op::SetMemberRole {
                user: new_user(),
                role: WorkspaceRole::Member,
            })
            .await,
        RejectCode::NotFound
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn project_roles_are_set_by_leads_and_guests_never_lead(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let guest = member(&pool, workspace, "gus", "guest").await;
    let plain = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let (mut owner, project, _) = with_project(&server, &pool, workspace, ada).await;
    let mut bob = Client::connect(&server, workspace, &session(&pool, plain).await).await;
    bob.hello(0).await;
    assert_eq!(
        owner
            .reject(set_role(project, guest, Some(ProjectRole::Lead)))
            .await,
        RejectCode::Forbidden
    );
    assert_eq!(
        bob.reject(set_role(project, guest, Some(ProjectRole::Viewer)))
            .await,
        RejectCode::NotFound,
        "a public project he is not in"
    );
    owner
        .ack(set_role(project, plain, Some(ProjectRole::Member)))
        .await;
    assert_eq!(
        bob.reject(set_role(project, guest, Some(ProjectRole::Viewer)))
            .await,
        RejectCode::Forbidden,
        "not the lead"
    );
    owner
        .ack(set_role(project, plain, Some(ProjectRole::Lead)))
        .await;
    bob.ack(set_role(project, guest, Some(ProjectRole::Viewer)))
        .await;
    bob.ack(set_role(project, guest, None)).await;
    let seen = owner
        .changes_until(
            |c| matches!(&c.row, Row::ProjectMember(m) if m.user == guest && m.role.is_none()),
        )
        .await;
    assert!(seen.iter().any(|c| matches!(
        &c.row,
        Row::ProjectMember(m) if m.user == guest && m.role == Some(ProjectRole::Viewer)
    )));
}

#[sqlx::test(migrations = "../../migrations")]
async fn gaining_or_losing_a_project_resends_what_the_member_sees(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let guest = member(&pool, workspace, "gus", "guest").await;
    let server = start(pool.clone()).await;
    let mut owner = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    owner.hello(0).await;
    let (project, issue) = new_ids();
    owner
        .ack(project_op(project, "SEC", Visibility::Private))
        .await;
    let states = owner
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
        )
        .await;
    let todo = state_in(&states, StatusCategory::Todo).id;
    owner.ack(issue_op(issue, project, todo, "Secret")).await;

    let mut gus = Client::connect(&server, workspace, &session(&pool, guest).await).await;
    let start = gus.hello(0).await;
    assert!(!has_issue(&start.rows, issue));

    owner
        .ack(set_role(project, guest, Some(ProjectRole::Member)))
        .await;
    let resent = snapshot_after_change(&mut gus).await;
    assert!(
        has_issue(&resent, issue),
        "the issue made before they joined"
    );

    owner.ack(set_role(project, guest, None)).await;
    let resent = snapshot_after_change(&mut gus).await;
    assert!(!has_issue(&resent, issue), "gone from the guest's copy");
}

/// The next snapshot pushed to `client` without a Hello.
async fn snapshot_after_change(client: &mut Client) -> Vec<Row> {
    let mut rows = Vec::new();
    loop {
        if let protocol::ServerMessage::Snapshot {
            rows: part, last, ..
        } = client.recv().await
        {
            rows.extend(part);
            if last {
                return rows;
            }
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_archived_member_loses_access_but_keeps_history(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let bob = member(&pool, workspace, "bob", "member").await;
    let server = start(pool.clone()).await;
    let (mut owner, project, states) = with_project(&server, &pool, workspace, ada).await;
    let todo = state_in(&states, StatusCategory::Todo).id;
    let issue = IssueId::from_uuid(Uuid::now_v7());
    owner.ack(issue_op(issue, project, todo, "Fix")).await;
    owner
        .ack(set_role(project, bob, Some(ProjectRole::Member)))
        .await;
    owner
        .ack(Op::UpdateIssue {
            id: issue,
            patch: IssuePatch {
                assignee: Some(Assignee::User(bob)),
                ..IssuePatch::default()
            },
        })
        .await;
    let mut bob_client = Client::connect(&server, workspace, &session(&pool, bob).await).await;
    bob_client.hello(0).await;
    owner
        .ack(Op::ArchiveMember {
            user: bob,
            archived: true,
            reason: String::new(),
        })
        .await;
    assert_eq!(bob_client.close_code().await, Some(1008));
    let rows = admin_snapshot(&server, &pool, workspace, ada).await;
    assert_eq!(
        member_in(&rows, bob).map(|m| m.status),
        Some(MembershipStatus::Archived)
    );
    assert!(
        rows.iter()
            .any(|row| matches!(row, Row::Issue(i) if i.id == issue && i.assignee == Some(bob)))
    );
    owner
        .ack(Op::ArchiveMember {
            user: bob,
            archived: false,
            reason: String::new(),
        })
        .await;
    let mut back = Client::connect(&server, workspace, &session(&pool, bob).await).await;
    assert_ne!(
        back.hello(0).await.rows.len(),
        0,
        "the restored member syncs again"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn guests_see_names_and_roles_but_only_their_own_email(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let gus = member(&pool, workspace, "gus", "guest").await;
    let mut guest = Client::connect(&server, workspace, &session(&pool, gus).await).await;
    let rows = guest.hello(0).await.rows;
    let owner = member_in(&rows, ada).unwrap();
    assert_eq!((owner.name.as_str(), owner.email.as_str()), ("ada", ""));
    assert_eq!(member_in(&rows, gus).unwrap().email, "gus@example.com");
}
