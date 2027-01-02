//! What Settings asks for outside sync, against a real server.
#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use client::{Auth, AuthError};
use common::{session, start};
use domain::{ImportFormat, ProjectId, WorkspaceRole};
use protocol::{AuditKind, AuditQuery, InviteLinkChange};
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrations = "../../migrations")]
async fn settings_calls_reach_the_server_and_read_its_answers(pool: PgPool) {
    let (workspace, owner) = server::bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
        .await
        .unwrap();
    let auth = Auth::new(&format!("http://{}", start(pool.clone()).await)).unwrap();
    let (token, _) = session(&pool, owner).await;
    let (other, _) = session(&pool, owner).await;

    let off = auth.invite_link(&token, workspace).await.unwrap();
    assert_eq!(
        (off.url, off.domain.as_deref()),
        (None, Some("acme.studio"))
    );
    let change = InviteLinkChange::On;
    let on = auth.change_invite_link(&token, workspace, change).await;
    assert!(on.unwrap().url.unwrap().contains("/join/"));

    let csv = auth
        .export_audit(&token, workspace, &AuditQuery::default())
        .await
        .unwrap();
    assert!(csv.contains("Turned on the invite link"), "{csv}");
    let query = AuditQuery {
        kind: Some(AuditKind::Private),
        q: Some("audit & log".into()),
        ..AuditQuery::default()
    };
    let page = auth.audit(&token, workspace, &query).await.unwrap();
    assert!(page.entries.is_empty(), "the text is escaped");
    let mut query = AuditQuery {
        q: Some("the".into()),
        ..AuditQuery::default()
    };
    let page = auth.audit(&token, workspace, &query).await.unwrap();
    assert_eq!((page.entries.len(), page.more), (2, false));
    assert_eq!(page.entries[0].kind, AuditKind::Private);
    query.before = Some(page.entries[0].id);
    let next = auth.audit(&token, workspace, &query).await.unwrap();
    assert_eq!(next.entries, page.entries[1..]);
    let query = AuditQuery {
        q: Some("the".into()),
        upto: Some(page.entries[0].id),
        skip: Some(1),
        limit: Some(1),
        ..AuditQuery::default()
    };
    let second = auth.audit(&token, workspace, &query).await.unwrap();
    assert_eq!(
        (second.entries, second.more),
        (page.entries[1..].to_vec(), false)
    );

    let mine = auth.sessions(&token).await.unwrap();
    let away = mine.iter().find(|row| !row.current).unwrap();
    auth.end_session(&token, away.id).await.unwrap();
    assert_eq!(auth.sessions(&token).await.unwrap().len(), 1);
    let ended = auth.sessions(&other).await;
    assert!(matches!(ended, Err(AuthError::Server(401))), "{ended:?}");

    let made = auth
        .create_workspace(&token, "Second", Some(3))
        .await
        .unwrap();
    assert_eq!(
        (made.name.as_str(), made.role),
        ("Second", WorkspaceRole::Owner)
    );
    let me = auth.me(&token).await.unwrap();
    assert_eq!(me.workspaces.len(), 2);
    assert!(me.workspaces.contains(&made));
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_api_token_is_shown_once_works_and_ends_when_revoked(pool: PgPool) {
    let (workspace, owner) = server::bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
        .await
        .unwrap();
    let base = format!("http://{}", start(pool.clone()).await);
    let auth = Auth::new(&base).unwrap();
    let (token, _) = session(&pool, owner).await;
    assert_eq!(auth.api_tokens(&token, workspace).await.unwrap(), []);

    let made = auth.create_api_token(&token, workspace, " Deploys ").await;
    let made = made.unwrap();
    assert_eq!(made.name, "Deploys");
    assert!(!format!("{made:?}").contains(made.token.expose()));
    let nameless = auth.create_api_token(&token, workspace, " ").await;
    assert!(matches!(nameless, Err(AuthError::Server(400))));

    let issues = format!("{base}/api/v1/workspaces/{workspace}/issues");
    let http = reqwest::Client::new();
    let call = async || {
        let request = http.get(&issues).bearer_auth(made.token.expose());
        request.send().await.unwrap().status().as_u16()
    };
    assert_eq!(call().await, 200);
    let listed = auth.api_tokens(&token, workspace).await.unwrap();
    assert_eq!((listed.len(), listed[0].id), (1, made.id));
    assert!(listed[0].last_used_ms.is_some() && !listed[0].revoked);

    auth.revoke_api_token(&token, made.id).await.unwrap();
    assert_eq!(call().await, 401);
    assert!(auth.api_tokens(&token, workspace).await.unwrap()[0].revoked);
    let again = auth.revoke_api_token(&token, made.id).await;
    assert!(matches!(again, Err(AuthError::Server(404))));
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_import_says_what_it_made_and_what_was_there(pool: PgPool) {
    let (workspace, owner) = server::bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let auth = Auth::new(&format!("http://{address}")).unwrap();
    let (token, _) = session(&pool, owner).await;
    let project = ProjectId::from_uuid(Uuid::now_v7());
    let op = protocol::Op::CreateProject {
        id: project,
        key: "WEB".into(),
        name: "Website".into(),
        color: "#6366F1".into(),
        visibility: domain::Visibility::Public,
        states: Vec::new(),
    };
    let mutation = protocol::Mutation {
        id: Uuid::now_v7(),
        op,
    };
    server::apply(&pool, workspace, owner, None, mutation)
        .await
        .unwrap();
    let csv = "title,status\nOne,Done\nTwo,Open\n";
    for expected in [(2, 0), (0, 2)] {
        let export = (ImportFormat::Csv, csv.to_owned());
        let done = auth.import_tasks(&token, workspace, project, export).await;
        let done = done.unwrap();
        assert_eq!((done.made, done.kept), expected);
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn people_and_a_persons_page_are_read_over_http(pool: PgPool) {
    let (workspace, owner) = server::bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
        .await
        .unwrap();
    let auth = Auth::new(&format!("http://{}", start(pool.clone()).await)).unwrap();
    let (token, _) = session(&pool, owner).await;
    let people = auth.people(&token, workspace, 4).await.unwrap();
    assert_eq!((people.people.len(), people.quiet), (0, vec![owner]));
    let page = auth.person(&token, workspace, owner, 8).await.unwrap();
    assert_eq!((page.work.user, page.work.weeks.len()), (owner, 8));
    let csv = auth.export_people(&token, workspace, 4).await.unwrap();
    assert!(csv.starts_with("name,"), "{csv}");
    assert!(auth.people(&token, workspace, 5).await.is_err());
}
