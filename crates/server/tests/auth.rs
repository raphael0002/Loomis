#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]

mod common;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Form, Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use domain::WorkspaceRole;
use protocol::{AuthConfig, Me, MyWorkspace, Provider, RefreshRequest, SignInRequest, Tokens};
use reqwest::Client;
use serde_json::{Value, json};
use server::{DbError, OidcProvider, bootstrap};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::{net::TcpListener, sync::oneshot};
use uuid::Uuid;

#[derive(Clone, Default)]
struct MockState {
    requests: Arc<Mutex<Vec<HashMap<String, String>>>>,
    claims: Arc<Mutex<Value>>,
}

struct Harness {
    base: String,
    http: Client,
    mock: MockState,
    _stop: oneshot::Sender<()>,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn jwt(claims: &Value) -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256"}"#);
    format!(
        "{header}.{}.sig",
        URL_SAFE_NO_PAD.encode(claims.to_string())
    )
}

async fn token_endpoint(
    State(mock): State<MockState>,
    Form(form): Form<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    let code = form.get("code").cloned().unwrap_or_default();
    mock.requests.lock().unwrap().push(form);
    match code.as_str() {
        "bad" => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "invalid_grant"})),
            );
        }
        "down" => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({}))),
        _ => {}
    }
    let id_token = jwt(&mock.claims.lock().unwrap());
    (
        StatusCode::OK,
        Json(json!({"id_token": id_token, "access_token": "g", "token_type": "Bearer"})),
    )
}

async fn start(pool: PgPool, configured: bool) -> Harness {
    google(pool, configured, None).await
}

/// A server that knows where people reach it.
async fn start_at(pool: PgPool, origin: Option<&str>) -> Harness {
    google(pool, true, origin).await
}

async fn google(pool: PgPool, configured: bool, origin: Option<&str>) -> Harness {
    let mock = MockState::default();
    *mock.claims.lock().unwrap() = json!({
        "iss": "https://accounts.google.com", "aud": "client-1", "sub": "google-sub-1",
        "email": "ada@example.com", "email_verified": true, "exp": now() + 600, "nonce": "n-1",
    });
    let provider_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let provider_addr = provider_listener.local_addr().unwrap();
    let app = Router::new()
        .route("/token", post(token_endpoint))
        .with_state(mock.clone());
    tokio::spawn(async move { axum::serve(provider_listener, app).await });
    let mut google = OidcProvider::google("client-1".into(), "secret-1".into());
    google.token_url = format!("http://{provider_addr}/token");
    google.origin = origin.map(Into::into);
    serve_harness(pool, configured.then_some(google), mock).await
}

/// A GitHub token and user API mock, and a server signing in with it.
async fn start_github(pool: PgPool) -> Harness {
    let mock = MockState::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = Router::new()
        .route("/token", post(github_token))
        .route("/user", get(github_user))
        .route("/user/emails", get(github_emails))
        .with_state(mock.clone());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let mut github = OidcProvider::github("gh-client".into(), Some("gh-secret".into()), None);
    github.token_url = format!("http://{addr}/token");
    github.user_api = format!("http://{addr}/user");
    github.emails_api = format!("http://{addr}/user/emails");
    serve_harness(pool, Some(github), mock).await
}

async fn serve_harness(pool: PgPool, provider: Option<OidcProvider>, mock: MockState) -> Harness {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (stop, stopped) = oneshot::channel::<()>();
    tokio::spawn(server::serve(listener, pool, provider, None, None, async {
        let _ = stopped.await;
    }));
    Harness {
        base,
        http: Client::new(),
        mock,
        _stop: stop,
    }
}

async fn github_token(
    State(mock): State<MockState>,
    Form(form): Form<std::collections::HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    mock.requests.lock().unwrap().push(form);
    (
        StatusCode::OK,
        Json(json!({"access_token": "gh-token", "token_type": "bearer"})),
    )
}

async fn github_user() -> (StatusCode, Json<Value>) {
    (
        StatusCode::OK,
        Json(json!({"id": 42, "login": "ada", "name": "Ada Lovelace", "email": null})),
    )
}

async fn github_emails() -> (StatusCode, Json<Value>) {
    (
        StatusCode::OK,
        Json(json!([{"email": "ada@example.com", "primary": true, "verified": true}])),
    )
}

fn request(code: &str) -> SignInRequest {
    SignInRequest {
        provider: Provider::Google,
        code: code.into(),
        code_verifier: "v".repeat(43),
        redirect_uri: "http://127.0.0.1:53111/callback".into(),
        nonce: "n-1".into(),
        device_name: "Ada's laptop".into(),
        seed: None,
    }
}

impl Harness {
    async fn sign_in(&self, code: &str) -> reqwest::Response {
        self.http
            .post(format!("{}/auth/sign-in", self.base))
            .json(&request(code))
            .send()
            .await
            .unwrap()
    }

    async fn tokens(&self) -> Tokens {
        let response = self.sign_in("code-1").await;
        assert_eq!(response.status(), 200);
        response.json().await.unwrap()
    }

    async fn me(&self, access: &str) -> reqwest::Response {
        self.http
            .get(format!("{}/auth/me", self.base))
            .bearer_auth(access)
            .send()
            .await
            .unwrap()
    }

    async fn refresh(&self, refresh: &str) -> reqwest::Response {
        let body = RefreshRequest {
            refresh_token: refresh.into(),
        };
        self.http
            .post(format!("{}/auth/refresh", self.base))
            .json(&body)
            .send()
            .await
            .unwrap()
    }
}

fn sha256(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

#[sqlx::test(migrations = "../../migrations")]
async fn sign_in_issues_tokens_and_stores_only_hashes(pool: PgPool) {
    let (workspace, user) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let h = start(pool.clone(), true).await;

    let config: AuthConfig = h
        .http
        .get(format!("{}/auth/config", h.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(config.provider, Provider::Google);
    assert_eq!(config.client_id, "client-1");
    assert_eq!(
        config.authorize_url,
        "https://accounts.google.com/o/oauth2/v2/auth"
    );

    let tokens = h.tokens().await;
    assert_eq!(tokens.user, user);
    assert_eq!(tokens.access_expires_in, 900);
    let sent = h.mock.requests.lock().unwrap()[0].clone();
    for (key, value) in [
        ("grant_type", "authorization_code"),
        ("code", "code-1"),
        ("client_id", "client-1"),
        ("client_secret", "secret-1"),
        ("redirect_uri", "http://127.0.0.1:53111/callback"),
    ] {
        assert_eq!(sent.get(key).map(String::as_str), Some(value), "{key}");
    }
    assert_eq!(sent.get("code_verifier"), Some(&"v".repeat(43)));

    let (access_hash, refresh_hash, device): (Vec<u8>, Vec<u8>, String) =
        sqlx::query_as("SELECT access_hash, refresh_hash, device_name FROM sessions")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(access_hash, sha256(&tokens.access_token));
    assert_eq!(refresh_hash, sha256(&tokens.refresh_token));
    assert_eq!(device, "Ada's laptop");

    let me: Me = h.me(&tokens.access_token).await.json().await.unwrap();
    assert_eq!(
        me,
        Me {
            user,
            name: "ada".into(),
            email: "ada@example.com".into(),
            workspaces: vec![MyWorkspace {
                id: workspace,
                name: "Acme".into(),
                slug: "acme".into(),
                role: WorkspaceRole::Owner,
                picture: None,
                look: None,
                needs: None,
            }],
            closed: Vec::new(),
        }
    );
    let subject: String =
        sqlx::query_scalar("SELECT subject FROM identities WHERE provider = 'google'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(subject, "google-sub-1");
}

#[sqlx::test(migrations = "../../migrations")]
async fn identity_is_reused_when_the_email_changes(pool: PgPool) {
    let (_, user) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let h = start(pool, true).await;
    h.tokens().await;
    h.mock.claims.lock().unwrap()["email"] = json!("ada@new.example");
    assert_eq!(h.tokens().await.user, user);
}

#[sqlx::test(migrations = "../../migrations")]
async fn rejects_bad_sign_ins_with_the_right_status(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let h = start(pool.clone(), true).await;

    h.mock.claims.lock().unwrap()["email"] = json!("eve@example.com");
    assert_eq!(h.sign_in("code-1").await.status(), 403, "not invited");
    h.mock.claims.lock().unwrap()["email"] = json!("ada@example.com");

    h.mock.claims.lock().unwrap()["email_verified"] = json!(false);
    assert_eq!(h.sign_in("code-1").await.status(), 401, "unverified email");
    h.mock.claims.lock().unwrap()["email_verified"] = json!(true);

    h.mock.claims.lock().unwrap()["nonce"] = json!("other");
    assert_eq!(h.sign_in("code-1").await.status(), 401, "nonce");
    h.mock.claims.lock().unwrap()["nonce"] = json!("n-1");

    let refused = h.sign_in("bad").await;
    assert_eq!(
        refused.status(),
        401,
        "invalid_grant is the caller's problem"
    );
    assert_eq!(
        refused.text().await.unwrap(),
        "unauthorized",
        "no hint which check failed"
    );
    assert_eq!(h.sign_in("down").await.status(), 502, "provider outage");

    let mut odd_verifier = request("code-1");
    odd_verifier.code_verifier = format!("{}!", "v".repeat(43));
    let response = h
        .http
        .post(format!("{}/auth/sign-in", h.base))
        .json(&odd_verifier)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400, "verifier outside RFC 7636 alphabet");
    let mut odd_device = request("code-1");
    odd_device.device_name = "lap\u{0}top".into();
    let response = h
        .http
        .post(format!("{}/auth/sign-in", h.base))
        .json(&odd_device)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400, "control character in device name");

    let mut remote = request("code-1");
    remote.redirect_uri = "https://evil.example/callback".into();
    let response = h
        .http
        .post(format!("{}/auth/sign-in", h.base))
        .json(&remote)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);

    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(sessions, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn sign_in_is_unavailable_when_not_configured(pool: PgPool) {
    let h = start(pool, false).await;
    assert_eq!(
        h.http
            .get(format!("{}/auth/config", h.base))
            .send()
            .await
            .unwrap()
            .status(),
        503
    );
    assert_eq!(h.sign_in("code-1").await.status(), 503);
}

#[sqlx::test(migrations = "../../migrations")]
async fn refresh_rotates_and_reuse_revokes_the_session(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let h = start(pool.clone(), true).await;
    let first = h.tokens().await;

    let response = h.refresh(&first.refresh_token).await;
    assert_eq!(response.status(), 200);
    let second: Tokens = response.json().await.unwrap();
    assert_ne!(second.refresh_token, first.refresh_token);
    assert_eq!(
        h.me(&first.access_token).await.status(),
        401,
        "old access token retired"
    );
    assert_eq!(h.me(&second.access_token).await.status(), 200);
    rotated_long_ago(&pool).await;
    assert_eq!(
        h.refresh(&first.refresh_token).await.status(),
        401,
        "reuse refused"
    );
    assert_eq!(
        h.me(&second.access_token).await.status(),
        401,
        "reuse revokes the session"
    );
    assert_eq!(h.refresh(&second.refresh_token).await.status(), 401);
}

/// A copy taken long ago is as telling as the last one.
#[sqlx::test(migrations = "../../migrations")]
async fn any_retired_refresh_token_ends_the_session(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let h = start(pool.clone(), true).await;
    let stolen = h.tokens().await;
    let mut current = stolen.refresh_token.clone();
    for _ in 0..3 {
        let next: Tokens = h.refresh(&current).await.json().await.unwrap();
        current = next.refresh_token;
    }
    // Inside the grace for a lost reply it is refused, and the session lives on.
    assert_eq!(h.refresh(&stolen.refresh_token).await.status(), 401);
    let live: Tokens = h.refresh(&current).await.json().await.unwrap();
    assert_eq!(h.me(&live.access_token).await.status(), 200);

    rotated_long_ago(&pool).await;
    assert_eq!(h.refresh(&stolen.refresh_token).await.status(), 401);
    assert_eq!(h.me(&live.access_token).await.status(), 401, "ended");
    assert_eq!(h.refresh(&live.refresh_token).await.status(), 401);

    sqlx::query("DELETE FROM sessions")
        .execute(&pool)
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM retired_refresh_tokens")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0, "they go with their session");
}

/// Moves every session's last refresh out of the grace for a lost reply.
async fn rotated_long_ago(pool: &PgPool) {
    sqlx::query(
        "UPDATE retired_refresh_tokens SET retired_at = retired_at - interval '31 seconds'",
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("UPDATE sessions SET last_used_at = last_used_at - interval '31 seconds'")
        .execute(pool)
        .await
        .unwrap();
}

/// The reply to a refresh can be lost on the way; asking again soon with the same token works.
#[sqlx::test(migrations = "../../migrations")]
async fn a_lost_refresh_reply_can_be_asked_for_again(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let h = start(pool.clone(), true).await;
    let first = h.tokens().await;
    let lost: Tokens = h.refresh(&first.refresh_token).await.json().await.unwrap();
    let again = h.refresh(&first.refresh_token).await;
    assert_eq!(again.status(), 200);
    let again: Tokens = again.json().await.unwrap();
    assert_eq!(h.me(&again.access_token).await.status(), 200);
    assert_eq!(h.me(&lost.access_token).await.status(), 401);
    // Had someone else taken the first reply, their next refresh would end the session for both.
    rotated_long_ago(&pool).await;
    assert_eq!(h.refresh(&lost.refresh_token).await.status(), 401);
    assert_eq!(h.me(&again.access_token).await.status(), 401);
}

#[sqlx::test(migrations = "../../migrations")]
async fn concurrent_refreshes_leave_one_live_pair(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let h = start(pool, true).await;
    let tokens = h.tokens().await;
    let (a, b) = tokio::join!(
        h.refresh(&tokens.refresh_token),
        h.refresh(&tokens.refresh_token)
    );
    let (a, b): (Tokens, Tokens) = (a.json().await.unwrap(), b.json().await.unwrap());
    let mut statuses = [
        h.me(&a.access_token).await.status().as_u16(),
        h.me(&b.access_token).await.status().as_u16(),
    ];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 401]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn sign_out_and_expiry_end_access(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let h = start(pool.clone(), true).await;

    assert_eq!(
        h.http
            .get(format!("{}/auth/me", h.base))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(h.me("garbage").await.status(), 401);

    let tokens = h.tokens().await;
    sqlx::query("UPDATE sessions SET access_expires_at = now() - interval '1 second'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(h.me(&tokens.access_token).await.status(), 401, "expired");
    let renewed: Tokens = h.refresh(&tokens.refresh_token).await.json().await.unwrap();
    assert_eq!(h.me(&renewed.access_token).await.status(), 200);

    let response = h
        .http
        .post(format!("{}/auth/sign-out", h.base))
        .bearer_auth(&renewed.access_token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 204);
    assert_eq!(h.me(&renewed.access_token).await.status(), 401);
    assert_eq!(h.refresh(&renewed.refresh_token).await.status(), 401);
}

#[sqlx::test(migrations = "../../migrations")]
async fn bootstrap_creates_an_owner_and_logs_the_member(pool: PgPool) {
    let (workspace, user) = bootstrap(&pool, "Ada@Example.com", "acme", "Acme")
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let role: String = sqlx::query_scalar("SELECT role FROM memberships WHERE user_id = $1")
        .bind(user.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(role, "owner");
    let (entity, entity_id): (String, Uuid) =
        sqlx::query_as("SELECT entity, entity_id FROM change_log")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!((entity.as_str(), entity_id), ("member", user.as_uuid()));
    tx.rollback().await.unwrap();

    let email: String = sqlx::query_scalar("SELECT email FROM users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(email, "ada@example.com");
    let again = bootstrap(&pool, "bob@example.com", "acme", "Other")
        .await
        .unwrap_err();
    assert!(matches!(again, DbError::Conflict), "{again:?}");

    let (second, same_user) = bootstrap(&pool, "ada@example.com", "acme-2", "Acme Two")
        .await
        .unwrap();
    assert_ne!(second, workspace);
    assert_eq!(same_user, user, "one person can own several workspaces");
    let long = format!("{}@example.com", "a".repeat(150));
    let (_, owner) = bootstrap(&pool, &long, "long", "Long").await.unwrap();
    let name: String = sqlx::query_scalar("SELECT name FROM users WHERE id = $1")
        .bind(owner.as_uuid())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(name.len(), 100);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_second_account_at_the_same_provider_is_refused(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let h = start(pool, true).await;
    h.tokens().await;
    h.mock.claims.lock().unwrap()["sub"] = json!("google-sub-2");
    assert_eq!(
        h.sign_in("code-1").await.status(),
        403,
        "new Google account claiming the same email"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_parsed_redirect_is_what_reaches_the_provider(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let h = start(pool, true).await;
    let mut tabbed = request("code-1");
    tabbed.redirect_uri = "http://127.0.0.1:53111/call\tback".into();
    let response = h
        .http
        .post(format!("{}/auth/sign-in", h.base))
        .json(&tabbed)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let sent = h.mock.requests.lock().unwrap()[0]["redirect_uri"].clone();
    assert_eq!(sent, "http://127.0.0.1:53111/callback");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_session_ends_ninety_days_after_sign_in(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let h = start(pool.clone(), true).await;
    let tokens = h.tokens().await;
    sqlx::query("UPDATE sessions SET created_at = now() - interval '89 days'")
        .execute(&pool)
        .await
        .unwrap();
    let response = h.refresh(&tokens.refresh_token).await;
    assert_eq!(response.status(), 200, "still inside the 90 days");
    let renewed: Tokens = response.json().await.unwrap();
    let capped: bool = sqlx::query_scalar(
        "SELECT refresh_expires_at <= created_at + interval '90 days' FROM sessions",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(capped, "a refresh never reaches past day 90");

    sqlx::query("UPDATE sessions SET created_at = now() - interval '90 days 1 second'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        h.refresh(&renewed.refresh_token).await.status(),
        401,
        "the session ended at day 90"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn purge_drops_only_sessions_dead_for_a_week(pool: PgPool) {
    let (_, user) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let sessions = [
        ("live", "now() + interval '1 day'", "NULL"),
        ("expired-8d", "now() - interval '8 days'", "NULL"),
        (
            "revoked-8d",
            "now() + interval '1 day'",
            "now() - interval '8 days'",
        ),
        ("expired-6d", "now() - interval '6 days'", "NULL"),
        (
            "revoked-2d",
            "now() + interval '1 day'",
            "now() - interval '2 days'",
        ),
    ];
    for (name, expires, revoked) in sessions {
        let sql = format!(
            "INSERT INTO sessions (id, user_id, access_hash, refresh_hash, access_expires_at, \
             refresh_expires_at, revoked_at) VALUES ($1, $2, $3, $4, now(), {expires}, {revoked})"
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(Uuid::now_v7())
            .bind(user.as_uuid())
            .bind(sha256(&format!("{name}-access")))
            .bind(sha256(&format!("{name}-refresh")))
            .execute(&pool)
            .await
            .unwrap();
    }
    assert_eq!(server::purge_sessions(&pool).await.unwrap(), 2);
    let mut left: Vec<Vec<u8>> = sqlx::query_scalar("SELECT access_hash FROM sessions")
        .fetch_all(&pool)
        .await
        .unwrap();
    left.sort();
    let mut kept: Vec<Vec<u8>> = ["live", "expired-6d", "revoked-2d"]
        .iter()
        .map(|name| sha256(&format!("{name}-access")))
        .collect();
    kept.sort();
    assert_eq!(left, kept);
}

/// Sends `GET path` as if Caddy forwarded it for `client` until the first 429; returns how
/// many went through first and the 429's `Retry-After`.
async fn until_limited(h: &Harness, path: &str, client: Option<&str>) -> (usize, Option<u64>) {
    for sent in 0..300 {
        let mut request = h.http.get(format!("{}{path}", h.base));
        if let Some(client) = client {
            request = request.header("x-forwarded-for", client);
        }
        let response = request.send().await.unwrap();
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            let retry = response
                .headers()
                .get("retry-after")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse().ok());
            return (sent, retry);
        }
    }
    (300, None)
}

#[sqlx::test(migrations = "../../migrations")]
async fn auth_and_sync_are_rate_limited_per_client(pool: PgPool) {
    let h = start(pool, true).await;
    let (passed, retry) = until_limited(&h, "/auth/me", Some("203.0.113.7")).await;
    assert!((120..130).contains(&passed), "burst of 120, got {passed}");
    assert!(retry.is_some_and(|seconds| seconds >= 1), "{retry:?}");

    let (passed, _) = until_limited(&h, "/auth/me", Some("198.51.100.1, 203.0.113.8")).await;
    assert!(passed >= 120, "another client has its own budget: {passed}");
    let (passed, _) = until_limited(&h, "/sync?workspace=x", Some("203.0.113.7")).await;
    assert!(
        (120..130).contains(&passed),
        "sync has its own budget: {passed}"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn this_machine_is_never_rate_limited(pool: PgPool) {
    let h = start(pool, true).await;
    let (passed, _) = until_limited(&h, "/auth/me", None).await;
    assert_eq!(passed, 300);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_server_purges_dead_sessions_when_it_starts(pool: PgPool) {
    let (_, user) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO sessions (id, user_id, access_hash, refresh_hash, access_expires_at, \
         refresh_expires_at) VALUES ($1, $2, $3, $4, now(), now() - interval '8 days')",
    )
    .bind(Uuid::now_v7())
    .bind(user.as_uuid())
    .bind(sha256("dead-access"))
    .bind(sha256("dead-refresh"))
    .execute(&pool)
    .await
    .unwrap();
    let _h = start(pool.clone(), true).await;
    for _ in 0..50 {
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
            .fetch_one(&pool)
            .await
            .unwrap();
        if left == 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the dead session is still there after 5 s");
}

/// Google and Microsoft, both exchanging codes at the mock.
async fn start_both(pool: PgPool) -> Harness {
    let h = start(pool.clone(), false).await;
    let token_url = format!("{}/token", mock_base(&h).await);
    let mut google = OidcProvider::google("client-1".into(), "secret-1".into());
    google.token_url.clone_from(&token_url);
    let mut microsoft = OidcProvider::microsoft("ms-client".into(), None, "common");
    microsoft.token_url = token_url;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (stop, stopped) = oneshot::channel::<()>();
    tokio::spawn(server::serve(
        listener,
        pool,
        [google, microsoft],
        None,
        None,
        async {
            let _ = stopped.await;
        },
    ));
    Harness {
        base,
        _stop: stop,
        ..h
    }
}

/// A token endpoint sharing `h`'s mock state, so tests set claims on `h.mock`.
async fn mock_base(h: &Harness) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = Router::new()
        .route("/token", post(token_endpoint))
        .with_state(h.mock.clone());
    tokio::spawn(async move { axum::serve(listener, app).await });
    format!("http://{addr}")
}

fn microsoft_claims(email: &str) -> Value {
    let tenant = "72f988bf-86f1-41af-91ab-2d7cd011db47";
    json!({
        "iss": format!("https://login.microsoftonline.com/{tenant}/v2.0"), "tid": tenant,
        "aud": "ms-client", "sub": "ms-sub-1", "email": email, "xms_edov": true,
        "name": "Dana Scully", "exp": now() + 600, "nonce": "n-1",
    })
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_config_lists_both_providers_and_picks_one(pool: PgPool) {
    let h = start_both(pool.clone()).await;
    let get = |query: &'static str| {
        let url = format!("{}/auth/config{query}", h.base);
        let http = h.http.clone();
        async move { http.get(url).send().await.unwrap() }
    };
    let default: AuthConfig = get("").await.json().await.unwrap();
    assert_eq!(default.provider, Provider::Google);
    assert_eq!(default.available, [Provider::Google, Provider::Microsoft]);
    let microsoft: AuthConfig = get("?provider=microsoft").await.json().await.unwrap();
    assert_eq!(microsoft.provider, Provider::Microsoft);
    assert_eq!(microsoft.client_id, "ms-client");
    assert!(
        microsoft
            .authorize_url
            .starts_with("https://login.microsoftonline.com/common/")
    );
    let only_google = start(pool, true).await;
    let response = only_google
        .http
        .get(format!(
            "{}/auth/config?provider=microsoft",
            only_google.base
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 503, "Microsoft is not set up there");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_sign_in_meant_for_another_server_gets_nobody_in(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let h = start_at(pool, Some("https://loomis.example.com")).await;
    let ask = async |origin: &str, seed: Option<&str>| {
        let made = Sha256::digest(protocol::meant_for("seed-1", origin, ""));
        let request = SignInRequest {
            code_verifier: format!("{}{}", protocol::MEANT, URL_SAFE_NO_PAD.encode(made)),
            seed: seed.map(Into::into),
            ..request("code-1")
        };
        let url = format!("{}/auth/sign-in", h.base);
        h.http
            .post(url)
            .json(&request)
            .send()
            .await
            .unwrap()
            .status()
    };
    // What a server Ada also uses was given, and hands on.
    assert_eq!(ask("https://evil.example.com", Some("seed-1")).await, 421);
    assert_eq!(ask("http://loomis.example.com", Some("seed-1")).await, 421);
    assert_eq!(ask("https://loomis.example.com", Some("seed-2")).await, 421);
    assert_eq!(ask("https://loomis.example.com", None).await, 400);
    assert!(h.mock.requests.lock().unwrap().is_empty());
    assert_eq!(ask("https://loomis.example.com", Some("seed-1")).await, 200);
    // An app from before that.
    assert_eq!(h.sign_in("code-1").await.status(), 200);
}

fn microsoft_request(code: &str) -> SignInRequest {
    SignInRequest {
        provider: Provider::Microsoft,
        ..request(code)
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_invited_person_joins_on_first_sign_in_and_keeps_one_account(pool: PgPool) {
    let (workspace, _) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let dana = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, email, name) VALUES ($1, 'dana@example.com', 'dana')")
        .bind(dana)
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, 'member')")
        .bind(workspace.as_uuid())
        .bind(dana)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let h = start_both(pool.clone()).await;
    *h.mock.claims.lock().unwrap() = microsoft_claims("Dana@Example.com");
    let response = h
        .http
        .post(format!("{}/auth/sign-in", h.base))
        .json(&microsoft_request("code-1"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let tokens: Tokens = response.json().await.unwrap();
    assert_eq!(tokens.user.as_uuid(), dana);
    let me: Me = h.me(&tokens.access_token).await.json().await.unwrap();
    assert_eq!(me.name, "Dana Scully", "name from the first sign-in");
    assert_eq!(me.workspaces.len(), 1);

    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let logged: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT payload FROM change_log WHERE entity = 'member' AND entity_id = $1 ORDER BY sync_id",
    )
    .bind(dana)
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let Some(protocol::Row::Member(row)) = logged.last().map(|p| protocol::decode_row(p).unwrap())
    else {
        panic!("no member change logged on first sign-in");
    };
    assert!(!row.invited);
    assert_eq!(row.name, "Dana Scully");

    *h.mock.claims.lock().unwrap() = json!({
        "iss": "https://accounts.google.com", "aud": "client-1", "sub": "google-dana",
        "email": "dana@example.com", "email_verified": true, "name": "Someone Else",
        "exp": now() + 600, "nonce": "n-1",
    });
    assert_eq!(
        h.sign_in("code-1").await.status(),
        403,
        "Google does not run the mail of that address: whoever had it before may hold the account"
    );
    // Whoever reads that mail may add it.
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let mail: String = sqlx::query_scalar(
        "SELECT text_body FROM mail_outbox WHERE to_email = 'dana@example.com' \
         AND subject LIKE 'Confirm your Google%'",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let token = mail.split("/auth/account/").nth(1).unwrap();
    let token = token.split_whitespace().next().unwrap();
    let link = format!("{}/auth/account/{token}", h.base);
    assert_eq!(h.http.get(&link).send().await.unwrap().status(), 200);
    assert_eq!(
        h.sign_in("code-1").await.status(),
        403,
        "looking adds nothing"
    );
    let wrong = h.http.post(format!("{link}x")).send().await.unwrap();
    assert_eq!(wrong.status(), 404);
    assert_eq!(h.http.post(&link).send().await.unwrap().status(), 200);
    assert_eq!(
        h.http.post(&link).send().await.unwrap().status(),
        404,
        "once"
    );
    h.mock.claims.lock().unwrap()["hd"] = json!("example.com");
    let again = h.tokens().await;
    assert_eq!(
        again.user.as_uuid(),
        dana,
        "Google and Microsoft: one person, one user"
    );
    let me: Me = h.me(&again.access_token).await.json().await.unwrap();
    assert_eq!(
        me.name, "Dana Scully",
        "only the first sign-in names the account"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn github_signs_in_through_its_user_api(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let h = start_github(pool).await;
    let verifier = "v".repeat(43);
    let response = h
        .http
        .post(format!("{}/auth/sign-in", h.base))
        .json(&SignInRequest {
            provider: Provider::GitHub,
            code: "code-1".into(),
            code_verifier: verifier.clone(),
            redirect_uri: "http://127.0.0.1:53111/callback".into(),
            nonce: String::new(),
            device_name: "Ada's laptop".into(),
            seed: None,
        })
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let tokens: Tokens = response.json().await.unwrap();
    let me = h.me(&tokens.access_token).await;
    assert_eq!(me.status(), 200);
    let body = me.text().await.unwrap();
    assert!(body.contains("ada@example.com"), "{body}");
    // The exchange carried the client secret and the verifier GitHub is given.
    let requests = h.mock.requests.lock().unwrap().clone();
    let form = requests.last().unwrap();
    assert_eq!(
        form.get("client_secret").map(String::as_str),
        Some("gh-secret")
    );
    assert_eq!(
        form.get("code_verifier").map(String::as_str),
        Some(verifier.as_str())
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn signing_in_joins_no_workspace_that_asked_meanwhile(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (beta, _) = bootstrap(&pool, "eve@evil.example", "beta", "Beta")
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(beta.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let invite = "INSERT INTO invitations (id, workspace_id, email, role_id, token_hash, expires_at) \
                  SELECT gen_random_uuid(), $1, email, r.id, sha256(email::bytea), \
                         now() + interval '1 day' \
                  FROM roles r, unnest(ARRAY['ada@example.com', 'new@example.com']) email \
                  WHERE r.kind = 'member'";
    sqlx::query(invite)
        .bind(beta.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let h = start(pool, true).await;
    let ada: Me = h
        .me(&h.tokens().await.access_token)
        .await
        .json()
        .await
        .unwrap();
    let names: Vec<_> = ada.workspaces.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(names, ["Acme"], "Beta still waits for an answer");

    let mut claims = h.mock.claims.lock().unwrap().clone();
    claims["sub"] = json!("google-new");
    claims["email"] = json!("new@example.com");
    *h.mock.claims.lock().unwrap() = claims;
    // Google does not run that mail: whoever had the address before may hold the account.
    let link = format!("{}/auth/invite/new@example.com", h.base);
    assert_eq!(h.http.get(&link).send().await.unwrap().status(), 200);
    let early = h.sign_in("code-1").await;
    assert_eq!(early.status(), 403);
    assert!(early.text().await.unwrap().contains("invitation mail"));
    assert_eq!(h.http.post(&link).send().await.unwrap().status(), 200);
    let new: Me = h
        .me(&h.tokens().await.access_token)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        new.workspaces.len(),
        1,
        "someone in none joins by signing in"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_stranger_cannot_fill_the_memory_through_sign_in(pool: PgPool) {
    let h = start(pool, true).await;
    for path in ["auth/sign-in", "auth/google", "auth/refresh"] {
        let much = format!(r#"{{"code":"{}"}}"#, "x".repeat(20_000));
        let asked = h.http.post(format!("{}/{path}", h.base));
        let answer = asked
            .header("content-type", "application/json")
            .body(much)
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status(), 413, "{path}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_comes_back_with_another_account_confirms_the_address_just_before(pool: PgPool) {
    let (workspace, _) = bootstrap(&pool, "bo@example.com", "acme", "Acme")
        .await
        .unwrap();
    // Somebody who was here once, with an account they no longer use, is invited again.
    let ada = Uuid::now_v7();
    for sql in [
        "INSERT INTO users (id, email, name) VALUES ($1, 'ada@example.com', 'Ada')",
        "INSERT INTO identities (provider, subject, user_id) VALUES ('google', 'old', $1)",
    ] {
        sqlx::query(sql).bind(ada).execute(&pool).await.unwrap();
    }
    let invite = "INSERT INTO invitations (id, workspace_id, email, role_id, token_hash, expires_at) \
                  SELECT gen_random_uuid(), $1, 'ada@example.com', id, sha256('link'), \
                         now() + interval '7 days' \
                  FROM roles WHERE kind = 'member'";
    common::scoped_exec(&pool, workspace, invite, &[workspace.as_uuid()]).await;
    let h = start_github(pool.clone()).await;
    let sign_in = async || {
        let request = SignInRequest {
            provider: Provider::GitHub,
            nonce: String::new(),
            ..request("code-1")
        };
        let answer = h
            .http
            .post(format!("{}/auth/sign-in", h.base))
            .json(&request);
        answer.send().await.unwrap()
    };
    let early = sign_in().await;
    assert_eq!(early.status(), 403);
    assert!(early.text().await.unwrap().contains("invitation mail"));

    let link = format!("{}/auth/invite/link", h.base);
    assert_eq!(h.http.post(&link).send().await.unwrap().status(), 200);
    let age = "UPDATE invitations SET proven_at = now() - interval '61 minutes' \
               WHERE workspace_id = $1";
    common::scoped_exec(&pool, workspace, age, &[workspace.as_uuid()]).await;
    assert_eq!(sign_in().await.status(), 403, "too long ago");

    assert_eq!(h.http.post(&link).send().await.unwrap().status(), 200);
    let tokens: Tokens = sign_in().await.json().await.unwrap();
    assert_eq!(tokens.user.as_uuid(), ada);
    let me: Me = h.me(&tokens.access_token).await.json().await.unwrap();
    assert_eq!(me.workspaces.len(), 1);
}
