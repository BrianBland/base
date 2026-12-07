use std::{net::SocketAddr, path::PathBuf, time::Duration};

use alloy_primitives::{B256, U256};
use clap::Parser;

/// Command-line configuration of the playground server.
#[derive(Debug, Clone, Parser)]
#[command(about = "Serve the post-quantum devnet playground")]
pub struct PlaygroundArgs {
    /// Address to bind. Keep it on loopback: the server spends faucet funds for anyone who can reach it.
    #[arg(long, default_value = "127.0.0.1:8547")]
    pub listen: SocketAddr,
    /// Devnet L2 JSON-RPC URL.
    #[arg(long, default_value = "http://127.0.0.1:8545")]
    pub rpc_url: String,
    /// Chain id accepted in addition to the devnet's; repeatable.
    #[arg(long = "allow-chain-id")]
    pub allowed_chain_ids: Vec<u64>,
    /// secp256k1 key the faucet pays from. Without it the faucet is disabled.
    #[arg(long, env = "PQ_PLAYGROUND_FAUCET_KEY", hide_env_values = true)]
    pub faucet_key: Option<B256>,
    /// Wei sent per faucet request.
    #[arg(long, default_value = "1000000000000000000")]
    pub faucet_amount_wei: U256,
    /// Minimum seconds between two faucet requests for one address.
    #[arg(long, default_value_t = 60)]
    pub faucet_cooldown_secs: u64,
    /// Command run for `/api/recovery/prove`; the request goes to its standard input.
    #[arg(long)]
    pub recovery_prover: Option<PathBuf>,
    /// Seconds after which the recovery prover is killed.
    #[arg(long, default_value_t = 1800)]
    pub recovery_timeout_secs: u64,
    /// Directory with the built page and module.
    #[arg(long, default_value = concat!(env!("CARGO_MANIFEST_DIR"), "/dist"))]
    pub static_dir: PathBuf,
}

impl PlaygroundArgs {
    /// Chain id of the local devnet (`L2_CHAIN_ID` in `etc/docker/devnet-env`).
    pub const DEVNET_CHAIN_ID: u64 = 84_538_453;

    /// Whether the server may run against `chain_id`.
    pub fn allows_chain(&self, chain_id: u64) -> bool {
        chain_id == Self::DEVNET_CHAIN_ID || self.allowed_chain_ids.contains(&chain_id)
    }

    /// The faucet cooldown.
    pub const fn faucet_cooldown(&self) -> Duration {
        Duration::from_secs(self.faucet_cooldown_secs)
    }

    /// The recovery prover timeout.
    pub const fn recovery_timeout(&self) -> Duration {
        Duration::from_secs(self.recovery_timeout_secs)
    }
}
