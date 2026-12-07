//! Base transaction authorization: resolves the sender and payer by native
//! secp256k1 recovery or post-quantum verification and records the
//! transaction's delegation entry.

use alloy_primitives::{Address, B256};
use base_common_consensus::{
    AccountChange, Delegation, TxBaseConstants, TxBasePqAuth, TxBaseSigned,
};

use crate::{DelegationEffect, TxAuthError};

/// The authorized result of a Base transaction: its sender, its payer, and
/// the delegation the execution layer must install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct AuthorizedTransaction {
    /// The authenticated sender.
    pub sender: Address,
    /// The authenticated gas payer: the sender for self-pay, the named payer, or
    /// the signer of an open-mode `payer_auth`.
    pub payer: Address,
    /// The delegation set or cleared by the transaction's delegation entry, if
    /// any. Not yet installed.
    pub delegation: Option<DelegationEffect>,
}

/// The sender account of a signed Base transaction, resolved but not yet
/// authenticated: the explicit wire `sender` when it is named, or the recovered
/// signer of a bare `sender_auth`.
///
/// Resolving the sender ahead of authorization lets block execution check the
/// nonce first. A recovered sender is already authenticated, so
/// [`TransactionAuthorizer`] does not run the secp256k1 recovery twice, and the
/// transaction hash binds it to the `signed` it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedSender {
    account: Address,
    recovered: bool,
    tx_hash: B256,
}

impl ResolvedSender {
    /// Resolves the sender account of `signed`.
    ///
    /// # Errors
    /// Returns [`TxAuthError::SenderRecovery`] when a bare `sender_auth` does
    /// not recover a signer.
    pub fn resolve(signed: &TxBaseSigned) -> Result<Self, TxAuthError> {
        let tx_hash = *signed.hash();
        if let Some(account) = signed.explicit_sender() {
            return Ok(Self { account, recovered: false, tx_hash });
        }
        let account = signed
            .recover_eoa_sender()
            .map_err(|_| TxAuthError::SenderRecovery)?
            .ok_or(TxAuthError::SenderRecovery)?;
        Ok(Self { account, recovered: true, tx_hash })
    }

    /// The resolved sender account.
    pub const fn account(&self) -> Address {
        self.account
    }

    /// Checks that this sender was resolved from `signed`.
    ///
    /// # Errors
    /// Returns [`TxAuthError::ResolvedSenderMismatch`] when it was resolved
    /// from a different transaction.
    pub fn check_resolved_from(&self, signed: &TxBaseSigned) -> Result<(), TxAuthError> {
        if self.tx_hash == *signed.hash() {
            Ok(())
        } else {
            Err(TxAuthError::ResolvedSenderMismatch)
        }
    }
}

/// Authorizes signed Base transactions.
///
/// Authorization never reads state. Every sender and payer is authenticated by
/// native secp256k1 recovery or, for a named account once `PqTransactionAuth`
/// is active, by a post-quantum key whose address is the account. That key is
/// the account's own key, which authorizes everything the transaction type
/// allows: originating the transaction, paying for it, and delegating.
///
/// `pq_auth` is whether `BaseFeature::PqTransactionAuth` is active where the
/// transaction is validated or executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct TransactionAuthorizer;

impl TransactionAuthorizer {
    /// Authorizes `signed`, whose sender was resolved as `sender`.
    ///
    /// - [`Self::check`] runs first;
    /// - a bare `sender_auth` recovers the sender; a named sender needs
    ///   `K1_AUTHENTICATOR || sig` recovering to that address, or a
    ///   [`TxBasePqAuth`] whose key controls that address and whose signature
    ///   verifies over the sender signature hash;
    /// - an open payer is whoever signed `payer_auth`; a named payer is
    ///   authenticated like a named sender, over the payer signature hash;
    /// - the delegation entry, if any, is recorded by [`Self::delegation`].
    ///
    /// # Errors
    /// Returns the first [`TxAuthError`] encountered, including
    /// [`TxAuthError::ResolvedSenderMismatch`] for a `sender` resolved from a
    /// different transaction.
    pub fn authorize(
        signed: &TxBaseSigned,
        sender: ResolvedSender,
        pq_auth: bool,
    ) -> Result<AuthorizedTransaction, TxAuthError> {
        sender.check_resolved_from(signed)?;
        Self::check(signed, pq_auth)?;
        let tx = signed.tx();

        let sender = if sender.recovered {
            sender.account
        } else {
            Self::authenticate_named(
                sender.account,
                tx.sender_signature_hash(),
                signed.sender_auth(),
            )?
        };

        let payer = match tx.payer {
            None => sender,
            Some(_) if tx.is_open_payer() => {
                TxBaseSigned::recover_raw_k1(tx.payer_signature_hash(sender), signed.payer_auth())
                    .map_err(|_| TxAuthError::PayerRecovery)?
            }
            Some(account) => Self::authenticate_named(
                account,
                tx.payer_signature_hash(sender),
                signed.payer_auth(),
            )?,
        };

        let delegation = Self::delegation(signed, sender)?;
        Ok(AuthorizedTransaction { sender, payer, delegation })
    }

    /// Checks the authentication shape of `signed` without verifying any
    /// signature: a self-paid transaction carries no `payer_auth`, and a named
    /// sender or named payer selects [`K1_AUTHENTICATOR`] or, when `pq_auth`,
    /// carries an exact-length [`TxBasePqAuth`].
    ///
    /// Gas estimation runs this in place of [`Self::authorize`], so a
    /// transaction it would reject is not priced.
    ///
    /// [`K1_AUTHENTICATOR`]: TxBaseConstants::K1_AUTHENTICATOR
    ///
    /// # Errors
    /// Returns [`TxAuthError::UnexpectedPayerAuth`],
    /// [`TxAuthError::UnsupportedAuthenticator`] or
    /// [`TxAuthError::MalformedPqAuth`].
    pub fn check(signed: &TxBaseSigned, pq_auth: bool) -> Result<(), TxAuthError> {
        let tx = signed.tx();
        if tx.payer.is_none() && !signed.payer_auth().is_empty() {
            return Err(TxAuthError::UnexpectedPayerAuth);
        }
        if tx.sender.is_some() {
            Self::check_named(signed.sender_auth(), pq_auth)?;
        }
        if tx.payer.is_some() && !tx.is_open_payer() {
            Self::check_named(signed.payer_auth(), pq_auth)?;
        }
        Ok(())
    }

    /// Checks the authenticator of a named sender's or payer's `auth`, and the
    /// exact length of a post-quantum one.
    fn check_named(auth: &[u8], pq_auth: bool) -> Result<(), TxAuthError> {
        if auth.starts_with(TxBaseConstants::K1_AUTHENTICATOR.as_slice()) {
            return Ok(());
        }
        match TxBasePqAuth::scheme_of(auth) {
            Some(_) if !pq_auth => Err(TxAuthError::UnsupportedAuthenticator),
            Some(_) if TxBasePqAuth::parse(auth).is_none() => Err(TxAuthError::MalformedPqAuth),
            Some(_) => Ok(()),
            None => Err(TxAuthError::UnsupportedAuthenticator),
        }
    }

    /// The delegation `sender`'s delegation entry sets or clears, if `signed`
    /// carries one. Not yet installed.
    ///
    /// # Errors
    /// Returns [`TxAuthError::MultipleDelegations`] when `signed` carries more
    /// than [`TxBaseConstants::MAX_ACCOUNT_CHANGES_PER_TX`] account changes.
    pub fn delegation(
        signed: &TxBaseSigned,
        sender: Address,
    ) -> Result<Option<DelegationEffect>, TxAuthError> {
        let changes = &signed.tx().account_changes;
        if changes.len() > TxBaseConstants::MAX_ACCOUNT_CHANGES_PER_TX {
            return Err(TxAuthError::MultipleDelegations);
        }
        Ok(changes.first().map(|AccountChange::Delegation(Delegation { target })| {
            DelegationEffect::new(sender, *target)
        }))
    }

    /// Authenticates a named `account` from its `auth` over `hash`, which
    /// [`Self::check`] has already accepted. A post-quantum key must control
    /// `account` before its signature is verified, so a mismatched key costs
    /// no verification.
    fn authenticate_named(
        account: Address,
        hash: B256,
        auth: &[u8],
    ) -> Result<Address, TxAuthError> {
        let Some(pq) = TxBasePqAuth::parse(auth) else {
            return Self::recover_named_k1(account, hash, auth);
        };
        if pq.scheme.address(pq.public_key) != account {
            return Err(TxAuthError::SignerMismatch);
        }
        if !pq.scheme.verify(pq.public_key, &hash, pq.signature) {
            return Err(TxAuthError::SignatureRecovery);
        }
        Ok(account)
    }

    /// Recovers `auth` (`K1_AUTHENTICATOR || r || s || v`) over `hash` and
    /// requires it to be `account`.
    fn recover_named_k1(account: Address, hash: B256, auth: &[u8]) -> Result<Address, TxAuthError> {
        let Some(signature) = auth.strip_prefix(TxBaseConstants::K1_AUTHENTICATOR.as_slice())
        else {
            return Err(TxAuthError::UnsupportedAuthenticator);
        };
        let recovered = TxBaseSigned::recover_raw_k1(hash, signature)
            .map_err(|_| TxAuthError::SignatureRecovery)?;
        if recovered != account {
            return Err(TxAuthError::SignerMismatch);
        }
        Ok(account)
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::{Bytes, address};
    use base_common_consensus::TxBase;
    use base_common_pq::{PqScheme, PqSigner};
    use k256::ecdsa::SigningKey as K256SigningKey;

    use super::*;
    use crate::test_utils::{K1, addr, auth_blob, key, sig, tx_with};

    /// Resolves the sender of `signed` and authorizes it with
    /// `PqTransactionAuth` active.
    fn authorize(signed: &TxBaseSigned) -> Result<AuthorizedTransaction, TxAuthError> {
        authorize_at(signed, true)
    }

    /// Resolves the sender of `signed` and authorizes it, with
    /// `PqTransactionAuth` active iff `pq_auth`.
    fn authorize_at(
        signed: &TxBaseSigned,
        pq_auth: bool,
    ) -> Result<AuthorizedTransaction, TxAuthError> {
        let sender = ResolvedSender::resolve(signed)?;
        TransactionAuthorizer::authorize(signed, sender, pq_auth)
    }

    /// `authenticator || public_key || signature` for `signer` over `hash`.
    fn pq_auth(signer: &PqSigner, hash: B256) -> Bytes {
        Bytes::from(
            [signer.scheme().authenticator().as_slice(), signer.public_key(), &signer.sign(&hash)]
                .concat(),
        )
    }

    fn pq_signer(scheme: PqScheme) -> PqSigner {
        PqSigner::from_seed(scheme, [0x5a; 32])
    }

    /// A self-paid transaction from the named `sender`, signed with
    /// `sender_auth`.
    fn named_sender_tx(sender: Address, sender_auth: impl FnOnce(B256) -> Bytes) -> TxBaseSigned {
        let tx = tx_with(Some(sender), None, Vec::new());
        let auth = sender_auth(tx.sender_signature_hash());
        TxBaseSigned::new(tx, auth, Bytes::new())
    }

    /// A transaction from an EOA `sender_key` sponsored by the named `payer`,
    /// whose `payer_auth` is built from the payer signature hash.
    fn named_payer_tx(
        sender_key: &K256SigningKey,
        payer: Address,
        payer_auth: impl FnOnce(B256) -> Bytes,
    ) -> TxBaseSigned {
        let tx = tx_with(None, Some(payer), Vec::new());
        let sender_auth = Bytes::from(sig(sender_key, tx.sender_signature_hash()));
        let auth = payer_auth(tx.payer_signature_hash(addr(sender_key)));
        TxBaseSigned::new(tx, sender_auth, auth)
    }

    /// Flips one bit of the last signature byte of a post-quantum blob.
    fn flip_signature_bit(auth: &Bytes) -> Bytes {
        let mut auth = auth.to_vec();
        *auth.last_mut().unwrap() ^= 1;
        Bytes::from(auth)
    }

    /// The spec's examples for each scheme, as sender and as payer: a valid
    /// signature by the named account's key is accepted, another account is a
    /// `SignerMismatch`, a flipped signature bit is a `SignatureRecovery`, and
    /// a blob one byte short is malformed.
    #[test]
    fn pq_authentication_examples() {
        let other = Address::repeat_byte(0x77);
        let sender_key = key(0x68);
        for scheme in PqScheme::ALL {
            let signer = pq_signer(scheme);
            let account = signer.address();

            let sender = named_sender_tx(account, |hash| pq_auth(&signer, hash));
            assert_eq!(
                sender.sender_auth().len(),
                20 + scheme.public_key_len() + scheme.signature_len()
            );
            let authorized = authorize(&sender).unwrap();
            assert_eq!((authorized.sender, authorized.payer), (account, account));
            let wrong_account = TxBaseSigned::new(
                TxBase { sender: Some(other), ..sender.tx().clone() },
                sender.sender_auth().clone(),
                Bytes::new(),
            );
            assert_eq!(authorize(&wrong_account), Err(TxAuthError::SignerMismatch));
            let flipped = TxBaseSigned::new(
                sender.tx().clone(),
                flip_signature_bit(sender.sender_auth()),
                Bytes::new(),
            );
            assert_eq!(authorize(&flipped), Err(TxAuthError::SignatureRecovery));
            let short = TxBaseSigned::new(
                sender.tx().clone(),
                sender.sender_auth().slice(..sender.sender_auth().len() - 1),
                Bytes::new(),
            );
            assert_eq!(authorize(&short), Err(TxAuthError::MalformedPqAuth));
            assert_eq!(
                TransactionAuthorizer::check(&short, true),
                Err(TxAuthError::MalformedPqAuth)
            );

            let payer = named_payer_tx(&sender_key, account, |hash| pq_auth(&signer, hash));
            let authorized = authorize(&payer).unwrap();
            assert_eq!((authorized.sender, authorized.payer), (addr(&sender_key), account));
            let payer_auth = payer.payer_auth().clone();
            let wrong_payer = named_payer_tx(&sender_key, other, |_| payer_auth.clone());
            assert_eq!(authorize(&wrong_payer), Err(TxAuthError::SignerMismatch));
            let flipped = named_payer_tx(&sender_key, account, |_| flip_signature_bit(&payer_auth));
            assert_eq!(authorize(&flipped), Err(TxAuthError::SignatureRecovery));
            let short =
                named_payer_tx(&sender_key, account, |_| payer_auth.slice(..payer_auth.len() - 1));
            assert_eq!(authorize(&short), Err(TxAuthError::MalformedPqAuth));
        }
    }

    /// The payer signs a different hash than the sender, so a post-quantum
    /// signature over the sender hash does not authorize the same key as payer.
    #[test]
    fn pq_sender_signature_is_not_a_payer_signature() {
        let sender_key = key(0x69);
        for scheme in PqScheme::ALL {
            let signer = pq_signer(scheme);
            let tx = tx_with(None, Some(signer.address()), Vec::new());
            let sender_auth = Bytes::from(sig(&sender_key, tx.sender_signature_hash()));
            let payer_auth = pq_auth(&signer, tx.sender_signature_hash());
            let signed = TxBaseSigned::new(tx, sender_auth, payer_auth);
            assert_eq!(authorize(&signed), Err(TxAuthError::SignatureRecovery), "{scheme:?}");
        }
    }

    /// Before `PqTransactionAuth`, only the k1 authenticator is accepted: a
    /// post-quantum sender or payer is unsupported, even with a valid
    /// signature, while a named k1 sender still authorizes.
    #[test]
    fn pq_authentication_is_unsupported_before_activation() {
        let sender_key = key(0x6a);
        for scheme in PqScheme::ALL {
            let signer = pq_signer(scheme);
            let sender = named_sender_tx(signer.address(), |hash| pq_auth(&signer, hash));
            let payer =
                named_payer_tx(&sender_key, signer.address(), |hash| pq_auth(&signer, hash));
            for signed in [sender, payer] {
                assert_eq!(
                    TransactionAuthorizer::check(&signed, false),
                    Err(TxAuthError::UnsupportedAuthenticator)
                );
                assert_eq!(
                    authorize_at(&signed, false),
                    Err(TxAuthError::UnsupportedAuthenticator)
                );
            }
        }

        let k1_sender = addr(&sender_key);
        let k1 = named_sender_tx(k1_sender, |hash| auth_blob(K1, &sig(&sender_key, hash)));
        assert_eq!(authorize_at(&k1, false).unwrap().sender, k1_sender);
    }

    /// Signs `tx` as an EOA (bare `sender_auth`, no payer).
    fn eoa_signed(tx: TxBase, sender: &K256SigningKey) -> TxBaseSigned {
        let hash = tx.sender_signature_hash();
        TxBaseSigned::new(tx, Bytes::from(sig(sender, hash)), Bytes::new())
    }

    /// Signs a named-sender transaction with native-k1 auth blobs.
    fn named_signed(
        tx: TxBase,
        sender: &K256SigningKey,
        payer: Option<&K256SigningKey>,
    ) -> TxBaseSigned {
        let sender_hash = tx.sender_signature_hash();
        let payer_auth = payer.map_or_else(Bytes::new, |payer| {
            let sender_account = tx.sender.expect("named sender");
            auth_blob(K1, &sig(payer, tx.payer_signature_hash(sender_account)))
        });
        TxBaseSigned::new(tx, auth_blob(K1, &sig(sender, sender_hash)), payer_auth)
    }

    /// Delegation and native k1 keys (named, bare, or an open payer's raw
    /// signature) authorize; every other authenticator is unsupported.
    #[test]
    fn authorizes_delegation_and_k1_keys() {
        let sender_key = key(0x61);
        let payer_key = key(0x62);
        let sender = addr(&sender_key);
        let payer = addr(&payer_key);
        let unsupported_authenticator = address!("0x0000000000000000000000000000000000000100");
        let delegation = AccountChange::Delegation(Delegation { target: payer });

        let eoa = eoa_signed(tx_with(None, None, vec![delegation]), &sender_key);
        let authorized = authorize(&eoa).unwrap();
        assert_eq!(authorized.sender, sender);
        assert_eq!(authorized.payer, sender);
        assert_eq!(authorized.delegation, Some(DelegationEffect::new(sender, payer)));

        let named = named_signed(
            tx_with(Some(sender), Some(payer), Vec::new()),
            &sender_key,
            Some(&payer_key),
        );
        let authorized = authorize(&named).unwrap();
        assert_eq!(authorized.sender, sender);
        assert_eq!(authorized.payer, payer);
        assert_eq!(authorized.delegation, None);

        let open_tx = tx_with(None, Some(TxBaseConstants::OPEN_PAYER), Vec::new());
        let payer_auth = sig(&payer_key, open_tx.payer_signature_hash(sender));
        let sender_auth = sig(&sender_key, open_tx.sender_signature_hash());
        let open = TxBaseSigned::new(open_tx, Bytes::from(sender_auth), Bytes::from(payer_auth));
        assert_eq!(authorize(&open).unwrap().payer, payer);

        let unsupported_sender = TxBaseSigned::new(
            tx_with(Some(sender), None, Vec::new()),
            auth_blob(unsupported_authenticator, &[0; 64]),
            Bytes::new(),
        );
        assert_eq!(
            TransactionAuthorizer::check(&unsupported_sender, true),
            Err(TxAuthError::UnsupportedAuthenticator)
        );
        assert_eq!(authorize(&unsupported_sender), Err(TxAuthError::UnsupportedAuthenticator));

        let unsupported_payer = TxBaseSigned::new(
            tx_with(None, Some(payer), Vec::new()),
            Bytes::from(sig(&sender_key, B256::ZERO)),
            auth_blob(unsupported_authenticator, &[0; 64]),
        );
        assert_eq!(
            TransactionAuthorizer::check(&unsupported_payer, true),
            Err(TxAuthError::UnsupportedAuthenticator)
        );
    }

    /// A named sender or payer must sign with its own key.
    #[test]
    fn named_signer_must_recover_to_the_named_account() {
        let sender_key = key(0x64);
        let other_key = key(0x65);
        let sender = addr(&sender_key);

        let wrong_sender = named_signed(tx_with(Some(sender), None, Vec::new()), &other_key, None);
        assert_eq!(authorize(&wrong_sender), Err(TxAuthError::SignerMismatch));

        let payer = addr(&key(0x66));
        let wrong_payer = named_signed(
            tx_with(Some(sender), Some(payer), Vec::new()),
            &sender_key,
            Some(&other_key),
        );
        assert_eq!(authorize(&wrong_payer), Err(TxAuthError::SignerMismatch));

        let truncated = TxBaseSigned::new(
            tx_with(Some(sender), None, Vec::new()),
            auth_blob(K1, &[0x1b; 64]),
            Bytes::new(),
        );
        assert_eq!(authorize(&truncated), Err(TxAuthError::SignatureRecovery));
    }

    #[test]
    fn multiple_delegations_are_rejected() {
        let delegation = AccountChange::Delegation(Delegation { target: Address::ZERO });
        let signed =
            eoa_signed(tx_with(None, None, vec![delegation.clone(), delegation]), &key(0x67));
        assert_eq!(authorize(&signed), Err(TxAuthError::MultipleDelegations));
    }

    /// A self-paid transaction carrying `payer_auth` is rejected.
    #[test]
    fn self_pay_with_payer_auth_is_rejected() {
        let sender_key = key(0x63);
        let tx = tx_with(None, None, Vec::new());
        let sender_auth = sig(&sender_key, tx.sender_signature_hash());
        let padded =
            TxBaseSigned::new(tx, Bytes::from(sender_auth), Bytes::from_static(&[0xab; 32]));

        assert_eq!(
            TransactionAuthorizer::check(&padded, true),
            Err(TxAuthError::UnexpectedPayerAuth)
        );
        assert_eq!(authorize(&padded), Err(TxAuthError::UnexpectedPayerAuth));
    }

    #[test]
    fn sender_resolved_from_another_transaction_is_rejected() {
        let first = eoa_signed(TxBase::default(), &key(0x11));
        let second = eoa_signed(TxBase::default(), &key(0x22));
        let sender = ResolvedSender::resolve(&first).unwrap();

        assert_eq!(
            TransactionAuthorizer::authorize(&second, sender, true),
            Err(TxAuthError::ResolvedSenderMismatch)
        );
    }
}
