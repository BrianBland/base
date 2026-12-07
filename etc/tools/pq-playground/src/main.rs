//! Serves the post-quantum devnet playground.

use base_pq_playground::{PlaygroundArgs, PlaygroundServer};
use clap::Parser;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> eyre::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let args = PlaygroundArgs::parse();
    if !args.listen.ip().is_loopback() {
        warn!(listen = %args.listen, "listening beyond loopback: anyone who can reach it can spend the faucet");
    }
    let server = PlaygroundServer::connect(&args).await?;
    let listener = tokio::net::TcpListener::bind(args.listen).await?;
    info!(url = %format!("http://{}", listener.local_addr()?), "playground listening");
    axum::serve(listener, server.router()).await?;
    Ok(())
}
