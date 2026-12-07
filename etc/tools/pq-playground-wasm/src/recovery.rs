//! The seed-ownership recovery transaction (spec section 8.2): the configuration that takes the
//! account over, whose hash the proof commits to, and the transaction that carries the proof.

use alloy_eips::Encodable2718;
use alloy_primitives::{Address, B256, Bytes, U256};
use base_common_base_tx::IntrinsicGas;
use base_common_consensus::{
    TxBase, TxBaseAccountConfig, TxBaseAccountOwner, TxBaseRecoveryAuth, TxBaseSigned,
};
use serde::{Deserialize, Serialize};

/// A recovery of `account` to a 1-of-1 configurable account owned by `owner`.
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
    /// `system || proof bytes` from the prover. Without it only the configuration hash is returned.
    #[serde(default)]
    pub proof: Option<Bytes>,
}

/// The new configuration's hash and, when the request carries a proof, the transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryTx {
    /// `config_hash(new_config)`, the `new_owner` the proof must commit to.
    pub new_owner: B256,
    /// RLP of the new configuration, as `updateConfig` takes it later.
    pub new_config: Bytes,
    /// EIP-2718 encoding, ready for `eth_sendRawTransaction`.
    pub raw: Option<Bytes>,
    /// Length of [`Self::raw`].
    pub raw_len: usize,
    /// Transaction hash.
    pub hash: Option<B256>,
    /// Gas limit: the intrinsic gas, which the proof's size dominates.
    pub gas_limit: u64,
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

    /// Builds the recovery: the named sender is the account, `sender_auth` is
    /// `RECOVERY_AUTHENTICATOR || rlp([hash_id, new_config, proof])` and there are no calls.
    pub fn build(&self) -> RecoveryTx {
        let config = self.new_config();
        let mut recovery = RecoveryTx {
            new_owner: config.hash(),
            new_config: config.encoded().into(),
            raw: None,
            raw_len: 0,
            hash: None,
            gas_limit: 0,
        };
        let Some(proof) = &self.proof else {
            return recovery;
        };
        let mut tx = TxBase {
            chain_id: self.chain_id,
            sender: Some(self.account),
            nonce_key: U256::ZERO,
            nonce_sequence: self.nonce,
            max_fee_per_gas: self.max_fee_per_gas.into(),
            max_priority_fee_per_gas: self.max_priority_fee_per_gas.into(),
            ..Default::default()
        };
        let auth: Bytes = TxBaseRecoveryAuth::encode(self.hash_id, &config, proof).into();
        let gas = IntrinsicGas::compute(
            &TxBaseSigned::new(tx.clone(), auth.clone(), Bytes::new()),
            self.account,
        );
        tx.gas_limit = gas.sender_intrinsic().max(gas.sender_floor());
        let signed = TxBaseSigned::new(tx, auth, Bytes::new());
        let raw: Bytes = signed.encoded_2718().into();
        recovery.raw_len = raw.len();
        recovery.raw = Some(raw);
        recovery.hash = Some(*signed.hash());
        recovery.gas_limit = signed.tx().gas_limit;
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

    #[test]
    fn without_a_proof_only_the_configuration_hash_is_returned() {
        let recovery = request(None).build();
        assert_eq!(recovery.new_owner, request(None).new_config().hash());
        assert_eq!(recovery.raw, None);
    }

    /// The transaction decodes to a named-sender recovery the node accepts the shape of, carrying
    /// the request's configuration and proof, with a gas limit equal to its intrinsic gas.
    #[test]
    fn the_transaction_carries_the_configuration_and_proof() {
        let proof = Bytes::from(vec![1u8; 1_000]);
        let recovery = request(Some(proof.clone())).build();
        let raw = recovery.raw.unwrap();
        let signed = TxBaseSigned::decode_2718(&mut raw.as_ref()).unwrap();
        assert_eq!(TxBaseStructure::validate(&signed), Ok(()));
        assert_eq!(signed.tx().sender, Some(request(None).account));
        assert_eq!(signed.tx().nonce_sequence, 4);
        let auth = TxBaseRecoveryAuth::parse(signed.sender_auth()).unwrap();
        assert_eq!(auth.new_config.hash(), recovery.new_owner);
        assert_eq!(auth.proof, proof.as_ref());
        let gas = IntrinsicGas::compute(&signed, request(None).account);
        assert_eq!(signed.tx().gas_limit, gas.sender_intrinsic().max(gas.sender_floor()));
        assert_eq!(recovery.raw_len, raw.len());
    }
}
