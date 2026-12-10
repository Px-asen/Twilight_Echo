//! Single-binary entrypoint for `twilight-server.exe` supporting headless daemon,
//! NDJSON Named-Pipe administration, backup/migration/upgrade, and Windows SCM hosting.

use clap::Parser;
use twilight_server::{ServerCli, run_cli};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = ServerCli::parse();
    if let Err(err) = run_cli(cli).await {
        eprintln!("{err}");
        std::process::exit(1);
    }
}
