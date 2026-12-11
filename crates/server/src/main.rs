//! Loomis server binary: `loomis-server` serves; `loomis-server migrate` applies migrations.
use std::{process::ExitCode, time::Duration};

use tokio::{net::TcpListener, sync::oneshot};
use tracing_subscriber::EnvFilter;

type BoxError = Box<dyn std::error::Error>;

const DRAIN_DEADLINE: Duration = Duration::from_secs(10);

fn main() -> ExitCode {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "server stopped");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), BoxError> {
    let migrate_only = match std::env::args().nth(1).as_deref() {
        None => false,
        Some("migrate") => true,
        Some(other) => return Err(format!("unknown command {other:?}").into()),
    };
    let config = server::Config::from_env()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let pool = server::connect(&config.database_url).await?;
        if migrate_only {
            server::migrate(&pool).await?;
            tracing::info!("migrations applied");
            return Ok(());
        }
        let listener = TcpListener::bind(config.listen).await?;
        tracing::info!(address = %config.listen, "listening");
        let (stopping, stopped) = oneshot::channel();
        let serving = server::serve(listener, pool.clone(), async move {
            shutdown_signal().await;
            let _ = stopping.send(());
        });
        // Draining waits for every open connection; long-lived sockets must not hold exit hostage.
        let deadline = async {
            if stopped.await.is_ok() {
                tokio::select! {
                    () = tokio::time::sleep(DRAIN_DEADLINE) => {}
                    () = shutdown_signal() => {}
                }
            } else {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            result = serving => result?,
            () = deadline => tracing::warn!("drain deadline passed; dropping open connections"),
        }
        pool.close().await;
        Ok(())
    })
}

/// Ctrl-C everywhere; SIGTERM too on Unix, where systemd stops the service with it.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "cannot listen for Ctrl-C");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "cannot listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
    tracing::info!("shutting down");
}
