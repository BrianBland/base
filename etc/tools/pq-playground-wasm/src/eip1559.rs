use alloy_consensus::{SignableTransaction, TxEip1559, TxEnvelope};
use alloy_eips::Encodable2718;
use alloy_primitives::{Address, B256, Bytes, Signature, TxKind, U256};
use serde::{Deserialize, Serialize};

use crate::{PlaygroundError, PlaygroundKey};

/// An EIP-1559 transaction to sign with a secp256k1 key, used to deploy and call contracts.
#[derive(Debug, Clone, Deserialize)]
pub struct Eip1559Request {
    /// EIP-155 chain id.
    pub chain_id: u64,
    /// The sender's account nonce.
    pub nonce: u64,
    /// Fee cap per gas, in wei. `u64` because the request JSON cannot carry `u128`.
    pub max_fee_per_gas: u64,
    /// Tip cap per gas, in wei.
    pub max_priority_fee_per_gas: u64,
    /// Gas limit.
    pub gas_limit: u64,
    /// Callee, or `None` to create a contract from [`Self::data`].
    pub to: Option<Address>,
    /// Wei sent.
    #[serde(default)]
    pub value: U256,
    /// Calldata or init code.
    #[serde(default)]
    pub data: Bytes,
}

/// A signed EIP-1559 transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignedEip1559Tx {
    /// EIP-2718 encoding, ready for `eth_sendRawTransaction`.
    pub raw: Bytes,
    /// Transaction hash.
    pub hash: B256,
    /// Length of [`Self::raw`].
    pub raw_len: usize,
    /// The address of the contract a creation deploys, `None` for a call.
    pub created: Option<Address>,
}

impl Eip1559Request {
    /// Signs the transaction with `key`.
    ///
    /// # Errors
    /// [`PlaygroundError::WrongScheme`] for a PQ key: EIP-1559 transactions are secp256k1 only.
    pub fn sign(&self, key: &PlaygroundKey) -> Result<SignedEip1559Tx, PlaygroundError> {
        let signing_key = key.secp256k1()?;
        let tx = TxEip1559 {
            chain_id: self.chain_id,
            nonce: self.nonce,
            gas_limit: self.gas_limit,
            max_fee_per_gas: self.max_fee_per_gas.into(),
            max_priority_fee_per_gas: self.max_priority_fee_per_gas.into(),
            to: self.to.map_or(TxKind::Create, TxKind::Call),
            value: self.value,
            access_list: Default::default(),
            input: self.data.clone(),
        };
        let (signature, recovery_id) = signing_key
            .sign_prehash_recoverable(tx.signature_hash().as_slice())
            .expect("a 32-byte prehash always signs");
        let signed =
            tx.into_signed(Signature::from_signature_and_parity(signature, recovery_id.is_y_odd()));
        let hash = *signed.hash();
        let raw: Bytes = TxEnvelope::Eip1559(signed).encoded_2718().into();
        Ok(SignedEip1559Tx {
            raw_len: raw.len(),
            raw,
            hash,
            created: self.to.is_none().then(|| key.address().create(self.nonce)),
        })
    }
}

#[cfg(test)]
mod tests {
    use alloy_consensus::transaction::SignerRecoverable;
    use alloy_eips::Decodable2718;
    use base_common_pq::PqScheme;

    use super::*;
    use crate::PlaygroundScheme;

    #[test]
    fn signed_creation_recovers_to_the_key_and_predicts_the_contract() {
        let key = PlaygroundKey::from_seed(PlaygroundScheme::Secp256k1, [5; 32]).unwrap();
        let request = Eip1559Request {
            chain_id: 84_538_453,
            nonce: 4,
            max_fee_per_gas: 10,
            max_priority_fee_per_gas: 1,
            gas_limit: 1_000_000,
            to: None,
            value: U256::ZERO,
            data: Bytes::from_static(&[0x60, 0x00]),
        };
        let out = request.sign(&key).unwrap();
        let envelope = TxEnvelope::decode_2718(&mut out.raw.as_ref()).unwrap();
        assert_eq!(envelope.recover_signer().unwrap(), key.address());
        assert_eq!(*envelope.tx_hash(), out.hash);
        assert_eq!(out.created, Some(key.address().create(4)));

        let pq =
            PlaygroundKey::from_seed(PlaygroundScheme::Pq(PqScheme::Falcon512), [5; 32]).unwrap();
        assert!(matches!(request.sign(&pq), Err(PlaygroundError::WrongScheme(_))));
    }
}
