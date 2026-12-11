//! HTTP surface: health and metrics. `/metrics` is for the VM's monitoring only; Caddy does not
//! expose it publicly.
use std::{future::Future, time::Instant};

use axum::{
    Router,
    extract::State,
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use sqlx::PgPool;
use tokio::net::TcpListener;

#[derive(Clone)]
struct AppState {
    pool: PgPool,
    started: Instant,
}

/// Serves until `shutdown` resolves, then drains in-flight requests.
pub async fn serve(
    listener: TcpListener,
    pool: PgPool,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/metrics", get(metrics))
        .with_state(AppState {
            pool,
            started: Instant::now(),
        });
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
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
