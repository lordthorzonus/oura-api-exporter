use std::io::IsTerminal;
use std::path::PathBuf;

use anyhow::Context;
use ouraring_api_exporter::app::App;
use ouraring_api_exporter::config::Config;
use ouraring_api_exporter::{admin, metrics};
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        // Plain text when stdout is a container log, colors in a terminal.
        .with_ansi(std::io::stdout().is_terminal())
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config_path = std::env::var_os("CONFIGURATION_FILE_PATH")
        .map_or_else(|| PathBuf::from("configuration.yaml"), PathBuf::from);
    let config = Config::load(&config_path)?;
    let app = App::new(&config)?;
    if app.exporters.is_empty() {
        warn!("no exporters configured; only poll summaries are logged");
    }

    let mut tasks = JoinSet::new();
    if let Some(mqtt) = app.mqtt {
        tasks.spawn(mqtt.run());
    }
    for poller in app.pollers.clone() {
        tasks.spawn(poller.run(app.schedule));
    }

    let admin_listener = bind(config.admin.listen).await?;
    info!("admin page at http://{}/", config.admin.listen);
    let metrics_listener = bind(config.metrics.listen).await?;
    info!("metrics at http://{}/metrics", config.metrics.listen);

    tokio::select! {
        result = admin::serve(admin_listener, app.admin) => result.context("admin server stopped")?,
        result = metrics::serve(metrics_listener, app.metrics) => result.context("metrics server stopped")?,
        _ = tasks.join_next() => anyhow::bail!("a poller or the MQTT connection stopped unexpectedly"),
        result = shutdown_signal() => {
            result.context("cannot listen for shutdown signals")?;
            info!("shutting down after token refreshes in progress");
            // Pollers keep running until main returns, so a refresh in progress finishes
            // and saves its token before its lock is free.
            let mut blocks = Vec::new();
            for auth in &app.auths {
                blocks.push(auth.block_refreshes().await);
            }
            info!("shut down");
        }
    }
    Ok(())
}

async fn bind(address: std::net::SocketAddr) -> anyhow::Result<TcpListener> {
    TcpListener::bind(address)
        .await
        .with_context(|| format!("cannot listen on {address}"))
}

async fn shutdown_signal() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    {
        tokio::signal::ctrl_c().await
    }
}
