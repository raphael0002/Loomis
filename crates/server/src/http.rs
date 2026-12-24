//! HTTP surface: health, metrics, sign-in, the sync socket and attachments. `/metrics` is for the VM's
//! monitoring only; Caddy does not expose it publicly.
use std::{
    future::Future,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    extract::{
        ConnectInfo, DefaultBodyLimit, FromRequestParts, Path, Query, Request, State,
        WebSocketUpgrade,
    },
    http::{StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    serve::ListenerExt,
};
use domain::{ATTACHMENT_MAX_BYTES, UserId, WorkspaceId};
use protocol::{AuthConfig, MAX_FRAME, Me, Provider, RefreshRequest, SignInRequest, Tokens};
use serde::Deserialize;
use sqlx::PgPool;
use tokio::net::TcpListener;
use uuid::Uuid;

use crate::{
    auth::{self, AuthError, OidcProvider},
    db,
    files::{self, Signer},
    limit::{self, Limiter},
    sync::{Connection, Hub},
    view::View,
};

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) pool: PgPool,
    started: Instant,
    providers: Arc<[OidcProvider]>,
    http: reqwest::Client,
    pub(crate) hub: Arc<Hub>,
    pub(crate) signer: Arc<Signer>,
}

/// Serves until `shutdown` resolves, then drains in-flight requests. Sign-in offers `providers`
/// in order, the first being the default; none turns sign-in off.
pub async fn serve(
    listener: TcpListener,
    pool: PgPool,
    providers: impl IntoIterator<Item = OidcProvider>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let state = AppState {
        pool,
        started: Instant::now(),
        providers: providers.into_iter().collect(),
        http: auth::http_client().map_err(std::io::Error::other)?,
        hub: Arc::new(Hub::new()),
        signer: Arc::new(Signer::new()?),
    };
    let (auth_limit, sync_limit, files_limit, hooks_limit, api_limit) = (
        Arc::new(per_client()),
        Arc::new(per_client()),
        Arc::new(per_client()),
        Arc::new(hooks()),
        Arc::new(per_client()),
    );
    let auth = Router::new()
        .route("/auth/config", get(auth_config))
        .route("/auth/sign-in", post(sign_in))
        .route("/auth/refresh", post(refresh))
        .route("/auth/sign-out", post(sign_out))
        .route("/auth/me", get(me))
        .route("/auth/invite/{token}", get(invite_link))
        .route_layer(middleware::from_fn_with_state(
            Arc::clone(&auth_limit),
            limited,
        ));
    let sockets =
        Router::new()
            .route("/sync", get(sync))
            .route_layer(middleware::from_fn_with_state(
                Arc::clone(&sync_limit),
                limited,
            ));
    // The body limit refuses a larger upload before it is read.
    let attachments = Router::new()
        .route("/attachments", post(files::upload))
        .route("/attachments/{id}/link", get(files::link))
        .route("/files/{id}", get(files::download))
        .layer(DefaultBodyLimit::max(ATTACHMENT_MAX_BYTES))
        .route_layer(middleware::from_fn_with_state(
            Arc::clone(&files_limit),
            limited,
        ));
    let api = api_routes(Arc::clone(&api_limit));
    // GitHub signs each delivery; the limit, and the handler's own caps on size, time and large
    // bodies at once, bound what an unsigned flood costs.
    let hooks = Router::new()
        .route("/github/{repo}", post(crate::github::hook))
        .route_layer(middleware::from_fn_with_state(
            Arc::clone(&hooks_limit),
            limited,
        ));
    let housekeeping = housekeeping(
        state.pool.clone(),
        [auth_limit, sync_limit, files_limit, hooks_limit, api_limit],
    );
    let jobs = crate::jobs::work(state.pool.clone());
    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/metrics", get(metrics))
        .merge(auth)
        .merge(sockets)
        .merge(attachments)
        .merge(hooks)
        .merge(api)
        .with_state(state);
    // Sync frames are small and latency-bound: never let Nagle hold one back.
    let listener = listener.tap_io(|stream| {
        if let Err(error) = stream.set_nodelay(true) {
            tracing::debug!(%error, "could not set TCP_NODELAY");
        }
    });
    let serving = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown);
    // Housekeeping and jobs live in this future, so it stops with the server however the server stops.
    tokio::select! {
        served = serving => served,
        never = housekeeping => match never {},
        never = jobs => match never {},
    }
}

/// The routes of the public API and of the app's Settings, under the per-client limit.
fn api_routes(limit: Arc<Limiter>) -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/tokens",
            get(crate::api::list_tokens).post(crate::api::create_token),
        )
        .route("/api/v1/tokens/{id}", delete(crate::api::revoke_token))
        .route(
            "/api/v1/workspaces/{workspace}/issues",
            get(crate::api::list_issues).post(crate::api::create_issue),
        )
        .route(
            "/api/v1/workspaces/{workspace}/issues/{id}",
            get(crate::api::get_issue).patch(crate::api::update_issue),
        )
        .route(
            "/api/v1/workspaces/{workspace}/projects/{project}/import",
            post(crate::api::import_issues),
        )
        .route(
            "/workspaces/{workspace}/audit",
            get(crate::settings::audit_page),
        )
        .route(
            "/workspaces/{workspace}/audit/export",
            get(crate::settings::audit_export),
        )
        .route_layer(middleware::from_fn_with_state(limit, limited))
}

/// Sized for an office of about 40 people behind one address all starting the app at once.
fn per_client() -> Limiter {
    Limiter::new(120, 2)
}

/// GitHub delivers every workspace's hooks from a few shared addresses and does not retry a
/// refused delivery on its own, so the bucket is wide; with the body cap it still bounds what a
/// burst holds in memory (200 x 2 MB, and the few large ones `github` lets in).
fn hooks() -> Limiter {
    Limiter::new(200, 20)
}

async fn limited(
    State(limiter): State<Arc<Limiter>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    if let Some(client) = limit::client_key(peer, request.headers())
        && let Err(wait) = limiter.check(client, Instant::now())
    {
        let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, seconds.to_string())],
            "too many requests",
        )
            .into_response();
    }
    next.run(request).await
}

/// Every minute: forget refilled rate-limit buckets. Every hour: purge dead sessions.
async fn housekeeping(pool: PgPool, limiters: [Arc<Limiter>; 5]) -> std::convert::Infallible {
    const SWEEP: Duration = Duration::from_secs(60);
    const SWEEPS_PER_PURGE: u32 = 60;
    let mut ticks = tokio::time::interval(SWEEP);
    let mut sweep = 0_u32;
    loop {
        sweep = (sweep + 1) % SWEEPS_PER_PURGE;
        ticks.tick().await;
        for limiter in &limiters {
            limiter.sweep(Instant::now());
        }
        if sweep == 1 {
            match auth::purge_sessions(&pool).await {
                Ok(0) => {}
                Ok(purged) => tracing::info!(purged, "dead sessions purged"),
                Err(error) => tracing::warn!(%error, "session purge failed"),
            }
        }
    }
}

async fn healthz(State(state): State<AppState>) -> (StatusCode, &'static str) {
    match sqlx::query_scalar!(r#"SELECT 1 AS "one!""#)
        .fetch_one(&state.pool)
        .await
    {
        Ok(_) => (StatusCode::OK, "ok"),
        Err(error) => {
            tracing::warn!(%error, "health check failed");
            (StatusCode::SERVICE_UNAVAILABLE, "database unavailable")
        }
    }
}

async fn metrics(State(state): State<AppState>) -> impl IntoResponse {
    let body = format!(
        "# TYPE loomis_up gauge\nloomis_up 1\n\
         # TYPE loomis_uptime_seconds gauge\nloomis_uptime_seconds {}\n\
         # TYPE loomis_db_connections gauge\n\
         loomis_db_connections{{state=\"idle\"}} {}\n\
         loomis_db_connections{{state=\"open\"}} {}\n",
        state.started.elapsed().as_secs(),
        state.pool.num_idle(),
        state.pool.size(),
    );
    ([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], body)
}

#[derive(Deserialize)]
struct ConfigQuery {
    provider: Option<Provider>,
}

/// The provider asked for, else the default one.
fn provider(state: &AppState, kind: Option<Provider>) -> Result<&OidcProvider, AuthError> {
    let mut providers = state.providers.iter();
    match kind {
        Some(kind) => providers.find(|p| p.kind == kind),
        None => providers.next(),
    }
    .ok_or(AuthError::NotConfigured)
}

async fn auth_config(
    State(state): State<AppState>,
    Query(query): Query<ConfigQuery>,
) -> Result<Json<AuthConfig>, AuthError> {
    let chosen = provider(&state, query.provider)?;
    Ok(Json(AuthConfig {
        provider: chosen.kind,
        authorize_url: chosen.authorize_url.clone(),
        client_id: chosen.client_id.clone(),
        available: state.providers.iter().map(|p| p.kind).collect(),
        redirect: chosen.redirect.clone(),
    }))
}

async fn sign_in(
    State(state): State<AppState>,
    Json(request): Json<SignInRequest>,
) -> Result<Json<Tokens>, AuthError> {
    let chosen = provider(&state, Some(request.provider))?;
    Ok(Json(
        auth::sign_in(&state.pool, &state.hub, &state.http, chosen, request).await?,
    ))
}

async fn refresh(
    State(state): State<AppState>,
    Json(request): Json<RefreshRequest>,
) -> Result<Json<Tokens>, AuthError> {
    Ok(Json(
        auth::refresh(&state.pool, &state.hub, &request.refresh_token).await?,
    ))
}

async fn sign_out(
    State(state): State<AppState>,
    session: Authenticated,
) -> Result<StatusCode, AuthError> {
    auth::sign_out(&state.pool, &state.hub, session.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn me(State(state): State<AppState>, session: Authenticated) -> Result<Json<Me>, AuthError> {
    Ok(Json(auth::me(&state.pool, session.user).await?))
}

/// Opens an invite link: says how to join. The token grants nothing
/// itself; signing in with the invited email does.
async fn invite_link(State(state): State<AppState>, Path(token): Path<String>) -> Response {
    match opened_invite(&state, &token).await {
        Ok(Some((workspace, email))) => page(
            StatusCode::OK,
            "Your invite is ready",
            &format!(
                "Open Loomis and sign in with <strong>{}</strong> to join {}.",
                crate::mail::escape(&email),
                crate::mail::escape(&workspace)
            ),
        ),
        Ok(None) => page(
            StatusCode::NOT_FOUND,
            "This invite link is not valid",
            "It may have expired, or been used or cancelled. Ask whoever invited you to send it again.",
        ),
        Err(error) => {
            tracing::warn!(%error, "invite link failed");
            page(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Something went wrong",
                "Try again in a moment.",
            )
        }
    }
}

/// The workspace and email of a live invite token, marking it opened; `None` for an unknown or
/// expired one.
async fn opened_invite(
    state: &AppState,
    token: &str,
) -> Result<Option<(String, String)>, db::DbError> {
    if let Some(found) = crate::invite::by_link(&state.pool, token).await? {
        return Ok(Some(found));
    }
    // Links from before invitations were their own table.
    let hash = auth::hash_token(token);
    let found = sqlx::query!(
        r#"SELECT workspace_id, user_id, expires_at <= now() AS "expired!"
           FROM invite_tokens WHERE token_hash = $1"#,
        &hash
    )
    .fetch_optional(&state.pool)
    .await?;
    let Some(found) = found else {
        return Ok(None);
    };
    if found.expired {
        return Ok(None);
    }
    let mut tx = db::begin_read(&state.pool, WorkspaceId::from_uuid(found.workspace_id)).await?;
    let workspace = sqlx::query_scalar!("SELECT name FROM workspaces")
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    let email = sqlx::query_scalar!("SELECT email FROM users WHERE id = $1", found.user_id)
        .fetch_one(&state.pool)
        .await?;
    sqlx::query!(
        "UPDATE invite_tokens SET opened_at = COALESCE(opened_at, now()) WHERE token_hash = $1",
        &hash
    )
    .execute(&state.pool)
    .await?;
    Ok(Some((workspace, email)))
}

/// A small page in the app's colours; `body` is already escaped HTML.
fn page(status: StatusCode, title: &str, body: &str) -> Response {
    let html = format!(
        r#"<!doctype html>
<html><head><meta charset="utf-8"><title>{title}</title></head>
<body style="margin:0;background:#F4F4F5;font-family:Segoe UI,Helvetica,Arial,sans-serif;color:#18181B">
  <div style="max-width:440px;margin:15vh auto;background:#FFFFFF;border:1px solid #E4E4E7;border-radius:12px;padding:32px">
    <div style="font-size:13px;letter-spacing:.08em;text-transform:uppercase;color:#71717A">Loomis</div>
    <h1 style="font-size:20px;margin:12px 0 8px">{title}</h1>
    <p style="font-size:14px;line-height:1.5;color:#3F3F46;margin:0">{body}</p>
  </div>
</body></html>"#,
        title = crate::mail::escape(title),
    );
    (
        status,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        html,
    )
        .into_response()
}

#[derive(Deserialize)]
struct SyncQuery {
    workspace: WorkspaceId,
}

/// Opens the sync socket for one workspace the caller is an active member of.
async fn sync(
    // First: a plain GET is refused before any database work.
    upgrade: WebSocketUpgrade,
    State(state): State<AppState>,
    session: Authenticated,
    Query(query): Query<SyncQuery>,
) -> Result<Response, AuthError> {
    let mut tx = db::begin_read(&state.pool, query.workspace).await?;
    let view = View::load(&mut tx, session.user, Some(session.id))
        .await?
        .ok_or(AuthError::NotMember)?;
    tx.commit().await?;
    let connection = Connection::new(
        state.pool,
        state.hub,
        query.workspace,
        session.id,
        session.user,
        view,
    );
    Ok(upgrade
        .max_message_size(MAX_FRAME)
        .max_frame_size(MAX_FRAME)
        .on_upgrade(move |socket| connection.run(socket)))
}

/// A request carrying a live `Authorization: Bearer <access token>`.
pub(crate) struct Authenticated {
    pub(crate) id: Uuid,
    pub(crate) user: UserId,
}

impl FromRequestParts<AppState> for Authenticated {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AuthError> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(AuthError::Unauthorized)?;
        let (id, user) = auth::authenticate(&state.pool, token).await?;
        Ok(Self { id, user })
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::NotConfigured => StatusCode::SERVICE_UNAVAILABLE,
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::InvalidIdToken(_) | Self::CodeRejected | Self::Unauthorized => {
                StatusCode::UNAUTHORIZED
            }
            Self::NotInvited | Self::NotMember => StatusCode::FORBIDDEN,
            Self::Provider => StatusCode::BAD_GATEWAY,
            Self::Random | Self::Db(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        // Callers learn the class of failure, never which check failed: details go to the log.
        match status {
            StatusCode::INTERNAL_SERVER_ERROR => {
                tracing::error!(error = %self, "auth request failed");
                (status, "internal error").into_response()
            }
            StatusCode::UNAUTHORIZED => {
                if !matches!(self, Self::Unauthorized) {
                    tracing::warn!(error = %self, "sign-in refused");
                }
                (status, "unauthorized").into_response()
            }
            _ => (status, self.to_string()).into_response(),
        }
    }
}
