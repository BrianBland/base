use alloy_eips::Encodable2718;
use alloy_primitives::{Address, B256, Bytes, U256};
use base_common_base_tx::IntrinsicGas;
use base_common_consensus::{Call, TxBase, TxBaseSigned};
use serde::{Deserialize, Serialize};

use crate::{PlaygroundCall, PlaygroundKey};

/// A self-paid Base transaction to sign, on the account nonce (nonce key 0).
#[derive(Debug, Clone, Deserialize)]
pub struct BaseTxRequest {
    /// EIP-155 chain id.
    pub chain_id: u64,
    /// The sender's account nonce.
    pub nonce: u64,
    /// Fee cap per gas, in wei. `u64` because the request JSON cannot carry `u128`.
    pub max_fee_per_gas: u64,
    /// Tip cap per gas, in wei.
    pub max_priority_fee_per_gas: u64,
    /// Calls, executed in one phase.
    pub calls: Vec<PlaygroundCall>,
    /// Gas the calls need beyond intrinsic gas; zero for transfers to accounts without code.
    #[serde(default)]
    pub execution_gas: u64,
}

/// A signed Base transaction and what it costs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignedBaseTx {
    /// EIP-2718 encoding, ready for `eth_sendRawTransaction`.
    pub raw: Bytes,
    /// Transaction hash.
    pub hash: B256,
    /// The sender account.
    pub sender: Address,
    /// Length of [`Self::raw`].
    pub raw_len: usize,
    /// Length of `sender_auth`.
    pub sender_auth_len: usize,
    /// Signed gas limit.
    pub gas_limit: u64,
    /// Sender-intrinsic gas ([`IntrinsicGas::sender_intrinsic`]).
    pub intrinsic_gas: u64,
    /// Authentication component of the intrinsic gas.
    pub sender_auth_gas: u64,
    /// Calldata component of the intrinsic gas.
    pub payload_gas: u64,
    /// EIP-7623 minimum gas ([`IntrinsicGas::sender_floor`]).
    pub sender_floor: u64,
}

impl BaseTxRequest {
    /// Signs the transaction with `key`: a PQ key as the named sender, a secp256k1 key as the bare
    /// sender. The gas limit is `max(sender_intrinsic + execution_gas, sender_floor)`.
    pub fn sign(&self, key: &PlaygroundKey) -> SignedBaseTx {
        let sender = key.address();
        let mut tx = TxBase {
            chain_id: self.chain_id,
            sender: matches!(key, PlaygroundKey::Pq(_)).then_some(sender),
            nonce_key: U256::ZERO,
            nonce_sequence: self.nonce,
            max_fee_per_gas: self.max_fee_per_gas.into(),
            max_priority_fee_per_gas: self.max_priority_fee_per_gas.into(),
            calls: vec![
                self.calls
                    .iter()
                    .map(|call| Call { to: call.to, value: call.value, data: call.data.clone() })
                    .collect(),
            ],
            ..Default::default()
        };
        // Intrinsic gas depends on the auth blob's scheme and length only, not on its signature or on
        // the gas limit, so an unsigned blob of the final shape prices the signed transaction.
        let unsigned_auth = Self::sender_auth(key, vec![0; key.signature_len()].into());
        let priced = IntrinsicGas::compute(
            &TxBaseSigned::new(tx.clone(), unsigned_auth, Bytes::new()),
            sender,
        );
        tx.gas_limit =
            priced.sender_intrinsic().saturating_add(self.execution_gas).max(priced.sender_floor());

        let signature = key.sign(&tx.sender_signature_hash());
        let signed = TxBaseSigned::new(tx, Self::sender_auth(key, signature), Bytes::new());
        let gas = IntrinsicGas::compute(&signed, sender);
        let raw: Bytes = signed.encoded_2718().into();
        SignedBaseTx {
            raw_len: raw.len(),
            raw,
            hash: *signed.hash(),
            sender,
            sender_auth_len: signed.sender_auth().len(),
            gas_limit: signed.tx().gas_limit,
            intrinsic_gas: gas.sender_intrinsic(),
            sender_auth_gas: gas.sender_auth,
            payload_gas: gas.payload,
            sender_floor: gas.sender_floor(),
        }
    }

    /// `authenticator || public_key || signature` for a named PQ sender, the bare `r || s || v` for
    /// secp256k1 (spec section 3).
    fn sender_auth(key: &PlaygroundKey, signature: Bytes) -> Bytes {
        match key {
            PlaygroundKey::Secp256k1(_) => signature,
            PlaygroundKey::Pq(signer) => {
                [signer.scheme().authenticator().as_slice(), signer.public_key(), &signature]
                    .concat()
                    .into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use alloy_eips::Decodable2718;
    use alloy_primitives::address;
    use base_execution_base_tx::{ResolvedSender, TransactionAuthorizer, TxAuthError};

    use super::*;
    use crate::PlaygroundScheme;

    const DEVNET: u64 = 84_538_453;

    fn transfer() -> BaseTxRequest {
        BaseTxRequest {
            chain_id: DEVNET,
            nonce: 3,
            max_fee_per_gas: 2_000_000_000,
            max_priority_fee_per_gas: 1_000_000,
            calls: vec![PlaygroundCall {
                to: address!("0x3333333333333333333333333333333333333333"),
                value: U256::from(10u64).pow(U256::from(15u64)),
                data: Bytes::new(),
            }],
            execution_gas: 0,
        }
    }

    fn authorize(signed: &TxBaseSigned, pq_auth: bool) -> Result<Address, TxAuthError> {
        let sender = ResolvedSender::resolve(signed)?;
        TransactionAuthorizer::authorize(signed, sender, pq_auth)
            .map(|authorized| authorized.sender)
    }

    #[test]
    fn signed_transactions_are_authorized_and_priced_by_the_node() {
        for (scheme, auth_len) in [
            (PlaygroundScheme::Secp256k1, 65),
            (PlaygroundScheme::Falcon512, 1583),
            (PlaygroundScheme::LeanSphincs, 7792),
        ] {
            let key = PlaygroundKey::from_seed(scheme, [9; 32]).unwrap();
            let out = transfer().sign(&key);
            let signed = TxBaseSigned::decode_2718(&mut out.raw.as_ref()).unwrap();

            assert_eq!(authorize(&signed, true), Ok(key.address()), "{scheme:?}");
            assert_eq!(*signed.hash(), out.hash);
            assert_eq!(signed.tx().nonce_sequence, 3);
            assert_eq!(out.raw_len, out.raw.len());
            assert_eq!(out.sender_auth_len, auth_len);

            let gas = IntrinsicGas::compute(&signed, key.address());
            assert_eq!(out.intrinsic_gas, gas.sender_intrinsic());
            assert_eq!(out.sender_auth_gas, gas.sender_auth);
            assert_eq!(out.sender_floor, gas.sender_floor());
            assert_eq!(out.gas_limit, gas.sender_intrinsic().max(gas.sender_floor()));
        }
    }

    #[test]
    fn pq_sender_needs_the_feature_and_execution_gas_raises_the_limit() {
        let key = PlaygroundKey::from_seed(PlaygroundScheme::Falcon512, [9; 32]).unwrap();
        let mut request = transfer();
        let plain = request.sign(&key);
        let signed = TxBaseSigned::decode_2718(&mut plain.raw.as_ref()).unwrap();
        assert_eq!(authorize(&signed, false), Err(TxAuthError::UnsupportedAuthenticator));

        request.execution_gas = 100_000;
        let funded = request.sign(&key);
        assert_eq!(funded.gas_limit, plain.intrinsic_gas + 100_000);
    }
}
