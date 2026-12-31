//! Loomis server binary: `loomis-server` serves, `migrate` applies migrations, `bootstrap`
//! creates a workspace and its first owner. It starts itself with `file-helper` to open a file.
use std::{process::ExitCode, time::Duration};

use tokio::{net::TcpListener, sync::oneshot};
use tracing_subscriber::EnvFilter;

type BoxError = Box<dyn std::error::Error>;

const DRAIN_DEADLINE: Duration = Duration::from_secs(10);
const USAGE: &str =
    "usage: loomis-server [migrate | bootstrap <owner-email> <slug> <workspace-name>]";

fn main() -> ExitCode {
    // Before anything else: this one gets no settings and must not write to standard output.
    if std::env::args().nth(1).as_deref() == Some("file-helper") {
        return server::help();
    }
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
    // The first thread has 1 MiB on Windows, too little for a debug build's jobs; Linux gives 8.
    let server = std::thread::Builder::new().stack_size(8 << 20).spawn(serve);
    match server.map(std::thread::JoinHandle::join) {
        Ok(Ok(code)) => code,
        Ok(Err(_)) => ExitCode::FAILURE,
        Err(error) => {
            tracing::error!(%error, "server did not start");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "server stopped");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), BoxError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let config = server::Config::from_env()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let pool = server::connect(&config.database_url).await?;
        server::check_role(&pool).await?;
        match args.as_slice() {
            [] => {}
            ["migrate"] => {
                server::migrate(&pool).await?;
                tracing::info!("migrations applied");
                return Ok(());
            }
            ["bootstrap", email, slug, name] => {
                let (workspace, user) = server::bootstrap(&pool, email, slug, name).await?;
                tracing::info!(%workspace, %user, "workspace created; the owner can sign in");
                return Ok(());
            }
            _ => return Err(USAGE.into()),
        }
        if let Some(key) = &config.secret_key {
            server::offer_second_step(key)?;
        }
        let helper = std::env::current_exe()?;
        let files = server::FileStore::open(&pool, config.files_dir, helper)
            .await?
            .with_limits(config.file_limits);
        let listener = TcpListener::bind(config.listen).await?;
        tracing::info!(address = %config.listen, "listening");
        let (stopping, stopped) = oneshot::channel();
        let providers = config
            .google
            .into_iter()
            .chain(config.microsoft)
            .chain(config.github);
        let serving = server::serve_with_files(
            listener,
            pool.clone(),
            providers,
            config.firebase,
            config.livekit,
            files,
            async move {
                shutdown_signal().await;
                let _ = stopping.send(());
            },
        );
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
