//! Voice channels over the real server, with a stand-in for `LiveKit`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "integration tests"
)]

#[path = "voice/calls.rs"]
mod calls;
mod common;
#[path = "voice/show.rs"]
mod show;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::post,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use common::{Client, Server, member, scoped_exec, session, start_with};
use domain::{
    ChannelId, ChannelKind, Level, Permission, RoleId, RoleKind, UserId, VOICE_MAX, WorkspaceId,
    Writers,
};
use hmac::{Hmac, KeyInit, Mac};
use protocol::{
    CallAction, CallNow, ClientMessage, InCall, JoinVoice, ModerateCall, Op, RejectCode, Row,
    ServerMessage, VoicePass,
};
use serde_json::{Value, json};
use server::{LiveKit, bootstrap};
use sha2::Sha256;
use sqlx::PgPool;
use tokio::{net::TcpListener, task::AbortHandle};
use uuid::Uuid;

const KEY: &str = "loomis";
const SECRET: &str = "a secret of at least thirty-two characters";
/// Instead of the 30 seconds between two looks.
const LOOK: Duration = Duration::from_millis(400);
const SOON: Duration = Duration::from_secs(8);

/// Who is in each room, with whether they may speak and hear.
type Seats = Vec<(String, bool, bool)>;

#[derive(Default)]
struct Stage {
    rooms: Mutex<HashMap<String, Seats>>,
    /// What each person may send, in `LiveKit`'s words; sending goes by this alone.
    sources: Mutex<HashMap<String, Vec<String>>>,
    down: Mutex<bool>,
    /// Nobody is taken out: a crowd nobody of the workspace is in stays for a test.
    crowded: Mutex<bool>,
}

/// What a pass says, once its signature and time hold.
fn claims(pass: &str) -> Value {
    let (signed, signature) = pass.rsplit_once('.').unwrap();
    let mac = <Hmac<Sha256> as KeyInit>::new_from_slice(SECRET.as_bytes()).unwrap();
    let signature = URL_SAFE_NO_PAD.decode(signature).unwrap();
    mac.chain_update(signed).verify_slice(&signature).unwrap();
    let payload = signed.split_once('.').unwrap().1;
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap();
    assert_eq!(claims["iss"], KEY);
    claims
}

async fn room_service(
    State(stage): State<Arc<Stage>>,
    Path(method): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if *stage.down.lock().unwrap() {
        return (StatusCode::BAD_GATEWAY, Json(json!("no such page")));
    }
    let pass = headers["authorization"].to_str().unwrap();
    let grant = claims(pass.strip_prefix("Bearer ").unwrap())["video"].clone();
    let mut rooms = stage.rooms.lock().unwrap();
    if method == "ListRooms" {
        assert_eq!(grant["roomList"], true);
        let names: Vec<Value> = rooms.keys().map(|name| json!({ "name": name })).collect();
        return (StatusCode::OK, Json(json!({ "rooms": names })));
    }
    assert_eq!(grant["roomAdmin"], true);
    assert_eq!(grant["room"], body["room"]);
    let Some(people) = rooms.get_mut(body["room"].as_str().unwrap()) else {
        let missing = json!({ "code": "not_found", "msg": "room does not exist" });
        return (StatusCode::NOT_FOUND, Json(missing));
    };
    match method.as_str() {
        "ListParticipants" => {
            let people: Vec<Value> = people
                .iter()
                .map(|(who, speaks, hears)| {
                    let sources = stage.sources.lock().unwrap().get(who).cloned();
                    let voice = || (*speaks).then(|| "MICROPHONE".to_owned());
                    let sources = sources.unwrap_or_else(|| voice().into_iter().collect());
                    let can = json!({
                        "can_publish": speaks, "can_subscribe": hears,
                        "can_publish_sources": sources,
                    });
                    json!({ "identity": who, "permission": can })
                })
                .collect();
            (StatusCode::OK, Json(json!({ "participants": people })))
        }
        "RemoveParticipant" if *stage.crowded.lock().unwrap() => (StatusCode::OK, Json(json!({}))),
        "RemoveParticipant" => {
            people.retain(|(who, ..)| body["identity"] != who.as_str());
            (StatusCode::OK, Json(json!({})))
        }
        "UpdateParticipant" => {
            let can = &body["permission"];
            assert_eq!(can["canPublishData"], false);
            let sources: Vec<String> =
                serde_json::from_value(can["canPublishSources"].clone()).unwrap();
            assert_eq!(
                can["canPublish"],
                !sources.is_empty(),
                "none would mean all"
            );
            let who = body["identity"].as_str().unwrap().to_owned();
            stage.sources.lock().unwrap().insert(who, sources);
            for person in people.iter_mut() {
                if body["identity"] == person.0.as_str() {
                    person.1 = can["canPublish"] == true;
                    person.2 = can["canSubscribe"] == true;
                }
            }
            (StatusCode::OK, Json(json!({})))
        }
        other => panic!("{other}"),
    }
}

impl Stage {
    async fn open() -> (Arc<Self>, String) {
        let stage = Arc::new(Self::default());
        let app = Router::new()
            .route("/twirp/livekit.RoomService/{method}", post(room_service))
            .with_state(Arc::clone(&stage));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        (stage, address)
    }

    /// Lets the holder of a pass in, as `LiveKit` does: a second device ends the first.
    fn enter(&self, pass: &VoicePass) {
        let claims = claims(pass.pass.expose());
        let grant = &claims["video"];
        assert_eq!(grant["roomJoin"], true);
        let who = claims["sub"].as_str().unwrap().to_owned();
        let room = grant["room"].as_str().unwrap().to_owned();
        let mut rooms = self.rooms.lock().unwrap();
        let people = rooms.entry(room).or_default();
        people.retain(|(other, ..)| *other != who);
        let can = |what: &str| grant[what] == true;
        let sources = grant["canPublishSources"].as_array().unwrap().iter();
        let sources = sources.map(|source| source.as_str().unwrap().to_uppercase());
        let sources = sources.collect();
        self.sources.lock().unwrap().insert(who.clone(), sources);
        people.push((who, can("canPublish"), can("canSubscribe")));
    }

    fn holds(&self, user: UserId) -> bool {
        let rooms = self.rooms.lock().unwrap();
        let mut people = rooms.values().flatten();
        people.any(|(who, ..)| *who == user.to_string())
    }

    /// Whether `user` may speak and hear in the call they are in.
    fn rights(&self, user: UserId) -> Option<(bool, bool)> {
        let rooms = self.rooms.lock().unwrap();
        let mut people = rooms.values().flatten();
        let found = people.find(|(who, ..)| *who == user.to_string());
        found.map(|&(_, speaks, hears)| (speaks, hears))
    }

    async fn without_if(&self, user: UserId, gone: bool) {
        if gone {
            self.without(user).await;
        }
    }

    /// Waits until `user` is there with these rights, and says how long that took.
    async fn with(&self, user: UserId, rights: (bool, bool)) -> Duration {
        let start = Instant::now();
        while self.rights(user) != Some(rights) {
            let now = self.rights(user);
            assert!(start.elapsed() < SOON, "still {now:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        start.elapsed()
    }

    /// Someone leaves the call by themselves; the last one ends it.
    fn leave(&self, user: UserId) {
        let mut rooms = self.rooms.lock().unwrap();
        for people in rooms.values_mut() {
            people.retain(|(who, ..)| *who != user.to_string());
        }
    }

    /// Waits until `user` is in no call, and says how long that took.
    async fn without(&self, user: UserId) -> Duration {
        let start = Instant::now();
        while self.holds(user) {
            assert!(start.elapsed() < SOON, "still in the call");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        start.elapsed()
    }
}

struct Fixture {
    pool: PgPool,
    stage: Arc<Stage>,
    api: String,
    server: Server,
    running: AbortHandle,
    workspace: WorkspaceId,
    ada: UserId,
    adas: String,
    /// The built-in role of members.
    member: RoleId,
    /// Ada, who owns the workspace.
    owner: Client,
}

fn livekit(api: &str) -> LiveKit {
    LiveKit::new("wss://voice.example", api, KEY.into(), SECRET.into())
        .unwrap()
        .looking_every(LOOK)
}

async fn fixture(pool: PgPool) -> Fixture {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (stage, api) = Stage::open().await;
    let (server, running) = start_with(pool.clone(), Some(livekit(&api))).await;
    let adas = session(&pool, ada).await;
    let mut owner = Client::connect(&server, workspace, &adas).await;
    let rows = owner.hello(0).await.rows;
    let member = rows.iter().find_map(|row| match row {
        Row::Role(role) if role.kind == RoleKind::Member => Some(role.id),
        _ => None,
    });
    Fixture {
        pool,
        stage,
        api,
        server,
        running,
        workspace,
        ada,
        adas,
        member: member.unwrap(),
        owner,
    }
}

impl Fixture {
    async fn person(&self, name: &str, role: &str) -> (UserId, String, Client) {
        let user = member(&self.pool, self.workspace, name, role).await;
        let token = session(&self.pool, user).await;
        let client = self.connect(&token).await;
        (user, token, client)
    }

    async fn connect(&self, token: &str) -> Client {
        let mut client = Client::connect(&self.server, self.workspace, token).await;
        client.hello(0).await;
        client
    }

    async fn channel(&mut self, kind: ChannelKind, voice: bool, members: &[UserId]) -> ChannelId {
        let id = ChannelId::from_uuid(Uuid::now_v7());
        self.owner.ack(create(id, kind, voice, members)).await;
        id
    }

    async fn ask(
        &self,
        token: &str,
        workspace: WorkspaceId,
        channel: ChannelId,
    ) -> Result<VoicePass, u16> {
        let request = reqwest::Client::new()
            .post(format!("{}/voice/join", self.server.http))
            .bearer_auth(token)
            .json(&JoinVoice { workspace, channel });
        let answer = request.send().await.unwrap();
        match answer.status().as_u16() {
            200 => Ok(answer.json().await.unwrap()),
            refused => Err(refused),
        }
    }

    async fn join(&self, token: &str, channel: ChannelId) -> Result<VoicePass, u16> {
        self.ask(token, self.workspace, channel).await
    }

    /// Joins as an app does: a pass, the call, then telling Loomis.
    async fn enter(&self, token: &str, client: &mut Client, channel: ChannelId) -> VoicePass {
        let pass = self.join(token, channel).await.unwrap();
        self.stage.enter(&pass);
        talk(client, Some(channel)).await;
        pass
    }
}

fn create(id: ChannelId, kind: ChannelKind, voice: bool, members: &[UserId]) -> Op {
    Op::CreateChannel {
        id,
        kind,
        name: format!("room-{}", id.as_uuid().simple()),
        topic: String::new(),
        members: members.to_vec(),
        voice,
    }
}

async fn talk(client: &mut Client, channel: Option<ChannelId>) {
    client
        .send(Uuid::now_v7(), ClientMessage::Voice { channel })
        .await;
}

/// The next news about who is in a call.
async fn heard(client: &mut Client) -> (UserId, Option<ChannelId>) {
    loop {
        while let Some(message) = client.live.pop_front() {
            if let ServerMessage::Voice { user, channel } = message {
                return (user, channel);
            }
        }
        client.pump().await;
    }
}

/// Whether nothing about calls comes for a while.
async fn hears_nothing(client: &mut Client) -> bool {
    let until = Instant::now() + Duration::from_millis(400);
    while Instant::now() < until {
        client.quiet(Duration::from_millis(100)).await;
        client.inbox.clear();
    }
    let voice = |m: &ServerMessage| matches!(m, ServerMessage::Voice { .. });
    !client.live.iter().any(voice)
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_gets_a_pass_and_who_may_speak(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, devs, _d) = f.person("dev", "member").await;
    let (gus, guests, _g) = f.person("gus", "guest").await;
    let public = f.channel(ChannelKind::Public, true, &[]).await;
    let private = f.channel(ChannelKind::Private, true, &[]).await;
    let client = f.channel(ChannelKind::Client, true, &[gus]).await;
    let text = f.channel(ChannelKind::Public, false, &[]).await;

    let pass = f.join(&devs, public).await.unwrap();
    assert_eq!(pass.url, "wss://voice.example");
    let said = claims(pass.pass.expose());
    assert_eq!(said["sub"], dev.to_string());
    assert_eq!(
        said["video"]["room"],
        format!("{}.{public}", f.workspace),
        "a channel's id is unique only in its workspace"
    );
    assert_eq!(said["video"]["canPublish"], true);
    assert!(f.join(&guests, client).await.is_ok());

    assert_eq!(f.join(&devs, private).await.unwrap_err(), 404);
    assert_eq!(f.join(&guests, public).await.unwrap_err(), 404);
    assert_eq!(f.join(&devs, text).await.unwrap_err(), 404);
    assert_eq!(f.join("nobody", public).await.unwrap_err(), 401);
    let nowhere = ChannelId::from_uuid(Uuid::now_v7());
    assert_eq!(f.join(&devs, nowhere).await.unwrap_err(), 404);

    // Another workspace's channel, asked for from either side.
    let (other, eve) = bootstrap(&f.pool, "eve@example.com", "other", "Other")
        .await
        .unwrap();
    let eves = session(&f.pool, eve).await;
    assert_eq!(f.ask(&eves, other, public).await.unwrap_err(), 404);
    assert_eq!(f.ask(&eves, f.workspace, public).await.unwrap_err(), 404);

    // A role without the right to write in public channels listens there.
    mute(&mut f, dev).await;
    let said = claims(f.join(&devs, public).await.unwrap().pass.expose());
    assert_eq!(said["video"]["canPublish"], false);
    assert_eq!(said["video"]["canPublishSources"], json!([]));

    let archive = Op::UpdateChannel {
        id: public,
        name: None,
        topic: None,
        archived: Some(true),
    };
    f.owner.ack(archive).await;
    assert_eq!(f.join(&devs, public).await.unwrap_err(), 404, "archived");
    let gone = "UPDATE memberships SET status = 'archived' WHERE user_id = $1";
    scoped_exec(&f.pool, f.workspace, gone, &[gus.as_uuid()]).await;
    assert_eq!(f.join(&guests, client).await.unwrap_err(), 404);
}

/// Gives `user` a role of its own that may not write in public channels.
async fn mute(f: &mut Fixture, user: UserId) {
    let role = RoleId::from_uuid(Uuid::now_v7());
    let rights = RoleKind::Member.rights();
    let save = Op::SaveRole {
        known: None,
        id: role,
        copy_of: Some(f.member),
        name: "Listener".into(),
        description: String::new(),
        rights: rights.with(Permission::PostPublicly, Level::No),
    };
    f.owner.ack(save).await;
    f.owner.ack(Op::AssignRole { user, role }).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_full_channel_and_a_silent_livekit_say_so(pool: PgPool) {
    let mut f = fixture(pool).await;
    *f.stage.crowded.lock().unwrap() = true;
    let (dev, devs, _d) = f.person("dev", "member").await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let name = format!("{}.{room}", f.workspace);
    let crowd = |n: usize| {
        (0..n)
            .map(|_| (Uuid::now_v7().to_string(), true, true))
            .collect()
    };
    let fill = |people: Seats| {
        f.stage.rooms.lock().unwrap().insert(name.clone(), people);
    };
    fill(crowd(VOICE_MAX));
    assert_eq!(f.join(&devs, room).await.unwrap_err(), 409);
    let mut with_me: Vec<_> = crowd(VOICE_MAX - 1);
    with_me.push((dev.to_string(), true, true));
    fill(with_me);
    assert!(f.join(&devs, room).await.is_ok(), "from another device");
    *f.stage.down.lock().unwrap() = true;
    assert_eq!(f.join(&devs, room).await.unwrap_err(), 503);
    let metrics = reqwest::get(format!("{}/metrics", f.server.http)).await;
    let metrics = metrics.unwrap().text().await.unwrap();
    assert!(metrics.contains("loomis_voice_people 0\n"), "{metrics}");
    assert!(
        metrics.contains("loomis_voice_failed_joins_total 2\n"),
        "{metrics}"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_those_who_read_a_channel_hear_who_is_in_it(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let (_, _, mut bobs) = f.person("bob", "member").await;
    let (_, _, mut guest) = f.person("gus", "guest").await;
    assert!(
        dev_app.live.contains(&ServerMessage::VoiceOffered) || {
            dev_app.quiet(Duration::from_millis(300)).await;
            dev_app.live.contains(&ServerMessage::VoiceOffered)
        }
    );
    let private = f.channel(ChannelKind::Private, true, &[dev]).await;
    let text = f.channel(ChannelKind::Public, false, &[]).await;

    f.enter(&devs, &mut dev_app, private).await;
    assert_eq!(heard(&mut f.owner).await, (dev, Some(private)));
    assert_eq!(heard(&mut dev_app).await, (dev, Some(private)), "itself");
    assert!(hears_nothing(&mut bobs).await);
    assert!(hears_nothing(&mut guest).await);

    // Someone who comes later is told, and someone who may not read it is not.
    let mut later = f.connect(&f.adas).await;
    assert_eq!(heard(&mut later).await, (dev, Some(private)));
    let (_, _, mut cleo) = f.person("cleo", "member").await;
    assert!(hears_nothing(&mut cleo).await);

    // Claiming to be where one may not be, or in a text channel, is nothing.
    talk(&mut bobs, Some(private)).await;
    assert!(hears_nothing(&mut f.owner).await);
    talk(&mut bobs, Some(text)).await;
    assert!(hears_nothing(&mut f.owner).await);

    talk(&mut dev_app, None).await;
    assert_eq!(heard(&mut f.owner).await, (dev, None));
    talk(&mut dev_app, Some(private)).await;
    assert_eq!(heard(&mut f.owner).await, (dev, Some(private)));
    drop(dev_app);
    assert_eq!(heard(&mut f.owner).await, (dev, None), "the app is gone");
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_devices_are_one_person(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, devs, mut first) = f.person("dev", "member").await;
    let mut second = f.connect(&devs).await;
    let one = f.channel(ChannelKind::Public, true, &[]).await;
    let two = f.channel(ChannelKind::Public, true, &[]).await;
    f.enter(&devs, &mut first, one).await;
    assert_eq!(heard(&mut f.owner).await, (dev, Some(one)));
    f.enter(&devs, &mut second, one).await;
    // Answered in order, so the server knows of the second device now.
    let read = Op::ReadChannel {
        channel: one,
        up_to: 0,
    };
    second.mutate(read).await;
    // The first device's call ended; the person is still there.
    talk(&mut first, None).await;
    drop(first);
    assert!(hears_nothing(&mut f.owner).await);
    let mut third = f.connect(&devs).await;
    f.enter(&devs, &mut third, two).await;
    assert_eq!(heard(&mut f.owner).await, (dev, Some(two)));
    let start = Instant::now();
    let left = format!("{}.{one}", f.workspace);
    while !f.stage.rooms.lock().unwrap()[&left].is_empty() {
        assert!(start.elapsed() < LOOK, "in two calls at once");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(f.stage.holds(dev), "the newer call goes on");
    // The device that was put out connects again and has not noticed yet.
    talk(&mut second, Some(one)).await;
    assert!(hears_nothing(&mut f.owner).await);
    assert!(f.stage.holds(dev), "the newer call still goes on");
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_loses_access_leaves_the_call_and_stays_out(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let private = f.channel(ChannelKind::Private, true, &[dev]).await;
    let old = f.enter(&devs, &mut dev_app, private).await;
    assert_eq!(heard(&mut f.owner).await, (dev, Some(private)));
    let member_of = |on| Op::SetChannelMember {
        channel: private,
        user: dev,
        on,
    };
    f.owner.ack(member_of(false)).await;
    assert_eq!(heard(&mut f.owner).await, (dev, None));
    f.stage.without(dev).await;
    f.stage.enter(&old);
    assert!(f.stage.without(dev).await < LOOK * 2, "on sight");
    assert_eq!(f.join(&devs, private).await.unwrap_err(), 404);

    // Back in the channel, they join as before and stay.
    f.owner.ack(member_of(true)).await;
    f.enter(&devs, &mut dev_app, private).await;
    assert_eq!(heard(&mut f.owner).await, (dev, Some(private)));
    tokio::time::sleep(LOOK * 4).await;
    assert!(f.stage.holds(dev));

    let archive = Op::UpdateChannel {
        id: private,
        name: None,
        topic: None,
        archived: Some(true),
    };
    f.owner.ack(archive).await;
    assert_eq!(heard(&mut f.owner).await, (dev, None), "archived channel");
    f.stage.without(dev).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_signs_out_or_is_archived_leaves_the_call(pool: PgPool) {
    let mut f = fixture(pool).await;
    let public = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let old = f.enter(&devs, &mut dev_app, public).await;
    assert_eq!(heard(&mut f.owner).await, (dev, Some(public)));
    let sign_out = reqwest::Client::new()
        .post(format!("{}/auth/sign-out", f.server.http))
        .bearer_auth(&devs);
    assert_eq!(sign_out.send().await.unwrap().status(), 204);
    assert_eq!(heard(&mut f.owner).await, (dev, None));
    f.stage.without(dev).await;
    f.stage.enter(&old);
    assert!(f.stage.without(dev).await < LOOK * 2, "on sight");
    // Signed in again, they are welcome at once.
    let again = session(&f.pool, dev).await;
    let mut dev_app = f.connect(&again).await;
    f.enter(&again, &mut dev_app, public).await;
    assert_eq!(heard(&mut f.owner).await, (dev, Some(public)));
    tokio::time::sleep(LOOK * 4).await;
    assert!(f.stage.holds(dev));

    let archive = Op::ArchiveMember {
        user: dev,
        archived: true,
        reason: String::new(),
    };
    f.owner.ack(archive).await;
    assert_eq!(heard(&mut f.owner).await, (dev, None));
    f.stage.without(dev).await;
    f.stage.enter(&old);
    f.stage.without(dev).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_call_without_loomis_ends_and_a_lost_connection_may_return(pool: PgPool) {
    let mut f = fixture(pool).await;
    let public = f.channel(ChannelKind::Public, true, &[]).await;
    // Slower than elsewhere: a busy computer has time to connect again before the third look.
    let look = LOOK * 3;
    f.running.abort();
    let slower = livekit(&f.api).looking_every(look);
    (f.server, f.running) = start_with(f.pool.clone(), Some(slower)).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    f.enter(&devs, &mut dev_app, public).await;
    drop(dev_app);
    tokio::time::sleep(look).await;
    assert!(f.stage.holds(dev), "a short gap is nothing");
    let mut dev_app = f.connect(&devs).await;
    talk(&mut dev_app, Some(public)).await;
    tokio::time::sleep(look * 4).await;
    assert!(f.stage.holds(dev));
    drop(dev_app);
    let took = f.stage.without(dev).await;
    assert!(took > look * 3 / 2, "waited for: {took:?}");
    assert!(
        took < look * 19 / 6 + Duration::from_millis(300),
        "{took:?}"
    );
}

/// Asking for passes does not buy time in a call Loomis is not told of.
#[sqlx::test(migrations = "../../migrations")]
async fn who_only_asks_for_passes_is_taken_out_too(pool: PgPool) {
    let mut f = fixture(pool).await;
    let public = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, _d) = f.person("dev", "member").await;
    f.stage.enter(&f.join(&devs, public).await.unwrap());
    let start = Instant::now();
    while f.stage.holds(dev) {
        assert!(start.elapsed() < LOOK * 5, "unseen in the call");
        f.join(&devs, public).await.unwrap();
        tokio::time::sleep(LOOK / 4).await;
    }
}

/// Who may no longer speak may not go on with a pass from before, but stays and listens.
#[sqlx::test(migrations = "../../migrations")]
async fn who_loses_the_right_to_speak_goes_on_listening(pool: PgPool) {
    let mut f = fixture(pool).await;
    let public = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let old = f.enter(&devs, &mut dev_app, public).await;
    mute(&mut f, dev).await;
    f.stage.with(dev, (false, true)).await;
    f.stage.enter(&old);
    f.stage.with(dev, (false, true)).await;
    tokio::time::sleep(LOOK * 3).await;
    assert!(f.stage.holds(dev), "listening is fine");
}

#[sqlx::test(migrations = "../../migrations")]
async fn where_only_chosen_people_write_only_they_speak(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let room = f.channel(ChannelKind::Private, true, &[dev]).await;
    f.enter(&devs, &mut dev_app, room).await;
    let chosen = |people: &[UserId]| Op::SetChannelWriters {
        channel: room,
        writers: Writers::Chosen,
        people: people.to_vec(),
    };
    f.owner.ack(chosen(&[])).await;
    f.stage.with(dev, (false, true)).await;
    let speaks = |pass: VoicePass| claims(pass.pass.expose())["video"]["canPublish"] == true;
    assert!(!speaks(f.join(&devs, room).await.unwrap()));
    f.owner.ack(chosen(&[dev])).await;
    f.stage.with(dev, (true, true)).await;
    assert!(speaks(f.join(&devs, room).await.unwrap()));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_restart_leaves_the_call_and_the_list_returns(pool: PgPool) {
    let mut f = fixture(pool).await;
    let public = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    f.enter(&devs, &mut dev_app, public).await;
    f.running.abort();
    drop(dev_app);
    // As in earnest, there is time to connect again before the third look.
    let look = LOOK * 4;
    let again = livekit(&f.api).looking_every(look);
    let (server, _running) = start_with(f.pool.clone(), Some(again)).await;
    f.server = server;
    let mut owner = f.connect(&f.adas).await;
    assert!(hears_nothing(&mut owner).await);
    let mut dev_app = f.connect(&devs).await;
    talk(&mut dev_app, Some(public)).await;
    assert_eq!(heard(&mut owner).await, (dev, Some(public)));
    tokio::time::sleep(look * 3).await;
    assert!(f.stage.holds(dev), "the sound went on");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_voice_channel_streams_as_one_and_never_a_direct_one(pool: PgPool) {
    let mut f = fixture(pool).await;
    let voice = f.channel(ChannelKind::Public, true, &[]).await;
    let text = f.channel(ChannelKind::Public, false, &[]).await;
    let mut again = Client::connect(&f.server, f.workspace, &f.adas).await;
    let rows = again.hello(0).await.rows;
    let is = |id: ChannelId| {
        let mut channels = rows.iter().filter_map(|row| match row {
            Row::Channel(channel) => Some(channel),
            _ => None,
        });
        channels.find(|channel| channel.id == id).unwrap().voice
    };
    assert!(is(voice) && !is(text));
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(f.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let (dev, _, _d) = f.person("dev", "member").await;
    let direct = sqlx::query(
        "INSERT INTO channels (workspace_id, id, kind, name, creator_id, first_id, second_id, voice) \
         VALUES ($1, $2, 'direct', '', $3, LEAST($3, $4), GREATEST($3, $4), true)",
    )
    .bind(f.workspace.as_uuid())
    .bind(Uuid::now_v7())
    .bind(f.ada.as_uuid())
    .bind(dev.as_uuid())
    .execute(&mut *tx)
    .await;
    let refused = direct.unwrap_err().to_string();
    assert!(refused.contains("channels_voice_check"), "{refused}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn without_livekit_there_is_no_voice_and_the_rest_works(pool: PgPool) {
    let mut f = fixture(pool).await;
    let made_before = f.channel(ChannelKind::Public, true, &[]).await;
    f.running.abort();
    let (server, _running) = start_with(f.pool.clone(), None).await;
    f.server = server;
    f.owner = f.connect(&f.adas).await;
    let id = ChannelId::from_uuid(Uuid::now_v7());
    let make = create(id, ChannelKind::Public, true, &[]);
    assert_eq!(f.owner.reject(make).await, RejectCode::Invalid);
    let text = f.channel(ChannelKind::Public, false, &[]).await;
    assert_eq!(f.join(&f.adas, made_before).await.unwrap_err(), 503);
    talk(&mut f.owner, Some(made_before)).await;
    assert!(hears_nothing(&mut f.owner).await);
    assert!(!f.owner.live.contains(&ServerMessage::VoiceOffered));
    let post = Op::PostMessage {
        reply_to: None,
        quiet: false,
        shout: None,
        id: domain::MessageId::from_uuid(Uuid::now_v7()),
        channel: text,
        thread: None,
        text: "hello".into(),
        mentions: Vec::new(),
        files: Vec::new(),
        card: None,
        share: None,
    };
    f.owner.ack(post).await;
    let metrics = reqwest::get(format!("{}/metrics", f.server.http)).await;
    let metrics = metrics.unwrap().text().await.unwrap();
    assert!(!metrics.contains("voice"), "{metrics}");
}

impl Fixture {
    /// Does something to someone in a call; the answer's status.
    async fn act(&self, token: &str, channel: ChannelId, user: UserId, action: CallAction) -> u16 {
        let request = reqwest::Client::new()
            .post(format!("{}/voice/moderate", self.server.http))
            .bearer_auth(token)
            .json(&ModerateCall {
                workspace: self.workspace,
                channel,
                user,
                action,
            });
        request.send().await.unwrap().status().as_u16()
    }

    async fn audited(&self) -> Vec<String> {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_scalar("SELECT what FROM audit_log ORDER BY at, id")
            .fetch_all(&mut *tx)
            .await
            .unwrap()
    }
}

/// The next news about how someone is in a call.
async fn how(client: &mut Client) -> InCall {
    loop {
        while let Some(message) = client.live.pop_front() {
            if let ServerMessage::InCall(how) = message {
                return how;
            }
        }
        client.pump().await;
    }
}

/// The next news about a call as a whole.
async fn call(client: &mut Client) -> CallNow {
    loop {
        while let Some(message) = client.live.pop_front() {
            if let ServerMessage::Call(now) = message {
                return now;
            }
        }
        client.pump().await;
    }
}

async fn state(client: &mut Client, muted: bool, sound_off: bool) {
    let state = ClientMessage::CallState { muted, sound_off };
    client.send(Uuid::now_v7(), state).await;
}

/// Takes in whatever is on its way.
async fn overhear(client: &mut Client) {
    let until = tokio::time::Instant::now() + Duration::from_millis(300);
    while let Ok(Some(_)) = tokio::time::timeout_at(until, client.read()).await {}
}

/// Hears whatever is on its way, and forgets it.
async fn settle(client: &mut Client) {
    overhear(client).await;
    client.live.clear();
}

/// A changed app goes on with the pass from before, comes back with it again and again, or joins
/// anew: it never gets back what a moderator took.
#[sqlx::test(migrations = "../../migrations")]
async fn a_moderated_mute_holds_against_a_changed_app(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let old = f.enter(&devs, &mut dev_app, room).await;
    assert_eq!(f.stage.rights(dev), Some((true, true)));
    let adas = f.adas.clone();
    let mute = |on| CallAction::Mute { on };
    assert_eq!(f.act(&adas, room, dev, mute(true)).await, 204);
    assert_eq!(f.stage.rights(dev), Some((false, true)), "at once");

    // Often, for as long as a pass from before works; far sooner than the next ordinary look.
    for _ in 0..5 {
        f.stage.leave(dev);
        f.stage.enter(&old);
        assert_eq!(f.stage.rights(dev), Some((true, true)), "the old pass");
        assert!(f.stage.with(dev, (false, true)).await < LOOK);
    }
    assert!(f.stage.holds(dev), "corrected, not thrown out");

    // Leaving and joining again as an honest app does changes nothing.
    talk(&mut dev_app, None).await;
    let again = f.enter(&devs, &mut dev_app, room).await;
    let said = claims(again.pass.expose());
    assert_eq!(said["video"]["canPublish"], false);
    assert_eq!(said["video"]["canPublishSources"], json!([]));

    // Nor does saying so over the socket or lifting it oneself.
    state(&mut dev_app, false, false).await;
    assert_eq!(f.act(&devs, room, dev, mute(false)).await, 403);
    tokio::time::sleep(LOOK * 3).await;
    assert_eq!(f.stage.rights(dev), Some((false, true)));

    assert_eq!(f.act(&adas, room, dev, mute(false)).await, 204);
    assert_eq!(f.stage.rights(dev), Some((true, true)), "lifted");
    let said = claims(f.join(&devs, room).await.unwrap().pass.expose());
    assert_eq!(said["video"]["canPublish"], true);
    let audited = f.audited().await;
    let has = |what: &str| audited.iter().any(|line| line.starts_with(what));
    assert!(has("Muted dev in the call of #room-"), "{audited:?}");
    assert!(has("Gave the microphone back to dev"), "{audited:?}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn sound_turned_off_by_a_moderator_holds_too(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let old = f.enter(&devs, &mut dev_app, room).await;
    let adas = f.adas.clone();
    let off = |on| CallAction::SoundOff { on };
    assert_eq!(f.act(&adas, room, dev, off(true)).await, 204);
    assert_eq!(f.stage.rights(dev), Some((true, false)));
    f.stage.enter(&old);
    f.stage.with(dev, (true, false)).await;
    let said = claims(f.join(&devs, room).await.unwrap().pass.expose());
    assert_eq!(said["video"]["canSubscribe"], false);
    // Both at once, and one lifted leaves the other.
    let mute = CallAction::Mute { on: true };
    assert_eq!(f.act(&adas, room, dev, mute).await, 204);
    assert_eq!(f.stage.rights(dev), Some((false, false)));
    assert_eq!(f.act(&adas, room, dev, off(false)).await, 204);
    assert_eq!(f.stage.rights(dev), Some((false, true)));
}

/// It is kept while the call goes on, also over a restart of the server, and forgotten with it.
#[sqlx::test(migrations = "../../migrations")]
async fn what_was_taken_ends_with_the_call(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let (bob, bobs, mut bob_app) = f.person("bob", "member").await;
    f.enter(&devs, &mut dev_app, room).await;
    f.enter(&bobs, &mut bob_app, room).await;
    let adas = f.adas.clone();
    let mute = CallAction::Mute { on: true };
    assert_eq!(f.act(&adas, room, dev, mute).await, 204);
    let speaks = |pass: VoicePass| claims(pass.pass.expose())["video"]["canPublish"] == true;

    // Out while the call goes on.
    talk(&mut dev_app, None).await;
    f.stage.leave(dev);
    assert!(!speaks(f.join(&devs, room).await.unwrap()));

    // The server starts anew in the middle of it.
    f.running.abort();
    let (server, running) = start_with(f.pool.clone(), Some(livekit(&f.api))).await;
    (f.server, f.running) = (server, running);
    let (mut dev_app, mut bob_app) = (f.connect(&devs).await, f.connect(&bobs).await);
    talk(&mut bob_app, Some(room)).await;
    let pass = f.enter(&devs, &mut dev_app, room).await;
    assert!(!speaks(pass));
    // They came over two connections, in either order.
    let mut told = [how(&mut dev_app).await, how(&mut dev_app).await];
    told.sort_by_key(|how| how.user == dev);
    assert_eq!(told[0].user, bob);
    assert_eq!(told[1].muted_by, Some(f.ada));

    // Nobody is left: over.
    for (app, user) in [(&mut dev_app, dev), (&mut bob_app, bob)] {
        talk(app, None).await;
        app.mutate(Op::ReadChannel {
            channel: room,
            up_to: 0,
        })
        .await;
        f.stage.leave(user);
    }
    // Coming back alone gives nothing back; the next call is someone else's to start.
    assert!(!speaks(f.join(&devs, room).await.unwrap()));
    assert!(speaks(f.enter(&bobs, &mut bob_app, room).await));
    assert!(
        speaks(f.enter(&devs, &mut dev_app, room).await),
        "a new call"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_may_do_something_to_whom_in_a_call(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let (amy, amys, mut amy_app) = f.person("amy", "admin").await;
    let (lee, lees, _l) = f.person("lee", "member").await;
    let (gus, guests, mut gus_app) = f.person("gus", "guest").await;
    // Lee makes a channel of their own, and names Dev to look after it.
    let id = ChannelId::from_uuid(Uuid::now_v7());
    let mut lee_app = f.connect(&lees).await;
    let people = [dev, amy, gus, f.ada];
    lee_app
        .ack(create(id, ChannelKind::Client, true, &people))
        .await;
    let public = f.channel(ChannelKind::Public, true, &[]).await;
    // Each role against a member, in each kind of channel that has calls.
    let (tess, lead_token, _t) = f.person("tess", "member").await;
    let lead = "UPDATE memberships SET role_id = (SELECT id FROM roles WHERE kind = 'team_lead') \
                WHERE user_id = $1";
    scoped_exec(&f.pool, f.workspace, lead, &[tess.as_uuid()]).await;
    let (max, maxs, mut max_app) = f.person("max", "member").await;
    let kinds = [
        ChannelKind::Public,
        ChannelKind::Private,
        ChannelKind::Client,
    ];
    for kind in kinds {
        let mut people = vec![dev, amy, max, tess];
        people.extend((kind == ChannelKind::Client).then_some(gus));
        let place = f.channel(kind, true, &people).await;
        f.enter(&maxs, &mut max_app, place).await;
        let guest = if kind == ChannelKind::Client {
            403
        } else {
            404
        };
        let table = [
            (&lead_token, 204),
            (&amys, 204),
            (&devs, 403),
            (&guests, guest),
        ];
        for (token, answer) in table {
            for action in [
                CallAction::Mute { on: true },
                CallAction::Mute { on: false },
                CallAction::SoundOff { on: true },
                CallAction::SoundOff { on: false },
            ] {
                let got = f.act(token, place, max, action).await;
                assert_eq!(got, answer, "{action:?} in {kind:?}");
            }
        }
        for (token, answer) in table {
            let got = f.act(token, place, max, CallAction::Disconnect).await;
            assert_eq!(got, answer, "{kind:?}");
            f.stage.without_if(max, got == 204).await;
            if got == 204 {
                f.enter(&maxs, &mut max_app, place).await;
            }
        }
    }
    for (token, app) in [(&devs, &mut dev_app), (&amys, &mut amy_app)] {
        f.enter(token, app, public).await;
    }
    let mute = CallAction::Mute { on: true };
    let (adas, ada) = (f.adas.clone(), f.ada);
    // In a channel that is not theirs, members may nothing.
    assert_eq!(f.act(&devs, public, amy, mute).await, 403);
    assert_eq!(f.act(&lees, public, dev, mute).await, 403);
    assert_eq!(f.act(&devs, public, dev, mute).await, 403, "themselves");
    assert_eq!(f.act(&amys, public, dev, mute).await, 204);
    assert_eq!(f.act(&amys, public, ada, mute).await, 403, "an owner");
    assert_eq!(f.act(&adas, public, amy, mute).await, 204);
    assert_eq!(
        f.act(&guests, public, dev, mute).await,
        404,
        "unknown to a guest"
    );
    assert_eq!(f.act("nobody", public, dev, mute).await, 401);
    // Who is not in the call.
    assert_eq!(f.act(&adas, public, lee, mute).await, 404);
    assert_eq!(f.act(&adas, public, lee, CallAction::Disconnect).await, 404);
    let stranger = UserId::from_uuid(Uuid::now_v7());
    assert_eq!(f.act(&adas, public, stranger, mute).await, 404);

    for (token, app) in [(&devs, &mut dev_app), (&guests, &mut gus_app)] {
        f.enter(token, app, id).await;
    }
    assert_eq!(f.act(&guests, id, dev, mute).await, 403, "a guest");
    assert_eq!(f.act(&devs, id, gus, mute).await, 403);
    assert_eq!(f.act(&lees, id, gus, mute).await, 204, "their own channel");
    let manager = |user, on| Op::SetChannelManager {
        channel: id,
        user,
        on,
    };
    lee_app.ack(manager(dev, true)).await;
    assert_eq!(
        f.act(&devs, id, gus, CallAction::Mute { on: false }).await,
        204
    );
    f.enter(&lees, &mut lee_app, id).await;
    assert_eq!(f.act(&devs, id, lee, mute).await, 403, "not who made it");
    assert_eq!(
        f.act(&devs, id, amy, mute).await,
        403,
        "someone with more rights"
    );
    assert_eq!(
        lee_app.reject(manager(gus, true)).await,
        RejectCode::Forbidden
    );
    lee_app.ack(manager(dev, false)).await;
    assert_eq!(f.act(&devs, id, gus, mute).await, 403, "no longer");

    // A moderator who is timed out themselves moderates nothing.
    f.owner.ack(time_out(amy, 3_600_000)).await;
    assert_eq!(f.act(&amys, public, dev, mute).await, 403);
}

fn time_out(user: UserId, ms: i64) -> Op {
    Op::TimeOut {
        user,
        until_ms: Some(now_ms() + ms),
        reason: "too loud".into(),
    }
}

fn now_ms() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    i64::try_from(now.unwrap().as_millis()).unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_is_timed_out_listens_and_speaks_again_by_the_clock(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let old = f.enter(&devs, &mut dev_app, room).await;
    f.owner.ack(time_out(dev, 3_600_000)).await;
    f.stage.with(dev, (false, true)).await;
    f.stage.enter(&old);
    assert!(f.stage.with(dev, (false, true)).await < LOOK);
    let said = claims(f.join(&devs, room).await.unwrap().pass.expose());
    assert_eq!(said["video"]["canPublish"], false);
    // The end comes: nothing is sent, nobody connects again.
    let over = "UPDATE time_outs SET until = now() WHERE user_id = $1";
    scoped_exec(&f.pool, f.workspace, over, &[dev.as_uuid()]).await;
    f.stage.with(dev, (true, true)).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_is_banned_from_a_channel_is_out_of_its_call(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let old = f.enter(&devs, &mut dev_app, room).await;
    assert_eq!(heard(&mut f.owner).await, (dev, Some(room)));
    let ban = |on| Op::BanFromChannel {
        channel: room,
        user: dev,
        on,
        reason: String::new(),
    };
    f.owner.ack(ban(true)).await;
    assert_eq!(heard(&mut f.owner).await, (dev, None));
    f.stage.without(dev).await;
    for _ in 0..3 {
        f.stage.enter(&old);
        assert!(f.stage.without(dev).await < LOOK, "the old pass");
    }
    assert_eq!(f.join(&devs, room).await.unwrap_err(), 404);
    talk(&mut dev_app, Some(room)).await;
    settle(&mut f.owner).await;
    assert!(hears_nothing(&mut f.owner).await);
    f.owner.ack(ban(false)).await;
    f.enter(&devs, &mut dev_app, room).await;
    tokio::time::sleep(LOOK * 3).await;
    assert!(f.stage.holds(dev));
}

/// Out of every call when it happens, with a pass from before kept for later.
#[sqlx::test(migrations = "../../migrations")]
async fn who_loses_a_right_while_away_is_met_at_the_door(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let (tom, toms, mut tom_app) = f.person("tom", "member").await;
    let kept = f.enter(&devs, &mut dev_app, room).await;
    let toms_kept = f.enter(&toms, &mut tom_app, room).await;
    for (user, app) in [(dev, &mut dev_app), (tom, &mut tom_app)] {
        talk(app, None).await;
        overhear(app).await;
        f.stage.leave(user);
    }
    let ban = Op::BanFromChannel {
        channel: room,
        user: dev,
        on: true,
        reason: String::new(),
    };
    f.owner.ack(ban).await;
    f.owner.ack(time_out(tom, 3_600_000)).await;
    tokio::time::sleep(LOOK).await;
    f.stage.enter(&kept);
    assert!(f.stage.without(dev).await < LOOK);
    tokio::time::sleep(LOOK).await;
    f.stage.enter(&toms_kept);
    // Whether they stay and listen depends on what their app says; they do not speak.
    let start = Instant::now();
    while f.stage.rights(tom).is_some_and(|(speaks, _)| speaks) {
        assert!(start.elapsed() < LOOK);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// A lesser role alone, with nobody else losing a right.
#[sqlx::test(migrations = "../../migrations")]
async fn who_is_made_a_guest_while_away_is_met_at_the_door(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (kim, kims, mut kim_app) = f.person("kim", "member").await;
    let kept = f.enter(&kims, &mut kim_app, room).await;
    talk(&mut kim_app, None).await;
    overhear(&mut kim_app).await;
    f.stage.leave(kim);
    let role = Op::SetMemberRole {
        user: kim,
        role: domain::WorkspaceRole::Guest,
    };
    f.owner.ack(role).await;
    tokio::time::sleep(LOOK).await;
    f.stage.enter(&kept);
    assert!(f.stage.without(kim).await < LOOK);
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_is_disconnected_may_come_back(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let old = f.enter(&devs, &mut dev_app, room).await;
    let adas = f.adas.clone();
    assert_eq!(f.act(&adas, room, dev, CallAction::Disconnect).await, 204);
    f.stage.without(dev).await;
    f.stage.enter(&old);
    assert!(f.stage.without(dev).await < LOOK, "only with a new pass");
    f.enter(&devs, &mut dev_app, room).await;
    tokio::time::sleep(LOOK * 3).await;
    assert!(f.stage.holds(dev));
}

#[sqlx::test(migrations = "../../migrations")]
async fn moving_someone_asks_their_app_and_ends_the_old_call(pool: PgPool) {
    let mut f = fixture(pool).await;
    let one = f.channel(ChannelKind::Public, true, &[]).await;
    let two = f.channel(ChannelKind::Public, true, &[]).await;
    let private = f.channel(ChannelKind::Private, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let (_, _, mut other) = f.person("bob", "member").await;
    let (amy, amys, _a) = f.person("amy", "admin").await;
    let (adas, ada) = (f.adas.clone(), f.ada);
    let to = |to| CallAction::Move { to };

    f.enter(&devs, &mut dev_app, one).await;
    state(&mut dev_app, false, false).await;
    assert_eq!(how(&mut f.owner).await.user, dev);
    assert_eq!(f.act(&adas, one, dev, to(private)).await, 404, "not theirs");
    assert_eq!(f.act(&adas, one, dev, to(one)).await, 400);
    // Lee's private channel, which the moderator does not know.
    let hidden = ChannelId::from_uuid(Uuid::now_v7());
    dev_app
        .ack(create(hidden, ChannelKind::Private, true, &[]))
        .await;
    let known = f.act(&amys, one, dev, to(hidden)).await;
    let nowhere = ChannelId::from_uuid(Uuid::now_v7());
    assert_eq!(known, f.act(&amys, one, dev, to(nowhere)).await);
    assert_eq!(known, 404);
    let _ = amy;
    let few = Op::SetCallPlaces {
        channel: two,
        most: Some(2),
    };
    f.owner.ack(few).await;
    let name = format!("{}.{two}", f.workspace);
    let crowd = |n: usize| {
        (0..n)
            .map(|_| (Uuid::now_v7().to_string(), true, true))
            .collect()
    };
    *f.stage.crowded.lock().unwrap() = true;
    f.stage.rooms.lock().unwrap().insert(name.clone(), crowd(2));
    assert_eq!(f.act(&adas, one, dev, to(two)).await, 409);
    *f.stage.crowded.lock().unwrap() = false;
    f.stage.rooms.lock().unwrap().clear();
    f.enter(&devs, &mut dev_app, one).await;
    state(&mut dev_app, false, false).await;

    // Their app goes there.
    settle(&mut dev_app).await;
    assert_eq!(f.act(&adas, one, dev, to(two)).await, 204);
    let moved = loop {
        if let Some(ServerMessage::Moved { from, to, by }) = dev_app.live.pop_front() {
            break (from, to, by);
        }
        dev_app.pump().await;
    };
    assert_eq!(moved, (one, two, ada));
    f.stage.leave(dev);
    f.enter(&devs, &mut dev_app, two).await;
    state(&mut dev_app, false, false).await;
    tokio::time::sleep(LOOK * 3).await;
    assert!(f.stage.holds(dev), "in the new call");
    overhear(&mut other).await;
    let asked = |m: &ServerMessage| matches!(m, ServerMessage::Moved { .. });
    assert!(!other.live.iter().any(asked), "nobody else is asked");

    // An app that does nothing is out of the old call soon.
    assert_eq!(f.act(&adas, two, dev, to(one)).await, 204);
    f.stage.without(dev).await;

    // One that lies about having gone, too.
    f.enter(&devs, &mut dev_app, two).await;
    state(&mut dev_app, false, false).await;
    assert_eq!(f.act(&adas, two, dev, to(one)).await, 204);
    talk(&mut dev_app, Some(one)).await;
    assert!(f.stage.without(dev).await < LOOK);
}

/// An app from before calls could be moderated never says how it is in a call.
#[sqlx::test(migrations = "../../migrations")]
async fn moving_someone_with_an_older_app_disconnects_them(pool: PgPool) {
    let mut f = fixture(pool).await;
    let one = f.channel(ChannelKind::Public, true, &[]).await;
    let two = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    f.enter(&devs, &mut dev_app, one).await;
    assert_eq!(heard(&mut f.owner).await, (dev, Some(one)));
    let adas = f.adas.clone();
    let to = CallAction::Move { to: two };
    assert_eq!(f.act(&adas, one, dev, to).await, 204);
    assert!(f.stage.without(dev).await < LOOK / 3);
    assert_eq!(heard(&mut f.owner).await, (dev, None));
    settle(&mut dev_app).await;
    f.enter(&devs, &mut dev_app, one).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn how_someone_is_in_a_call_is_told_to_its_readers_only(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let (_, _, mut bobs) = f.person("bob", "member").await;
    let private = f.channel(ChannelKind::Private, true, &[dev]).await;
    let before = now_ms();
    f.enter(&devs, &mut dev_app, private).await;
    let first = how(&mut f.owner).await;
    assert_eq!((first.user, first.channel), (dev, private));
    assert!(first.since_ms >= before - 1_000 && first.since_ms <= now_ms() + 1_000);
    assert!(!first.muted && !first.sound_off && first.muted_by.is_none());
    let began = call(&mut f.owner).await;
    assert_eq!(began.channel, private);
    assert!(began.began_ms.is_some() && began.about.is_empty());

    state(&mut dev_app, true, false).await;
    assert!(how(&mut f.owner).await.muted);
    let about = |about: &str| ClientMessage::CallAbout {
        channel: private,
        about: about.into(),
    };
    dev_app.send(Uuid::now_v7(), about(" the plan ")).await;
    let now = call(&mut f.owner).await;
    assert_eq!(
        (now.about.as_str(), now.began_ms),
        ("the plan", began.began_ms)
    );

    // Too long, from someone who may not speak, or who does not know the channel: nothing.
    let too_long = "x".repeat(81);
    dev_app.send(Uuid::now_v7(), about(&too_long)).await;
    bobs.send(Uuid::now_v7(), about("hello")).await;
    let adas = f.adas.clone();
    let mute = CallAction::Mute { on: true };
    assert_eq!(f.act(&adas, private, dev, mute).await, 204);
    assert_eq!(how(&mut f.owner).await.muted_by, Some(f.ada));
    dev_app.send(Uuid::now_v7(), about("me again")).await;
    settle(&mut dev_app).await;
    let mut later = f.connect(&f.adas).await;
    let known = how(&mut later).await;
    assert_eq!(
        (known.user, known.muted, known.muted_by),
        (dev, true, Some(f.ada))
    );
    assert_eq!(call(&mut later).await.about, "the plan");

    overhear(&mut bobs).await;
    let (_, _, mut cleo) = f.person("cleo", "member").await;
    overhear(&mut cleo).await;
    for app in [&bobs, &cleo] {
        let call = |m: &ServerMessage| {
            matches!(
                m,
                ServerMessage::InCall(_) | ServerMessage::Call(_) | ServerMessage::Voice { .. }
            )
        };
        assert!(!app.live.iter().any(call), "{:?}", app.live);
    }

    // With the last one the call is over, and what it was about.
    settle(&mut f.owner).await;
    talk(&mut dev_app, None).await;
    let over = call(&mut f.owner).await;
    assert_eq!((over.began_ms, over.about.as_str()), (None, ""));
    f.enter(&devs, &mut dev_app, private).await;
    assert_eq!(call(&mut f.owner).await.about, "");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_channel_sets_how_many_its_call_holds(pool: PgPool) {
    let mut f = fixture(pool).await;
    *f.stage.crowded.lock().unwrap() = true;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let text = f.channel(ChannelKind::Public, false, &[]).await;
    let (_, devs, mut dev_app) = f.person("dev", "member").await;
    let places = |channel, most| Op::SetCallPlaces { channel, most };
    assert_eq!(
        dev_app.reject(places(room, Some(2))).await,
        RejectCode::Forbidden
    );
    for wrong in [0, 1, 26] {
        let refused = f.owner.reject(places(room, Some(wrong))).await;
        assert_eq!(refused, RejectCode::Invalid);
    }
    let refused = f.owner.reject(places(text, Some(2))).await;
    assert_eq!(refused, RejectCode::Invalid);
    f.owner.ack(places(room, Some(2))).await;
    let name = format!("{}.{room}", f.workspace);
    let crowd = |n: usize| {
        (0..n)
            .map(|_| (Uuid::now_v7().to_string(), true, true))
            .collect()
    };
    f.stage.rooms.lock().unwrap().insert(name, crowd(2));
    assert_eq!(f.join(&devs, room).await.unwrap_err(), 409);
    f.owner.ack(places(room, None)).await;
    assert!(f.join(&devs, room).await.is_ok());
}

/// Someone in a real call: a process that prints what happens to it.
struct Seat {
    child: std::process::Child,
    lines: std::sync::mpsc::Receiver<String>,
}

impl Seat {
    fn take(pass: &str) -> Self {
        let mut child = std::process::Command::new(trial("target/release/voice-trial.exe"))
            .arg("seat")
            .env("VOICE_URL", "ws://127.0.0.1:7880")
            .env("VOICE_PASS", pass)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        let (tell, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufRead::lines(std::io::BufReader::new(out)).map_while(Result::ok)
            {
                if tell.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }

    /// Everything said until a line begins with `what`, and how long that took.
    async fn until(&self, what: &str) -> (Vec<String>, Duration) {
        let start = Instant::now();
        let mut said = Vec::new();
        loop {
            while let Ok(line) = self.lines.try_recv() {
                said.push(line);
                if said.last().unwrap().starts_with(what) {
                    return (said, start.elapsed());
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(25),
                "no {what}: {said:?}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn quiet(&self) -> bool {
        !self.lines.try_iter().any(|line| line.starts_with("out"))
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

/// Ends the program also when the test fails.
struct Ends(std::process::Child);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

fn trial(file: &str) -> std::path::PathBuf {
    let folder = std::env::var_os("LOOMIS_VOICE_TRIAL").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../local/voice-trial"),
        std::path::PathBuf::from,
    );
    folder.join(file)
}

/// What the real `LiveKit` lets `user` do in `room`, and how many sounds they send; `None` when they
/// are not in it.
async fn really(secret: &str, room: &str, user: UserId) -> Option<(bool, bool, usize)> {
    let part = |value: Value| URL_SAFE_NO_PAD.encode(value.to_string());
    let now = u64::try_from(now_ms() / 1000).unwrap();
    let video = json!({ "roomAdmin": true, "room": room });
    let claims = json!({ "iss": "trial", "nbf": now - 5, "exp": now + 60, "video": video });
    let signed = format!(
        "{}.{}",
        part(json!({ "alg": "HS256", "typ": "JWT" })),
        part(claims)
    );
    let mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()).unwrap();
    let end = mac.chain_update(&signed).finalize().into_bytes();
    let answer: Value = reqwest::Client::new()
        .post("http://127.0.0.1:7880/twirp/livekit.RoomService/ListParticipants")
        .bearer_auth(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(end)))
        .json(&json!({ "room": room }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let people = answer["participants"].as_array()?;
    let person = people.iter().find(|p| p["identity"] == user.to_string())?;
    let can = |what: &str| person["permission"][what] == true;
    let sounds = person["tracks"].as_array().map_or(0, Vec::len);
    Some((can("can_publish"), can("can_subscribe"), sounds))
}

/// Waits until the real `LiveKit` says so; how long that took.
async fn until_really(
    secret: &str,
    room: &str,
    user: UserId,
    what: impl Fn(Option<(bool, bool, usize)>) -> bool,
) -> Duration {
    let start = Instant::now();
    loop {
        let now = really(secret, room, user).await;
        if what(now) {
            return start.elapsed();
        }
        assert!(start.elapsed() < Duration::from_secs(10), "still {now:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// By hand, against the real thing in `local/voice-trial`.
#[ignore = "needs the LiveKit server and the seat program of local/voice-trial"]
#[sqlx::test(migrations = "../../migrations")]
async fn the_real_livekit_does_the_same(pool: PgPool) {
    let yaml = std::fs::read_to_string(trial("server.yaml")).unwrap();
    let secret = yaml.lines().find_map(|l| l.trim().strip_prefix("trial: "));
    let secret = secret.unwrap().trim_matches('"').to_owned();
    let _real = Ends(
        std::process::Command::new(trial("dl/server/livekit-server.exe"))
            .arg("--config")
            .arg(trial("server.yaml"))
            .current_dir(trial(""))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    while reqwest::get("http://127.0.0.1:7880").await.is_err() {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let mut f = fixture(pool).await;
    f.running.abort();
    let look = Duration::from_secs(2);
    let api = "http://127.0.0.1:7880";
    let livekit = LiveKit::new("ws://127.0.0.1:7880", api, "trial".into(), secret.clone())
        .unwrap()
        .looking_every(look);
    let (server, _running) = start_with(f.pool.clone(), Some(livekit)).await;
    f.server = server;
    f.owner = f.connect(&f.adas).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;

    let adas = f.adas.clone();
    let ada_seat = Seat::take(f.join(&adas, room).await.unwrap().pass.expose());
    println!("ada: {:?}", ada_seat.until("data").await);
    talk(&mut f.owner, Some(room)).await;
    let old = f.join(&devs, room).await.unwrap();
    let seat = Seat::take(old.pass.expose());
    let said = seat.until("data").await.0;
    println!("dev: {said:?}");
    assert!(said.contains(&"speaks".into()));
    talk(&mut dev_app, Some(room)).await;
    println!("ada hears dev: {:?}", ada_seat.until("hears").await);
    tokio::time::sleep(look * 4).await;
    assert!(seat.quiet() && ada_seat.quiet(), "both stay");

    // A second device ends the first.
    let second = Seat::take(f.join(&devs, room).await.unwrap().pass.expose());
    println!("first device: {:?}", seat.until("out").await);
    second.until("data").await;

    // Muted by a moderator: at once, for a pass from before too, and they stay and listen.
    let name = format!("{}.{room}", f.workspace);
    let kept = f.join(&devs, room).await.unwrap();
    let silent = |now: Option<(bool, bool, usize)>| now == Some((false, true, 0));
    let act = CallAction::Mute { on: true };
    assert_eq!(f.act(&adas, room, dev, act).await, 204);
    let took = until_really(&secret, &name, dev, silent).await;
    println!("muted after {took:?}");
    let again = Seat::take(kept.pass.expose());
    println!("with the old pass: {:?}", again.until("data").await);
    second.until("out").await;
    let second = again;
    let took = until_really(&secret, &name, dev, silent).await;
    println!("muted again after {took:?}");
    tokio::time::sleep(look * 3).await;
    assert!(second.quiet(), "not thrown out");
    let off = CallAction::SoundOff { on: true };
    assert_eq!(f.act(&adas, room, dev, off).await, 204);
    until_really(&secret, &name, dev, |now| now == Some((false, false, 0))).await;
    for lift in [
        CallAction::Mute { on: false },
        CallAction::SoundOff { on: false },
    ] {
        assert_eq!(f.act(&adas, room, dev, lift).await, 204);
    }
    let free = |now: Option<(bool, bool, usize)>| now.is_some_and(|(s, h, _)| s && h);
    until_really(&secret, &name, dev, free).await;

    // Without the right to speak they go on listening, and join anew as a listener.
    mute(&mut f, dev).await;
    until_really(&secret, &name, dev, silent).await;
    let listener = Seat::take(f.join(&devs, room).await.unwrap().pass.expose());
    let said = listener.until("data").await.0;
    println!("listener: {said:?}");
    assert!(said.contains(&"listens".into()));

    // Archived: out at once, and out again with a pass from before.
    let archive = Op::ArchiveMember {
        user: dev,
        archived: true,
        reason: String::new(),
    };
    let last = f.join(&devs, room).await.unwrap();
    f.owner.ack(archive).await;
    println!("archived: {:?}", listener.until("out").await);
    // Taken out before they are in, so their program may not even learn of it.
    let back = Seat::take(last.pass.expose());
    let (mut looks, mut seen) = (0, 0);
    let start = Instant::now();
    while start.elapsed() < look * 4 {
        looks += 1;
        seen += usize::from(really(&secret, &name, dev).await.is_some());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let said: Vec<String> = back.lines.try_iter().collect();
    println!("back with a pass from before: there in {seen} of {looks} looks, said {said:?}");
    assert!(seen * 10 < looks);
    assert!(!said.iter().any(|line| line.starts_with("hears")));
    until_really(&secret, &name, dev, |now| now.is_none()).await;
    drop(back);

    // Someone who never tells Loomis.
    let (_, eves, _e) = f.person("eve", "member").await;
    let silent = Seat::take(f.join(&eves, room).await.unwrap().pass.expose());
    println!("silent: {:?}", silent.until("out").await);

    // A pass is good for a minute; LiveKit itself keeps the number of people.
    let sign = |claims: Value| {
        let part = |text: String| URL_SAFE_NO_PAD.encode(text);
        let head = json!({ "alg": "HS256", "typ": "JWT" }).to_string();
        let signed = format!("{}.{}", part(head), part(claims.to_string()));
        let mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes()).unwrap();
        let end = mac.chain_update(&signed).finalize().into_bytes();
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(end))
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let small = |who: &str, exp: u64| {
        sign(json!({
            "iss": "trial", "sub": who, "nbf": exp - 60, "exp": exp,
            "video": { "room": "small", "roomJoin": true },
            "roomConfig": { "maxParticipants": 1 },
        }))
    };
    let one = Seat::take(&small("one", now + 60));
    one.until("in").await;
    println!(
        "full: {:?}",
        Seat::take(&small("two", now + 60)).until("refused").await
    );
    println!(
        "late: {:?}",
        Seat::take(&small("one", now - 90)).until("refused").await
    );
}

/// By hand: the client of the last release, built from its tag, beside a call.
#[ignore = "needs LOOMIS_OLD_CLIENT, a program built from the last release"]
#[sqlx::test(migrations = "../../migrations")]
async fn the_last_release_still_syncs(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    let (bob, _, _b) = f.person("bob", "member").await;
    let voice = f.channel(ChannelKind::Public, true, &[]).await;
    let other = f.channel(ChannelKind::Public, false, &[]).await;
    f.enter(&devs, &mut dev_app, voice).await;
    let (ada, adas) = (f.ada, f.adas.clone());
    f.owner.ack(Op::OpenDirect { user: dev }).await;
    let mut round = false;
    let (workspace, http) = (f.workspace, f.server.http.clone());
    let old = tokio::task::spawn_blocking(move || {
        std::process::Command::new(std::env::var("LOOMIS_OLD_CLIENT").unwrap())
            .args(["--ignored", "--nocapture", "old_client_beside_a_call"])
            .env("OLD_SERVER", http)
            .env("OLD_WORKSPACE", workspace.to_string())
            .env("OLD_USER", ada.to_string())
            .env("OLD_TOKEN", adas)
            .env("OLD_CHANNEL", voice.to_string())
            .output()
            .unwrap()
    });
    // People come and go in the call while the old client is connected.
    while !old.is_finished() {
        talk(&mut dev_app, None).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        talk(&mut dev_app, Some(voice)).await;
        // And everything it does not know: how they are in the call, bans, time outs, managers.
        round = !round;
        state(&mut dev_app, round, false).await;
        let about = ClientMessage::CallAbout {
            channel: voice,
            about: format!("round {round}"),
        };
        dev_app.send(Uuid::now_v7(), about).await;
        let mute = CallAction::Mute { on: round };
        assert_eq!(f.act(&f.adas, voice, dev, mute).await, 204);
        let (until_ms, reason) = (round.then(|| now_ms() + 3_600_000), String::new());
        let ban = Op::BanFromChannel {
            channel: other,
            user: dev,
            on: round,
            reason: reason.clone(),
        };
        let out = Op::TimeOut {
            user: dev,
            until_ms,
            reason: reason.clone(),
        };
        let ban_all = Op::BanFromWorkspace {
            user: bob,
            on: round,
            until_ms: None,
            reason,
        };
        let places = Op::SetCallPlaces {
            channel: voice,
            most: round.then_some(5),
        };
        let wipe = Op::WipeMessages {
            user: dev,
            channel: None,
            days: round.then_some(1),
        };
        let rings_from = Op::SetRingsFrom {
            from: domain::RingsFrom::All,
        };
        for op in [ban, out, ban_all, places, wipe, rings_from] {
            f.owner.ack(op).await;
        }
        // It is rung, and that stops: a live message, a line and an Inbox entry it cannot know.
        let direct = domain::direct_channel(dev, ada);
        // Whoever is timed out calls nobody.
        let rung = f.rings(&devs, direct, &[ada], None).await;
        assert_eq!(rung.is_err(), round);
        let silent = Op::SetChannelRings {
            channel: direct,
            on: round,
        };
        f.owner.ack(silent).await;
        f.stops(&devs, direct).await.unwrap();
        f.later(660_000).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let old = old.await.unwrap();
    let said = String::from_utf8_lossy(&old.stdout);
    println!("{said}");
    assert!(
        old.status.success(),
        "{}",
        String::from_utf8_lossy(&old.stderr)
    );
    assert!(said.contains("1 passed"));
}
