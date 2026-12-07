//! The seed-ownership recovery transaction (spec section 8.2): the configuration that takes the
//! account over, the transaction body, the `new_owner` commitment to both that the proof must make,
//! and the transaction that carries the proof.

use alloy_eips::Encodable2718;
use alloy_primitives::{Address, B256, Bytes, U256};
use base_common_base_tx::IntrinsicGas;
use base_common_consensus::{
    TxBase, TxBaseAccountConfig, TxBaseAccountOwner, TxBaseRecoveryAuth, TxBaseSigned,
};
use serde::{Deserialize, Serialize};

/// A recovery of `account` to a 1-of-1 configurable account owned by `owner`.
///
/// The proof commits to the transaction body, so every field but `proof` must be the same when
/// the proof is requested and when the transaction is built: a changed nonce or fee needs a new
/// proof.
#[derive(Debug, Clone, Deserialize)]
pub struct RecoveryTxRequest {
    /// EIP-155 chain id the proof commits to.
    pub chain_id: u64,
    /// The secp256k1 account being recovered.
    pub account: Address,
    /// The account's nonce.
    pub nonce: u64,
    /// Fee cap per gas, in wei.
    pub max_fee_per_gas: u64,
    /// Tip cap per gas, in wei.
    pub max_priority_fee_per_gas: u64,
    /// The new owner, typically a PQ address.
    pub owner: Address,
    /// Salt of the new configuration; zero by default.
    #[serde(default)]
    pub salt: B256,
    /// The derivation the proof is for: 1 from the seed (the default), 2 from the mnemonic.
    #[serde(default = "RecoveryTxRequest::default_hash_id")]
    pub hash_id: u8,
    /// `system || proof bytes` from the prover. Without it only the body and the commitment are
    /// returned.
    #[serde(default)]
    pub proof: Option<Bytes>,
}

/// The body the proof authorizes, its commitment and, when the request carries a proof, the
/// transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryTx {
    /// `config_hash(new_config)`.
    pub config_hash: B256,
    /// RLP of the new configuration, as `updateConfig` takes it later.
    pub new_config: Bytes,
    /// The sender signature hash of the body, which the proof binds.
    pub sender_signature_hash: B256,
    /// The `new_owner` the proof must commit to:
    /// `keccak256("base:account-recovery:v1" || config_hash || sender_signature_hash)`.
    pub new_owner: B256,
    /// The transaction body being authorized, for the user to check before proving.
    pub body: RecoveryTxBody,
    /// EIP-2718 encoding, ready for `eth_sendRawTransaction`.
    pub raw: Option<Bytes>,
    /// Length of [`Self::raw`].
    pub raw_len: usize,
    /// Transaction hash.
    pub hash: Option<B256>,
}

/// The fields of a recovery's body a user checks before proving.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryTxBody {
    /// Chain id.
    pub chain_id: u64,
    /// The recovered account, the named sender.
    pub sender: Address,
    /// Protocol nonce.
    pub nonce: u64,
    /// Fee cap per gas, in wei.
    pub max_fee_per_gas: u64,
    /// Tip cap per gas, in wei.
    pub max_priority_fee_per_gas: u64,
    /// Gas limit: the intrinsic gas of a recovery whose proof has the maximum length.
    pub gas_limit: u64,
    /// Number of calls: none, the recovery only hands the account over.
    pub calls: usize,
    /// The payer: none, the account pays for itself.
    pub payer: Option<Address>,
}

impl RecoveryTxRequest {
    const fn default_hash_id() -> u8 {
        TxBaseRecoveryAuth::HASH_ID_BIP32_SEED
    }

    /// `[salt, 0, 1, [[owner, 1]]]`.
    pub fn new_config(&self) -> TxBaseAccountConfig {
        TxBaseAccountConfig {
            salt: self.salt,
            version: 0,
            threshold: 1,
            owners: vec![TxBaseAccountOwner { owner: self.owner, weight: 1 }],
        }
    }

    /// The self-paid body with no calls. Its gas limit is the intrinsic gas with a proof of
    /// [`TxBaseRecoveryAuth::MAX_PROOF_LEN`] bytes, so it is known before the proof and covers
    /// any proof.
    pub fn body(&self) -> TxBase {
        let mut tx = TxBase {
            chain_id: self.chain_id,
            sender: Some(self.account),
            nonce_key: U256::ZERO,
            nonce_sequence: self.nonce,
            max_fee_per_gas: self.max_fee_per_gas.into(),
            max_priority_fee_per_gas: self.max_priority_fee_per_gas.into(),
            ..Default::default()
        };
        let largest_proof = vec![0u8; TxBaseRecoveryAuth::MAX_PROOF_LEN];
        let auth = TxBaseRecoveryAuth::encode(self.hash_id, &self.new_config(), &largest_proof);
        let gas = IntrinsicGas::compute(
            &TxBaseSigned::new(tx.clone(), auth.into(), Bytes::new()),
            self.account,
        );
        tx.gas_limit = gas.sender_intrinsic().max(gas.sender_floor());
        tx
    }

    /// Builds the recovery: the body, its commitment and, with a proof, the transaction whose
    /// named sender is the account and whose `sender_auth` is
    /// `RECOVERY_AUTHENTICATOR || rlp([hash_id, new_config, proof])`.
    pub fn build(&self) -> RecoveryTx {
        let config = self.new_config();
        let tx = self.body();
        let config_hash = config.hash();
        let sender_signature_hash = tx.sender_signature_hash();
        let mut recovery = RecoveryTx {
            config_hash,
            new_config: config.encoded().into(),
            sender_signature_hash,
            new_owner: TxBaseRecoveryAuth::new_owner(config_hash, sender_signature_hash),
            body: RecoveryTxBody {
                chain_id: tx.chain_id,
                sender: self.account,
                nonce: self.nonce,
                max_fee_per_gas: self.max_fee_per_gas,
                max_priority_fee_per_gas: self.max_priority_fee_per_gas,
                gas_limit: tx.gas_limit,
                calls: tx.calls.iter().map(Vec::len).sum(),
                payer: tx.payer,
            },
            raw: None,
            raw_len: 0,
            hash: None,
        };
        let Some(proof) = &self.proof else {
            return recovery;
        };
        let auth: Bytes = TxBaseRecoveryAuth::encode(self.hash_id, &config, proof).into();
        let signed = TxBaseSigned::new(tx, auth, Bytes::new());
        let raw: Bytes = signed.encoded_2718().into();
        recovery.raw_len = raw.len();
        recovery.raw = Some(raw);
        recovery.hash = Some(*signed.hash());
        recovery
    }
}

#[cfg(test)]
mod tests {
    use alloy_eips::Decodable2718;
    use alloy_primitives::address;
    use base_common_consensus::TxBaseStructure;

    use super::*;

    fn request(proof: Option<Bytes>) -> RecoveryTxRequest {
        RecoveryTxRequest {
            chain_id: 84_538_453,
            account: address!("0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266"),
            nonce: 4,
            max_fee_per_gas: 2_000_000_000,
            max_priority_fee_per_gas: 1_000_000,
            owner: address!("0x5B38Da6a701c568545dCfcB03FcB875f56beddC4"),
            salt: B256::ZERO,
            hash_id: 1,
            proof,
        }
    }

    /// Without a proof, the body and the commitment the prover needs are returned: `new_owner`
    /// commits to the configuration and the body's sender signature hash.
    #[test]
    fn without_a_proof_the_body_and_its_commitment_are_returned() {
        let recovery = request(None).build();
        assert_eq!(recovery.config_hash, request(None).new_config().hash());
        let body = request(None).body();
        assert_eq!(recovery.sender_signature_hash, body.sender_signature_hash());
        assert_eq!(
            recovery.new_owner,
            TxBaseRecoveryAuth::new_owner(recovery.config_hash, body.sender_signature_hash())
        );
        assert_eq!((recovery.body.nonce, recovery.body.gas_limit), (4, body.gas_limit));
        assert_eq!(recovery.raw, None);
    }

    /// A different nonce or fee is a different body, so it needs a different proof.
    #[test]
    fn the_commitment_changes_with_the_nonce_and_the_fees() {
        let base = request(None).build().new_owner;
        let nonce = RecoveryTxRequest { nonce: 5, ..request(None) }.build().new_owner;
        let fee =
            RecoveryTxRequest { max_fee_per_gas: 3_000_000_000, ..request(None) }.build().new_owner;
        assert_ne!(base, nonce);
        assert_ne!(base, fee);
    }

    /// The transaction is the body the commitment was made for, carrying the request's
    /// configuration and proof, and its gas limit covers its intrinsic gas.
    #[test]
    fn the_transaction_is_the_committed_body_with_the_proof() {
        let proof = Bytes::from(vec![1u8; 1_000]);
        let recovery = request(Some(proof.clone())).build();
        let raw = recovery.raw.unwrap();
        let signed = TxBaseSigned::decode_2718(&mut raw.as_ref()).unwrap();
        assert_eq!(TxBaseStructure::validate(&signed), Ok(()));
        assert_eq!(signed.tx(), &request(None).body());
        assert_eq!(signed.tx().sender_signature_hash(), recovery.sender_signature_hash);
        let auth = TxBaseRecoveryAuth::parse(signed.sender_auth()).unwrap();
        assert_eq!(auth.new_config.hash(), recovery.config_hash);
        assert_eq!(auth.proof, proof.as_ref());
        let gas = IntrinsicGas::compute(&signed, request(None).account);
        assert!(signed.tx().gas_limit >= gas.sender_intrinsic().max(gas.sender_floor()));
        assert_eq!(recovery.raw_len, raw.len());
    }
}
