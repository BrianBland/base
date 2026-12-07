//! Seed-ownership recovery of a named Base transaction sender: a proof that
//! the account's secp256k1 key derives from a seed the sender knows, and the
//! configurable-account configuration that takes the account over.

use alloc::vec::Vec;

use alloy_primitives::{B256, keccak256};
use alloy_rlp::{Decodable, Encodable, Header};

use super::{TxBaseAccountConfig, TxBaseConstants};

/// A named sender's auth blob that selects
/// [`TxBaseConstants::RECOVERY_AUTHENTICATOR`]:
/// `authenticator(20) || rlp([hash_id, new_config, proof])`.
///
/// Parsing checks the shape and verifies nothing: a known `hash_id`, a
/// well-formed configuration, a `proof` of 1 to [`Self::MAX_PROOF_LEN`] bytes
/// (`system(1) || proof bytes`), canonical RLP and no trailing bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxBaseRecoveryAuth<'a> {
    /// The derivation from secret to key that was proven.
    pub hash_id: u8,
    /// The configuration that controls the account once it is recovered.
    pub new_config: TxBaseAccountConfig,
    /// `system(1) || proof bytes`.
    pub proof: &'a [u8],
}

impl<'a> TxBaseRecoveryAuth<'a> {
    /// `hash_id` of a proof from a BIP-32 seed.
    pub const HASH_ID_BIP32_SEED: u8 = 1;
    /// `hash_id` of a proof from a BIP-39 mnemonic.
    pub const HASH_ID_BIP39_MNEMONIC: u8 = 2;
    /// Maximum length of `proof`, system byte included: room above the
    /// 223,047 bytes of a RISC Zero succinct proof.
    pub const MAX_PROOF_LEN: usize = 256 * 1024;
    /// Domain of [`Self::new_owner`].
    pub const NEW_OWNER_DOMAIN: &'static [u8] = b"base:account-recovery:v1";

    /// The `new_owner` public value a recovery proof must commit to:
    /// `keccak256(NEW_OWNER_DOMAIN || config_hash(new_config) ||
    /// sender_signature_hash)`. Committing to the sender signature hash binds
    /// the proof to the whole transaction body (chain id, nonce, fees, gas
    /// limit, account changes, calls, metadata and payer), so an observer
    /// cannot reuse a pending proof in another transaction.
    pub fn new_owner(config_hash: B256, sender_signature_hash: B256) -> B256 {
        keccak256(
            [Self::NEW_OWNER_DOMAIN, config_hash.as_slice(), sender_signature_hash.as_slice()]
                .concat(),
        )
    }

    /// Whether the leading 20 bytes of `auth` select the recovery
    /// authenticator, whatever the rest of the blob.
    pub fn is_selected_by(auth: &[u8]) -> bool {
        auth.starts_with(TxBaseConstants::RECOVERY_AUTHENTICATOR.as_slice())
    }

    /// The proof-system byte of [`Self::proof`].
    pub fn system(&self) -> u8 {
        self.proof[0]
    }

    /// The proof bytes after the system byte.
    pub fn proof_bytes(&self) -> &'a [u8] {
        &self.proof[1..]
    }

    /// Parses `auth`. Returns `None` when it does not select the recovery
    /// authenticator or is malformed.
    pub fn parse(auth: &'a [u8]) -> Option<Self> {
        let mut blob = auth.strip_prefix(TxBaseConstants::RECOVERY_AUTHENTICATOR.as_slice())?;
        let mut items = Header::decode_bytes(&mut blob, true).ok()?;
        if !blob.is_empty() {
            return None;
        }
        let hash_id = u8::decode(&mut items).ok()?;
        if hash_id != Self::HASH_ID_BIP32_SEED && hash_id != Self::HASH_ID_BIP39_MNEMONIC {
            return None;
        }
        let new_config = TxBaseAccountConfig::decode_from(&mut items)?;
        let proof = Header::decode_bytes(&mut items, false).ok()?;
        if !items.is_empty() || proof.is_empty() || proof.len() > Self::MAX_PROOF_LEN {
            return None;
        }
        Some(Self { hash_id, new_config, proof })
    }

    /// Encodes `authenticator || rlp([hash_id, new_config, proof])`.
    pub fn encode(hash_id: u8, new_config: &TxBaseAccountConfig, proof: &[u8]) -> Vec<u8> {
        let outer = Header {
            list: true,
            payload_length: hash_id.length() + new_config.length() + proof.length(),
        };
        let mut blob = TxBaseConstants::RECOVERY_AUTHENTICATOR.to_vec();
        blob.reserve(outer.length() + outer.payload_length);
        outer.encode(&mut blob);
        hash_id.encode(&mut blob);
        new_config.encode(&mut blob);
        proof.encode(&mut blob);
        blob
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use alloy_primitives::{Address, B256};

    use super::*;
    use crate::TxBaseAccountOwner;

    fn config() -> TxBaseAccountConfig {
        TxBaseAccountConfig {
            salt: B256::repeat_byte(0x5e),
            version: 0,
            threshold: 1,
            owners: vec![TxBaseAccountOwner { owner: Address::repeat_byte(0x11), weight: 1 }],
        }
    }

    #[test]
    fn round_trips_a_well_formed_blob() {
        let proof = [1u8, 2, 3];
        let blob = TxBaseRecoveryAuth::encode(1, &config(), &proof);
        assert!(TxBaseRecoveryAuth::is_selected_by(&blob));
        let parsed = TxBaseRecoveryAuth::parse(&blob).expect("well formed");
        assert_eq!(parsed, TxBaseRecoveryAuth { hash_id: 1, new_config: config(), proof: &proof });
        assert_eq!((parsed.system(), parsed.proof_bytes()), (1, &proof[1..]));
    }

    #[test]
    fn malformed_blobs_are_rejected() {
        let malformed_config = TxBaseAccountConfig { threshold: 2, ..config() };
        let oversized = vec![1u8; TxBaseRecoveryAuth::MAX_PROOF_LEN + 1];
        let cases = [
            ("unknown hash_id", TxBaseRecoveryAuth::encode(3, &config(), &[1])),
            ("zero hash_id", TxBaseRecoveryAuth::encode(0, &config(), &[1])),
            ("malformed config", TxBaseRecoveryAuth::encode(1, &malformed_config, &[1])),
            ("empty proof", TxBaseRecoveryAuth::encode(1, &config(), &[])),
            ("oversized proof", TxBaseRecoveryAuth::encode(1, &config(), &oversized)),
        ];
        for (case, blob) in cases {
            assert_eq!(TxBaseRecoveryAuth::parse(&blob), None, "{case}");
        }
        let mut trailing = TxBaseRecoveryAuth::encode(1, &config(), &[1]);
        trailing.push(0);
        assert_eq!(TxBaseRecoveryAuth::parse(&trailing), None, "trailing bytes");
        let mut other = TxBaseConstants::CONFIGURABLE_ACCOUNT_AUTHENTICATOR.to_vec();
        other.extend_from_slice(&TxBaseRecoveryAuth::encode(1, &config(), &[1])[20..]);
        assert_eq!(TxBaseRecoveryAuth::parse(&other), None, "other authenticator");
    }

    #[test]
    fn new_owner_commits_to_the_domain_the_config_and_the_body() {
        let (config_hash, body) = (B256::repeat_byte(0x11), B256::repeat_byte(0x22));
        let preimage = [b"base:account-recovery:v1".as_slice(), &[0x11; 32], &[0x22; 32]].concat();
        assert_eq!(TxBaseRecoveryAuth::new_owner(config_hash, body), keccak256(preimage));
    }
}
