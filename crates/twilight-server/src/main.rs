//! Headless async media & Subsonic/Bridge server CLI (`twilight-server`).

use clap::Parser;
use twilight_core::CoreRuntimeInfo;

#[derive(Debug, Parser)]
#[command(
    name = "twilight-server",
    version,
    about = "Twilight Echo Headless Media Server"
)]
struct ServerCli {
    /// Bind address for the HTTP/Bridge listener
    #[arg(long, default_value = "127.0.0.1:4533")]
    bind: String,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args = ServerCli::parse();
    let runtime = CoreRuntimeInfo::default();
    tracing::info!(
        bind = %args.bind,
        app_version = runtime.app_version,
        tae_version = runtime.audio_engine_version,
        "Twilight Server initialized"
    );
    Ok(())
}
