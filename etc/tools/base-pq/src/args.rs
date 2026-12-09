use std::{convert::Infallible, fmt, path::PathBuf, str::FromStr};

use alloy_primitives::{Address, B256, Bytes, U64, U256};
use base_common_pq::PqScheme;
use base_pq_playground_wasm::{
    BaseTxRequest, BaseTxSigner, ConfigurableAccount, PlaygroundCall, PlaygroundKey,
    PlaygroundKeyRegistry, PlaygroundScheme,
};
use clap::{Args, Parser, Subcommand, ValueEnum, builder::PossibleValue};
use eyre::{Result, ensure, eyre};
use serde_json::{Value, json};
use url::Url;

use crate::{Rpc, Runner, Step, Tripwire};

/// CLI entry point.
#[derive(Debug, Parser)]
#[command(about, version)]
pub struct Cli {
    /// Requested operation.
    #[command(subcommand)]
    pub command: Command,
}

/// Scheme flag for a key's 32-byte seed: any [`PlaygroundScheme`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scheme(pub PlaygroundScheme);

impl Scheme {
    const ALL: [Self; PlaygroundScheme::ALL.len()] = {
        let mut all = [Self(PlaygroundScheme::Secp256k1); PlaygroundScheme::ALL.len()];
        let mut index = 0;
        while index < all.len() {
            all[index] = Self(PlaygroundScheme::ALL[index]);
            index += 1;
        }
        all
    };
}

impl ValueEnum for Scheme {
    fn value_variants<'a>() -> &'a [Self] {
        &Self::ALL
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        Some(PossibleValue::new(self.0.name()).help(self.0.label()))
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

/// One owner of a configurable account: `<scheme>:<32-byte hex seed>[:<weight>]`, weight 1 by
/// default. Like [`SecretSeed`] it is validated after parsing, so no error ever echoes the seed.
#[derive(Clone)]
pub struct OwnerSpec(String);

impl OwnerSpec {
    const FORMAT: &str = "expected an owner as <scheme>:<32-byte hex seed>[:<weight>]";

    /// The owner's signing key and weight.
    pub fn parse(&self) -> Result<(PlaygroundKey, u8)> {
        let mut parts = self.0.split(':');
        let (Some(scheme), Some(seed), weight, None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(eyre!(Self::FORMAT));
        };
        let scheme: PlaygroundScheme = scheme.parse().map_err(|_| {
            eyre!(
                "unknown owner scheme; expected one of {}",
                PlaygroundScheme::ALL.map(PlaygroundScheme::name).join(", ")
            )
        })?;
        let seed: B256 = seed.parse().map_err(|_| eyre!("expected a 32-byte hex owner seed"))?;
        let weight = weight.map_or(Ok(1), str::parse).map_err(|_| eyre!(Self::FORMAT))?;
        Ok((PlaygroundKey::from_seed(scheme, seed.0)?, weight))
    }
}

impl fmt::Debug for OwnerSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

impl FromStr for OwnerSpec {
    type Err = Infallible;

    fn from_str(spec: &str) -> Result<Self, Self::Err> {
        Ok(Self(spec.to_owned()))
    }
}

/// An M-of-N configurable account (spec section 4) at its genesis configuration (version 0).
#[derive(Debug, Args)]
pub struct AccountArgs {
    /// Owner as `<scheme>:<32-byte hex seed>[:<weight>]`; repeat the flag, or separate owners with
    /// commas, once per owner.
    #[arg(
        long = "owner",
        env = "BASE_PQ_OWNERS",
        value_delimiter = ',',
        hide_env_values = true,
        allow_hyphen_values = true,
        required = true
    )]
    pub owners: Vec<OwnerSpec>,
    /// Total owner weight a transaction's signers must reach.
    #[arg(long)]
    pub threshold: u8,
    /// Salt of the genesis configuration (zero if omitted).
    #[arg(long)]
    pub salt: Option<B256>,
}

impl AccountArgs {
    /// The owner keys, in `--owner` order, and the account they control.
    pub fn derive(&self) -> Result<(Vec<PlaygroundKey>, ConfigurableAccount)> {
        let owners = self.owners.iter().map(OwnerSpec::parse).collect::<Result<Vec<_>>>()?;
        let weights = owners.iter().map(|(key, weight)| (key.address(), *weight)).collect();
        let account =
            ConfigurableAccount::derive(self.salt.unwrap_or_default(), self.threshold, weights)?;
        Ok((owners.into_iter().map(|(key, _)| key).collect(), account))
    }

    /// The keys of the owners at `indices` (zero-based, in `--owner` order).
    pub fn signers<'a>(
        keys: &'a [PlaygroundKey],
        indices: &[usize],
    ) -> Result<Vec<&'a PlaygroundKey>> {
        indices
            .iter()
            .map(|&index| {
                keys.get(index).ok_or_else(|| {
                    eyre!("--signers {index} is not an owner index (0 to {})", keys.len() - 1)
                })
            })
            .collect()
    }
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
        /// Sign with the signature alone, omitting the public key: Falcon-512 only, and the key must
        /// already be registered (`register-key`).
        #[arg(long)]
        omit_key: bool,
    },
    /// Register a Falcon-512 key in the key registry, sent from that key's own (funded) account.
    RegisterKey {
        /// Builder connection.
        #[command(flatten)]
        rpc: RpcArgs,
        /// 32-byte hex seed of the Falcon-512 key.
        #[arg(long, env = "BASE_PQ_SEED", hide_env_values = true, allow_hyphen_values = true)]
        seed: SecretSeed,
    },
    /// Derive an M-of-N configurable account and print its address and owners.
    Account {
        /// The account.
        #[command(flatten)]
        account: AccountArgs,
    },
    /// Send a Base transaction from an M-of-N configurable account, signed by the chosen owners.
    /// The account must still have its genesis configuration.
    AccountSend {
        /// Builder connection.
        #[command(flatten)]
        rpc: RpcArgs,
        /// The account.
        #[command(flatten)]
        account: AccountArgs,
        /// Zero-based indices, in `--owner` order, of the owners who sign. The set must be
        /// minimal: removing any signer must leave their weight below the threshold.
        #[arg(long, value_delimiter = ',', required = true)]
        signers: Vec<usize>,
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
    /// Trip the secp256k1 and ecrecover tripwire as the activation admin and check its effects,
    /// emitting JSON Lines.
    Tripwire {
        /// Builder connection.
        #[command(flatten)]
        rpc: RpcArgs,
        /// Scheme of the activation admin key: a post-quantum scheme, since secp256k1 stops
        /// authenticating once the tripwire is active.
        #[arg(long, default_value = "leansphincs")]
        admin_scheme: Scheme,
        /// 32-byte hex seed of the activation admin key.
        #[arg(
            long,
            env = "BASE_PQ_ADMIN_SEED",
            hide_env_values = true,
            allow_hyphen_values = true
        )]
        admin_seed: SecretSeed,
        /// 32-byte hex secp256k1 key that funds the admin and signs the transfer that must be
        /// refused.
        #[arg(
            long,
            env = "BASE_PQ_FUNDER_KEY",
            hide_env_values = true,
            allow_hyphen_values = true
        )]
        funder_key: SecretSeed,
    },
}

impl Cli {
    /// Executes the selected operation, returning an object for standalone commands.
    pub async fn run(self) -> Result<Option<Value>> {
        let value = match self.command {
            Command::Keygen { scheme, seed } => {
                let key = match seed {
                    Some(seed) => Self::key(scheme, &seed)?,
                    None => PlaygroundKey::from_seed(scheme.0, Self::random()?.0)?,
                };
                json!({"scheme": key.scheme(), "public_key": key.public_key(), "address": key.address()})
            }
            Command::Address { scheme, seed } => {
                let key = Self::key(scheme, &seed)?;
                json!({"scheme": key.scheme(), "address": key.address()})
            }
            Command::Fund { rpc, funder_key, to, value } => {
                let key = Self::key(Scheme(PlaygroundScheme::Secp256k1), &funder_key)?;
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
                omit_key,
            } => {
                let key = Self::key(scheme, &seed)?;
                key.pq()?;
                let payer = payer_key
                    .zip(payer_scheme)
                    .map(|(seed, scheme)| Self::key(scheme, &seed))
                    .transpose()?;
                let sender = if omit_key {
                    BaseTxSigner::RegisteredKey(&key)
                } else {
                    BaseTxSigner::Key(&key)
                };
                let rpc = Rpc::connect(&rpc.rpc_url, rpc.allow_chain_id).await?;
                let mut step = Step::new("send");
                let result = async {
                    let execution_gas = Self::execution_gas(&rpc, execution_gas, key.address(), to, value).await?;
                    let tx = rpc.base_request(key.address(), PlaygroundCall { to, value, data }, execution_gas).await?;
                    let signed = tx.sign_with(sender, payer.as_ref().map(BaseTxSigner::Key))?;
                    step.submit_base(&rpc, signed).await?;
                    Ok(json!({"to": to, "value": value, "payer": payer.as_ref().map(PlaygroundKey::address), "omit_key": omit_key}))
                }.await;
                step.finish(result);
                return Ok(Some(json!(step)));
            }
            Command::RegisterKey { rpc, seed } => {
                let key = Self::key(Scheme(PlaygroundScheme::Pq(PqScheme::Falcon512)), &seed)?;
                let register = PlaygroundKeyRegistry::register_call(&key)?;
                let rpc = Rpc::connect(&rpc.rpc_url, rpc.allow_chain_id).await?;
                let mut step = Step::new("register-key");
                let result = async {
                    let tx = rpc.base_request(key.address(), register, PlaygroundKeyRegistry::REGISTER_EXECUTION_GAS).await?;
                    step.submit_base(&rpc, tx.sign(&key)).await?;
                    let registered = rpc.registered_key(key.address()).await?;
                    ensure!(
                        registered.as_ref() == Some(&key.public_key()),
                        "eth_call registeredKey({}): the registry does not hold the key after its registration was included",
                        key.address()
                    );
                    Ok(json!({"account": key.address(), "registered": true}))
                }.await;
                step.finish(result);
                return Ok(Some(json!(step)));
            }
            Command::Account { account } => {
                let (keys, derived) = account.derive()?;
                let owners: Vec<_> = keys
                    .iter()
                    .map(|key| json!({"scheme": key.scheme(), "address": key.address(), "weight": derived.config().weight_of(key.address())}))
                    .collect();
                json!({"address": derived.address(), "config_hash": derived.config().hash(), "threshold": account.threshold, "owners": owners})
            }
            Command::AccountSend { rpc, account, signers, to, value, data, execution_gas } => {
                let (keys, derived) = account.derive()?;
                let signers = AccountArgs::signers(&keys, &signers)?;
                let rpc = Rpc::connect(&rpc.rpc_url, rpc.allow_chain_id).await?;
                let mut step = Step::new("account-send");
                let result = async {
                    let sender = derived.address();
                    let execution_gas = Self::execution_gas(&rpc, execution_gas, sender, to, value).await?;
                    let tx = rpc.base_request(sender, PlaygroundCall { to, value, data }, execution_gas).await?;
                    let signed = tx.sign_with(BaseTxSigner::Configurable(&derived, &signers), None)?;
                    let gas = json!({"intrinsic": signed.intrinsic_gas, "sender_auth": signed.sender_auth_gas, "limit": signed.gas_limit});
                    step.submit_base(&rpc, signed).await?;
                    let schemes: Vec<_> = signers.iter().map(|key| key.scheme()).collect();
                    Ok(json!({"account": sender, "signer_schemes": schemes, "to": to, "value": value, "gas": gas}))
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
                let funder = Self::key(Scheme(PlaygroundScheme::Secp256k1), &funder_key)?;
                let builder = Rpc::connect(&rpc.rpc_url, rpc.allow_chain_id).await?;
                Runner::new(builder, funder)?
                    .run(follower_rpc_url.as_ref(), rpc.allow_chain_id, out.as_deref())
                    .await?;
                return Ok(None);
            }
            Command::Tripwire { rpc, admin_scheme, admin_seed, funder_key } => {
                ensure!(
                    matches!(
                        admin_scheme.0.name(),
                        "falcon512" | "leansphincs" | "slh-dsa-sha2-128s"
                    ),
                    "--admin-scheme must be post-quantum (falcon512, leansphincs, or slh-dsa-sha2-128s)"
                );
                let admin = Self::key(admin_scheme, &admin_seed)?;
                let funder = Self::key(Scheme(PlaygroundScheme::Secp256k1), &funder_key)?;
                let rpc = Rpc::connect(&rpc.rpc_url, rpc.allow_chain_id).await?;
                Tripwire::new(rpc, admin, funder)?.run().await?;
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
        Ok(PlaygroundKey::from_seed(scheme.0, seed.0)?)
    }

    /// `explicit`, or the gas to create `to` when a value transfer from `sender` would.
    async fn execution_gas(
        rpc: &Rpc,
        explicit: Option<u64>,
        sender: Address,
        to: Address,
        value: U256,
    ) -> Result<u64> {
        Ok(match explicit {
            Some(gas) => gas,
            None if !value.is_zero() && to != sender && rpc.is_empty_account(to).await? => {
                BaseTxRequest::NEW_ACCOUNT_GAS
            }
            None => 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    fn seed(byte: u8) -> String {
        format!("0x{}", format!("{byte:02x}").repeat(32))
    }

    #[tokio::test]
    async fn parses_an_account_description_and_derives_its_address() {
        let owners = format!("falcon512:{}:2,p521:{}", seed(1), seed(2));
        let cli = Cli::try_parse_from([
            "base-pq",
            "account",
            "--owner",
            &owners,
            "--owner",
            &format!("secp256k1:{}:1", seed(3)),
            "--threshold",
            "2",
        ])
        .unwrap();
        assert!(!format!("{cli:?}").contains(&"01".repeat(32)));

        let keys = [(PqScheme::Falcon512, 1), (PqScheme::P521, 2)].map(|(scheme, byte)| {
            PlaygroundKey::from_seed(PlaygroundScheme::Pq(scheme), [byte; 32]).unwrap()
        });
        let k1 = PlaygroundKey::from_seed(PlaygroundScheme::Secp256k1, [3; 32]).unwrap();
        let expected = ConfigurableAccount::derive(
            B256::ZERO,
            2,
            vec![(keys[0].address(), 2), (keys[1].address(), 1), (k1.address(), 1)],
        )
        .unwrap();
        let out = cli.run().await.unwrap().unwrap();
        assert_eq!(out["address"], json!(expected.address()));
        let owners: Vec<_> = out["owners"]
            .as_array()
            .unwrap()
            .iter()
            .map(|owner| (owner["scheme"].clone(), owner["weight"].clone()))
            .collect();
        assert_eq!(
            owners,
            [
                (json!("falcon512"), json!(2)),
                (json!("p521"), json!(1)),
                (json!("secp256k1"), json!(1))
            ]
        );
    }

    #[tokio::test]
    async fn owner_errors_never_echo_the_seed() {
        let secret = "ab".repeat(32);
        for (owner, error) in [
            (format!("shrincs:0x{secret}"), "unknown owner scheme"),
            (format!("0x{secret}:falcon512"), "unknown owner scheme"),
            (format!("falcon512:0x{secret}zz"), "expected a 32-byte hex owner seed"),
            (format!("falcon512:0x{secret}:300"), "expected an owner as"),
            (format!("falcon512:0x{secret}:1:2"), "expected an owner as"),
        ] {
            let cli =
                Cli::try_parse_from(["base-pq", "account", "--owner", &owner, "--threshold", "1"])
                    .unwrap();
            assert!(!format!("{cli:?}").contains(&secret));
            let message = cli.run().await.unwrap_err().to_string();
            assert!(message.contains(error), "{owner}: {message}");
            assert!(!message.contains(&secret), "{message}");
        }
    }

    #[test]
    fn account_send_takes_signer_indices_and_refuses_unknown_ones() {
        let cli = Cli::try_parse_from([
            "base-pq",
            "account-send",
            "--rpc-url",
            "http://localhost:8545",
            "--owner",
            &format!("secp256k1:{}:2,falcon512:{},p521:{}", seed(1), seed(2), seed(3)),
            "--threshold",
            "2",
            "--signers",
            "1,2",
            "--to",
            "0x3333333333333333333333333333333333333333",
        ])
        .unwrap();
        let Command::AccountSend { account, signers, .. } = cli.command else {
            panic!("not an account-send command")
        };
        assert_eq!(signers, [1, 2]);
        let (keys, _) = account.derive().unwrap();
        let chosen = AccountArgs::signers(&keys, &signers).unwrap();
        assert_eq!(
            chosen.iter().map(|key| key.scheme().name()).collect::<Vec<_>>(),
            ["falcon512", "p521"]
        );
        let error = AccountArgs::signers(&keys, &[3]).unwrap_err().to_string();
        assert_eq!(error, "--signers 3 is not an owner index (0 to 2)");
    }

    #[test]
    fn send_takes_omit_key_and_register_key_takes_a_seed() {
        let send = |extra: &[&str]| {
            let mut args = vec![
                "base-pq",
                "send",
                "--rpc-url",
                "http://localhost:8545",
                "--scheme",
                "falcon512",
                "--seed",
                "0x0101010101010101010101010101010101010101010101010101010101010101",
                "--to",
                "0x3333333333333333333333333333333333333333",
            ];
            args.extend_from_slice(extra);
            match Cli::try_parse_from(args).unwrap().command {
                Command::Send { omit_key, .. } => omit_key,
                command => panic!("not a send command: {command:?}"),
            }
        };
        assert!(!send(&[]));
        assert!(send(&["--omit-key"]));

        let secret = "42".repeat(32);
        let cli = Cli::try_parse_from([
            "base-pq",
            "register-key",
            "--rpc-url",
            "http://localhost:8545",
            "--seed",
            &secret,
        ])
        .unwrap();
        assert!(matches!(cli.command, Command::RegisterKey { .. }));
        assert!(!format!("{cli:?}").contains(&secret));
        assert!(Cli::try_parse_from(["base-pq", "register-key", "--scheme", "p521"]).is_err());
    }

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

    #[test]
    fn tripwire_takes_an_admin_seed_and_never_echoes_it() {
        let secret = "53".repeat(32);
        let cli = Cli::try_parse_from([
            "base-pq",
            "tripwire",
            "--rpc-url",
            "http://localhost:8545",
            "--admin-seed",
            &secret,
            "--funder-key",
            &"42".repeat(32),
        ])
        .unwrap();
        let Command::Tripwire { admin_scheme, .. } = &cli.command else {
            panic!("not a tripwire command")
        };
        assert_eq!(*admin_scheme, Scheme(PlaygroundScheme::Pq(PqScheme::LeanSphincs)));
        assert!(!format!("{cli:?}").contains(&secret));
        assert!(
            Cli::try_parse_from(["base-pq", "tripwire", "--rpc-url", "http://localhost:8545"])
                .is_err()
        );
    }

    #[tokio::test]
    async fn tripwire_refuses_a_secp256k1_admin_before_connecting() {
        let cli = Cli::try_parse_from([
            "base-pq",
            "tripwire",
            "--rpc-url",
            "http://127.0.0.1:9",
            "--admin-scheme",
            "secp256k1",
            "--admin-seed",
            &"53".repeat(32),
            "--funder-key",
            &"42".repeat(32),
        ])
        .unwrap();
        let error = cli.run().await.unwrap_err().to_string();
        assert!(error.contains("--admin-scheme must be post-quantum"), "{error}");
    }
}
