//! Phone notifications over the real server, with a stand-in for Google.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "integration tests"
)]

mod common;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use aws_lc_rs::{
    encoding::{AsDer, Pkcs8V1Der},
    rsa::{KeyPair, KeySize},
    signature::{KeyPair as _, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey},
};
use axum::{
    Form, Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use common::{
    Client, Server, issue_op, member, new_ids, project_op, scoped_exec, session, state_in,
};
use domain::{
    ChannelId, ChannelKind, Choice, ChosenStatus, CommentId, Day, IssueId, MessageId, Notify,
    ProjectId, ProjectRole, Shout, StatusCategory, UserId, Visibility, WorkspaceId, direct_channel,
};
use protocol::{Assignee, ClientMessage, Here, IssuePatch, Op, Row};
use serde_json::{Value, json};
use server::{Firebase, bootstrap};
use sqlx::PgPool;
use tokio::net::TcpListener;
use uuid::Uuid;

/// Long enough for a push that is coming, retries included.
const SOON: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Seen {
    refused: bool,
    logins: usize,
    sent: Vec<Value>,
    tries: HashMap<String, usize>,
}

struct Google {
    seen: Mutex<Seen>,
    public: Vec<u8>,
}

/// Checks the login the way Google does: signed by the key's owner, for this scope, for an hour.
async fn login(
    State(google): State<Arc<Google>>,
    Form(form): Form<HashMap<String, String>>,
) -> Result<Json<Value>, StatusCode> {
    // Too many logins, as Google says it now and then: the next try gets in.
    if !std::mem::replace(&mut google.seen.lock().unwrap().refused, true) {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    assert_eq!(
        form["grant_type"],
        "urn:ietf:params:oauth:grant-type:jwt-bearer"
    );
    let (signed, signature) = form["assertion"].rsplit_once('.').unwrap();
    let signature = URL_SAFE_NO_PAD.decode(signature).unwrap();
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, &google.public)
        .verify(signed.as_bytes(), &signature)
        .expect("signed with the key");
    let (header, claims) = signed.split_once('.').unwrap();
    let part = |part: &str| -> Value {
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap()
    };
    assert_eq!(part(header), json!({"alg": "RS256", "typ": "JWT"}));
    let claims = part(claims);
    assert_eq!(claims["iss"], "push@test-project.example");
    assert_eq!(
        claims["scope"],
        "https://www.googleapis.com/auth/firebase.messaging"
    );
    assert!(claims["aud"].as_str().unwrap().ends_with("/token"));
    let life = claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap();
    assert!((1..=3600).contains(&life));
    google.seen.lock().unwrap().logins += 1;
    let login = json!({"access_token": "google-token", "expires_in": 3599, "token_type": "Bearer"});
    Ok(Json(login))
}

async fn send(
    State(google): State<Arc<Google>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    assert_eq!(headers["authorization"], "Bearer google-token");
    let token = body["message"]["token"].as_str().unwrap().to_owned();
    let attempt = {
        let mut seen = google.seen.lock().unwrap();
        let tries = seen.tries.entry(token.clone()).or_default();
        *tries += 1;
        *tries
    };
    let failed = |code: u16, error: &str| {
        let details = json!([{
            "@type": "type.googleapis.com/google.firebase.fcm.v1.FcmError",
            "errorCode": error,
        }]);
        let body = json!({"error": {"code": code, "message": "no", "details": details}});
        (StatusCode::from_u16(code).unwrap(), Json(body))
    };
    match token.as_str() {
        "gone" => failed(404, "UNREGISTERED"),
        "busy" if attempt == 1 => failed(503, "UNAVAILABLE"),
        "hangs" => {
            tokio::time::sleep(Duration::from_secs(60)).await;
            failed(500, "INTERNAL")
        }
        _ => {
            google.seen.lock().unwrap().sent.push(body);
            (StatusCode::OK, Json(json!({"name": "sent"})))
        }
    }
}

struct Fixture {
    pool: PgPool,
    server: Server,
    google: Arc<Google>,
    workspace: WorkspaceId,
    ada: UserId,
    /// Ada, who owns the workspace and does everything here.
    owner: Client,
    project: ProjectId,
    issue: IssueId,
}

/// The stand-in, and the key it knows.
async fn google() -> (Arc<Google>, Firebase) {
    let key = KeyPair::generate(KeySize::Rsa2048).unwrap();
    let der: Pkcs8V1Der = key.as_der().unwrap();
    let google = Arc::new(Google {
        seen: Mutex::default(),
        public: key.public_key().as_ref().to_vec(),
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new()
        .route("/token", post(login))
        .route("/v1/projects/test-project/messages:send", post(send))
        .with_state(Arc::clone(&google));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let account = json!({
        "type": "service_account",
        "project_id": "test-project",
        "client_email": "push@test-project.example",
        "private_key": format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
            STANDARD.encode(der.as_ref())
        ),
        "token_uri": format!("{url}/token"),
    });
    assert!(Firebase::from_key(&account.to_string()).is_some());
    let encoded = STANDARD.encode(account.to_string());
    let firebase = Firebase::from_key(&encoded).unwrap().at(&url);
    (google, firebase)
}

async fn fixture(pool: PgPool) -> Fixture {
    fixture_with(pool, None).await
}

async fn fixture_with(pool: PgPool, livekit: Option<server::LiveKit>) -> Fixture {
    let (google, firebase) = google().await;
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(server::serve(
        listener,
        pool.clone(),
        None,
        Some(firebase),
        livekit,
        std::future::pending(),
    ));
    let server = Server {
        http: format!("http://{address}"),
        ws: format!("ws://{address}"),
    };
    let mut owner = Client::connect(&server, workspace, &session(&pool, ada).await).await;
    owner.hello(0).await;
    let (project, issue) = new_ids();
    owner
        .ack(project_op(project, "WEB", Visibility::Public))
        .await;
    let states = owner
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
        )
        .await;
    let todo = state_in(&states, StatusCategory::Todo);
    owner
        .ack(issue_op(issue, project, todo.id, "Secret title"))
        .await;
    Fixture {
        pool,
        server,
        google,
        workspace,
        ada,
        owner,
        project,
        issue,
    }
}

impl Fixture {
    async fn register(&self, session: &str, token: &str) -> u16 {
        let url = format!("{}/push-device", self.server.http);
        let request = reqwest::Client::new().put(url).bearer_auth(session);
        let answer = request.json(&json!({ "token": token })).send().await;
        answer.unwrap().status().as_u16()
    }

    /// A member who is in the project.
    async fn person(&mut self, name: &str) -> UserId {
        let user = member(&self.pool, self.workspace, name, "member").await;
        self.owner
            .ack(Op::SetProjectRole {
                project: self.project,
                user,
                role: Some(ProjectRole::Member),
            })
            .await;
        user
    }

    async fn channel(&mut self, members: &[UserId]) -> ChannelId {
        let id = ChannelId::from_uuid(Uuid::now_v7());
        self.owner
            .ack(Op::CreateChannel {
                id,
                kind: ChannelKind::Private,
                name: "launch".into(),
                topic: String::new(),
                members: members.to_vec(),
                voice: false,
            })
            .await;
        id
    }

    /// A member with Loomis closed on a phone whose token is `name`, and their session.
    async fn phone(&mut self, name: &str) -> (UserId, String) {
        let user = self.person(name).await;
        let session = session(&self.pool, user).await;
        assert_eq!(self.register(&session, name).await, 204);
        (user, session)
    }

    async fn mention(&mut self, name: &str) {
        self.owner
            .ack(Op::CreateComment {
                id: CommentId::from_uuid(Uuid::now_v7()),
                issue: self.issue,
                parent: None,
                body_md: format!("@{name} secret words"),
            })
            .await;
    }

    async fn say(&mut self, channel: ChannelId, mentions: &[UserId]) -> MessageId {
        let id = MessageId::from_uuid(Uuid::now_v7());
        self.owner
            .ack(Op::PostMessage {
                id,
                channel,
                thread: None,
                text: "secret words".into(),
                mentions: mentions.to_vec(),
                files: Vec::new(),
                card: None,
                share: None,
                reply_to: None,
                quiet: false,
                shout: None,
            })
            .await;
        id
    }

    /// Waits until phones got `count` notifications in all, and returns them as they came.
    async fn sent(&self, count: usize) -> Vec<Value> {
        let started = Instant::now();
        loop {
            let sent = self.google.seen.lock().unwrap().sent.clone();
            if sent.len() >= count {
                assert_eq!(sent.len(), count, "{sent:#?}");
                return sent;
            }
            assert!(started.elapsed() < SOON, "only {sent:#?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Which phones got one, sorted, once `count` did.
    async fn phones(&self, count: usize) -> Vec<String> {
        let sent = self.sent(count).await;
        let token = |body: &Value| body["message"]["token"].as_str().unwrap().to_owned();
        let mut phones: Vec<String> = sent.iter().map(token).collect();
        phones.sort();
        phones
    }

    async fn devices(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM push_devices")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_closed_phone_hears_of_a_task_without_its_words(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dana, _) = f.phone("dana").await;
    let patch = IssuePatch {
        assignee: Some(Assignee::User(dana)),
        ..IssuePatch::default()
    };
    let id = f.issue;
    f.owner.ack(Op::UpdateIssue { id, patch }).await;
    f.sent(1).await;
    f.mention("dana").await;
    let sent = f.sent(2).await;

    let message = &sent[0]["message"];
    assert_eq!(message["token"], "dana");
    assert_eq!(message["android"]["priority"], "HIGH");
    let data = &message["data"];
    assert_eq!(data["kind"], "assigned");
    assert_eq!(data["by"], "ada");
    assert_eq!(data["task"], "WEB-1");
    assert_eq!(data["issue"], f.issue.to_string());
    assert_eq!(data["project"], f.project.to_string());
    assert_eq!(data["workspace"], f.workspace.to_string());
    let mention = &sent[1]["message"]["data"];
    assert_eq!(mention["kind"], "mention");
    assert!(mention["comment"].is_string());
    for body in &sent {
        assert!(
            !body.to_string().to_lowercase().contains("secret"),
            "{body}"
        );
        let data = body["message"]["data"].as_object().unwrap();
        assert!(
            data.values().all(Value::is_string),
            "Google takes only text"
        );
    }
    assert_eq!(f.google.seen.lock().unwrap().logins, 1, "one login is kept");
}

#[sqlx::test(migrations = "../../migrations")]
async fn chat_follows_each_persons_setting(pool: PgPool) {
    let mut f = fixture(pool).await;
    let mut people = Vec::new();
    for (name, notify) in [
        ("all", Notify::All),
        ("mentions", Notify::Mentions),
        ("nothing", Notify::Nothing),
    ] {
        let (user, session) = f.phone(name).await;
        people.push((user, session, notify));
    }
    let members: Vec<UserId> = people.iter().map(|(user, ..)| *user).collect();
    let channel = f.channel(&members).await;
    for (_, session, notify) in &people {
        let mut client = Client::connect(&f.server, f.workspace, session).await;
        client.hello(0).await;
        let notify = *notify;
        client.ack(Op::SetChannelNotify { channel, notify }).await;
        client.ws.close(None).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(300)).await;

    let message = f.say(channel, &[]).await;
    assert_eq!(f.phones(1).await, ["all"]);
    let first = &f.sent(1).await[0]["message"];
    assert_eq!(first["android"]["priority"], "HIGH");
    assert_eq!(first["data"]["kind"], "message");
    assert_eq!(first["data"]["by"], "ada");
    assert_eq!(first["data"]["channel"], channel.to_string());
    assert_eq!(first["data"]["message"], message.to_string());

    // A reaction sends the message's row again; it is not a new message.
    f.owner
        .ack(Op::ReactToMessage {
            id: message,
            emoji: "\u{1F44D}".into(),
            on: true,
        })
        .await;
    f.say(channel, &members).await;
    assert_eq!(f.phones(3).await, ["all", "all", "mentions"], "once each");

    f.owner.ack(Op::OpenDirect { user: members[0] }).await;
    f.say(direct_channel(f.ada, members[0]), &[]).await;
    let last = f.sent(4).await.pop().unwrap();
    assert_eq!(last["message"]["token"], "all");
    assert_eq!(last["message"]["android"]["priority"], "HIGH");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_person_who_is_active_elsewhere_is_left_alone(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dana, _) = f.phone("dana").await;
    f.phone("erin").await;
    let desktop = session(&f.pool, dana).await;
    let mut desktop = Client::connect(&f.server, f.workspace, &desktop).await;
    desktop.hello(0).await;
    f.mention("dana").await;
    f.mention("erin").await;
    assert_eq!(f.phones(1).await, ["erin"]);

    desktop.ws.close(None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    f.mention("dana").await;
    assert_eq!(f.phones(2).await, ["dana", "erin"]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn no_phone_rings_for_who_is_not_to_be_disturbed(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dana, _) = f.phone("dana").await;
    f.phone("erin").await;
    let desktop = session(&f.pool, dana).await;
    let mut desktop = Client::connect(&f.server, f.workspace, &desktop).await;
    desktop.hello_from(0, Some(Here::ACTIVE)).await;
    let until = |choice, seconds: i64| {
        let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis();
        let status = ChosenStatus {
            choice,
            until_ms: Some(i64::try_from(now).unwrap() + seconds * 1000),
            ..ChosenStatus::default()
        };
        ClientMessage::SetStatus { status, age_ms: 0 }
    };
    let quiet = until(Choice::DoNotDisturb, 4);
    desktop.send(Uuid::now_v7(), quiet).await;
    // Gone from the computer, the phone stays silent all the same.
    desktop
        .send(Uuid::now_v7(), ClientMessage::Here(Here::ASLEEP))
        .await;
    let channel = f.channel(&[dana]).await;
    let message = f.say(channel, &[dana]).await;
    f.mention("dana").await;
    f.mention("erin").await;
    assert_eq!(f.phones(1).await, ["erin"]);
    // The Inbox fills, and has all of it.
    let rows =
        desktop.changes_until(|c| matches!(&c.row, Row::ChatNotice(n) if n.message == message));
    rows.await;
    // Its end is kept with nobody at any device.
    tokio::time::sleep(Duration::from_secs(4)).await;
    f.mention("dana").await;
    assert_eq!(f.phones(2).await, ["dana", "erin"]);
    // Someone who appears offline still hears of news themself.
    let hidden = until(Choice::AppearOffline, 60);
    desktop.send(Uuid::now_v7(), hidden).await;
    f.mention("dana").await;
    assert_eq!(f.phones(3).await, ["dana", "dana", "erin"]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_signed_out_or_lost_access_hears_nothing(pool: PgPool) {
    let mut f = fixture(pool).await;
    let people = ["out", "off", "left", "barred", "idle", "erin"];
    let mut sessions = HashMap::new();
    let mut members = Vec::new();
    for name in people {
        let (user, session) = f.phone(name).await;
        members.push(user);
        sessions.insert(name, session);
    }
    let channel = f.channel(&members).await;
    let http = reqwest::Client::new();
    let sign_out = http.post(format!("{}/auth/sign-out", f.server.http));
    let turn_off = http.delete(format!("{}/push-device", f.server.http));
    for (request, name) in [(sign_out, "out"), (turn_off, "off")] {
        let answer = request.bearer_auth(&sessions[name]).send().await.unwrap();
        assert_eq!(answer.status(), 204);
    }
    let leave = "UPDATE memberships SET status = 'archived' \
                 WHERE user_id = (SELECT id FROM users WHERE email = 'left@example.com')";
    scoped_exec(&f.pool, f.workspace, leave, &[]).await;
    // The workspace opens with GitHub only and ends a sign-in after a week without use.
    let rules = "UPDATE workspaces SET providers = '{github}', idle_days = 7";
    scoped_exec(&f.pool, f.workspace, rules, &[]).await;
    sqlx::query(
        "UPDATE sessions s SET \
             provider = CASE WHEN u.name = 'barred' THEN 'google' ELSE 'github' END, \
             last_used_at = CASE WHEN u.name = 'idle' THEN now() - interval '8 days' \
                 ELSE s.last_used_at END \
         FROM users u WHERE u.id = s.user_id",
    )
    .execute(&f.pool)
    .await
    .unwrap();
    f.say(channel, &[]).await;
    assert_eq!(f.phones(1).await, ["erin"]);
    // One batch makes them all at once, so a second one would have been right behind.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(f.phones(1).await, ["erin"]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_phone_belongs_to_whoever_signed_in_last(pool: PgPool) {
    let mut f = fixture(pool).await;
    assert_eq!(f.register("nobody", "phone").await, 401);
    let dana = f.person("dana").await;
    let erin = f.person("erin").await;
    let (danas, erins) = (session(&f.pool, dana).await, session(&f.pool, erin).await);
    for refused in [
        String::new(),
        "x".repeat(4097),
        "a b".into(),
        "\u{e9}".into(),
    ] {
        assert_eq!(f.register(&danas, &refused).await, 400);
    }
    assert_eq!(f.register(&danas, "old").await, 204);
    assert_eq!(f.register(&danas, "phone").await, 204);
    assert_eq!(f.devices().await, 1, "a new token replaces the old one");
    assert_eq!(f.register(&erins, "phone").await, 204);
    assert_eq!(f.devices().await, 1, "the phone changed hands");
    f.mention("dana").await;
    f.mention("erin").await;
    assert_eq!(f.phones(1).await, ["phone"]);
    sqlx::query("DELETE FROM sessions WHERE user_id = $1")
        .bind(erin.as_uuid())
        .execute(&f.pool)
        .await
        .unwrap();
    assert_eq!(f.devices().await, 0, "it goes with its session");
}

#[sqlx::test(migrations = "../../migrations")]
async fn google_being_slow_or_down_costs_the_app_nothing(pool: PgPool) {
    let mut f = fixture(pool).await;
    let people = ["hangs", "gone", "busy", "erin"];
    for name in people {
        f.phone(name).await;
    }
    let started = Instant::now();
    for name in people {
        f.mention(name).await;
    }
    assert!(started.elapsed() < Duration::from_secs(2), "writes waited");
    assert_eq!(f.phones(2).await, ["busy", "erin"]);
    let started = Instant::now();
    while f.devices().await != 3 {
        assert!(started.elapsed() < SOON, "a dead token stays");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn news_of_a_task_and_of_a_week_reaches_a_closed_phone(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dana, _) = f.phone("dana").await;
    let id = f.issue;
    let patch = IssuePatch {
        assignee: Some(Assignee::User(dana)),
        ..IssuePatch::default()
    };
    f.owner.ack(Op::UpdateIssue { id, patch }).await;
    f.sent(1).await;
    f.owner
        .ack(Op::CreateComment {
            id: CommentId::from_uuid(Uuid::now_v7()),
            issue: id,
            parent: None,
            body_md: "secret words".into(),
        })
        .await;
    let sent = f.sent(2).await;
    let data = &sent[1]["message"]["data"];
    assert_eq!(data["kind"], "comment");
    assert_eq!(data["task"], "WEB-1");
    assert!(!sent[1].to_string().contains("secret"));

    let erin = f.person("erin").await;
    let erins = session(&f.pool, erin).await;
    let mut client = Client::connect(&f.server, f.workspace, &erins).await;
    client.hello(0).await;
    let monday = Day::from_ymd(2026, 7, 6).unwrap();
    client
        .ack(Op::SubmitWeek {
            week_start: monday,
            note: String::new(),
        })
        .await;
    client.ws.close(None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(f.register(&erins, "erin").await, 204);
    f.owner
        .ack(Op::DecideWeek {
            user: erin,
            week_start: monday,
            approved: true,
            note: String::new(),
            minutes: None,
        })
        .await;
    let sent = f.sent(3).await;
    let message = &sent[2]["message"];
    assert_eq!(message["token"], "erin");
    assert_eq!(message["data"]["kind"], "week_approved");
    assert_eq!(message["data"]["user"], erin.to_string());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_phone_rings_once_for_a_reply_or_a_shout_and_never_for_a_pin(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dana, session) = f.phone("dana").await;
    let (eli, _) = f.phone("eli").await;
    let mut client = Client::connect(&f.server, f.workspace, &session).await;
    client.hello(0).await;
    let channel = f.channel(&[dana, eli]).await;
    let own = MessageId::from_uuid(Uuid::now_v7());
    let post = |id, reply_to, shout| Op::PostMessage {
        id,
        channel,
        thread: None,
        text: "secret words".into(),
        mentions: Vec::new(),
        files: Vec::new(),
        card: None,
        share: None,
        reply_to,
        quiet: false,
        shout,
    };
    client.ack(post(own, None, None)).await;
    client.ws.close(None).await.unwrap();
    assert_eq!(f.phones(1).await, ["eli"]);
    tokio::time::sleep(Duration::from_millis(300)).await;

    let new = || MessageId::from_uuid(Uuid::now_v7());
    f.owner.ack(post(new(), Some(own), None)).await;
    assert_eq!(f.phones(3).await, ["dana", "eli", "eli"], "one each");
    let kinds = |sent: &[Value], token: &str| {
        let to = |body: &&Value| body["message"]["token"] == token;
        let kind = |body: &Value| body["message"]["data"]["kind"].as_str().unwrap().to_owned();
        sent.iter().filter(to).map(kind).collect::<Vec<_>>()
    };
    assert_eq!(kinds(&f.sent(3).await, "dana"), ["reply"]);

    f.owner.ack(post(new(), None, Some(Shout::Everyone))).await;
    let sent = f.sent(5).await;
    assert_eq!(kinds(&sent, "dana"), ["reply", "message"]);
    let last = &sent[4]["message"]["data"];
    assert_eq!(last["shout"], "true", "{last}");

    // A line about a pin rings nobody, and a muted channel does not either.
    f.owner.ack(Op::PinMessage { id: own, on: true }).await;
    let mut client = Client::connect(&f.server, f.workspace, &session).await;
    client.hello(0).await;
    let year = 365 * 24 * 60 * 60 * 1000;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = i64::try_from(now.unwrap().as_millis()).unwrap();
    client
        .ack(Op::MuteChannel {
            channel,
            until_ms: Some(now + year),
        })
        .await;
    client.ws.close(None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    for shout in [None, Some(Shout::Everyone)] {
        f.owner.ack(post(new(), Some(own), shout)).await;
    }
    let sent = f.sent(7).await;
    assert_eq!(kinds(&sent, "dana").len(), 2, "{sent:#?}");
    assert_eq!(kinds(&sent, "eli").len(), 5);
}

async fn calls<T: serde::de::DeserializeOwned>(
    f: &Fixture,
    user: UserId,
    what: &str,
    body: Value,
) -> T {
    let request = reqwest::Client::new()
        .post(format!("{}/calls/{what}", f.server.http))
        .bearer_auth(session(&f.pool, user).await)
        .json(&body);
    let answer = request.send().await.unwrap();
    assert!(answer.status().is_success(), "{answer:?}");
    answer.json().await.unwrap()
}

/// A call rings on every phone at once, for no longer than it does elsewhere, and stops there.
#[sqlx::test(migrations = "../../migrations")]
async fn a_call_rings_on_phones_and_stops(pool: PgPool) {
    let secret = "a secret of at least thirty-two characters".to_owned();
    let livekit = server::LiveKit::new("wss://v.example", "http://127.0.0.1:9", "k".into(), secret);
    let mut f = fixture_with(pool, Some(livekit.unwrap())).await;
    let (dana, _) = f.phone("dana").await;
    // Also while she is at her computer.
    let mut desk = Client::connect(&f.server, f.workspace, &session(&f.pool, dana).await).await;
    desk.hello(0).await;
    let direct = direct_channel(f.ada, dana);
    let ring = json!({
        "workspace": f.workspace, "channel": direct, "users": [dana], "name": null,
    });
    let stop = json!({ "workspace": f.workspace, "channel": direct, "user": null });
    let _: protocol::Rung = calls(&f, f.ada, "ring", ring.clone()).await;
    let sent = f.sent(1).await;
    let message = &sent[0]["message"];
    assert_eq!(message["token"], "dana");
    assert_eq!(message["android"]["priority"], "HIGH");
    let ttl = message["android"]["ttl"].as_str().unwrap();
    let ttl: u64 = ttl.strip_suffix('s').unwrap().parse().unwrap();
    assert!((25..=30).contains(&ttl), "{ttl}");
    let data = &message["data"];
    assert_eq!(data["kind"], "ring");
    assert_eq!(data["channel"], direct.to_string());
    assert_eq!(data["user"], f.ada.to_string());
    assert!(data["by"].is_string() && data["until"].is_string());
    let _: protocol::Rings = calls(&f, f.ada, "stop", stop).await;
    let sent = f.sent(2).await;
    let kind = |sent: &Value| sent["message"]["data"]["kind"].as_str().unwrap().to_owned();
    let stopped = sent.iter().find(|sent| kind(sent) == "ring_stop").unwrap();
    assert_eq!(stopped["message"]["android"]["priority"], "HIGH");
    assert_eq!(stopped["message"]["data"]["channel"], direct.to_string());
    // Someone who wants no calls: no phone rings, then or later.
    drop(desk);
    let (eli, elis) = f.phone("eli").await;
    let mut eli_app = Client::connect(&f.server, f.workspace, &elis).await;
    eli_app.hello(0).await;
    let from = domain::RingsFrom::Nobody;
    eli_app.ack(Op::SetRingsFrom { from }).await;
    drop(eli_app);
    let direct = direct_channel(f.ada, eli);
    let ring = json!({
        "workspace": f.workspace, "channel": direct, "users": [eli], "name": null,
    });
    let _: protocol::Rung = calls(&f, f.ada, "ring", ring).await;
    let stop = json!({ "workspace": f.workspace, "channel": direct, "user": null });
    let _: protocol::Rings = calls(&f, f.ada, "stop", stop).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!f.phones(2).await.contains(&"eli".to_owned()));
}

/// The server's own worker looks half a minute after it started; what it costs never leaves.
#[sqlx::test(migrations = "../../migrations")]
async fn a_renewal_rings_who_looks_after_it_and_names_no_amount(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dana, _) = f.phone("dana").await;
    f.phone("eli").await;
    f.owner
        .ack(Op::SetFinanceAccess {
            user: dana,
            on: true,
        })
        .await;
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis();
    let next = domain::Day::from_ms(i64::try_from(now).unwrap()).plus(3);
    f.owner
        .ack(Op::AddSubscription {
            id: domain::SubscriptionId::from_uuid(Uuid::now_v7()),
            project: f.project,
            fields: protocol::SubscriptionFields {
                name: "example.com".into(),
                provider: "Namecheap".into(),
                kind: domain::SubscriptionKind::Domain,
                amount_minor: 1_299,
                cadence: domain::Cadence {
                    every: 1,
                    unit: domain::CadenceUnit::Year,
                },
                started: None,
                next,
                auto: true,
                url: String::new(),
                note: "An account".into(),
                person: Some(dana),
            },
        })
        .await;
    let now = "UPDATE jobs SET run_at = now() WHERE kind = 'renewals'";
    common::scoped_exec(&f.pool, f.workspace, now, &[]).await;
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert_eq!(f.phones(1).await, ["dana"]);
    let sent = f.sent(1).await;
    let data = &sent[0]["message"]["data"];
    assert_eq!(data["kind"], "renewal");
    assert_eq!(data["day"], next.days().to_string());
    assert_eq!(data["project"], f.project.to_string());
    let text = sent[0].to_string();
    for secret in [
        "example.com",
        "1299",
        "12.99",
        "USD",
        "Namecheap",
        "An account",
    ] {
        assert!(!text.contains(secret), "{text}");
    }
}
