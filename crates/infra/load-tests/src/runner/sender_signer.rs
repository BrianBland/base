use std::sync::Arc;

use alloy_eips::Encodable2718;
use alloy_primitives::{Address, B256, Bytes, U256, keccak256};
use alloy_signer::SignerSync;
use alloy_signer_local::PrivateKeySigner;
use alloy_sol_types::SolCall;
use base_common_base_tx::IntrinsicGas;
use base_common_consensus::{
    Call, TxBase, TxBaseAccountConfig, TxBaseAccountOwner, TxBaseConfigAuth, TxBaseConstants,
    TxBaseRegisteredKeyAuth, TxBaseSigned,
};
use base_common_pq::{PqKeyRegistry, PqScheme, PqSigner};
use base_common_precompiles::{IPqKeyRegistry, PqKeyRegistryPrecompile};

use crate::{BaselineError, Result};

/// Named sender authentication supported by the transfer workload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamedAuthKind {
    /// Named secp256k1.
    NamedK1,
    /// Falcon-512.
    Falcon512,
    /// Falcon-512 with its key registered during setup, authenticating with its signature alone.
    Falcon512Registered,
    /// leanSPHINCS.
    LeanSphincs,
    /// SLH-DSA-SHA2-128s.
    SlhDsaSha2128s,
    /// ML-DSA-44.
    MlDsa44,
    /// ML-DSA-65.
    MlDsa65,
    /// ML-DSA-87.
    MlDsa87,
    /// SLH-DSA-SHA2-128f.
    SlhDsaSha2128f,
    /// SLH-DSA-SHAKE-128s.
    SlhDsaShake128s,
    /// SLH-DSA-SHAKE-128f.
    SlhDsaShake128f,
    /// FAEST-128s.
    Faest128s,
    /// FAEST-128f.
    Faest128f,
    /// Configurable account requiring both secp256k1 and Falcon-512.
    Config2Of2Falcon512,
}

impl NamedAuthKind {
    /// Stable YAML workload name.
    pub const fn workload_name(self) -> &'static str {
        match self {
            Self::NamedK1 => "eip8430_transfer_named_k1",
            Self::Falcon512 => "eip8430_transfer_falcon512",
            Self::Falcon512Registered => "eip8430_transfer_falcon512_registered",
            Self::LeanSphincs => "eip8430_transfer_leansphincs",
            Self::SlhDsaSha2128s => "eip8430_transfer_slhdsa_sha2_128s",
            Self::MlDsa44 => "eip8430_transfer_mldsa44",
            Self::MlDsa65 => "eip8430_transfer_mldsa65",
            Self::MlDsa87 => "eip8430_transfer_mldsa87",
            Self::SlhDsaSha2128f => "eip8430_transfer_slhdsa_sha2_128f",
            Self::SlhDsaShake128s => "eip8430_transfer_slhdsa_shake_128s",
            Self::SlhDsaShake128f => "eip8430_transfer_slhdsa_shake_128f",
            Self::Faest128s => "eip8430_transfer_faest_128s",
            Self::Faest128f => "eip8430_transfer_faest_128f",
            Self::Config2Of2Falcon512 => "eip8430_transfer_config_2of2_falcon512",
        }
    }
}

/// Cached signing material for one funded sender.
#[derive(Clone, Debug)]
pub enum SenderSigner {
    /// Legacy EIP-1559 or bare Base transaction key.
    Legacy(PrivateKeySigner),
    /// Named EIP-8430 signer.
    Named(Arc<NamedSenderSigner>),
}

impl SenderSigner {
    /// Key used by existing Ethereum and validity submission paths.
    pub const fn legacy_key(&self) -> Option<&PrivateKeySigner> {
        match self {
            Self::Legacy(key) => Some(key),
            Self::Named(_) => None,
        }
    }
}

/// Deterministically derived signer for a named EIP-8430 workload account.
#[derive(Debug)]
pub enum NamedSenderSigner {
    /// Single named secp256k1 signer.
    K1(PrivateKeySigner),
    /// Single PQ signer and cached address.
    Pq(PqSigner, Address),
    /// Falcon-512 signer whose key is registered, and its cached address: signs with the signature
    /// alone.
    RegisteredFalcon512(PqSigner, Address),
    /// A version-zero two-owner account and its derived address.
    Config {
        /// First or second signer, as determined by owner address.
        k1: PrivateKeySigner,
        /// First or second signer, as determined by owner address.
        falcon: PqSigner,
        /// Owner order and threshold embedded in the transaction.
        config: TxBaseAccountConfig,
        /// Address derived from the initial configuration.
        account: Address,
    },
}

impl NamedSenderSigner {
    /// Derives the named signer from a deterministic sender-pool key. The PQ derivation is
    /// domain-separated from the input key and from other named workloads.
    pub fn derive(kind: NamedAuthKind, k1: PrivateKeySigner) -> Self {
        if kind == NamedAuthKind::NamedK1 {
            return Self::K1(k1);
        }
        let seed = keccak256(
            [
                b"base-load-test:sender:".as_slice(),
                kind.workload_name().as_bytes(),
                k1.to_bytes().as_slice(),
            ]
            .concat(),
        );
        let scheme = match kind {
            NamedAuthKind::LeanSphincs => PqScheme::LeanSphincs,
            NamedAuthKind::SlhDsaSha2128s => PqScheme::SlhDsaSha2128s,
            NamedAuthKind::MlDsa44 => PqScheme::MlDsa44,
            NamedAuthKind::MlDsa65 => PqScheme::MlDsa65,
            NamedAuthKind::MlDsa87 => PqScheme::MlDsa87,
            NamedAuthKind::SlhDsaSha2128f => PqScheme::SlhDsaSha2128f,
            NamedAuthKind::SlhDsaShake128s => PqScheme::SlhDsaShake128s,
            NamedAuthKind::SlhDsaShake128f => PqScheme::SlhDsaShake128f,
            NamedAuthKind::Faest128s => PqScheme::Faest128s,
            NamedAuthKind::Faest128f => PqScheme::Faest128f,
            _ => PqScheme::Falcon512,
        };
        let pq = PqSigner::from_seed(scheme, seed.0);
        let address = pq.address();
        if kind == NamedAuthKind::Config2Of2Falcon512 {
            let mut owners = [k1.address(), address];
            owners.sort_unstable();
            let config = TxBaseAccountConfig {
                salt: keccak256([b"base-load-test:config:".as_slice(), seed.as_slice()].concat()),
                version: 0,
                threshold: 2,
                owners: owners
                    .into_iter()
                    .map(|owner| TxBaseAccountOwner { owner, weight: 1 })
                    .collect(),
            };
            let account = config.account();
            Self::Config { k1, falcon: pq, config, account }
        } else if kind == NamedAuthKind::Falcon512Registered {
            Self::RegisteredFalcon512(pq, address)
        } else {
            Self::Pq(pq, address)
        }
    }

    /// Funded sender address committed to by the transaction signature.
    pub const fn address(&self) -> Address {
        match self {
            Self::K1(key) => key.address(),
            Self::Pq(_, address)
            | Self::RegisteredFalcon512(_, address)
            | Self::Config { account: address, .. } => *address,
        }
    }

    /// Signs a named sender digest in its on-chain auth format.
    pub fn sign(&self, hash: B256) -> Result<Bytes> {
        let sign_k1 = |key: &PrivateKeySigner, digest: &B256| {
            key.sign_hash_sync(digest).map(|sig| sig.as_bytes()).map_err(|e| {
                BaselineError::Transaction(format!("failed to sign native sender digest: {e}"))
            })
        };
        let sign_pq = |key: &PqSigner, digest: &B256| {
            [key.scheme().authenticator().as_slice(), key.public_key(), &key.sign(digest)].concat()
        };
        Ok(Bytes::from(match self {
            Self::K1(key) => {
                [TxBaseConstants::K1_AUTHENTICATOR.as_slice(), &sign_k1(key, &hash)?].concat()
            }
            Self::Pq(key, _) => sign_pq(key, &hash),
            Self::RegisteredFalcon512(key, _) => [
                key.scheme().authenticator().as_slice(),
                &key.sign(&TxBaseRegisteredKeyAuth::signing_hash(hash)),
            ]
            .concat(),
            Self::Config { k1, falcon, config, account } => {
                let digest = config.owner_digest(hash, *account);
                let k1_sig = sign_k1(k1, &digest)?;
                let pq_sig = sign_pq(falcon, &digest);
                let mut signatures = [k1_sig.as_slice(), pq_sig.as_slice()];
                if config.owners[0].owner != k1.address() {
                    signatures.swap(0, 1);
                }
                TxBaseConfigAuth::encode(config, &signatures)
            }
        }))
    }

    /// The encoded Base transaction that registers this signer's key in the key registry, sent
    /// from its own account at `nonce` and carrying the key, or `None` for a signer whose
    /// transfers carry their keys. Its gas limit is the node's intrinsic gas plus the price of
    /// storing a new entry.
    pub fn registration(
        &self,
        chain_id: u64,
        nonce: u64,
        max_fee_per_gas: u128,
        max_priority_fee_per_gas: u128,
    ) -> Option<Bytes> {
        let Self::RegisteredFalcon512(key, address) = self else {
            return None;
        };
        let data = IPqKeyRegistry::registerCall {
            authenticator: key.scheme().authenticator(),
            publicKey: Bytes::copy_from_slice(key.public_key()),
        }
        .abi_encode();
        let mut tx = TxBase {
            chain_id,
            sender: Some(*address),
            nonce_sequence: nonce,
            max_fee_per_gas,
            max_priority_fee_per_gas,
            calls: vec![vec![Call {
                to: PqKeyRegistry::ADDRESS,
                value: U256::ZERO,
                data: data.into(),
            }]],
            ..Default::default()
        };
        let auth = |signature: &[u8]| {
            Bytes::from(
                [key.scheme().authenticator().as_slice(), key.public_key(), signature].concat(),
            )
        };
        // Intrinsic gas depends on the auth blob's length, not its signature.
        let unsigned = vec![0; key.scheme().signature_len()];
        let intrinsic = IntrinsicGas::compute(
            &TxBaseSigned::new(tx.clone(), auth(&unsigned), Bytes::new()),
            *address,
        );
        tx.gas_limit = (intrinsic.sender_intrinsic() + PqKeyRegistryPrecompile::REGISTER_COST)
            .max(intrinsic.sender_floor());
        let signature = key.sign(&tx.sender_signature_hash());
        Some(Bytes::from(TxBaseSigned::new(tx, auth(&signature), Bytes::new()).encoded_2718()))
    }
}
