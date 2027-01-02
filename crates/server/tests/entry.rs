//! Who a workspace lets in, beside its members' roles: each test comes in as someone who should not.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::hmac;
use common::{Client, Server, member, open, scoped_exec, session, start};
use domain::{InvitationId, UserId, WorkspaceId, WorkspaceRole};
use protocol::{
    MadeApiToken, Me, NEEDS, Needs, Op, Provider, RejectCode, SecondStep, SecondStepCodes,
    SecondStepSecret,
};
use reqwest::Method;
use serde_json::{Value, json};
use server::{bootstrap, offer_second_step};
use sqlx::PgPool;
use uuid::Uuid;

struct World {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    owner: UserId,
    token: String,
    client: Client,
}

impl World {
    async fn new(pool: PgPool) -> Self {
        offer_second_step("a key for tests, which nobody uses").unwrap();
        let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
            .await
            .unwrap();
        let server = start(pool.clone()).await;
        let token = session(&pool, owner).await;
        let mut client = Client::connect(&server, workspace, &token).await;
        client.hello(0).await;
        Self {
            pool,
            server,
            workspace,
            owner,
            token,
            client,
        }
    }

    /// Another workspace, in which `user` is a member and whose owner's client comes with it.
    async fn other(&self, user: UserId) -> (WorkspaceId, Client, String) {
        let (beta, bo) = bootstrap(&self.pool, "bo@example.com", "beta", "Beta")
            .await
            .unwrap();
        let join =
            "INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, 'member')";
        scoped_exec(&self.pool, beta, join, &[beta.as_uuid(), user.as_uuid()]).await;
        let token = session(&self.pool, bo).await;
        let mut client = Client::connect(&self.server, beta, &token).await;
        client.hello(0).await;
        (beta, client, token)
    }

    async fn opens(&self, workspace: WorkspaceId, token: &str) -> bool {
        match open(&self.server, workspace, Some(token)).await {
            Ok(_) => true,
            Err(401 | 403) => false,
            Err(other) => panic!("{other}"),
        }
    }

    async fn ask(&self, method: Method, path: &str, token: &str, body: Value) -> reqwest::Response {
        reqwest::Client::new()
            .request(method, format!("{}{path}", self.server.http))
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
            .unwrap()
    }

    async fn needs(&self, workspace: WorkspaceId, token: &str) -> Option<Needs> {
        let me = self.ask(Method::GET, "/auth/me", token, json!({})).await;
        let me: Me = me.json().await.unwrap();
        let mut all = me.workspaces.into_iter();
        all.find(|one| one.id == workspace).unwrap().needs
    }

    /// What was mailed, the newest first.
    async fn mails(&self) -> Vec<String> {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_scalar("SELECT subject FROM mail_outbox ORDER BY id DESC")
            .fetch_all(&mut *tx)
            .await
            .unwrap()
    }

    async fn code(&self, method: Method, token: &str, code: &str) -> reqwest::Response {
        self.ask(method, "/auth/second-step", token, json!({ "code": code }))
            .await
    }

    /// Turns the second step on for whoever has `token`: the secret and the spare codes.
    async fn enrol(&self, token: &str) -> (Vec<u8>, Vec<String>) {
        let begun = self
            .ask(Method::POST, "/auth/second-step", token, json!({}))
            .await;
        assert_eq!(begun.status(), 200);
        let begun: SecondStepSecret = begun.json().await.unwrap();
        assert!(begun.link.expose().contains(begun.secret.expose()));
        let secret = unbase32(begun.secret.expose());
        let passed = self.code(Method::PUT, token, &now_code(&secret, 0)).await;
        assert_eq!(passed.status(), 200);
        let codes: SecondStepCodes = passed.json().await.unwrap();
        let spare = codes.spare.iter().map(|code| code.expose().to_owned());
        (secret, spare.collect())
    }
}

/// What a socket asks with.
fn upgrade() -> reqwest::header::HeaderMap {
    let asked = [
        ("connection", "upgrade"),
        ("upgrade", "websocket"),
        ("sec-websocket-version", "13"),
        ("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ];
    let pairs = asked.map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()));
    pairs.into_iter().collect()
}

fn rules(domains: &[&str], session_days: Option<u16>, second_step: bool) -> Op {
    Op::SetEntryRules {
        email_domains: domains.iter().map(|&one| one.to_owned()).collect(),
        session_days,
        second_step,
    }
}

fn unbase32(text: &str) -> Vec<u8> {
    let (mut held, mut bits, mut bytes) = (0_u32, 0, Vec::new());
    for c in text.bytes() {
        let value = if c.is_ascii_uppercase() {
            c - b'A'
        } else {
            c - b'2' + 26
        };
        held = (held << 5) | u32::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push(u8::try_from((held >> bits) & 255).unwrap());
        }
    }
    bytes
}

/// What a phone shows now, or `ahead` half minutes later.
fn now_code(secret: &[u8], ahead: u64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret);
    let tag = hmac::sign(&key, &(now / 30 + ahead).to_be_bytes());
    let at = usize::from(tag.as_ref()[19] & 15);
    let four = u32::from_be_bytes(tag.as_ref()[at..at + 4].try_into().unwrap());
    format!("{:06}", (four & 0x7fff_ffff) % 1_000_000)
}

#[sqlx::test(migrations = "../../migrations")]
async fn signing_a_member_out_closes_this_workspace_only(pool: PgPool) {
    let mut world = World::new(pool).await;
    let user = member(&world.pool, world.workspace, "mia", "member").await;
    let (beta, _, _) = world.other(user).await;
    let token = session(&world.pool, user).await;
    let mut here = Client::connect(&world.server, world.workspace, &token).await;
    here.hello(0).await;

    world.client.ack(Op::SignOutMember { user }).await;
    assert!(here.close_code().await.is_some());
    assert!(!world.opens(world.workspace, &token).await);
    assert!(
        world.opens(beta, &token).await,
        "another workspace of theirs"
    );
    let needs = world.needs(world.workspace, &token).await;
    assert_eq!(needs, Some(Needs::SignInAgain));
    assert_eq!(world.needs(beta, &token).await, None);

    let again = session(&world.pool, user).await;
    assert!(world.opens(world.workspace, &again).await);
}

#[sqlx::test(migrations = "../../migrations")]
async fn everybody_signs_in_again_and_api_tokens_end(pool: PgPool) {
    let mut world = World::new(pool).await;
    let user = member(&world.pool, world.workspace, "mia", "member").await;
    let token = session(&world.pool, user).await;
    let mut mia = Client::connect(&world.server, world.workspace, &token).await;
    mia.hello(0).await;
    assert_eq!(
        mia.reject(Op::SignEverybodyOut).await,
        RejectCode::Forbidden
    );
    let body = json!({ "workspace": world.workspace, "name": "cli" });
    let made = world
        .ask(Method::POST, "/api/v1/tokens", &token, body)
        .await;
    assert_eq!(made.status(), 200);
    let made: MadeApiToken = made.json().await.unwrap();
    let list = format!("/api/v1/workspaces/{}/issues", world.workspace);
    let status = async |world: &World| {
        let asked = world.ask(Method::GET, &list, made.token.expose(), json!({}));
        asked.await.status().as_u16()
    };
    assert_eq!(status(&world).await, 200);

    world.client.ack(Op::SignEverybodyOut).await;
    assert!(mia.close_code().await.is_some());
    assert_eq!(status(&world).await, 401);
    for token in [&token, &world.token] {
        assert!(!world.opens(world.workspace, token).await);
    }
    let again = session(&world.pool, world.owner).await;
    assert!(world.opens(world.workspace, &again).await);
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_addresses_of_the_company_get_in(pool: PgPool) {
    let mut world = World::new(pool).await;
    let user = member(&world.pool, world.workspace, "mia", "member").await;
    sqlx::query("UPDATE users SET email = 'mia@elsewhere.test' WHERE id = $1")
        .bind(user.as_uuid())
        .execute(&world.pool)
        .await
        .unwrap();
    let token = session(&world.pool, user).await;
    let mut mia = Client::connect(&world.server, world.workspace, &token).await;
    mia.hello(0).await;
    let company = rules(&["example.com"], None, false);
    assert_eq!(mia.reject(company.clone()).await, RejectCode::Forbidden);
    // Nobody locks themself out, nor an owner.
    let away = rules(&["elsewhere.test"], None, false);
    assert_eq!(world.client.reject(away).await, RejectCode::Conflict);
    let anybody = rules(&["gmail.com"], None, false);
    assert_eq!(world.client.reject(anybody).await, RejectCode::Invalid);

    world.client.ack(company).await;
    assert!(mia.close_code().await.is_some());
    assert!(!world.opens(world.workspace, &token).await);
    let needs = world.needs(world.workspace, &token).await;
    assert_eq!(needs, Some(Needs::OtherAddress));
    let invite = |email: &str| Op::InviteMember {
        user: UserId::from_uuid(InvitationId::from_uuid(Uuid::now_v7()).as_uuid()),
        email: email.into(),
        name: String::new(),
        role: WorkspaceRole::Member,
    };
    let refused = world
        .client
        .reject(invite("sam@example.com.evil.test"))
        .await;
    assert_eq!(refused, RejectCode::Invalid);
    world.client.ack(invite("sam@example.com")).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_sign_in_lasts_as_long_as_the_workspace_says(pool: PgPool) {
    let mut world = World::new(pool).await;
    let user = member(&world.pool, world.workspace, "mia", "member").await;
    let token = session(&world.pool, user).await;
    sqlx::query("UPDATE sessions SET created_at = now() - interval '8 days' WHERE user_id = $1")
        .bind(user.as_uuid())
        .execute(&world.pool)
        .await
        .unwrap();
    assert!(world.opens(world.workspace, &token).await);
    let odd = rules(&[], Some(8), false);
    assert_eq!(world.client.reject(odd).await, RejectCode::Invalid);
    world.client.ack(rules(&[], Some(7), false)).await;
    assert!(!world.opens(world.workspace, &token).await);
    let needs = world.needs(world.workspace, &token).await;
    assert_eq!(needs, Some(Needs::SignInAgain));
    world.client.ack(rules(&[], Some(30), false)).await;
    assert!(world.opens(world.workspace, &token).await);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_second_step_is_asked_of_every_sign_in(pool: PgPool) {
    let mut world = World::new(pool).await;
    let user = member(&world.pool, world.workspace, "mia", "member").await;
    let stolen = session(&world.pool, user).await;
    let ask = rules(&[], None, true);
    // Who asks for it has it.
    assert_eq!(world.client.reject(ask.clone()).await, RejectCode::Conflict);
    world.enrol(&world.token).await;
    let body = json!({ "workspace": world.workspace, "name": "cli" });
    let made = world.ask(Method::POST, "/api/v1/tokens", &stolen, body);
    let made: MadeApiToken = made.await.json().await.unwrap();
    let list = format!("/api/v1/workspaces/{}/issues", world.workspace);
    let by_token = async |world: &World| {
        let asked = world.ask(Method::GET, &list, made.token.expose(), json!({}));
        asked.await.status().as_u16()
    };
    assert_eq!(by_token(&world).await, 200);
    world.client.ack(ask).await;
    assert_eq!(
        by_token(&world).await,
        401,
        "it goes around the second step"
    );
    assert!(world.opens(world.workspace, &world.token).await);

    let phone = session(&world.pool, user).await;
    assert!(!world.opens(world.workspace, &phone).await);
    let (secret, spare) = world.enrol(&phone).await;
    assert_eq!(spare.len(), 10);
    assert!(world.opens(world.workspace, &phone).await);

    // Another sign-in of the same person has not passed, cannot make itself a new secret, and does
    // not get in with a code that was used.
    let needs = world.needs(world.workspace, &stolen).await;
    assert_eq!(needs, Some(Needs::SecondStep));
    let socket = reqwest::Client::new()
        .get(format!(
            "{}/sync?workspace={}",
            world.server.http, world.workspace
        ))
        .bearer_auth(&stolen)
        .headers(upgrade())
        .send()
        .await
        .unwrap();
    assert_eq!(socket.status(), 403);
    assert_eq!(socket.headers()[NEEDS], "second_step");
    let again = world.ask(Method::POST, "/auth/second-step", &stolen, json!({}));
    assert_eq!(again.await.status(), 400);
    let used = now_code(&secret, 0);
    assert_eq!(world.code(Method::PUT, &stolen, &used).await.status(), 403);
    assert_eq!(
        world.code(Method::DELETE, &stolen, &used).await.status(),
        403
    );
    assert!(!world.opens(world.workspace, &stolen).await);
    // A spare code works once, however it is typed.
    let typed = spare[0].to_lowercase().replace('-', " ");
    assert_eq!(world.code(Method::PUT, &stolen, &typed).await.status(), 200);
    assert!(world.opens(world.workspace, &stolen).await);
    assert_eq!(
        world.code(Method::PUT, &stolen, &spare[0]).await.status(),
        403
    );
    let state = world.ask(Method::GET, "/auth/second-step", &stolen, json!({}));
    let state: SecondStep = state.await.json().await.unwrap();
    assert_eq!((state.on, state.passed, state.spare), (true, true, 9));

    // Turning it off closes the workspace to all of their sign-ins.
    let off = world.code(Method::DELETE, &phone, &spare[1]).await;
    assert_eq!(off.status(), 204);
    assert!(!world.opens(world.workspace, &phone).await);
}

#[sqlx::test(migrations = "../../migrations")]
async fn codes_cannot_be_tried_one_after_the_other(pool: PgPool) {
    let world = World::new(pool).await;
    let (secret, spare) = world.enrol(&world.token).await;
    let right = now_code(&secret, 1);
    let wrong = if right == "000000" {
        "000001"
    } else {
        "000000"
    };
    let mut tries = Vec::new();
    for _ in 0..5 {
        tries.push(
            world
                .code(Method::PUT, &world.token, wrong)
                .await
                .status()
                .as_u16(),
        );
    }
    assert_eq!(tries, [403; 5]);
    let refused = world.code(Method::PUT, &world.token, &right).await;
    assert_eq!(refused.status(), 429, "not even the right one");
    // Each further wrong one makes the wait twice as long.
    for (minutes, code, status) in [
        (14, right.as_str(), 429),
        (16, wrong, 403),
        (29, &right, 429),
        (31, wrong, 403),
        (59, &right, 429),
    ] {
        sqlx::query("UPDATE second_steps SET wrong_at = now() - make_interval(mins => $1)")
            .bind(minutes)
            .execute(&world.pool)
            .await
            .unwrap();
        let answer = world.code(Method::PUT, &world.token, code).await;
        assert_eq!(answer.status(), status, "after {minutes} minutes");
    }
    // Whoever is kept out by somebody else's tries has the spare codes.
    let after = world.code(Method::PUT, &world.token, &spare[0]).await;
    assert_eq!(after.status(), 200);
    assert_eq!(
        world.mails().await,
        ["Wrong codes for your second step", "Your second step is on"]
    );
    // What the database holds opens nothing.
    let stored: Vec<u8> = sqlx::query_scalar("SELECT secret FROM second_steps")
        .fetch_one(&world.pool)
        .await
        .unwrap();
    assert!(!stored.windows(secret.len()).any(|part| part == secret));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_second_step_is_reset_only_where_it_is_asked_for_and_nowhere_else(pool: PgPool) {
    let mut world = World::new(pool).await;
    let user = member(&world.pool, world.workspace, "mia", "member").await;
    let phone = session(&world.pool, user).await;
    world.enrol(&phone).await;
    let reset = Op::ResetSecondStep { user };
    assert_eq!(
        world.client.reject(reset.clone()).await,
        RejectCode::Forbidden,
        "not asked for"
    );
    world.enrol(&world.token).await;
    world.client.ack(rules(&[], None, true)).await;
    let own = Op::ResetSecondStep { user: world.owner };
    assert_eq!(world.client.reject(own).await, RejectCode::Forbidden);

    // Whoever invites somebody must not take from them what keeps another workspace closed.
    let (beta, mut bo, token) = world.other(user).await;
    world.enrol(&token).await;
    bo.ack(rules(&[], None, true)).await;
    assert_eq!(
        world.client.reject(reset.clone()).await,
        RejectCode::Forbidden
    );
    assert!(world.opens(beta, &phone).await);

    bo.ack(rules(&[], None, false)).await;
    world.client.ack(reset).await;
    assert!(!world.opens(world.workspace, &phone).await);
    // Whoever holds the old sign-in cannot set one up in their place.
    let stolen = world
        .ask(Method::POST, "/auth/second-step", &phone, json!({}))
        .await;
    assert_eq!(stolen.status(), 401);
    let phone = session(&world.pool, user).await;
    world.enrol(&phone).await;
    assert!(world.opens(world.workspace, &phone).await);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_api_token_ends_with_what_it_was_made_with(pool: PgPool) {
    let mut world = World::new(pool).await;
    let user = member(&world.pool, world.workspace, "mia", "member").await;
    let token = session(&world.pool, user).await;
    sqlx::query(
        "UPDATE sessions SET provider = CASE WHEN user_id = $1 THEN 'github' ELSE 'google' END",
    )
    .bind(user.as_uuid())
    .execute(&world.pool)
    .await
    .unwrap();
    let list = format!("/api/v1/workspaces/{}/issues", world.workspace);
    let mut made = Vec::new();
    for name in ["one", "two"] {
        let body = json!({ "workspace": world.workspace, "name": name });
        let one = world
            .ask(Method::POST, "/api/v1/tokens", &token, body)
            .await;
        let one: MadeApiToken = one.json().await.unwrap();
        made.push(one);
    }
    let status = async |world: &World, at: usize| {
        let asked = world.ask(Method::GET, &list, made[at].token.expose(), json!({}));
        asked.await.status().as_u16()
    };
    assert_eq!(
        (status(&world, 0).await, status(&world, 1).await),
        (200, 200)
    );
    let year: bool = sqlx::query_scalar(
        "SELECT bool_and(expires_at BETWEEN now() + interval '364 days' AND now() + interval '366 days') \
         FROM api_tokens",
    )
    .fetch_one(&world.pool)
    .await
    .unwrap();
    assert!(year);
    sqlx::query("UPDATE api_tokens SET expires_at = now() WHERE id = $1")
        .bind(made[0].id)
        .execute(&world.pool)
        .await
        .unwrap();
    assert_eq!(
        (status(&world, 0).await, status(&world, 1).await),
        (401, 200)
    );

    world
        .client
        .ack(Op::SetSecurity {
            idle_days: None,
            providers: vec![Provider::Google],
        })
        .await;
    assert_eq!(status(&world, 1).await, 401);
}
