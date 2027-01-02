//! Google's account sheet: a statement that came through a phone (ADR 0012).
#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]

use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

use aws_lc_rs::{
    rand::SystemRandom,
    rsa::{KeyPair, KeySize},
    signature::{KeyPair as _, RSA_PKCS1_SHA256},
};
use axum::{Json, Router, http::StatusCode, response::IntoResponse, routing::get};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use protocol::{
    AuthConfig, MEANT, Made, Me, SessionRow, SignInNumber, StatementRequest, Tokens, meant_for,
};
use reqwest::{Client, Response};
use serde_json::{Value, json};
use server::{AccountSheet, OidcProvider, bootstrap};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::net::TcpListener;

const APP: &str = "web-1.apps.example";
const ANDROID: &str = "android-1.apps.example";

struct Google {
    key: KeyPair,
    /// How often the server asked for the keys.
    asked: Arc<AtomicU32>,
    url: String,
}

impl Google {
    async fn start(cache: &'static str) -> Self {
        let key = KeyPair::generate(KeySize::Rsa2048).unwrap();
        // An RSAPublicKey of 2048 bits in DER: two headers, a zero, `n`, a header, `e`.
        let public = key.public_key().as_ref();
        let (n, e) = (&public[9..265], &public[267..]);
        let text = |bytes: &[u8]| URL_SAFE_NO_PAD.encode(bytes);
        let keys = json!({"keys": [
            {"kid": "other", "kty": "EC", "alg": "ES256", "use": "sig"},
            {
                "kid": "key-1", "kty": "RSA", "alg": "RS256", "use": "sig",
                "n": text(n),
                "e": text(e),
            },
        ]});
        let asked = Arc::new(AtomicU32::new(0));
        let count = Arc::clone(&asked);
        let answer = move || async move {
            count.fetch_add(1, Ordering::SeqCst);
            ([("cache-control", cache)], Json(keys)).into_response()
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/keys", listener.local_addr().unwrap());
        let app = Router::new().route("/keys", get(answer));
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self { key, asked, url }
    }

    fn sign(&self, header: &Value, claims: &Value) -> String {
        let text = |value: &Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let signed = format!("{}.{}", text(header), text(claims));
        let mut signature = vec![0; self.key.public_modulus_len()];
        self.key
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                signed.as_bytes(),
                &mut signature,
            )
            .unwrap();
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature))
    }

    fn state(&self, claims: &Value) -> String {
        self.sign(&json!({"alg": "RS256", "kid": "key-1"}), claims)
    }
}

struct Server {
    base: String,
    http: Client,
}

impl Server {
    async fn start(pool: PgPool, sheet: Option<AccountSheet>) -> Self {
        let mut google = OidcProvider::google("client-1".into(), "secret-1".into());
        google.sheet = sheet;
        google.origin = Some("https://loomis.example.com".into());
        let github = OidcProvider::github("gh".into(), None, None);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(server::serve(
            listener,
            pool,
            [google, github],
            None,
            None,
            std::future::pending(),
        ));
        Self {
            base,
            http: Client::new(),
        }
    }

    async fn with(pool: PgPool, google: &Google) -> Self {
        let sheet = AccountSheet::new(APP.into(), ANDROID.into()).at(&google.url);
        Self::start(pool, Some(sheet)).await
    }

    async fn config(&self, provider: &str) -> AuthConfig {
        let url = format!("{}/auth/config?provider={provider}", self.base);
        self.http
            .get(url)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    async fn ask_number(&self) -> Response {
        let url = format!("{}/auth/google/number", self.base);
        self.http.post(url).send().await.unwrap()
    }

    async fn claims(&self) -> Value {
        let number: SignInNumber = self.ask_number().await.json().await.unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        json!({
            "iss": "https://accounts.google.com", "aud": APP, "azp": ANDROID, "sub": "sub-1",
            "email": "Ada@example.com", "email_verified": true, "name": "Ada Lovelace",
            "exp": now + 600, "nonce": number.nonce,
        })
    }

    async fn sign_in(&self, id_token: String) -> Response {
        self.sign_in_made(id_token, None).await
    }

    async fn sign_in_made(&self, id_token: String, made: Option<Made>) -> Response {
        let request = StatementRequest {
            id_token,
            device_name: "Pixel".into(),
            made,
        };
        let url = format!("{}/auth/google", self.base);
        self.http.post(url).json(&request).send().await.unwrap()
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, path: &str, access: &str) -> T {
        let url = format!("{}{path}", self.base);
        let asked = self.http.get(url).bearer_auth(access);
        asked.send().await.unwrap().json().await.unwrap()
    }
}

async fn invited(pool: &PgPool, email: &str) {
    bootstrap(pool, email, "acme", "Acme").await.unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_statement_signs_in_like_the_browser_does(pool: PgPool) {
    invited(&pool, "ada@example.com").await;
    let google = Google::start("public, max-age=3600").await;
    let server = Server::with(pool.clone(), &google).await;
    let answer = server.sign_in(google.state(&server.claims().await)).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let tokens: Tokens = answer.json().await.unwrap();
    let me: Me = server.get("/auth/me", &tokens.access_token).await;
    assert_eq!(
        (me.name.as_str(), me.email.as_str(), me.workspaces.len()),
        ("Ada Lovelace", "ada@example.com", 1)
    );
    let sessions: Vec<SessionRow> = server.get("/sessions", &tokens.access_token).await;
    assert_eq!(sessions[0].device, "Pixel");
    let workspace = me.workspaces[0].id;
    let audit: protocol::AuditPage = server
        .get(
            &format!("/workspaces/{workspace}/audit"),
            &tokens.access_token,
        )
        .await;
    let audit = format!("{:?}", audit.entries);
    assert!(audit.contains("Signed in with Google"), "{audit}");

    // Known by now, whatever the statement says about the email.
    let mut claims = server.claims().await;
    claims["email"] = json!("ada@new.example.com");
    let again = server.sign_in(google.state(&claims)).await;
    assert_eq!(again.json::<Tokens>().await.unwrap().user, tokens.user);
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_flaw_in_a_statement_is_refused(pool: PgPool) {
    invited(&pool, "ada@example.com").await;
    let google = Google::start("max-age=3600").await;
    let server = Server::with(pool.clone(), &google).await;
    for (claim, value) in [
        ("iss", json!("https://evil.example")),
        ("aud", json!("client-1")),
        ("aud", json!("someone-else")),
        ("aud", json!([APP, "someone-else"])),
        ("azp", json!("another-app")),
        ("azp", Value::Null),
        ("exp", json!(1_700_000_000)),
        ("email_verified", json!(false)),
        ("email_verified", Value::Null),
        ("nonce", json!("made-up")),
        ("nonce", json!("")),
        ("sub", json!("")),
    ] {
        let mut claims = server.claims().await;
        claims[claim] = value.clone();
        let status = server.sign_in(google.state(&claims)).await.status();
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{claim} = {value}");
    }

    let stranger = Google::start("max-age=3600").await;
    let claims = server.claims().await;
    let honest = google.state(&claims);
    let (signed, _) = honest.rsplit_once('.').unwrap();
    for (what, forged) in [
        ("another key's signature", stranger.state(&claims)),
        ("no signature", format!("{signed}.")),
        (
            "an unknown key",
            google.sign(&json!({"alg": "RS256", "kid": "key-2"}), &claims),
        ),
        (
            "a key of another kind",
            google.sign(&json!({"alg": "RS256", "kid": "other"}), &claims),
        ),
        (
            "another algorithm",
            google.sign(&json!({"alg": "none", "kid": "key-1"}), &claims),
        ),
        ("no statement", "nonsense".into()),
        ("one part too many", format!("{honest}.x")),
    ] {
        let status = server.sign_in(forged).await.status();
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{what}");
    }
    // None of them used the number up.
    assert_eq!(server.sign_in(honest).await.status(), StatusCode::OK);
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(sessions, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_statement_meant_for_another_server_gets_nobody_in(pool: PgPool) {
    invited(&pool, "ada@example.com").await;
    let google = Google::start("max-age=3600").await;
    let server = Server::with(pool, &google).await;
    let mut claims = server.claims().await;
    let number = claims["nonce"].as_str().unwrap().to_owned();
    let made = |seed: &str| {
        Some(Made {
            seed: seed.into(),
            number: number.clone(),
        })
    };
    let mut state = |origin: &str| {
        let nonce = Sha256::digest(meant_for("seed-1", origin, &number));
        claims["nonce"] = json!(format!("{MEANT}{}", URL_SAFE_NO_PAD.encode(nonce)));
        google.state(&claims)
    };
    // What another server got out of Ada's phone with a number it had asked for here.
    let stolen = state("https://evil.example.com");
    let refused = server.sign_in_made(stolen.clone(), made("seed-1")).await;
    assert_eq!(refused.status(), StatusCode::MISDIRECTED_REQUEST);
    assert_eq!(
        server.sign_in(stolen).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let honest = state("https://loomis.example.com");
    let answer = server.sign_in_made(honest.clone(), made("seed-2")).await;
    assert_eq!(answer.status(), StatusCode::MISDIRECTED_REQUEST);
    let answer = server.sign_in_made(honest.clone(), made("seed-1")).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let again = server.sign_in_made(honest, made("seed-1")).await;
    assert_eq!(again.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_statement_works_once(pool: PgPool) {
    invited(&pool, "ada@example.com").await;
    let google = Google::start("max-age=3600").await;
    let server = Server::with(pool, &google).await;
    let statement = google.state(&server.claims().await);
    let both = tokio::join!(
        server.sign_in(statement.clone()),
        server.sign_in(statement.clone())
    );
    let mut both = [both.0.status(), both.1.status()];
    both.sort();
    assert_eq!(both, [StatusCode::OK, StatusCode::UNAUTHORIZED]);
    let third = server.sign_in(statement).await.status();
    assert_eq!(third, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../../migrations")]
async fn someone_nobody_invited_is_refused(pool: PgPool) {
    invited(&pool, "bob@example.com").await;
    let google = Google::start("max-age=3600").await;
    let server = Server::with(pool, &google).await;
    let answer = server.sign_in(google.state(&server.claims().await)).await;
    assert_eq!(answer.status(), StatusCode::FORBIDDEN);
}

#[sqlx::test(migrations = "../../migrations")]
async fn googles_keys_are_kept_as_long_as_google_says(pool: PgPool) {
    invited(&pool, "ada@example.com").await;
    for (cache, asked) in [("public, max-age=3600, no-transform", 1), ("no-cache", 3)] {
        let google = Google::start(cache).await;
        let server = Server::with(pool.clone(), &google).await;
        for _ in 0..3 {
            let statement = google.state(&server.claims().await);
            assert_eq!(server.sign_in(statement).await.status(), StatusCode::OK);
        }
        assert_eq!(google.asked.load(Ordering::SeqCst), asked, "{cache}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn without_googles_keys_nobody_is_let_in(pool: PgPool) {
    invited(&pool, "ada@example.com").await;
    let mut google = Google::start("max-age=3600").await;
    google.url = google.url.replace("/keys", "/gone");
    let server = Server::with(pool, &google).await;
    let answer = server.sign_in(google.state(&server.claims().await)).await;
    assert_eq!(answer.status(), StatusCode::BAD_GATEWAY);
}

#[sqlx::test(migrations = "../../migrations")]
async fn phones_learn_whether_the_sheet_can_be_used(pool: PgPool) {
    let google = Google::start("max-age=3600").await;
    let with = Server::with(pool.clone(), &google).await;
    let config = with.config("google").await;
    assert_eq!(config.app_client_id.as_deref(), Some(APP));
    assert_eq!(config.client_id, "client-1", "the browser keeps its own");
    assert_eq!(with.config("github").await.app_client_id, None);

    let without = Server::start(pool, None).await;
    assert_eq!(without.config("google").await.app_client_id, None);
    let refused = StatusCode::SERVICE_UNAVAILABLE;
    assert_eq!(without.ask_number().await.status(), refused);
    let statement = google.state(&with.claims().await);
    assert_eq!(without.sign_in(statement).await.status(), refused);
}
