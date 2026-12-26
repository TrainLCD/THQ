mod config;
mod domain;
mod freeze;
mod graphql;
mod imu_arrival;
mod ride_guidance;
mod ride_labels;
mod ride_waveform;
mod rows;
mod segment;
mod server;
mod state;
mod stop_comparison;
mod storage;

use clap::Parser;
use config::{Cli, Config};

/// Starts the server using configuration parsed from command-line arguments.
///
/// # Examples
///
/// ```no_run
/// // Start the server with the application's command-line configuration.
/// // cargo run -- --help
/// ```
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_tracing();
    let cli = Cli::parse();
    let config = Config::from_cli(cli)?;
    tracing::info!(
        host = %config.host,
        port = config.port,
        db = %config.database_url.as_deref().unwrap_or("<none>"),
        observer_auth_configured = config.observer_auth_token.is_some(),
        events_auth_configured = config.events_auth_token.is_some(),
        telemetry_auth_configured = config.telemetry_auth_token.is_some(),
        "starting thq-server"
    );
    match server::run_server(config).await {
        Ok(()) => {
            tracing::warn!("thq-server exited normally (no error)");
            Ok(())
        }
        Err(err) => {
            tracing::error!(?err, "thq-server exited with error");
            Err(err)
        }
    }
}

fn init_tracing() {
    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "info,thq_server=debug".into());
    tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_target(false)
        .init();
}
