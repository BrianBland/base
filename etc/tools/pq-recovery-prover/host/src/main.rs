//! `seedproof`: proves that a secp256k1 account's key derives from a BIP-32 seed or BIP-39 mnemonic
//! the caller knows, for a recovery transaction (docs/pq/SPEC.md section 8.2).
//!
//! - `seedproof` reads one JSON request on standard input and prints one JSON response on standard
//!   output (the format is in the README; it is the `--recovery-prover` contract of the playground).
//! - `seedproof info` prints the guest's image ID, the program identifier a node must pin.
//!
//! Progress and errors go to standard error. The secret never leaves this process.
use std::{io::Read, time::Instant};

use anyhow::{bail, ensure, Context, Result};
use risc0_zkvm::{
    default_prover, sha::Digest, sha::Digestible, ExecutorEnv, InnerReceipt, MaybePruned,
    ProverOpts,
};
use seedproof_core::{
    bip39_seed, prove_statement, HashId, PublicValues, Secret, StatementInput, Witness, HARDENED,
};
use seedproof_methods::{SEEDPROOF_GUEST_ELF, SEEDPROOF_GUEST_ID};
use serde::Deserialize;
use serde_json::json;

/// The proof-system byte of a RISC Zero 3.1 succinct receipt in a recovery auth blob.
const RISC0_SUCCINCT_V3: u8 = 1;

/// One proving request.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    /// BIP-39 mnemonic sentence (ASCII, words separated by whitespace). Exclusive with `seed`.
    mnemonic: Option<String>,
    /// BIP-39 passphrase (ASCII), empty by default.
    #[serde(default)]
    passphrase: String,
    /// Hex BIP-32 seed, 16 to 64 bytes. Exclusive with `mnemonic`.
    seed: Option<String>,
    /// `1` proves knowledge of the seed (for a mnemonic, the BIP-39 seed it derives), `2` proves
    /// knowledge of the mnemonic itself (about 68 times more cycles). Defaults to 1.
    hash_id: Option<u8>,
    /// BIP-32 path such as `m/44'/60'/0'/0/0`; `'` or `h` marks a hardened index.
    derivation_path: String,
    /// The values the proof commits to.
    public_values: RequestPublicValues,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestPublicValues {
    chain_id: u64,
    /// The account being recovered, 20-byte hex.
    account: String,
    /// The commitment to the new owners' configuration and to the recovery transaction body,
    /// 32-byte hex (docs/pq/SPEC.md section 8.2).
    new_owner: String,
}

impl Request {
    fn statement(self) -> Result<StatementInput> {
        let hash_id = HashId::try_from(self.hash_id.unwrap_or(HashId::Bip32Seed as u8))
            .map_err(|_| anyhow::anyhow!("hash_id must be 1 or 2"))?;
        ensure!(self.passphrase.is_ascii(), "only ASCII passphrases are supported");
        let secret = match (self.mnemonic, self.seed, hash_id) {
            (Some(mnemonic), None, hash_id) => {
                ensure!(mnemonic.is_ascii(), "only ASCII (English) mnemonics are supported");
                let sentence = mnemonic.split_whitespace().collect::<Vec<_>>().join(" ");
                match hash_id {
                    HashId::Bip32Seed => Secret::Seed(
                        bip39_seed(sentence.as_bytes(), self.passphrase.as_bytes()).to_vec(),
                    ),
                    HashId::Bip39Mnemonic => Secret::Mnemonic {
                        sentence: sentence.into_bytes(),
                        passphrase: self.passphrase.into_bytes(),
                    },
                }
            }
            (None, Some(seed), HashId::Bip32Seed) => Secret::Seed(hex_bytes(&seed, "seed")?),
            (None, Some(_), HashId::Bip39Mnemonic) => bail!("hash_id 2 needs a mnemonic"),
            _ => bail!("give exactly one of mnemonic and seed"),
        };
        Ok(StatementInput {
            public: PublicValues {
                account: hex_array(&self.public_values.account, "account")?,
                new_owner: hex_array(&self.public_values.new_owner, "new_owner")?,
                chain_id: self.public_values.chain_id,
                hash_id,
            },
            witness: Witness { secret, path: parse_path(&self.derivation_path)? },
        })
    }
}

fn hex_bytes(value: &str, field: &str) -> Result<Vec<u8>> {
    hex::decode(value.strip_prefix("0x").unwrap_or(value))
        .with_context(|| format!("{field} is not hex"))
}

fn hex_array<const N: usize>(value: &str, field: &str) -> Result<[u8; N]> {
    hex_bytes(value, field)?
        .try_into()
        .map_err(|bytes: Vec<u8>| anyhow::anyhow!("{field} is {} bytes, expected {N}", bytes.len()))
}

fn parse_path(path: &str) -> Result<Vec<u32>> {
    let mut parts = path.split('/');
    ensure!(parts.next() == Some("m"), "derivation path must start with m");
    parts
        .map(|part| {
            let (digits, hardened) = match part.strip_suffix(['\'', 'h']) {
                Some(digits) => (digits, HARDENED),
                None => (part, 0),
            };
            let index: u32 = digits.parse().with_context(|| format!("bad path index {part:?}"))?;
            ensure!(index < HARDENED, "path index {part:?} out of range");
            Ok(index | hardened)
        })
        .collect()
}

fn image_id() -> Digest {
    Digest::from(SEEDPROOF_GUEST_ID)
}

/// Proves `input` and returns `system || borsh(succinct receipt with its claim pruned)`.
fn prove(input: &StatementInput) -> Result<Vec<u8>> {
    // Fail fast, natively, on a witness that cannot satisfy the statement.
    prove_statement(input).map_err(|error| anyhow::anyhow!("witness rejected: {error:?}"))?;
    let env = ExecutorEnv::builder().write(input)?.build()?;
    let started = Instant::now();
    let info =
        default_prover().prove_with_opts(env, SEEDPROOF_GUEST_ELF, &ProverOpts::succinct())?;
    eprintln!(
        "proved in {:.1} s, {} user cycles",
        started.elapsed().as_secs_f64(),
        info.stats.user_cycles
    );
    info.receipt.verify(image_id()).context("fresh proof does not verify")?;
    ensure!(
        info.receipt.journal.bytes == input.public.to_bytes(),
        "journal differs from public values"
    );
    let InnerReceipt::Succinct(mut receipt) = info.receipt.inner else {
        bail!("prover returned a non-succinct receipt");
    };
    receipt.claim = MaybePruned::Pruned(receipt.claim.digest());
    let mut proof = vec![RISC0_SUCCINCT_V3];
    proof.extend(borsh::to_vec(&receipt)?);
    Ok(proof)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["info"] => {
            println!(
                "{}",
                json!({ "image_id": format!("0x{}", image_id()), "risc0_zkvm": risc0_zkvm::VERSION })
            );
        }
        [] => {
            let mut body = String::new();
            std::io::stdin().read_to_string(&mut body)?;
            let request: Request = serde_json::from_str(&body).context("malformed request")?;
            let input = request.statement()?;
            let proof = prove(&input)?;
            println!(
                "{}",
                json!({
                    "proof": format!("0x{}", hex::encode(&proof)),
                    "image_id": format!("0x{}", image_id()),
                    "public_values": format!("0x{}", hex::encode(input.public.to_bytes())),
                })
            );
        }
        _ => {
            eprintln!("usage: seedproof [info]  (proving request as JSON on standard input)");
            std::process::exit(2);
        }
    }
    Ok(())
}
