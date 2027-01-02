//! Pictures of people and workspaces: who may set them, what is kept, who sees them.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use std::io::Cursor;

use common::{Client, Server, member, session, start};
use domain::{ChannelId, ChannelKind, MessageId, PictureId, WORKSPACE_LOOKS, WorkspaceId};
use image::{ImageFormat, Rgba, RgbaImage};
use protocol::{Me, MyWorkspace, NewWorkspace, Op, RejectCode, Row};
use reqwest::{Method, StatusCode};
use sqlx::PgPool;
use uuid::Uuid;

fn png(wide: u32, high: u32) -> Vec<u8> {
    let picture = RgbaImage::from_pixel(wide, high, Rgba([200, 40, 40, 255]));
    let mut file = Cursor::new(Vec::new());
    picture.write_to(&mut file, ImageFormat::Png).unwrap();
    file.into_inner()
}

struct Call<'a>(&'a Server, &'a str);

impl Call<'_> {
    async fn send(&self, method: Method, path: &str, body: Vec<u8>) -> reqwest::Response {
        let Self(server, token) = self;
        let url = format!("{}{path}", server.http);
        let request = reqwest::Client::new().request(method, url);
        request.bearer_auth(token).body(body).send().await.unwrap()
    }

    async fn status(&self, method: Method, path: &str, body: Vec<u8>) -> StatusCode {
        self.send(method, path, body).await.status()
    }
}

async fn kept(pool: &PgPool) -> i64 {
    let count = sqlx::query_scalar("SELECT count(*) FROM pictures");
    count.fetch_one(pool).await.unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_person_s_picture_is_seen_by_everyone_and_the_old_one_goes(pool: PgPool) {
    let (workspace, owner) = server::bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let mia = member(&pool, workspace, "mia", "member").await;
    let (mine, theirs) = (session(&pool, mia).await, session(&pool, owner).await);
    let mut watcher = Client::connect(&server, workspace, &theirs).await;
    watcher.hello(0).await;

    let call = Call(&server, &mine);
    let sent = call.send(Method::PUT, "/me/picture", png(512, 300)).await;
    assert_eq!(sent.status(), StatusCode::OK);
    let id: PictureId = sent.json().await.unwrap();
    let there = |c: &protocol::Change| matches!(&c.row, Row::Member(m) if m.user == mia && m.picture == Some(id));
    watcher.changes_until(there).await;

    let path = format!("/pictures/{id}");
    let got = Call(&server, &theirs)
        .send(Method::GET, &path, vec![])
        .await;
    assert_eq!(got.headers()["content-type"], "image/webp");
    let shown = image::load_from_memory(&got.bytes().await.unwrap()).unwrap();
    assert_eq!((shown.width(), shown.height()), (256, 256));
    let nobody = Call(&server, "nobody");
    let refused = nobody.status(Method::GET, &path, vec![]).await;
    assert_eq!(refused, StatusCode::UNAUTHORIZED);

    for bad in [
        b"<svg onload=alert(1)>".to_vec(),
        png(4000, 10),
        b"GIF89a".to_vec(),
    ] {
        let status = call.status(Method::PUT, "/me/picture", bad).await;
        assert!(status.is_client_error(), "{status}");
    }
    let huge = vec![0; 3 * 1024 * 1024];
    // Refused before it was read to its end: the answer or the closed connection comes first.
    let sent = reqwest::Client::new()
        .put(format!("{}/me/picture", server.http))
        .bearer_auth(&mine)
        .body(huge)
        .send()
        .await;
    if let Ok(answer) = sent {
        assert_eq!(answer.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }
    assert_eq!(kept(&pool).await, 1);

    let again = call.status(Method::PUT, "/me/picture", png(64, 64)).await;
    assert_eq!(again, StatusCode::OK);
    assert_eq!(kept(&pool).await, 1, "only the new one");
    let gone = call.status(Method::GET, &path, vec![]).await;
    assert_eq!(gone, StatusCode::NOT_FOUND);
    let off = call.status(Method::DELETE, "/me/picture", vec![]).await;
    assert_eq!(off, StatusCode::NO_CONTENT);
    assert_eq!(kept(&pool).await, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_runs_a_workspace_dresses_it(pool: PgPool) {
    let (workspace, owner) = server::bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let mia = member(&pool, workspace, "mia", "member").await;
    let (theirs, mine) = (session(&pool, mia).await, session(&pool, owner).await);
    let picture = format!("/workspaces/{workspace}/picture");
    let look = |look: u8| format!("/workspaces/{workspace}/look/{look}");

    let member = Call(&server, &theirs);
    let refused = member.status(Method::PUT, &picture, png(64, 64)).await;
    assert_eq!(refused, StatusCode::FORBIDDEN);
    let refused = member.status(Method::PUT, &look(1), vec![]).await;
    assert_eq!(refused, StatusCode::FORBIDDEN);
    assert_eq!(kept(&pool).await, 0);

    let mut watcher = Client::connect(&server, workspace, &theirs).await;
    watcher.hello(0).await;
    let call = Call(&server, &mine);
    let done = call.status(Method::PUT, &picture, png(64, 64)).await;
    assert_eq!(done, StatusCode::NO_CONTENT);
    let there = |c: &protocol::Change| matches!(&c.row, Row::Workspace(w) if w.picture.is_some());
    watcher.changes_until(there).await;

    let done = call.status(Method::PUT, &look(41), vec![]).await;
    assert_eq!(done, StatusCode::NO_CONTENT);
    let shape = |c: &protocol::Change| matches!(&c.row, Row::Workspace(w) if w.look == Some(41) && w.picture.is_none());
    watcher.changes_until(shape).await;
    assert_eq!(kept(&pool).await, 0);
    let wrong = call
        .status(Method::PUT, &look(WORKSPACE_LOOKS), vec![])
        .await;
    assert!(wrong.is_client_error());

    let new = NewWorkspace {
        name: "Lab".into(),
        look: Some(7),
    };
    let url = format!("{}/workspaces", server.http);
    let made = reqwest::Client::new()
        .post(url)
        .bearer_auth(&mine)
        .json(&new);
    let made: MyWorkspace = made.send().await.unwrap().json().await.unwrap();
    assert_eq!(made.look, Some(7));
    let me = call.send(Method::GET, "/auth/me", vec![]).await;
    let me: Me = me.json().await.unwrap();
    let of = |id: WorkspaceId| me.workspaces.iter().find(|w| w.id == id).unwrap().look;
    assert_eq!((of(workspace), of(made.id)), (Some(41), Some(7)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_workspace_s_own_emoji_are_added_used_and_removed(pool: PgPool) {
    let (workspace, owner) = server::bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let mia = member(&pool, workspace, "mia", "member").await;
    let gus = member(&pool, workspace, "gus", "guest").await;
    let (owners, guests) = (session(&pool, owner).await, session(&pool, gus).await);
    let mut ada = Client::connect(&server, workspace, &owners).await;
    ada.hello(0).await;
    let mut mias = Client::connect(&server, workspace, &session(&pool, mia).await).await;
    mias.hello(0).await;

    let call = Call(&server, &owners);
    let path = |name: &str| format!("/workspaces/{workspace}/emoji/{name}");
    let status = call
        .status(Method::PUT, &path("party_cat"), png(300, 100))
        .await;
    assert!(status.is_success(), "{status}");
    let names = |change: &protocol::Change| match &change.row {
        Row::Workspace(row) => {
            let names = row.emoji.iter().map(|emoji| emoji.name.clone());
            Some(names.collect::<Vec<_>>())
        }
        _ => None,
    };
    let has = |change: &protocol::Change| names(change) == Some(vec!["party_cat".to_owned()]);
    let changes = mias.changes_until(has).await;
    let row = changes.iter().find_map(|change| match &change.row {
        Row::Workspace(row) => row.emoji.first().cloned(),
        _ => None,
    });
    let picture = format!("/pictures/{}", row.unwrap().picture);
    let got = call.send(Method::GET, &picture, vec![]).await;
    let shown = image::load_from_memory(&got.bytes().await.unwrap()).unwrap();
    assert_eq!((shown.width(), shown.height()), (128, 128));
    let shown = shown.into_rgba8();
    assert_eq!(
        shown.get_pixel(64, 4)[3],
        0,
        "it is not cut, but stands in a square"
    );
    assert_eq!(shown.get_pixel(64, 64)[3], 255);

    for name in ["Party", "a", "no-dash", "x".repeat(33).as_str()] {
        let status = call.status(Method::PUT, &path(name), png(64, 64)).await;
        assert!(status.is_client_error(), "{name}: {status}");
    }
    let guest = Call(&server, &guests);
    let status = guest.status(Method::PUT, &path("mine"), png(64, 64)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let status = guest
        .status(Method::DELETE, &path("party_cat"), vec![])
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let channel = ChannelId::from_uuid(Uuid::now_v7());
    ada.ack(Op::CreateChannel {
        id: channel,
        kind: ChannelKind::Public,
        name: "general".into(),
        topic: String::new(),
        members: Vec::new(),
        voice: false,
    })
    .await;
    let id = MessageId::from_uuid(Uuid::now_v7());
    ada.ack(Op::PostMessage {
        id,
        channel,
        thread: None,
        text: "Hello :party_cat:".into(),
        mentions: Vec::new(),
        files: Vec::new(),
        card: None,
        share: None,
        reply_to: None,
        quiet: false,
        shout: None,
    })
    .await;
    let react = |emoji: &str| Op::ReactToMessage {
        id,
        emoji: emoji.into(),
        on: true,
    };
    ada.ack(react(":party_cat:")).await;
    assert_eq!(ada.reject(react(":nobody:")).await, RejectCode::NotFound);

    // Another picture under the same name takes the place of the first.
    let before = kept(&pool).await;
    call.status(Method::PUT, &path("party_cat"), png(64, 64))
        .await;
    assert_eq!(kept(&pool).await, before);
    let status = call
        .status(Method::DELETE, &path("party_cat"), vec![])
        .await;
    assert!(status.is_success(), "{status}");
    mias.changes_until(|change| names(change) == Some(Vec::new()))
        .await;
    assert_eq!(kept(&pool).await, before - 1);
    assert_eq!(ada.reject(react(":party_cat:")).await, RejectCode::NotFound);
}
