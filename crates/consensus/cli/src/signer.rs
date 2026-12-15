//! Signer CLI Flags for consensus clients.
//!
//! This module defines argument types for configuring block signing,
//! supporting local secp256k1 keys, local post-quantum keys, and remote signers.

use std::{ffi::OsStr, fmt, path::PathBuf, str::FromStr, sync::Arc, time::Instant};

use alloy_primitives::{Address, B256};
use alloy_signer::{Signer, k256::ecdsa};
use alloy_signer_local::PrivateKeySigner;
use base_common_pq::{EpochCertificate, PqScheme, PqSigner, RotatingEpochSigner};
use base_consensus_peers::SecretKeyLoader;
use base_consensus_sources::{BlockSigner, ClientCert, RemoteSigner};
use clap::{
    Arg, Command, Parser,
    builder::{PossibleValue, PossibleValuesParser, TypedValueParser},
    error::ErrorKind,
};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use tracing::{info, warn};
use url::Url;

/// Signer CLI Flags
#[derive(Debug, Clone, Parser, Default, PartialEq, Eq)]
pub struct SignerArgs {
    /// An optional flag to specify a local private key for the sequencer to sign unsafe blocks.
    #[arg(
        long = "p2p.sequencer.key",
        env = "BASE_NODE_P2P_SEQUENCER_KEY",
        value_parser = SecretB256Parser,
        conflicts_with = "endpoint"
    )]
    pub sequencer_key: Option<B256>,
    /// An optional path to a file containing the sequencer private key.
    /// This is mutually exclusive with `p2p.sequencer.key`.
    #[arg(
        long = "p2p.sequencer.key.path",
        env = "BASE_NODE_P2P_SEQUENCER_KEY_PATH",
        conflicts_with = "sequencer_key"
    )]
    pub sequencer_key_path: Option<PathBuf>,
    /// The post-quantum scheme of the sequencer's local block signing key, used in place of
    /// `p2p.sequencer.key`. Requires `p2p.sequencer.pq-seed`. `faest-128s` and `faest-128f` cannot
    /// sign blocks directly and require `p2p.sequencer.pq-epoch`.
    #[arg(
        long = "p2p.sequencer.pq-scheme",
        env = "BASE_NODE_P2P_SEQUENCER_PQ_SCHEME",
        value_parser = PqSchemeParser,
        requires = "sequencer_pq_seed",
        conflicts_with_all = ["sequencer_key", "sequencer_key_path", "endpoint"]
    )]
    pub sequencer_pq_scheme: Option<PqScheme>,
    /// The 32-byte seed the post-quantum block signing key is derived from. Requires
    /// `p2p.sequencer.pq-scheme`.
    #[arg(
        long = "p2p.sequencer.pq-seed",
        env = "BASE_NODE_P2P_SEQUENCER_PQ_SEED",
        value_parser = SecretB256Parser.map(PqSeed),
        requires = "sequencer_pq_scheme",
        hide_env_values = true
    )]
    pub sequencer_pq_seed: Option<PqSeed>,
    /// Sign each block with a one-time key of an in-memory epoch tree that the post-quantum key
    /// certifies, instead of with the post-quantum key itself (`docs/pq/SPEC.md` section 7.1).
    /// Requires `p2p.sequencer.pq-scheme`.
    #[arg(
        long = "p2p.sequencer.pq-epoch",
        env = "BASE_NODE_P2P_SEQUENCER_PQ_EPOCH",
        default_value_t = false,
        requires = "sequencer_pq_scheme"
    )]
    pub sequencer_pq_epoch: bool,
    /// Threads that sign with an SLH-DSA key: the sequencer's block key when it signs each block
    /// itself, and the p2p identity key when it signs each handshake itself. Takes effect only in
    /// builds with the `mach205` feature, which sign on a persistent thread pool with the top
    /// hypertree layers cached (`docs/pq/SPEC.md` section 7); 0 or 1 signs on the calling thread.
    /// Defaults to 8.
    #[arg(long = "p2p.pq-sign-threads", env = "BASE_NODE_P2P_PQ_SIGN_THREADS")]
    pub pq_sign_threads: Option<usize>,
    /// The URL of the remote signer endpoint. If not provided, remote signer will be disabled.
    /// This is mutually exclusive with `p2p.sequencer.key`.
    /// This is required if any of the other signer flags are provided.
    #[arg(
        long = "p2p.signer.endpoint",
        env = "BASE_NODE_P2P_SIGNER_ENDPOINT",
        requires = "address"
    )]
    pub endpoint: Option<Url>,
    /// The address to sign transactions for. Required if `signer.endpoint` is provided.
    #[arg(
        long = "p2p.signer.address",
        env = "BASE_NODE_P2P_SIGNER_ADDRESS",
        requires = "endpoint"
    )]
    pub address: Option<Address>,
    /// Headers to pass to the remote signer. Format `key=value`. Value can contain any character
    /// allowed in a HTTP header. When using env vars, split with commas. When using flags one
    /// key value pair per flag.
    #[arg(long = "p2p.signer.header", env = "BASE_NODE_P2P_SIGNER_HEADER", requires = "endpoint")]
    pub header: Vec<String>,
    /// An optional path to CA certificates to be used for the remote signer.
    #[arg(long = "p2p.signer.tls.ca", env = "BASE_NODE_P2P_SIGNER_TLS_CA", requires = "endpoint")]
    pub ca_cert: Option<PathBuf>,
    /// An optional path to the client certificate for the remote signer. If specified,
    /// `signer.tls.key` must also be specified.
    #[arg(
        long = "p2p.signer.tls.cert",
        env = "BASE_NODE_P2P_SIGNER_TLS_CERT",
        requires = "key",
        requires = "endpoint"
    )]
    pub cert: Option<PathBuf>,
    /// An optional path to the client key for the remote signer. If specified,
    /// `signer.tls.cert` must also be specified.
    #[arg(
        long = "p2p.signer.tls.key",
        env = "BASE_NODE_P2P_SIGNER_TLS_KEY",
        requires = "cert",
        requires = "endpoint"
    )]
    pub key: Option<PathBuf>,
}

/// The 32-byte seed of a post-quantum key. `Debug` never prints it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PqSeed(pub B256);

impl fmt::Debug for PqSeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PqSeed(<redacted>)")
    }
}

/// Parses a post-quantum scheme name, one of [`PqSchemeParser::NAMES`].
#[derive(Debug, Clone, Copy)]
pub struct PqSchemeParser;

impl PqSchemeParser {
    /// The accepted names with their schemes, in the order of their wire ids: every post-quantum
    /// scheme.
    pub const SCHEMES: [(&'static str, PqScheme); 11] = [
        ("falcon512", PqScheme::Falcon512),
        ("leansphincs", PqScheme::LeanSphincs),
        ("slh-dsa-sha2-128s", PqScheme::SlhDsaSha2128s),
        ("ml-dsa-44", PqScheme::MlDsa44),
        ("ml-dsa-65", PqScheme::MlDsa65),
        ("ml-dsa-87", PqScheme::MlDsa87),
        ("slh-dsa-sha2-128f", PqScheme::SlhDsaSha2128f),
        ("slh-dsa-shake-128s", PqScheme::SlhDsaShake128s),
        ("slh-dsa-shake-128f", PqScheme::SlhDsaShake128f),
        ("faest-128s", PqScheme::Faest128s),
        ("faest-128f", PqScheme::Faest128f),
    ];
    /// The accepted names, in the order of their schemes' wire ids.
    pub const NAMES: [&'static str; 11] = {
        let mut names = [""; 11];
        let mut index = 0;
        while index < names.len() {
            names[index] = Self::SCHEMES[index].0;
            index += 1;
        }
        names
    };
}

impl TypedValueParser for PqSchemeParser {
    type Value = PqScheme;

    fn parse_ref(
        &self,
        cmd: &Command,
        arg: Option<&Arg>,
        value: &OsStr,
    ) -> Result<PqScheme, clap::Error> {
        let name = PossibleValuesParser::new(Self::NAMES).parse_ref(cmd, arg, value)?;
        Ok(Self::SCHEMES
            .into_iter()
            .find_map(|(known, scheme)| (known == name).then_some(scheme))
            .expect("the possible values are the known names"))
    }

    fn possible_values(&self) -> Option<Box<dyn Iterator<Item = PossibleValue> + '_>> {
        Some(Box::new(Self::NAMES.into_iter().map(PossibleValue::new)))
    }
}

/// Parses a secret 32-byte hex value. Unlike clap's inferred parser, its error never echoes the
/// supplied value, so a malformed secret is not printed at startup.
#[derive(Debug, Clone, Copy)]
pub struct SecretB256Parser;

impl TypedValueParser for SecretB256Parser {
    type Value = B256;

    fn parse_ref(
        &self,
        cmd: &Command,
        arg: Option<&Arg>,
        value: &OsStr,
    ) -> Result<B256, clap::Error> {
        value.to_str().and_then(|value| value.parse().ok()).ok_or_else(|| {
            let arg = arg.map_or_else(|| "...".to_owned(), ToString::to_string);
            clap::Error::raw(
                ErrorKind::ValueValidation,
                format!("invalid value for '{arg}': expected a 32-byte hex value (not shown)\n"),
            )
            .with_cmd(cmd)
        })
    }
}

/// Errors that can occur when parsing the signer arguments.
#[derive(Debug, thiserror::Error)]
pub enum SignerArgsParseError {
    /// The local sequencer key and remote signer cannot be specified at the same time.
    #[error("local sequencer key and remote signer cannot be specified at the same time")]
    LocalAndRemoteSigner,
    /// A post-quantum key cannot be combined with another signer. The remote signer is
    /// secp256k1-only.
    #[error(
        "--p2p.sequencer.pq-scheme/--p2p.sequencer.pq-seed cannot be combined with \
         --p2p.sequencer.key, --p2p.sequencer.key.path or the remote signer"
    )]
    PqAndOtherSigner,
    /// The post-quantum scheme and seed must be specified together.
    #[error("--p2p.sequencer.pq-scheme and --p2p.sequencer.pq-seed must be specified together")]
    IncompletePqSigner,
    /// The post-quantum scheme signs too slowly to sign each block directly.
    #[error("--p2p.sequencer.pq-scheme {0:?} requires --p2p.sequencer.pq-epoch")]
    PqSchemeRequiresEpoch(PqScheme),
    /// Both sequencer key and sequencer key path cannot be specified at the same time.
    #[error(
        "sequencer key and sequencer key path cannot both be specified, use either --p2p.sequencer.key or --p2p.sequencer.key.path"
    )]
    ConflictingSequencerKeyInputs,
    /// The sequencer key is invalid.
    #[error("sequencer key is invalid")]
    SequencerKeyInvalid(#[from] ecdsa::Error),
    /// Failed to load sequencer key from file.
    #[error("failed to load sequencer key from file")]
    SequencerKeyFileError(#[from] base_consensus_peers::KeypairError),
    /// The address is required if `signer.endpoint` is provided.
    #[error("address is required when `signer.endpoint` is provided")]
    AddressRequired,
    /// The header is invalid.
    #[error("header is invalid")]
    InvalidHeader,
    /// The private key field is required if `signer.tls.cert` is provided.
    #[error("private key field is required when `signer.tls.cert` is provided")]
    KeyRequired,
    /// The header name is invalid.
    #[error("header name is invalid")]
    InvalidHeaderName(#[from] reqwest::header::InvalidHeaderName),
    /// The header value is invalid.
    #[error("header value is invalid")]
    InvalidHeaderValue(#[from] reqwest::header::InvalidHeaderValue),
}

impl SignerArgs {
    /// Creates a [`BlockSigner`] from the [`SignerArgs`].
    ///
    /// The `l2_chain_id` is used to set the chain ID on the signer.
    pub fn config(self, l2_chain_id: u64) -> Result<Option<BlockSigner>, SignerArgsParseError> {
        match (self.sequencer_pq_scheme, self.sequencer_pq_seed) {
            (None, None) => {}
            (Some(scheme), Some(seed)) => {
                if self.sequencer_key.is_some()
                    || self.sequencer_key_path.is_some()
                    || self.endpoint.is_some()
                {
                    return Err(SignerArgsParseError::PqAndOtherSigner);
                }
                if self.sequencer_pq_epoch {
                    let root = Arc::new(self.pq_signer(scheme, seed.0.0, false));
                    return Ok(Some(
                        Arc::new(RotatingEpochSigner::new(
                            root,
                            EpochCertificate::BLOCK_DOMAIN,
                            l2_chain_id,
                        ))
                        .into(),
                    ));
                }
                if !scheme.signs_blocks() {
                    return Err(SignerArgsParseError::PqSchemeRequiresEpoch(scheme));
                }
                return Ok(Some(Arc::new(self.pq_signer(scheme, seed.0.0, true)).into()));
            }
            _ => return Err(SignerArgsParseError::IncompletePqSigner),
        }

        // First, resolve the sequencer key from either raw input or file
        let sequencer_key = self.resolve_sequencer_key()?;

        // The sequencer signer obtained from the CLI arguments.
        match (sequencer_key, self.config_remote()?) {
            (Some(_), Some(_)) => Err(SignerArgsParseError::LocalAndRemoteSigner),
            (Some(key), None) => Ok(Some(
                PrivateKeySigner::from_bytes(&key)?.with_chain_id(Some(l2_chain_id)).into(),
            )),
            (None, Some(signer)) => Ok(Some(signer.into())),
            (None, None) => Ok(None),
        }
    }

    /// The post-quantum key of `scheme` derived from `seed`. A key that signs each block or
    /// handshake itself (`direct`) is set up for frequent signing with
    /// `p2p.pq-sign-threads` ([`PqSigner::from_seed_with_threads`]); a key that only certifies
    /// epochs signs too rarely to need it. A direct SLH-DSA key signs once at startup to log its
    /// signing time, as a warning in a build without the `mach205` feature.
    pub fn pq_signer(&self, scheme: PqScheme, seed: [u8; 32], direct: bool) -> PqSigner {
        if !direct {
            return PqSigner::from_seed(scheme, seed);
        }
        let sign_threads = self.pq_sign_threads.unwrap_or(PqSigner::DEFAULT_SIGN_THREADS);
        let started = Instant::now();
        let signer = PqSigner::from_seed_with_threads(scheme, seed, sign_threads);
        if !scheme.is_slh_dsa() {
            return signer;
        }
        let setup = started.elapsed();
        let started = Instant::now();
        signer.sign(&B256::ZERO);
        let sign = started.elapsed();
        if PqSigner::FAST_SLH_DSA {
            info!(
                scheme = ?scheme,
                sign_threads,
                setup = ?setup,
                sign = ?sign,
                "signing SLH-DSA with mach205"
            );
        } else {
            warn!(
                scheme = ?scheme,
                sign = ?sign,
                "signing SLH-DSA with slh-dsa on one thread; build with the mach205 feature to sign faster"
            );
        }
        signer
    }

    /// Resolves the sequencer key from either the raw key or the key file.
    fn resolve_sequencer_key(&self) -> Result<Option<B256>, SignerArgsParseError> {
        match (self.sequencer_key, &self.sequencer_key_path) {
            (Some(key), None) => Ok(Some(key)),
            (None, Some(path)) => {
                let keypair = SecretKeyLoader::load(path)?;
                // Extract the private key bytes from the secp256k1 keypair
                let secp256k1_keypair = keypair
                    .try_into_secp256k1()
                    .map_err(|_| SignerArgsParseError::SequencerKeyInvalid(ecdsa::Error::new()))?;
                Ok(Some(B256::from_slice(&secp256k1_keypair.secret().to_bytes())))
            }
            (Some(_), Some(_)) => Err(SignerArgsParseError::ConflictingSequencerKeyInputs),
            (None, None) => Ok(None),
        }
    }

    /// Creates a [`RemoteSigner`] from the [`SignerArgs`].
    fn config_remote(self) -> Result<Option<RemoteSigner>, SignerArgsParseError> {
        let Some(endpoint) = self.endpoint else {
            return Ok(None);
        };

        let Some(address) = self.address else {
            return Err(SignerArgsParseError::AddressRequired);
        };

        let headers = self
            .header
            .iter()
            .map(|h| {
                let (key, value) = h.split_once('=').ok_or(SignerArgsParseError::InvalidHeader)?;
                Ok((HeaderName::from_str(key)?, HeaderValue::from_str(value)?))
            })
            .collect::<Result<HeaderMap, SignerArgsParseError>>()?;

        let client_cert = self
            .cert
            .clone()
            .map(|cert| {
                Ok::<_, SignerArgsParseError>(ClientCert {
                    cert,
                    key: self.key.clone().ok_or(SignerArgsParseError::KeyRequired)?,
                })
            })
            .transpose()?;

        Ok(Some(RemoteSigner {
            address,
            endpoint,
            ca_cert: self.ca_cert.clone(),
            client_cert,
            headers,
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use alloy_primitives::hex;

    use super::*;

    const SEED: &str = "0x0101010101010101010101010101010101010101010101010101010101010101";

    /// The flag accepts only post-quantum schemes that can certify block epochs.
    #[test]
    fn pq_scheme_flag_rejects_unsupported_schemes() {
        for name in ["slhdsa-sha2-128s", "p521", "shrincs"] {
            let args = ["test", "--p2p.sequencer.pq-scheme", name, "--p2p.sequencer.pq-seed", SEED];
            assert!(SignerArgs::try_parse_from(args).is_err(), "{name}");
        }
    }

    #[test]
    fn pq_flags_configure_a_local_pq_signer() {
        for (name, scheme) in [
            ("falcon512", PqScheme::Falcon512),
            ("leansphincs", PqScheme::LeanSphincs),
            ("ml-dsa-44", PqScheme::MlDsa44),
            ("ml-dsa-65", PqScheme::MlDsa65),
            ("ml-dsa-87", PqScheme::MlDsa87),
            ("slh-dsa-sha2-128s", PqScheme::SlhDsaSha2128s),
            ("slh-dsa-sha2-128f", PqScheme::SlhDsaSha2128f),
            ("slh-dsa-shake-128s", PqScheme::SlhDsaShake128s),
            ("slh-dsa-shake-128f", PqScheme::SlhDsaShake128f),
        ] {
            let args = SignerArgs::try_parse_from([
                "test",
                "--p2p.sequencer.pq-scheme",
                name,
                "--p2p.sequencer.pq-seed",
                SEED,
            ])
            .unwrap();

            let Some(BlockSigner::LocalPq(signer)) = args.config(8453).unwrap() else {
                panic!("expected a local PQ signer for {name}");
            };
            assert_eq!(signer.address(), PqSigner::from_seed(scheme, [1; 32]).address());
        }
    }

    /// FAEST does not sign blocks directly ([`PqScheme::signs_blocks`]), so it is accepted only as
    /// the root key of epoch signing.
    #[test]
    fn faest_requires_epoch_signing() {
        for (name, scheme) in
            [("faest-128s", PqScheme::Faest128s), ("faest-128f", PqScheme::Faest128f)]
        {
            let pq = ["test", "--p2p.sequencer.pq-scheme", name, "--p2p.sequencer.pq-seed", SEED];
            let direct = SignerArgs::try_parse_from(pq).unwrap();
            assert!(!direct.sequencer_pq_epoch);
            let error = direct.config(8453).unwrap_err();
            assert!(
                matches!(error, SignerArgsParseError::PqSchemeRequiresEpoch(s) if s == scheme),
                "{name}"
            );
            assert!(error.to_string().contains("--p2p.sequencer.pq-epoch"), "{error}");

            let epoch =
                SignerArgs::try_parse_from([&pq[..], &["--p2p.sequencer.pq-epoch"]].concat())
                    .unwrap();
            assert!(epoch.sequencer_pq_epoch);
            let Some(BlockSigner::LocalPqEpoch(signer)) = epoch.config(8453).unwrap() else {
                panic!("expected a local epoch signer for {name}");
            };
            assert_eq!(signer.root().address(), PqSigner::from_seed(scheme, [1; 32]).address());
        }
    }

    #[test]
    fn pq_epoch_flag_parses_and_requires_a_pq_scheme() {
        let pq =
            ["test", "--p2p.sequencer.pq-scheme", "falcon512", "--p2p.sequencer.pq-seed", SEED];
        assert!(!SignerArgs::try_parse_from(pq).unwrap().sequencer_pq_epoch);
        let args =
            SignerArgs::try_parse_from([&pq[..], &["--p2p.sequencer.pq-epoch"]].concat()).unwrap();
        assert!(args.sequencer_pq_epoch);
        assert!(SignerArgs::try_parse_from(["test", "--p2p.sequencer.pq-epoch"]).is_err());
    }

    #[test]
    fn pq_sign_threads_flag_parses_without_a_pq_scheme() {
        assert_eq!(SignerArgs::try_parse_from(["test"]).unwrap().pq_sign_threads, None);
        let args = SignerArgs::try_parse_from(["test", "--p2p.pq-sign-threads", "0"]).unwrap();
        assert_eq!(args.pq_sign_threads, Some(0));
        assert!(SignerArgs::try_parse_from(["test", "--p2p.pq-sign-threads", "-1"]).is_err());
        assert!(SignerArgs::try_parse_from(["test", "--p2p.pq-sign-threads", "many"]).is_err());
    }

    /// Direct SLH-DSA and ML-DSA keys and epoch roots all sign as the same key: the thread count
    /// changes how a direct SLH-DSA key signs, never what it signs.
    #[test]
    fn pq_sign_threads_select_the_signer_without_changing_the_key() {
        let message = B256::repeat_byte(0xcd);
        for (name, scheme) in
            [("slh-dsa-sha2-128f", PqScheme::SlhDsaSha2128f), ("ml-dsa-44", PqScheme::MlDsa44)]
        {
            let reference = PqSigner::from_seed(scheme, [1; 32]);
            for threads in ["1", "3"] {
                let args = SignerArgs::try_parse_from([
                    "test",
                    "--p2p.sequencer.pq-scheme",
                    name,
                    "--p2p.sequencer.pq-seed",
                    SEED,
                    "--p2p.pq-sign-threads",
                    threads,
                ])
                .unwrap();
                let Some(BlockSigner::LocalPq(signer)) = args.config(8453).unwrap() else {
                    panic!("expected a direct PQ signer for {name}");
                };
                assert_eq!(signer.public_key(), reference.public_key(), "{name}");
                assert_eq!(signer.sign(&message), reference.sign(&message), "{name}");
            }
        }
        let epoch = SignerArgs::try_parse_from([
            "test",
            "--p2p.sequencer.pq-scheme",
            "slh-dsa-sha2-128f",
            "--p2p.sequencer.pq-seed",
            SEED,
            "--p2p.sequencer.pq-epoch",
            "--p2p.pq-sign-threads",
            "3",
        ])
        .unwrap();
        let Some(BlockSigner::LocalPqEpoch(signer)) = epoch.config(8453).unwrap() else {
            panic!("expected an epoch signer");
        };
        assert_eq!(
            signer.root().public_key(),
            PqSigner::from_seed(PqScheme::SlhDsaSha2128f, [1; 32]).public_key()
        );
    }

    #[test]
    fn debug_output_redacts_the_pq_seed() {
        let args = SignerArgs::try_parse_from([
            "test",
            "--p2p.sequencer.pq-scheme",
            "slh-dsa-sha2-128s",
            "--p2p.sequencer.pq-seed",
            SEED,
            "--p2p.sequencer.pq-epoch",
        ])
        .unwrap();
        assert_eq!(args.sequencer_pq_seed, Some(PqSeed(B256::repeat_byte(1))));

        for debug in [format!("{args:?}"), format!("{args:#?}")] {
            assert!(!debug.contains(&SEED[2..]), "{debug}");
        }
    }

    /// A malformed secret, such as the real one with a trailing newline from an environment
    /// variable, must not be echoed in the startup error.
    #[test]
    fn malformed_secrets_are_not_echoed_in_parse_errors() {
        let pq = |seed: &str| {
            SignerArgs::try_parse_from([
                "test",
                "--p2p.sequencer.pq-scheme",
                "falcon512",
                "--p2p.sequencer.pq-seed",
                seed,
            ])
        };
        let key = |key: &str| SignerArgs::try_parse_from(["test", "--p2p.sequencer.key", key]);

        assert_eq!(pq(SEED).unwrap().sequencer_pq_seed, Some(PqSeed(B256::repeat_byte(1))));
        assert_eq!(key(SEED).unwrap().sequencer_key, Some(B256::repeat_byte(1)));
        for malformed in [format!("{SEED}\n"), format!("{SEED}01"), SEED[2..65].to_string()] {
            for error in [pq(&malformed).unwrap_err(), key(&malformed).unwrap_err()] {
                assert_eq!(error.kind(), clap::error::ErrorKind::ValueValidation);
                for rendered in [error.to_string(), error.render().ansi().to_string()] {
                    assert!(!rendered.contains(&SEED[2..65]), "{rendered}");
                }
            }
        }
    }

    /// The devnet names the unsafe block signer by address; it must be the seed's key.
    #[test]
    fn devnet_pq_sequencer_addresses_match_the_seed() {
        let devnet_env: HashMap<&str, &str> = include_str!("../../../../etc/docker/devnet-env")
            .lines()
            .filter_map(|line| line.split_once('='))
            .collect();
        let seed: B256 = devnet_env["SEQUENCER_PQ_SEED"].parse().unwrap();
        for (variable, scheme) in [
            ("SEQUENCER_PQ_FALCON512_ADDR", PqScheme::Falcon512),
            ("SEQUENCER_PQ_LEANSPHINCS_ADDR", PqScheme::LeanSphincs),
            ("SEQUENCER_PQ_SLH_DSA_ADDR", PqScheme::SlhDsaSha2128s),
            ("SEQUENCER_PQ_ML_DSA_44_ADDR", PqScheme::MlDsa44),
            ("SEQUENCER_PQ_ML_DSA_65_ADDR", PqScheme::MlDsa65),
            ("SEQUENCER_PQ_ML_DSA_87_ADDR", PqScheme::MlDsa87),
            ("SEQUENCER_PQ_SLH_DSA_SHA2_128F_ADDR", PqScheme::SlhDsaSha2128f),
            ("SEQUENCER_PQ_SLH_DSA_SHAKE_128S_ADDR", PqScheme::SlhDsaShake128s),
            ("SEQUENCER_PQ_SLH_DSA_SHAKE_128F_ADDR", PqScheme::SlhDsaShake128f),
            ("SEQUENCER_PQ_FAEST_128S_ADDR", PqScheme::Faest128s),
            ("SEQUENCER_PQ_FAEST_128F_ADDR", PqScheme::Faest128f),
        ] {
            let address: Address = devnet_env[variable].parse().unwrap();
            assert_eq!(address, PqSigner::from_seed(scheme, seed.0).address(), "{variable}");
        }
    }

    /// The PQ-system-addresses devnet mode hands the L2 system roles to these addresses by name; each
    /// must be its seed's leanSPHINCS key.
    #[test]
    fn devnet_pq_system_addresses_match_their_seeds() {
        let devnet_env: HashMap<&str, &str> = include_str!("../../../../etc/docker/devnet-env")
            .lines()
            .filter_map(|line| line.split_once('='))
            .collect();
        for (seed_variable, address_variable) in [
            ("PQ_SYSTEM_OWNER_SEED", "PQ_SYSTEM_OWNER_ADDR"),
            ("PQ_ACTIVATION_ADMIN_SEED", "PQ_ACTIVATION_ADMIN_ADDR"),
        ] {
            let seed: B256 = devnet_env[seed_variable].parse().unwrap();
            let address: Address = devnet_env[address_variable].parse().unwrap();
            assert_eq!(
                address,
                PqSigner::from_seed(PqScheme::LeanSphincs, seed.0).address(),
                "{address_variable}"
            );
        }
    }

    #[test]
    fn pq_flags_conflict_with_other_signers_and_require_each_other() {
        let pq = ["--p2p.sequencer.pq-scheme", "falcon512", "--p2p.sequencer.pq-seed", SEED];
        let key = hex::encode([2u8; 32]);
        for other in [
            vec!["--p2p.sequencer.key", key.as_str()],
            vec!["--p2p.sequencer.key.path", "/tmp/key.hex"],
            vec![
                "--p2p.signer.endpoint",
                "http://localhost:8080",
                "--p2p.signer.address",
                "0xAf6E19BE0F9cE7f8afd49a1824851023A8249e8a",
            ],
        ] {
            let argv = [&["test"][..], &pq, &other].concat();
            assert!(SignerArgs::try_parse_from(&argv).is_err(), "{other:?}");
        }
        assert!(
            SignerArgs::try_parse_from(["test", "--p2p.sequencer.pq-scheme", "falcon512"]).is_err()
        );
        assert!(SignerArgs::try_parse_from(["test", "--p2p.sequencer.pq-seed", SEED]).is_err());
        assert!(
            SignerArgs::try_parse_from([
                "test",
                "--p2p.sequencer.pq-scheme",
                "dilithium",
                "--p2p.sequencer.pq-seed",
                SEED
            ])
            .is_err()
        );
    }

    #[test]
    fn pq_signer_with_remote_signer_is_a_startup_error() {
        let args = SignerArgs {
            sequencer_pq_scheme: Some(PqScheme::Falcon512),
            sequencer_pq_seed: Some(PqSeed(B256::repeat_byte(1))),
            endpoint: Some(Url::parse("http://localhost:8080").unwrap()),
            address: Some(Address::repeat_byte(1)),
            ..Default::default()
        };
        assert!(matches!(args.config(8453), Err(SignerArgsParseError::PqAndOtherSigner)));

        let incomplete =
            SignerArgs { sequencer_pq_scheme: Some(PqScheme::Falcon512), ..Default::default() };
        assert!(matches!(incomplete.config(8453), Err(SignerArgsParseError::IncompletePqSigner)));
    }
}
