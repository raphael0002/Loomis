#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{Form, Json, Router, extract::State, http::StatusCode, routing::post};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use client::{Auth, AuthError};
use protocol::Me;
use serde_json::{Value, json};
use server::{OidcProvider, bootstrap};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::net::TcpListener;

/// What the fake provider learned from the authorize request.
struct Grant {
    challenge: String,
    nonce: String,
    redirect: String,
}

/// Grants keyed by the code the fake provider issued.
#[derive(Clone, Default)]
struct Provider {
    issued: Arc<Mutex<HashMap<String, Grant>>>,
}

async fn token(
    State(provider): State<Provider>,
    Form(form): Form<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    let Some(Grant {
        challenge,
        nonce,
        redirect,
    }) = provider.issued.lock().unwrap().remove(&form["code"])
    else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid_grant"})),
        );
    };
    let verified =
        URL_SAFE_NO_PAD.encode(Sha256::digest(form["code_verifier"].as_bytes())) == challenge;
    if !verified || form["redirect_uri"] != redirect || form["client_secret"] != "secret-1" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid_grant"})),
        );
    }
    let exp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 600;
    let claims = json!({
        "iss": "https://accounts.google.com", "aud": "client-1", "sub": "sub-1",
        "email": "ada@example.com", "email_verified": true, "exp": exp, "nonce": nonce,
    });
    let jwt = format!("e30.{}.sig", URL_SAFE_NO_PAD.encode(claims.to_string()));
    (StatusCode::OK, Json(json!({"id_token": jwt})))
}

async fn start(pool: PgPool) -> (String, Provider) {
    start_at(pool, None).await
}

/// `origin` is where that server thinks it is reached, if not where it is.
async fn start_at(pool: PgPool, origin: Option<&str>) -> (String, Provider) {
    let provider = Provider::default();
    let provider_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let provider_addr = provider_listener.local_addr().unwrap();
    let app = Router::new()
        .route("/token", post(token))
        .with_state(provider.clone());
    tokio::spawn(async move { axum::serve(provider_listener, app).await });

    let mut google = OidcProvider::google("client-1".into(), "secret-1".into());
    google.authorize_url = format!("http://{provider_addr}/authorize");
    google.token_url = format!("http://{provider_addr}/token");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    google.origin = Some(origin.unwrap_or(&base).into());
    tokio::spawn(server::serve(
        listener,
        pool,
        Some(google),
        None,
        None,
        std::future::pending(),
    ));
    (base, provider)
}

/// Plays the browser: reads the authorize URL, "consents", and follows the redirect.
fn browser(provider: Provider, forged_first: bool) -> impl FnOnce(&str) -> std::io::Result<()> {
    move |url: &str| {
        let url = reqwest::Url::parse(url).unwrap();
        let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
        assert_eq!(query["code_challenge_method"], "S256");
        assert_eq!(query["client_id"], "client-1");
        let redirect = query["redirect_uri"].clone();
        provider.issued.lock().unwrap().insert(
            "code-1".into(),
            Grant {
                challenge: query["code_challenge"].clone(),
                nonce: query["nonce"].clone(),
                redirect: redirect.clone(),
            },
        );
        let state = query["state"].clone();
        tokio::spawn(async move {
            if forged_first {
                let _ = reqwest::get(format!("{redirect}?code=stolen&state=forged")).await;
            }
            let _ = reqwest::get(format!("{redirect}?code=code-1&state={state}")).await;
        });
        Ok(())
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn signs_in_through_the_browser_and_refreshes(pool: PgPool) {
    let (_, user) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (base, provider) = start(pool).await;
    let auth = Auth::new(&base).unwrap();

    let (tokens, signed) = auth
        .sign_in(
            protocol::Provider::Google,
            "Ada's laptop",
            browser(provider, false),
        )
        .await
        .unwrap();
    assert_eq!(tokens.user, user);
    let me: Me = reqwest::Client::new()
        .get(format!("{base}/auth/me"))
        .bearer_auth(&tokens.access_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me.email, "ada@example.com");
    assert_eq!(auth.me(&tokens.access_token).await.unwrap(), me);
    assert_eq!(signed, me);
    assert_eq!(me.workspaces.len(), 1);
    assert!(matches!(
        auth.me("not-a-token").await,
        Err(AuthError::Server(401))
    ));

    let renewed = auth.refresh(&tokens.refresh_token).await.unwrap();
    assert_ne!(renewed.access_token, tokens.access_token);
    // As if that reply never arrived: the same token gets another pair for a short while.
    let again = auth.refresh(&tokens.refresh_token).await.unwrap();
    assert_ne!(again.access_token, renewed.access_token);
    assert!(auth.me(&again.access_token).await.is_ok());
    assert!(matches!(
        auth.refresh("not-a-token").await,
        Err(AuthError::Server(401))
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_server_with_another_address_says_so(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (base, provider) = start_at(pool, Some("https://loomis.example.com")).await;
    let auth = Auth::new(&base).unwrap();
    let signed = auth.sign_in(
        protocol::Provider::Google,
        "laptop",
        browser(provider, false),
    );
    assert!(matches!(signed.await, Err(AuthError::OtherAddress)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn sign_out_ends_the_session(pool: PgPool) {
    bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (base, provider) = start(pool).await;
    let auth = Auth::new(&base).unwrap();
    let (tokens, _) = auth
        .sign_in(
            protocol::Provider::Google,
            "laptop",
            browser(provider, false),
        )
        .await
        .unwrap();
    auth.sign_out(&tokens.access_token).await.unwrap();
    assert!(matches!(
        auth.refresh(&tokens.refresh_token).await,
        Err(AuthError::Server(401))
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_forged_callback_does_not_end_sign_in(pool: PgPool) {
    let (_, user) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (base, provider) = start(pool.clone()).await;
    let auth = Auth::new(&base).unwrap();
    let (tokens, _) = auth
        .sign_in(
            protocol::Provider::Google,
            "laptop",
            browser(provider, true),
        )
        .await
        .unwrap();
    assert_eq!(tokens.user, user);
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(sessions, 1, "the forged code never reached the server");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_uninvited_account_is_refused(pool: PgPool) {
    bootstrap(&pool, "bob@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (base, provider) = start(pool).await;
    let result = Auth::new(&base)
        .unwrap()
        .sign_in(
            protocol::Provider::Google,
            "laptop",
            browser(provider, false),
        )
        .await;
    assert!(
        matches!(result, Err(AuthError::Server(403))),
        "{:?}",
        result.err()
    );
}
