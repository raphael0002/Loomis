#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]

use std::net::SocketAddr;

use sqlx::PgPool;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::oneshot,
};

async fn get(addr: SocketAddr, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    response
}

#[sqlx::test(migrations = "../../migrations")]
async fn health_metrics_and_unknown_paths(pool: PgPool) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let server = tokio::spawn(server::serve(
        listener,
        pool.clone(),
        None,
        None,
        None,
        async {
            let _ = stopped.await;
        },
    ));

    let health = get(addr, "/healthz").await;
    assert!(health.starts_with("HTTP/1.1 200"), "{health}");
    assert!(health.ends_with("ok"), "{health}");

    // Apps ask before they update; the version alone, and to anyone.
    let version = get(addr, "/version").await;
    assert!(version.starts_with("HTTP/1.1 200"), "{version}");
    let told = version.rsplit("\r\n").next().unwrap();
    assert_eq!(told, env!("CARGO_PKG_VERSION"));

    let metrics = get(addr, "/metrics").await;
    assert!(metrics.starts_with("HTTP/1.1 200"), "{metrics}");
    assert!(metrics.contains("\nloomis_up 1\n"), "{metrics}");
    assert!(
        metrics.contains("loomis_db_connections{state=\"idle\"}"),
        "{metrics}"
    );

    let nothing = get(addr, "/nope").await;
    assert!(nothing.starts_with("HTTP/1.1 404"));
    for answer in [health, version, nothing] {
        assert!(
            answer.contains("x-content-type-options: nosniff"),
            "{answer}"
        );
        assert!(answer.contains("cache-control: no-store"), "{answer}");
    }

    pool.close().await;
    assert!(get(addr, "/healthz").await.starts_with("HTTP/1.1 503"));

    stop.send(()).unwrap();
    server.await.unwrap().unwrap();
}

#[tokio::test]
#[ignore = "needs a PostgreSQL with ssl and a certificate of its own, in LOOMIS_TLS_URL"]
async fn the_way_to_the_database_is_encrypted() {
    let url = std::env::var("LOOMIS_TLS_URL").unwrap();
    for (mode, opens) in [
        ("", true),
        ("?sslmode=require", true),
        ("?sslmode=verify-full", false),
    ] {
        let pool = server::connect(&format!("{url}{mode}")).await;
        // Nobody vouches for this certificate.
        assert_eq!(pool.is_ok(), opens, "{mode}");
        let Ok(pool) = pool else { continue };
        let ask = "SELECT ssl FROM pg_stat_ssl WHERE pid = pg_backend_pid()";
        let encrypted: bool = sqlx::query_scalar(ask).fetch_one(&pool).await.unwrap();
        assert!(encrypted, "{mode}");
    }
}
