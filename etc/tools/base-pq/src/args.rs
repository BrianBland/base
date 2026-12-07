use std::{convert::Infallible, fmt, path::PathBuf, str::FromStr};

use alloy_primitives::{Address, B256, Bytes, U64, U256};
use base_pq_playground_wasm::{
    BaseTxRequest, BaseTxSigner, PlaygroundCall, PlaygroundKey, PlaygroundScheme,
};
use clap::{Args, Parser, Subcommand, ValueEnum};
use eyre::{Result, eyre};
use serde_json::{Value, json};
use url::Url;

use crate::{Rpc, Runner, Step};

/// CLI entry point.
#[derive(Debug, Parser)]
#[command(about, version)]
pub struct Cli {
    /// Requested operation.
    #[command(subcommand)]
    pub command: Command,
}

/// Scheme flag for a key's 32-byte seed.
#[derive(Debug, Clone, Copy, ValueEnum)]
#[value(rename_all = "lower")]
pub enum Scheme {
    /// secp256k1.
    Secp256k1,
    /// Falcon-512.
    Falcon512,
    /// leanSPHINCS.
    LeanSphincs,
}

impl From<Scheme> for PlaygroundScheme {
    fn from(value: Scheme) -> Self {
        match value {
            Scheme::Secp256k1 => Self::Secp256k1,
            Scheme::Falcon512 => Self::Falcon512,
            Scheme::LeanSphincs => Self::LeanSphincs,
        }
    }
}

/// Raw seed input validated without exposing its value in diagnostics.
#[derive(Clone)]
pub struct SecretSeed(String);

impl fmt::Debug for SecretSeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

impl FromStr for SecretSeed {
    type Err = Infallible;

    fn from_str(seed: &str) -> Result<Self, Self::Err> {
        Ok(Self(seed.to_owned()))
    }
}

/// HTTP RPC options shared by commands that access a chain.
#[derive(Debug, Args)]
pub struct RpcArgs {
    /// Ethereum JSON-RPC endpoint.
    #[arg(long, env = "BASE_PQ_RPC_URL")]
    pub rpc_url: Url,
    /// Explicit additional chain id to permit (devnet 84538453 is always permitted).
    #[arg(long)]
    pub allow_chain_id: Option<u64>,
}

/// Supported CLI operations.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Derive a throwaway key and print only its public information.
    Keygen {
        /// Signature scheme.
        #[arg(long)]
        scheme: Scheme,
        /// 32-byte hex seed, omitted for ephemeral random generation.
        #[arg(long, env = "BASE_PQ_SEED", hide_env_values = true, allow_hyphen_values = true)]
        seed: Option<SecretSeed>,
    },
    /// Derive an address from an existing seed.
    Address {
        /// Signature scheme.
        #[arg(long)]
        scheme: Scheme,
        /// 32-byte hex seed.
        #[arg(long, env = "BASE_PQ_SEED", hide_env_values = true, allow_hyphen_values = true)]
        seed: SecretSeed,
    },
    /// Fund an address with a secp256k1 EIP-1559 transfer.
    Fund {
        /// Builder connection.
        #[command(flatten)]
        rpc: RpcArgs,
        /// 32-byte hex funding key.
        #[arg(
            long,
            env = "BASE_PQ_FUNDER_KEY",
            hide_env_values = true,
            allow_hyphen_values = true
        )]
        funder_key: SecretSeed,
        /// Recipient address.
        #[arg(long)]
        to: Address,
        /// Amount in wei.
        #[arg(long)]
        value: U256,
    },
    /// Send a Base transaction from a PQ key, optionally with a named payer.
    Send {
        /// Builder connection.
        #[command(flatten)]
        rpc: RpcArgs,
        /// Sender's signature scheme.
        #[arg(long)]
        scheme: Scheme,
        /// 32-byte hex seed.
        #[arg(long, env = "BASE_PQ_SEED", hide_env_values = true, allow_hyphen_values = true)]
        seed: SecretSeed,
        /// Recipient address.
        #[arg(long)]
        to: Address,
        /// Amount in wei.
        #[arg(long, default_value = "0")]
        value: U256,
        /// Hex calldata.
        #[arg(long, default_value = "0x")]
        data: Bytes,
        /// Gas beyond sender intrinsic. If omitted, only new-recipient gas is reserved.
        #[arg(long)]
        execution_gas: Option<u64>,
        /// Optional named payer's 32-byte hex seed.
        #[arg(
            long,
            env = "BASE_PQ_PAYER_KEY",
            hide_env_values = true,
            allow_hyphen_values = true,
            requires = "payer_scheme"
        )]
        payer_key: Option<SecretSeed>,
        /// Optional named payer's scheme.
        #[arg(long, requires = "payer_key")]
        payer_scheme: Option<Scheme>,
    },
    /// Sign a message and call and estimate its verify precompile.
    CallPrecompile {
        /// Builder connection.
        #[command(flatten)]
        rpc: RpcArgs,
        /// PQ signature scheme.
        #[arg(long)]
        scheme: Scheme,
        /// 32-byte hex seed.
        #[arg(long, env = "BASE_PQ_SEED", hide_env_values = true, allow_hyphen_values = true)]
        seed: SecretSeed,
        /// 32-byte message (zero if omitted).
        #[arg(long)]
        hash: Option<B256>,
    },
    /// Run the live devnet feature checks and emit JSON Lines.
    E2e {
        /// Builder connection.
        #[command(flatten)]
        rpc: RpcArgs,
        /// Optional follower JSON-RPC endpoint.
        #[arg(long)]
        follower_rpc_url: Option<Url>,
        /// 32-byte hex funding key.
        #[arg(
            long,
            env = "BASE_PQ_FUNDER_KEY",
            hide_env_values = true,
            allow_hyphen_values = true
        )]
        funder_key: SecretSeed,
        /// Also write the full report as Markdown.
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

impl Cli {
    /// Executes the selected operation, returning an object for standalone commands.
    pub async fn run(self) -> Result<Option<Value>> {
        let value = match self.command {
            Command::Keygen { scheme, seed } => {
                let key = match seed {
                    Some(seed) => Self::key(scheme, &seed)?,
                    None => PlaygroundKey::from_seed(scheme.into(), Self::random()?.0)?,
                };
                json!({"scheme": key.scheme(), "public_key": key.public_key(), "address": key.address()})
            }
            Command::Address { scheme, seed } => {
                let key = Self::key(scheme, &seed)?;
                json!({"scheme": key.scheme(), "address": key.address()})
            }
            Command::Fund { rpc, funder_key, to, value } => {
                let key = Self::key(Scheme::Secp256k1, &funder_key)?;
                let rpc = Rpc::connect(&rpc.rpc_url, rpc.allow_chain_id).await?;
                let mut step = Step::new("fund");
                let result = async {
                    let tx = rpc
                        .eip1559_request(&key, Some(to), value, Bytes::new())
                        .await?
                        .sign(&key)?;
                    step.submit_eip1559(&rpc, tx).await?;
                    Ok(json!({"to": to, "value": value}))
                }
                .await;
                step.finish(result);
                return Ok(Some(json!(step)));
            }
            Command::Send {
                rpc,
                scheme,
                seed,
                to,
                value,
                data,
                execution_gas,
                payer_key,
                payer_scheme,
            } => {
                let key = Self::key(scheme, &seed)?;
                key.pq()?;
                let payer = payer_key
                    .zip(payer_scheme)
                    .map(|(seed, scheme)| Self::key(scheme, &seed))
                    .transpose()?;
                let rpc = Rpc::connect(&rpc.rpc_url, rpc.allow_chain_id).await?;
                let mut step = Step::new("send");
                let result = async {
                    let execution_gas = match execution_gas {
                        Some(gas) => gas,
                        None if !value.is_zero() && to != key.address() && rpc.is_empty_account(to).await? => BaseTxRequest::NEW_ACCOUNT_GAS,
                        None => 0,
                    };
                    let tx = rpc.base_request(key.address(), PlaygroundCall { to, value, data }, execution_gas).await?;
                    let signed = tx.sign_with(BaseTxSigner::Key(&key), payer.as_ref().map(BaseTxSigner::Key))?;
                    step.submit_base(&rpc, signed).await?;
                    Ok(json!({"to": to, "value": value, "payer": payer.as_ref().map(PlaygroundKey::address)}))
                }.await;
                step.finish(result);
                return Ok(Some(json!(step)));
            }
            Command::CallPrecompile { rpc, scheme, seed, hash } => {
                let key = Self::key(scheme, &seed)?;
                let rpc = Rpc::connect(&rpc.rpc_url, rpc.allow_chain_id).await?;
                let (to, data) = key.precompile_input(hash.unwrap_or_default())?;
                let call = json!({"to": to, "data": data});
                let (output, gas) = tokio::try_join!(
                    rpc.request::<Bytes>("eth_call", json!([call, "latest"])),
                    rpc.request::<U64>("eth_estimateGas", json!([call, "latest"])),
                )?;
                json!({"precompile": to, "input_bytes": data.len(), "output": output, "gas_estimate": gas.to::<u64>()})
            }
            Command::E2e { rpc, follower_rpc_url, funder_key, out } => {
                let funder = Self::key(Scheme::Secp256k1, &funder_key)?;
                let builder = Rpc::connect(&rpc.rpc_url, rpc.allow_chain_id).await?;
                Runner::new(builder, funder)?
                    .run(follower_rpc_url.as_ref(), rpc.allow_chain_id, out.as_deref())
                    .await?;
                return Ok(None);
            }
        };
        Ok(Some(value))
    }

    /// Samples 32 bytes from the platform CSPRNG.
    pub fn random() -> Result<B256> {
        let mut seed = B256::ZERO;
        getrandom::fill(seed.as_mut_slice())
            .map_err(|error| eyre!("system randomness failed: {error}"))?;
        Ok(seed)
    }

    fn key(scheme: Scheme, seed: &SecretSeed) -> Result<PlaygroundKey> {
        let seed: B256 = seed.0.parse().map_err(|_| eyre!("expected a 32-byte hex seed"))?;
        Ok(PlaygroundKey::from_seed(scheme.into(), seed.0)?)
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[tokio::test]
    async fn parses_e2e_and_never_echoes_invalid_seed() {
        let args = Cli::try_parse_from([
            "base-pq",
            "e2e",
            "--rpc-url",
            "http://localhost:8545",
            "--follower-rpc-url",
            "http://localhost:8546",
            "--allow-chain-id",
            "123",
            "--out",
            "report.md",
            "--funder-key",
            &"42".repeat(32),
        ])
        .unwrap();
        assert!(matches!(args.command, Command::E2e { .. }));
        assert!(!format!("{args:?}").contains(&"42".repeat(32)));
        let args = Cli::try_parse_from([
            "base-pq",
            "address",
            "--scheme",
            "falcon512",
            "--seed",
            "private-but-malformed",
        ])
        .unwrap();
        let error = args.run().await.unwrap_err().to_string();
        assert_eq!(error, "expected a 32-byte hex seed");
    }
}
