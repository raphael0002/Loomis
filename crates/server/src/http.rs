//! HTTP surface: health, metrics, sign-in, the sync socket and attachments. `/metrics` answers this
//! machine only.
use std::{
    collections::HashMap,
    future::Future,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Form, Json, Router,
    extract::{
        ConnectInfo, DefaultBodyLimit, FromRequestParts, Path, Query, Request, State,
        WebSocketUpgrade, rejection::FormRejection,
    },
    http::{HeaderMap, StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    serve::ListenerExt,
};
use domain::{UserId, WorkspaceId};
use protocol::{
    AuthConfig, EmailChoices, MAX_FRAME, Me, Provider, RefreshRequest, SignInNumber, SignInRequest,
    StatementRequest, Tokens,
};
use serde::Deserialize;
use sqlx::PgPool;
use tokio::net::TcpListener;
use uuid::Uuid;

use crate::{
    audit::By,
    auth::{self, AccountSheet, AuthError, OidcProvider},
    calls, db,
    files::{self, FileStore, Signer},
    limit::{self, Limiter},
    notices,
    push::{self, Firebase},
    status,
    sync::{Connection, Hub},
    view::View,
    voice::{self, LiveKit},
};

/// A page's button; with the class `press` it follows the light or dark theme.
const BUTTON: &str = "display:inline-block;font:inherit;font-weight:600;background:#0A0A0B;\
     color:#FFFFFF;border:0;padding:10px 18px;border-radius:8px;text-decoration:none;\
     cursor:pointer";
/// The largest form a page sends: one address.
const JOIN_MAX_BYTES: usize = 4 * 1024;

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) pool: PgPool,
    started: Instant,
    providers: Arc<[OidcProvider]>,
    http: reqwest::Client,
    pub(crate) hub: Arc<Hub>,
    pub(crate) signer: Arc<Signer>,
    pub(crate) files: FileStore,
}

fn auth_routes(limit: Arc<Limiter>) -> Router<AppState> {
    Router::new()
        .route("/auth/config", get(auth_config))
        .route("/auth/sign-in", post(sign_in))
        .route("/auth/google", post(google_sign_in))
        .route("/auth/google/number", post(google_number))
        .route("/auth/refresh", post(refresh))
        .route("/auth/sign-out", post(sign_out))
        .route("/auth/me", get(me))
        .route("/auth/invite/{token}", get(invite_link).post(accept_invite))
        .route_layer(middleware::from_fn_with_state(limit, limited))
}

/// Serves until `shutdown` resolves, then drains in-flight requests. Sign-in offers `providers`
/// in order, the first being the default; none turns sign-in off. Without `firebase` no phone is
/// notified, without `livekit` there are no voice channels. Files are kept in the database.
pub async fn serve(
    listener: TcpListener,
    pool: PgPool,
    providers: impl IntoIterator<Item = OidcProvider>,
    firebase: Option<Firebase>,
    livekit: Option<LiveKit>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let files = FileStore::database();
    serve_with_files(
        listener, pool, providers, firebase, livekit, files, shutdown,
    )
    .await
}

/// [`serve`], with what is in files kept in `files`.
pub async fn serve_with_files(
    listener: TcpListener,
    pool: PgPool,
    providers: impl IntoIterator<Item = OidcProvider>,
    firebase: Option<Firebase>,
    livekit: Option<LiveKit>,
    files: FileStore,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let (news, committed) = push::queue();
    let state = AppState {
        pool,
        started: Instant::now(),
        providers: providers.into_iter().collect(),
        http: auth::http_client().map_err(std::io::Error::other)?,
        hub: Arc::new(Hub::new(
            firebase.is_some().then_some(news),
            livekit.map(Arc::new),
        )),
        signer: Arc::new(Signer::new()?),
        files,
    };
    let (auth_limit, sync_limit, files_limit, views_limit, hooks_limit, api_limit, join_limit) = (
        Arc::new(per_client()),
        Arc::new(per_client()),
        Arc::new(per_client()),
        Arc::new(views()),
        Arc::new(hooks()),
        Arc::new(per_client()),
        Arc::new(joins()),
    );
    let auth = auth_routes(Arc::clone(&auth_limit));
    let sockets =
        Router::new()
            .route("/sync", get(sync))
            .route_layer(middleware::from_fn_with_state(
                Arc::clone(&sync_limit),
                limited,
            ));
    let attachments = file_routes(Arc::clone(&files_limit), Arc::clone(&views_limit));
    let api = api_routes(Arc::clone(&api_limit));
    let hooks = hook_routes(Arc::clone(&hooks_limit));
    let join = join_routes(Arc::clone(&join_limit));
    let limits = [
        auth_limit,
        sync_limit,
        files_limit,
        views_limit,
        hooks_limit,
        api_limit,
        join_limit,
    ];
    let housekeeping = housekeeping(state.pool.clone(), limits);
    let jobs = crate::jobs::work(state.pool.clone(), Arc::clone(&state.hub));
    let (pool, hub) = (state.pool.clone(), Arc::clone(&state.hub));
    let pushing = async move {
        match firebase {
            Some(firebase) => push::work(pool, hub, firebase, committed).await,
            None => std::future::pending().await,
        }
    };
    let looking = voice::work(state.pool.clone(), Arc::clone(&state.hub));
    let filing = files::work(state.files.clone(), state.pool.clone());
    let calling = calls::work(state.pool.clone(), Arc::clone(&state.hub));
    let telling = status::work(state.pool.clone(), Arc::clone(&state.hub));
    let (pool, hub) = (state.pool.clone(), Arc::clone(&state.hub));
    let shutdown = async move {
        shutdown.await;
        status::stop(&pool, &hub).await;
    };
    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/version", get(version))
        .route("/metrics", get(metrics))
        .merge(auth)
        .merge(sockets)
        .merge(attachments)
        .merge(hooks)
        .merge(api)
        .merge(join)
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
        never = pushing => match never {},
        never = looking => match never {},
        never = calling => match never {},
        never = telling => match never {},
        never = filing => match never {},
    }
}

/// The routes of files. Looking at them has a limit of its own, as one page may show many.
fn file_routes(limit: Arc<Limiter>, views: Arc<Limiter>) -> Router<AppState> {
    // An upload is read piece by piece, and stops by itself at what its workspace allows.
    let changes = Router::new()
        .route("/attachments", post(files::upload))
        .route("/attachments/{id}/link", get(files::link))
        .route("/files/{id}", get(files::download))
        .route_layer(middleware::from_fn_with_state(limit, limited));
    Router::new()
        .route("/attachments/{id}/file", get(files::file))
        .route("/attachments/{id}/copy", get(files::copy))
        .route("/attachments/{id}/details", get(files::details))
        .route_layer(middleware::from_fn_with_state(views, limited))
        .merge(changes)
}

/// The routes of the public API, of the app's Settings and of its People page, under the per-client limit.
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
            "/workspaces/{workspace}/people",
            get(crate::people::everyone),
        )
        .route(
            "/workspaces/{workspace}/people/export",
            get(crate::people::export),
        )
        .route(
            "/workspaces/{workspace}/people/{user}",
            get(crate::people::person),
        )
        .route("/workspaces", post(crate::settings::create_workspace))
        .route("/sessions", get(crate::settings::sessions))
        .route("/sessions/{id}", delete(crate::settings::end_session))
        .route(
            "/workspaces/{workspace}/email",
            get(crate::settings::email_choices).put(crate::settings::choose_email),
        )
        .route(
            "/workspaces/{workspace}/file-settings",
            get(files::settings).put(files::change_settings),
        )
        .route("/push-device", put(push::register).delete(push::unregister))
        .route("/voice/join", post(voice::join))
        .route("/voice/moderate", post(voice::moderate))
        .route("/voice/show", post(voice::show))
        .route("/calls/ring", post(calls::ring))
        .route("/calls/stop", post(calls::stop))
        .route("/calls/answer", post(calls::answer))
        .route(
            "/workspaces/{workspace}/invite-link",
            get(crate::settings::invite_link).put(crate::settings::change_invite_link),
        )
        .route(
            "/workspaces/{workspace}/audit/export",
            get(crate::settings::audit_export),
        )
        .route_layer(middleware::from_fn_with_state(limit, limited))
}

/// What GitHub calls. It signs each delivery; the limit, and the handler's own caps on size, time
/// and large bodies at once, bound what an unsigned flood costs.
fn hook_routes(limit: Arc<Limiter>) -> Router<AppState> {
    Router::new()
        .route("/github/{repo}", post(crate::github::hook))
        .route_layer(middleware::from_fn_with_state(limit, limited))
}

/// The page behind a workspace's invite link, for anyone who has it.
fn join_routes(limit: Arc<Limiter>) -> Router<AppState> {
    Router::new()
        .route("/join/{code}", get(join_page).post(ask_to_join))
        .route("/open/{workspace}/{what}", get(open_page))
        .route(
            "/email/{workspace}/{link}",
            get(email_page).post(email_chosen),
        )
        .layer(DefaultBodyLimit::max(JOIN_MAX_BYTES))
        .route_layer(middleware::from_fn_with_state(limit, limited))
}

/// Each request may send a mail, so far fewer than elsewhere: still a team behind one address.
fn joins() -> Limiter {
    Limiter::new(30, 1)
}

/// Sized for an office of about 40 people behind one address all starting the app at once.
fn per_client() -> Limiter {
    Limiter::new(120, 2)
}

/// A page full of pictures asks for dozens at once, for each of the people behind one address.
fn views() -> Limiter {
    Limiter::new(1_200, 40)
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
async fn housekeeping(pool: PgPool, limiters: [Arc<Limiter>; 7]) -> std::convert::Infallible {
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

/// What this server is, for apps that ask before they update (ADR 0014).
async fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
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

async fn metrics(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if limit::client_key(peer, &headers).is_some() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let voice = state.hub.voice().map_or_else(String::new, |livekit| {
        format!(
            "# TYPE loomis_voice_people gauge\nloomis_voice_people {}\n\
             # TYPE loomis_voice_failed_joins_total counter\n\
             loomis_voice_failed_joins_total {}\n",
            state.hub.in_calls(),
            livekit.failed(),
        )
    });
    let body = format!(
        "# TYPE loomis_up gauge\nloomis_up 1\n\
         # TYPE loomis_uptime_seconds gauge\nloomis_uptime_seconds {}\n\
         # TYPE loomis_db_connections gauge\n\
         loomis_db_connections{{state=\"idle\"}} {}\n\
         loomis_db_connections{{state=\"open\"}} {}\n{voice}",
        state.started.elapsed().as_secs(),
        state.pool.num_idle(),
        state.pool.size(),
    );
    ([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], body).into_response()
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
        app_client_id: chosen.sheet.as_ref().map(|sheet| sheet.client_id.clone()),
    }))
}

fn sheet(state: &AppState) -> Result<&AccountSheet, AuthError> {
    let google = provider(state, Some(Provider::Google))?;
    google.sheet.as_ref().ok_or(AuthError::NotConfigured)
}

async fn google_number(State(state): State<AppState>) -> Result<Json<SignInNumber>, AuthError> {
    sheet(&state)?;
    let nonce = auth::new_number(&state.signer, auth::unix_now())?;
    Ok(Json(SignInNumber { nonce }))
}

async fn google_sign_in(
    State(state): State<AppState>,
    Json(request): Json<StatementRequest>,
) -> Result<Json<Tokens>, AuthError> {
    let sheet = sheet(&state)?;
    let AppState {
        pool,
        hub,
        http,
        signer,
        ..
    } = &state;
    let signed = auth::sign_in_with_statement(pool, hub, http, signer, sheet, &request);
    Ok(Json(signed.await?))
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

/// Opens an invite link: says how to join, or asks someone who is in another workspace already.
/// Opening it changes nothing, as mail scanners do it too.
async fn invite_link(State(state): State<AppState>, Path(token): Path<String>) -> Response {
    match opened_invite(&state, &token).await {
        Ok(Some((workspace, email, joins))) => {
            let (workspace, email) = (crate::mail::escape(&workspace), crate::mail::escape(&email));
            let body = if joins {
                format!(
                    r#"<form method="post">
  <p style="margin:0 0 16px">You will join {workspace} as <strong>{email}</strong>.</p>
  <button class="press" style="{BUTTON}">Join {workspace}</button>
</form>"#
                )
            } else {
                format!(
                    "Open Loomis and sign in with <strong>{email}</strong> to join {workspace}."
                )
            };
            page(StatusCode::OK, "Your invite is ready", &body)
        }
        Ok(None) => unusable_invite(),
        Err(error) => failed(&error),
    }
}

fn unusable_invite() -> Response {
    page(
        StatusCode::NOT_FOUND,
        "This invite link is not valid",
        "It may have expired, or been used or cancelled. Ask whoever invited you to send it again.",
    )
}

/// Joins the workspace of an invite link, for someone who is in another one already.
async fn accept_invite(State(state): State<AppState>, Path(token): Path<String>) -> Response {
    match joined(&state, &token).await {
        Ok(Some(workspace)) => page(
            StatusCode::OK,
            &format!("You are in {workspace}"),
            "Open Loomis and choose it in the menu at the top left. If Loomis is open, start it again first.",
        ),
        Ok(None) => unusable_invite(),
        Err(error) => failed(&error),
    }
}

async fn joined(state: &AppState, token: &str) -> Result<Option<String>, db::DbError> {
    let Some(linked) = crate::invite::by_link(&state.pool, token).await? else {
        return Ok(None);
    };
    let Some(user) = crate::invite::joins_here(&state.pool, &linked.email).await? else {
        return Ok(None);
    };
    crate::invite::accept_link(&state.pool, &state.hub, user, &linked).await?;
    Ok(Some(linked.name))
}

fn failed(error: &db::DbError) -> Response {
    tracing::warn!(%error, "a linked page failed");
    page(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Something went wrong",
        "Try again in a moment.",
    )
}

/// The workspace's name and domain, or the page to answer with instead.
async fn opened_link(state: &AppState, code: &str) -> Result<(String, String), Response> {
    match crate::invite::opened(&state.pool, code).await {
        Ok(Some(found)) => Ok(found),
        Ok(None) => Err(page(
            StatusCode::NOT_FOUND,
            "This invite link is not valid",
            "It may have expired or been turned off. Ask whoever gave it to you for a new one.",
        )),
        Err(error) => Err(failed(&error)),
    }
}

/// Opens a workspace's invite link: asks for a company address.
async fn join_page(State(state): State<AppState>, Path(code): Path<String>) -> Response {
    let (workspace, domain) = match opened_link(&state, &code).await {
        Ok(found) => found,
        Err(answer) => return answer,
    };
    page(
        StatusCode::OK,
        &format!("Join {workspace}"),
        &format!(
            r#"<form method="post">
  <label for="email">Your address at {}</label>
  <input id="email" name="email" type="email" required maxlength="254" autocomplete="email" style="display:block;box-sizing:border-box;width:100%;margin:8px 0 16px;padding:10px 12px;font:inherit;border:1px solid #A1A1AA;border-radius:8px">
  <button class="press" style="{BUTTON}">Mail me an invitation</button>
</form>"#,
            crate::mail::escape(&domain)
        ),
    )
}

#[derive(Deserialize)]
struct AskToJoin {
    #[serde(default)]
    email: String,
}

/// Mails an invitation if the address may have one. The answer is the same, and as fast, whether
/// it may, is a member's already or is no address at all, so nobody learns who works here.
async fn ask_to_join(
    State(state): State<AppState>,
    Path(code): Path<String>,
    Form(asked): Form<AskToJoin>,
) -> Response {
    let (workspace, domain) = match opened_link(&state, &code).await {
        Ok(found) => found,
        Err(answer) => return answer,
    };
    tokio::spawn(async move {
        let done = crate::invite::ask(&state.pool, &state.hub, &code, &asked.email).await;
        if let Err(error) = done {
            tracing::warn!(%error, "asking to join failed");
        }
    });
    page(
        StatusCode::OK,
        "Check your mail",
        &format!(
            "If you gave an address at {} that is not in {} yet, an invitation is on its way to it.",
            crate::mail::escape(&domain),
            crate::mail::escape(&workspace)
        ),
    )
}

/// The workspace and email of a live invite token and whether its person joins on its page, marking
/// it opened; `None` for an unknown or expired one.
async fn opened_invite(
    state: &AppState,
    token: &str,
) -> Result<Option<(String, String, bool)>, db::DbError> {
    if let Some(found) = crate::invite::by_link(&state.pool, token).await? {
        let joins = crate::invite::joins_here(&state.pool, &found.email).await?;
        return Ok(Some((found.name, found.email, joins.is_some())));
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
    Ok(Some((workspace, email, false)))
}

/// Where an email's button leads: opens `what`, a task's number, `inbox`, `chat`,
/// `timesheet` or `approvals`, in the app. It says only what the address does, as anybody can open it.
async fn open_page(Path((workspace, what)): Path<(WorkspaceId, String)>) -> Response {
    let named = match what.as_str() {
        "inbox" => "Your Inbox".to_owned(),
        "chat" => "Chat".to_owned(),
        "timesheet" => "Your timesheet".to_owned(),
        "approvals" => "Weeks to decide".to_owned(),
        task if is_task(task) => task.to_owned(),
        _ => {
            return page(
                StatusCode::NOT_FOUND,
                "This link is not valid",
                "Open Loomis and look in your Inbox.",
            );
        }
    };
    let body = format!(
        r#"<p style="margin:0 0 20px">It opens in the Loomis app on this device.</p>
<a class="press" href="loomis://open/{workspace}/{what}" style="{BUTTON}">Open in Loomis</a>
<p style="margin:20px 0 0;font-size:13px">Nothing happens? Open Loomis yourself: it is in your Inbox.</p>"#
    );
    page(StatusCode::OK, &named, &body)
}

/// Whether `text` looks like `WEB-12`.
fn is_task(text: &str) -> bool {
    text.split_once('-').is_some_and(|(key, number)| {
        (1..=10).contains(&key.len())
            && key
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && (1..=9).contains(&number.len())
            && number.bytes().all(|b| b.is_ascii_digit())
    })
}

/// What a member gets by email, from the link in one. Opening it changes nothing, as mail
/// scanners do it too.
async fn email_page(
    State(state): State<AppState>,
    Path((workspace, link)): Path<(WorkspaceId, Uuid)>,
) -> Response {
    let found = async {
        let mut tx = db::begin_read(&state.pool, workspace).await?;
        match notices::linked(&mut tx, link).await? {
            Some((user, name)) => Ok(Some((name, notices::choices(&mut tx, user).await?))),
            None => Ok(None),
        }
    };
    let (name, choices) = match found.await {
        Ok(Some(found)) => found,
        Ok(None) => return unusable_email(),
        Err(error) => return failed(&error),
    };
    let groups = [
        ("tasks", "Tasks", choices.tasks),
        ("chat", "Messages", choices.chat),
        ("github", "Pull requests", choices.github),
        ("timesheets", "Timesheets", choices.timesheets),
    ];
    let boxes: Vec<String> = groups
        .iter()
        .map(|(id, label, on)| {
            let on = if *on { " checked" } else { "" };
            format!(
                r#"<label style="display:block;padding:8px 0"><input type="checkbox" name="{id}"{on} style="margin:0 10px 0 0">{label}</label>"#
            )
        })
        .collect();
    let body = format!(
        r#"<p style="margin:0 0 12px">From {name}, when you have not read something in the app within {minutes} minutes.</p>
<form method="post"><input type="hidden" name="chosen" value="1">{boxes}
<button class="press" style="{BUTTON};margin-top:12px">Save</button></form>"#,
        name = crate::mail::escape(&name),
        boxes = boxes.concat(),
        minutes = domain::MAIL_AFTER_MINUTES,
    );
    page(StatusCode::OK, "What you get by email", &body)
}

/// Saves the page's form. A mail program's own "unsubscribe" posts here too, with none of its
/// fields and perhaps in another encoding, and turns everything off.
async fn email_chosen(
    State(state): State<AppState>,
    Path((workspace, link)): Path<(WorkspaceId, Uuid)>,
    form: Result<Form<HashMap<String, String>>, FormRejection>,
) -> Response {
    let form = form.map_or_else(|_| HashMap::new(), |Form(form)| form);
    let on = |group: &str| form.contains_key("chosen") && form.contains_key(group);
    let choices = EmailChoices {
        tasks: on("tasks"),
        chat: on("chat"),
        github: on("github"),
        timesheets: on("timesheets"),
    };
    let saved = async {
        let mut tx = db::begin_write(&state.pool, workspace).await?;
        let Some((user, _)) = notices::linked(&mut tx, link).await? else {
            return Ok(false);
        };
        notices::choose(&mut tx, workspace, user, choices).await?;
        tx.commit().await?;
        Ok(true)
    };
    match saved.await {
        Ok(true) => page(
            StatusCode::OK,
            "Saved",
            "You can change it again from this page, or in Loomis under Settings.",
        ),
        Ok(false) => unusable_email(),
        Err(error) => failed(&error),
    }
}

fn unusable_email() -> Response {
    page(
        StatusCode::NOT_FOUND,
        "This link is not valid",
        "Choose what you get by email in Loomis, under Settings.",
    )
}

/// A small page in the app's colours, light or dark; `body` is already escaped HTML.
fn page(status: StatusCode, title: &str, body: &str) -> Response {
    let html = format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title}</title><style>{sheet}</style></head>
<body class="page" style="margin:0;padding:16px;background:#F4F4F5;{font}">
  <main class="sheet" style="max-width:440px;box-sizing:border-box;margin:12vh auto 0;background:#FFFFFF;border:1px solid #E4E4E7;border-radius:14px;padding:32px">
    <div class="ink" style="font-size:15px;font-weight:600;color:#0A0A0B">Loomis</div>
    <h1 class="ink" style="font-size:22px;line-height:30px;font-weight:600;margin:20px 0 8px;color:#0A0A0B">{title}</h1>
    <div class="soft" style="font-size:15px;line-height:23px;color:#52525B">{body}</div>
  </main>
</body></html>"#,
        title = crate::mail::escape(title),
        sheet = crate::mail::SHEET,
        font = crate::mail::FONT,
    );
    let headers = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; \
             frame-ancestors 'none'",
        ),
        // The address holds the link's secret.
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    (status, headers, html).into_response()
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

impl Authenticated {
    pub(crate) fn by(&self) -> By {
        By {
            user: self.user,
            session: Some(self.id),
        }
    }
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
