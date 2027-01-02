use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use crate::{Auth, Cache, TokenStore};
use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
use domain::UserId;
use protocol::{RefreshRequest, Tokens};
use tokio::{net::TcpListener, sync::mpsc};
use uuid::Uuid;

use super::*;

type Script = Arc<Mutex<(VecDeque<Result<Tokens, StatusCode>>, Vec<String>)>>;

fn tokens(access: &str, refresh: &str, expires_in: u32) -> Tokens {
    Tokens {
        user: UserId::from_uuid(Uuid::from_u128(1)),
        access_token: access.into(),
        access_expires_in: expires_in,
        refresh_token: refresh.into(),
    }
}

async fn refresh(
    State(script): State<Script>,
    Json(request): Json<RefreshRequest>,
) -> Result<Json<Tokens>, StatusCode> {
    let mut script = script.lock().unwrap();
    script.1.push(request.refresh_token);
    script
        .0
        .pop_front()
        .unwrap_or(Err(StatusCode::UNAUTHORIZED))
        .map(Json)
}

/// A server whose refresh endpoint answers from `replies`, then 401.
async fn fake(replies: Vec<Result<Tokens, StatusCode>>) -> (Auth, Script) {
    let script: Script = Arc::new(Mutex::new((replies.into(), Vec::new())));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new()
        .route("/auth/refresh", post(refresh))
        .with_state(Arc::clone(&script));
    tokio::spawn(async move { axum::serve(listener, app).await });
    (Auth::new(&base).unwrap(), script)
}

fn store() -> Arc<TokenStore> {
    let store: Arc<keyring_core::CredentialStore> = keyring_core::mock::Store::new().unwrap();
    Arc::new(TokenStore::new(&store, "default@http://127.0.0.1").unwrap())
}

#[test]
fn refreshes_at_four_fifths_of_the_lifetime() {
    assert_eq!(refresh_after(3_600), Duration::from_mins(48));
    assert_eq!(refresh_after(1), Duration::from_millis(800));
    assert_eq!(refresh_after(0), Duration::ZERO);
}

#[tokio::test]
async fn refreshes_before_expiry_and_keeps_the_new_refresh_token() {
    let (auth, script) = fake(vec![
        Ok(tokens("a2", "r2", 1)),
        Ok(tokens("a3", "r3", 3_600)),
    ])
    .await;
    let tokens = store();
    let (fresh, mut access) = mpsc::unbounded_channel();
    let task = tokio::spawn({
        let tokens = Arc::clone(&tokens);
        async move { keep_fresh(&auth, &tokens, "r1".into(), 1, &fresh, &Notify::new()).await }
    });
    let started = Instant::now();
    assert_eq!(access.recv().await.as_deref(), Some("a2"));
    assert!(
        started.elapsed() >= Duration::from_millis(700),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(access.recv().await.as_deref(), Some("a3"));
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(script.lock().unwrap().1, ["r1", "r2"]);
    assert_eq!(tokens.load().unwrap().as_deref(), Some("r3"));
    task.abort();
}

#[tokio::test]
async fn a_refused_refresh_signs_out() {
    let (auth, _) = fake(vec![Err(StatusCode::UNAUTHORIZED)]).await;
    let (fresh, mut access) = mpsc::unbounded_channel();
    let ended = keep_fresh(&auth, &store(), "r1".into(), 0, &fresh, &Notify::new()).await;
    assert_eq!(ended, Ended::SignedOut);
    drop(fresh);
    assert_eq!(access.recv().await, None);
}

#[tokio::test]
async fn a_failing_server_is_retried() {
    let (auth, script) = fake(vec![
        Err(StatusCode::SERVICE_UNAVAILABLE),
        Ok(tokens("a2", "r2", 3_600)),
    ])
    .await;
    let (fresh, mut access) = mpsc::unbounded_channel();
    let tokens = store();
    let task = tokio::spawn({
        let tokens = Arc::clone(&tokens);
        async move { keep_fresh(&auth, &tokens, "r1".into(), 0, &fresh, &Notify::new()).await }
    });
    let started = Instant::now();
    assert_eq!(access.recv().await.as_deref(), Some("a2"));
    assert!(started.elapsed() >= FIRST_RETRY / 2);
    assert_eq!(script.lock().unwrap().1, ["r1", "r1"]);
    task.abort();
}

#[tokio::test]
async fn stops_when_nobody_listens() {
    let (auth, _) = fake(vec![Ok(tokens("a2", "r2", 3_600))]).await;
    let (fresh, access) = mpsc::unbounded_channel();
    drop(access);
    let ended = keep_fresh(&auth, &store(), "r1".into(), 0, &fresh, &Notify::new()).await;
    assert_eq!(ended, Ended::Dropped);
}

#[test]
fn forgetting_clears_the_token_and_the_cache() {
    let tokens = store();
    tokens.save("r1").unwrap();
    let path = std::env::temp_dir().join(format!("loomis-app-{}.sqlite", Uuid::now_v7()));
    drop(Cache::open(&path).unwrap());
    forget(&tokens, Some(&path), false).unwrap();
    assert_eq!(tokens.load().unwrap(), None);
    assert!(!path.exists());
    forget(&tokens, Some(&path), false).unwrap();
}

#[tokio::test]
async fn bad_request_and_forbidden_also_sign_out() {
    for status in [StatusCode::BAD_REQUEST, StatusCode::FORBIDDEN] {
        let (auth, _) = fake(vec![Err(status)]).await;
        let (fresh, _access) = mpsc::unbounded_channel();
        let ended = keep_fresh(&auth, &store(), "r1".into(), 0, &fresh, &Notify::new()).await;
        assert_eq!(ended, Ended::SignedOut, "{status}");
    }
}

#[tokio::test]
async fn a_wake_refreshes_at_once() {
    let (auth, script) = fake(vec![Ok(tokens("a2", "r2", 3_600))]).await;
    let (fresh, mut access) = mpsc::unbounded_channel();
    let wake = Arc::new(Notify::new());
    let task = tokio::spawn({
        let wake = Arc::clone(&wake);
        async move { keep_fresh(&auth, &store(), "r1".into(), 3_600, &fresh, &wake).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        access.try_recv().is_err(),
        "the timer alone waits 48 minutes"
    );
    wake.notify_one();
    let renewed = tokio::time::timeout(Duration::from_secs(2), access.recv()).await;
    assert_eq!(renewed.unwrap().as_deref(), Some("a2"));
    assert_eq!(script.lock().unwrap().1, ["r1"]);
    task.abort();
}

#[test]
fn forgetting_wipes_the_cache_even_when_the_token_store_fails() {
    let creds: Arc<keyring_core::CredentialStore> = keyring_core::mock::Store::new().unwrap();
    let tokens = TokenStore::new(&creds, "default@http://127.0.0.1").unwrap();
    tokens.save("r1").unwrap();
    let entry =
        keyring_core::Entry::new_in_store(&creds, "Loomis", "default@http://127.0.0.1").unwrap();
    entry
        .as_any()
        .downcast_ref::<keyring_core::mock::Cred>()
        .unwrap()
        .set_error(keyring_core::Error::NoStorageAccess("locked".into()));
    let path = std::env::temp_dir().join(format!("loomis-app-{}.sqlite", Uuid::now_v7()));
    drop(Cache::open(&path).unwrap());
    assert!(forget(&tokens, Some(&path), false).is_err());
    assert!(
        !path.exists(),
        "cache wiped although the token store failed"
    );
}

#[test]
fn each_server_workspace_and_user_gets_its_own_cache() {
    let dir = Path::new("C:/data/Loomis/default");
    let (w1, w2) = (
        WorkspaceId::from_uuid(Uuid::from_u128(1)),
        WorkspaceId::from_uuid(Uuid::from_u128(2)),
    );
    let (u1, u2) = (
        UserId::from_uuid(Uuid::from_u128(3)),
        UserId::from_uuid(Uuid::from_u128(4)),
    );
    let a = cache_path(dir, "https://loomis.example", w1, u1);
    assert_eq!(a, cache_path(dir, "https://loomis.example", w1, u1));
    assert_eq!(a.parent(), Some(dir));
    let name = a.file_name().unwrap().to_str().unwrap();
    assert_eq!(name.len(), "0123456789abcdef0123456789abcdef.sqlite".len());
    assert!(name.ends_with(".sqlite"));
    let others = [
        cache_path(dir, "https://staging.example", w1, u1),
        cache_path(dir, "https://loomis.example", w2, u1),
        cache_path(dir, "https://loomis.example", w1, u2),
    ];
    for other in &others {
        assert_ne!(&a, other);
    }
}

#[test]
fn a_trailing_slash_is_the_same_server() {
    let dir = Path::new("C:/data/Loomis/default");
    let (w, u) = (
        WorkspaceId::from_uuid(Uuid::from_u128(1)),
        UserId::from_uuid(Uuid::from_u128(2)),
    );
    assert_eq!(
        cache_path(dir, "https://loomis.example/", w, u),
        cache_path(dir, "https://loomis.example", w, u)
    );
}
