//! Checks on the sender-signed transaction a `payer_sendTransaction` request carries.

use alloy_primitives::{Address, B256, U256};
use base_common_consensus::{
    BaseTxEnvelope, TxBaseConstants, TxBaseRecoveryAuth, TxBaseRegisteredKeyAuth, TxBaseSigned,
    TxBaseTimestampError, decode_2718_canonical,
};
use base_execution_base_tx::{
    AccountConfigClaim, ResolvedSender, TransactionAuthorizer, TxAuthError, TxAuthFeatures,
};
use thiserror::Error;

/// A Base transaction that names a payer and leaves `payer_auth` for it to fill, with its
/// sender resolved. Its sender authorization is verified by [`Self::authorize_sender`], after
/// the cheap state checks.
#[derive(Debug, Clone)]
pub struct PayerTransaction {
    signed: TxBaseSigned,
    sender: ResolvedSender,
    features: TxAuthFeatures,
    /// The claim the sender's authorization declares on its stored
    /// configuration hash, checked with [`Self::check_sender_claim`].
    sender_claim: Option<AccountConfigClaim>,
}

impl PayerTransaction {
    /// Decodes `raw` and checks it against `chain_id`, without verifying any
    /// signature or proof beyond resolving the sender: a bare `sender_auth`
    /// must recover the sender, and a declared sender's authorization must be
    /// well formed under `features` and carry its public key. The claim the
    /// authorization declares on
    /// the sender's stored configuration hash is kept for
    /// [`Self::check_sender_claim`].
    pub fn decode(
        raw: &[u8],
        chain_id: u64,
        features: TxAuthFeatures,
    ) -> Result<Self, PayerTransactionError> {
        let envelope = decode_2718_canonical::<BaseTxEnvelope>(raw)
            .map_err(|_| PayerTransactionError::Undecodable)?;
        let BaseTxEnvelope::Base(signed) = envelope else {
            return Err(PayerTransactionError::NotTxBase);
        };
        if signed.tx().chain_id != chain_id {
            return Err(PayerTransactionError::ChainIdMismatch);
        }
        if signed.tx().payer.is_none() {
            return Err(PayerTransactionError::MissingPayer);
        }
        if !signed.payer_auth().is_empty() {
            return Err(PayerTransactionError::PayerAuthPresent);
        }
        TransactionAuthorizer::check_sender(&signed, features)?;
        if TxBaseRegisteredKeyAuth::parse(signed.sender_auth()).is_some() {
            return Err(PayerTransactionError::KeyOmittedSender);
        }
        let sender = ResolvedSender::resolve(&signed)?;
        // The payer has not signed, so the only declared claim is the sender's.
        let sender_claim =
            TransactionAuthorizer::declared_claims(&signed, sender.account(), features)
                .find(|claim| claim.account == sender.account());
        Ok(Self { signed, sender, features, sender_claim })
    }

    /// Verifies the sender's authorization as block execution would, without
    /// the payer: a declared sender must sign with its own key, which may be
    /// post-quantum or a configurable account, or present a recovery proof.
    /// Run it after [`Self::check_sender_claim`] and [`Self::check_nonce`], so
    /// a stale transaction buys no verification.
    pub fn authorize_sender(&self) -> Result<(), PayerTransactionError> {
        TransactionAuthorizer::authorize_sender(&self.signed, self.sender, self.features)?;
        Ok(())
    }

    /// The account whose stored configuration hash the sender's authorization
    /// depends on, if any.
    pub fn claimed_account(&self) -> Option<Address> {
        self.sender_claim.map(|claim| claim.account)
    }

    /// Rejects this transaction when the sender's authorization does not hold
    /// against `stored`, the latest configuration hash of
    /// [`Self::claimed_account`]: a stale configuration, a repeated recovery or
    /// a retired secp256k1 key.
    pub fn check_sender_claim(&self, stored: B256) -> Result<(), PayerTransactionError> {
        self.sender_claim.map_or(Ok(()), |claim| {
            claim.check(stored).map(|_| ()).map_err(PayerTransactionError::from)
        })
    }

    /// The account that must have no code for the sender's authorization to
    /// hold: a recovered sender, checked with [`Self::check_sender_code`].
    pub fn code_checked_account(&self) -> Option<Address> {
        self.sender_claim.filter(AccountConfigClaim::requires_no_code).map(|claim| claim.account)
    }

    /// Rejects this transaction when its sender is recovered but has code,
    /// whose hash in the latest state is `code_hash`, as inclusion would.
    pub fn check_sender_code(&self, code_hash: B256) -> Result<(), PayerTransactionError> {
        self.sender_claim.map_or(Ok(()), |claim| {
            claim.check_code(code_hash).map_err(PayerTransactionError::from)
        })
    }

    /// The sender and `nonce_key` whose nonce this transaction uses, or `None` for a nonce-free
    /// transaction, which relies on its expiry instead.
    pub fn nonce_channel(&self) -> Option<(Address, U256)> {
        let nonce_key = self.signed.tx().nonce_key;
        (nonce_key != TxBaseConstants::NONCE_KEY_MAX).then_some((self.sender.account(), nonce_key))
    }

    /// Whether the sender presents a recovery proof, the costliest authorization to verify: the
    /// node verifies it only once the transaction's nonce is known to be fresh.
    pub fn is_recovery(&self) -> bool {
        TxBaseRecoveryAuth::is_selected_by(self.signed.sender_auth())
    }

    /// The id under which inclusion of this transaction, as a nonce-free transaction, is recorded
    /// against replay.
    pub fn replay_id(&self) -> B256 {
        self.signed.tx().replay_id(self.sender.account())
    }

    /// Rejects this nonce-free transaction when it cannot be included at `now_ms`: its nonce-free
    /// fields are malformed, `now_ms` is outside its validity window, or its replay id is recorded
    /// until `replay_expiry_ms` (zero when it is not recorded), after `now_ms`.
    pub fn check_nonce_free(
        &self,
        now_ms: u64,
        replay_expiry_ms: u64,
    ) -> Result<(), PayerTransactionError> {
        self.signed.validate_timestamp(now_ms)?;
        if replay_expiry_ms > now_ms {
            return Err(PayerTransactionError::NonceUsed);
        }
        Ok(())
    }

    /// Rejects this transaction when `next`, the next unused nonce in its channel, is past its
    /// `nonce_sequence`. Such a transaction can never be included, such as one replayed from
    /// chain with its `payer_auth` stripped.
    pub fn check_nonce(&self, next: U256) -> Result<(), PayerTransactionError> {
        if U256::from(self.signed.tx().nonce_sequence) < next {
            return Err(PayerTransactionError::NonceUsed);
        }
        Ok(())
    }
}

/// A `payer_sendTransaction` transaction rejected before it is forwarded.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PayerTransactionError {
    /// The bytes are not a canonical EIP-2718 transaction.
    #[error("transaction is not a valid EIP-2718 encoding")]
    Undecodable,
    /// The transaction is not a Base transaction.
    #[error("payer_sendTransaction requires a Base transaction")]
    NotTxBase,
    /// The transaction's chain id is not this node's.
    #[error("transaction chain id does not match this node")]
    ChainIdMismatch,
    /// The transaction does not set `payer`.
    #[error("transaction must name the offer's payer")]
    MissingPayer,
    /// The transaction already carries `payer_auth`.
    #[error("payer_auth must be empty for the payer to fill")]
    PayerAuthPresent,
    /// The sender's auth blob omits its public key, which the payer RPC does
    /// not look up in the key registry.
    #[error("sender_auth must carry the sender's public key")]
    KeyOmittedSender,
    /// The sender's authorization is malformed, does not recover, does not
    /// verify, or is not from the declared sender.
    #[error("sender authorization failed: {0}")]
    SenderAuth(#[from] TxAuthError),
    /// The transaction's nonce was already used.
    #[error("transaction nonce was already used")]
    NonceUsed,
    /// The transaction's validity window or nonce-free fields rule out inclusion.
    #[error("transaction validity window: {0}")]
    ValidityWindow(#[from] TxBaseTimestampError),
}

#[cfg(test)]
mod tests {
    use alloy_consensus::{Signed, TxEip1559};
    use alloy_eips::Encodable2718;
    use alloy_primitives::{Bytes, Signature};
    use alloy_signer::SignerSync;
    use alloy_signer_local::PrivateKeySigner;
    use base_common_consensus::{Call, TxBase};
    use base_common_pq::{PqScheme, PqSigner};

    use super::*;

    const CHAIN_ID: u64 = 8453;
    const NONE: TxAuthFeatures =
        TxAuthFeatures { pq_auth: false, account_recovery: false, secp256k1_disabled: false };
    const PQ: TxAuthFeatures =
        TxAuthFeatures { pq_auth: true, account_recovery: false, secp256k1_disabled: false };

    fn call(to: u8) -> Call {
        Call { to: Address::repeat_byte(to), value: U256::ZERO, data: Bytes::new() }
    }

    fn transaction(sender: Option<Address>, payer: Option<Address>) -> TxBase {
        TxBase {
            chain_id: CHAIN_ID,
            sender,
            max_fee_per_gas: 1,
            gas_limit: 100_000,
            calls: vec![vec![call(0x11)], vec![call(0x22)]],
            payer,
            ..Default::default()
        }
    }

    fn encode(tx: TxBase, sender_auth: Vec<u8>, payer_auth: Bytes) -> Vec<u8> {
        BaseTxEnvelope::Base(TxBaseSigned::new(tx, sender_auth.into(), payer_auth)).encoded_2718()
    }

    fn signature(signer: &PrivateKeySigner, tx: &TxBase) -> [u8; 65] {
        signer.sign_hash_sync(&tx.sender_signature_hash()).unwrap().as_bytes()
    }

    fn k1_auth(signer: &PrivateKeySigner, tx: &TxBase) -> Vec<u8> {
        [TxBaseConstants::K1_AUTHENTICATOR.as_slice(), &signature(signer, tx)].concat()
    }

    fn payer() -> Option<Address> {
        Some(Address::repeat_byte(0xaa))
    }

    #[test]
    fn accepts_an_eoa_transaction_from_the_key_that_signed_it() {
        let signer = PrivateKeySigner::random();
        let tx = transaction(None, payer());
        let raw = encode(tx.clone(), signature(&signer, &tx).to_vec(), Bytes::new());

        let transaction = PayerTransaction::decode(&raw, CHAIN_ID, NONE).unwrap();

        assert_eq!(transaction.nonce_channel(), Some((signer.address(), U256::ZERO)));
    }

    #[test]
    fn accepts_an_open_payer() {
        let signer = PrivateKeySigner::random();
        let tx = transaction(None, Some(TxBaseConstants::OPEN_PAYER));
        let raw = encode(tx.clone(), signature(&signer, &tx).to_vec(), Bytes::new());

        assert!(PayerTransaction::decode(&raw, CHAIN_ID, NONE).is_ok());
    }

    #[test]
    fn rejects_a_transaction_the_payer_cannot_co_sign() {
        let signer = PrivateKeySigner::random();
        let signed = |tx: TxBase, payer_auth: Bytes| {
            encode(tx.clone(), signature(&signer, &tx).to_vec(), payer_auth)
        };

        let self_paid = signed(transaction(None, None), Bytes::new());
        let co_signed = signed(transaction(None, payer()), Bytes::from(vec![0x01; 85]));
        let mut other_chain = transaction(None, payer());
        other_chain.chain_id = 84532;
        let other_chain = signed(other_chain, Bytes::new());

        assert_eq!(
            PayerTransaction::decode(&self_paid, CHAIN_ID, NONE).unwrap_err(),
            PayerTransactionError::MissingPayer
        );
        assert_eq!(
            PayerTransaction::decode(&co_signed, CHAIN_ID, NONE).unwrap_err(),
            PayerTransactionError::PayerAuthPresent
        );
        assert_eq!(
            PayerTransaction::decode(&other_chain, CHAIN_ID, NONE).unwrap_err(),
            PayerTransactionError::ChainIdMismatch
        );
    }

    #[test]
    fn rejects_a_nonce_its_channel_already_used() {
        let signer = PrivateKeySigner::random();
        let mut tx = transaction(None, payer());
        tx.nonce_key = U256::from(7);
        tx.nonce_sequence = 3;
        let raw = encode(tx.clone(), signature(&signer, &tx).to_vec(), Bytes::new());
        let transaction = PayerTransaction::decode(&raw, CHAIN_ID, NONE).unwrap();

        assert_eq!(transaction.nonce_channel(), Some((signer.address(), U256::from(7))));
        assert_eq!(transaction.check_nonce(U256::from(4)), Err(PayerTransactionError::NonceUsed));
        assert_eq!(transaction.check_nonce(U256::from(3)), Ok(()));
        assert_eq!(transaction.check_nonce(U256::from(2)), Ok(()));
    }

    #[test]
    fn leaves_a_nonce_free_transaction_to_its_expiry() {
        let signer = PrivateKeySigner::random();
        let mut tx = transaction(None, payer());
        tx.nonce_key = TxBaseConstants::NONCE_KEY_MAX;
        tx.valid_before = 1;
        let raw = encode(tx.clone(), signature(&signer, &tx).to_vec(), Bytes::new());

        assert_eq!(PayerTransaction::decode(&raw, CHAIN_ID, NONE).unwrap().nonce_channel(), None);
    }

    #[test]
    fn rejects_bytes_that_are_not_a_base_tx() {
        let signed = Signed::new_unhashed(TxEip1559::default(), Signature::test_signature());
        let eip1559 = BaseTxEnvelope::Eip1559(signed).encoded_2718();

        assert_eq!(
            PayerTransaction::decode(&eip1559, CHAIN_ID, NONE).unwrap_err(),
            PayerTransactionError::NotTxBase
        );
        assert_eq!(
            PayerTransaction::decode(&[0x79, 0xff], CHAIN_ID, NONE).unwrap_err(),
            PayerTransactionError::Undecodable
        );
    }

    #[test]
    fn rejects_an_eoa_signature_that_does_not_recover() {
        let raw = encode(transaction(None, payer()), vec![0x01; 65], Bytes::new());

        assert_eq!(
            PayerTransaction::decode(&raw, CHAIN_ID, NONE).unwrap_err(),
            PayerTransactionError::SenderAuth(TxAuthError::SenderRecovery)
        );
    }

    #[test]
    fn requires_a_declared_sender_to_sign_with_its_own_k1_key() {
        let sender = PrivateKeySigner::random();
        let other = PrivateKeySigner::random();
        let tx = transaction(Some(sender.address()), payer());
        let own_key = encode(tx.clone(), k1_auth(&sender, &tx), Bytes::new());
        let other_key = encode(tx.clone(), k1_auth(&other, &tx), Bytes::new());
        let mut non_k1_auth = Address::repeat_byte(0x05).to_vec();
        non_k1_auth.extend_from_slice(&[0x01; 64]);
        let non_k1 = encode(tx, non_k1_auth, Bytes::new());

        let own_key = PayerTransaction::decode(&own_key, CHAIN_ID, NONE).unwrap();
        assert_eq!(own_key.nonce_channel(), Some((sender.address(), U256::ZERO)));
        assert_eq!(own_key.authorize_sender(), Ok(()));
        assert_eq!(
            PayerTransaction::decode(&other_key, CHAIN_ID, NONE).unwrap().authorize_sender(),
            Err(PayerTransactionError::SenderAuth(TxAuthError::SignerMismatch))
        );
        assert_eq!(
            PayerTransaction::decode(&non_k1, CHAIN_ID, NONE).unwrap_err(),
            PayerTransactionError::SenderAuth(TxAuthError::UnsupportedAuthenticator)
        );
    }

    /// A declared post-quantum sender asking for sponsorship is accepted once
    /// `PqTransactionAuth` is active, before its payer has signed.
    #[test]
    fn accepts_a_post_quantum_sender_once_pq_transaction_auth_is_active() {
        for scheme in PqScheme::ALL {
            let signer = PqSigner::from_seed(scheme, [0x31; 32]);
            let tx = transaction(Some(signer.address()), payer());
            let hash = tx.sender_signature_hash();
            let auth =
                [scheme.authenticator().as_slice(), signer.public_key(), &signer.sign(&hash)]
                    .concat();
            let raw = encode(tx, auth, Bytes::new());

            let transaction = PayerTransaction::decode(&raw, CHAIN_ID, PQ).unwrap();
            assert_eq!(transaction.nonce_channel(), Some((signer.address(), U256::ZERO)));
            assert_eq!(transaction.authorize_sender(), Ok(()));
            assert_eq!(
                PayerTransaction::decode(&raw, CHAIN_ID, NONE).unwrap_err(),
                PayerTransactionError::SenderAuth(TxAuthError::UnsupportedAuthenticator)
            );
        }
    }

    /// A sender's Falcon-512 blob without its public key is rejected with
    /// its own error, whether or not the key is registered.
    #[test]
    fn rejects_a_key_omitted_sender() {
        let signer = PqSigner::from_seed(PqScheme::Falcon512, [0x32; 32]);
        let tx = transaction(Some(signer.address()), payer());
        let hash = tx.sender_signature_hash();
        let auth = [PqScheme::Falcon512.authenticator().as_slice(), &signer.sign(&hash)].concat();
        assert_eq!(auth.len(), 686);
        let raw = encode(tx, auth, Bytes::new());

        assert_eq!(
            PayerTransaction::decode(&raw, CHAIN_ID, PQ).unwrap_err(),
            PayerTransactionError::KeyOmittedSender
        );
        assert_eq!(
            PayerTransaction::decode(&raw, CHAIN_ID, NONE).unwrap_err(),
            PayerTransactionError::SenderAuth(TxAuthError::UnsupportedAuthenticator)
        );
    }
}
