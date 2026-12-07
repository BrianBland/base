//! Base transaction authorization: resolves the sender and payer by native
//! secp256k1 recovery, post-quantum verification or configurable-account
//! owner signatures, and records the transaction's delegation entry.

use alloy_primitives::{Address, B256};
use base_common_consensus::{
    AccountChange, Delegation, TxBaseConfigAuth, TxBaseConstants, TxBaseOwnerSignature,
    TxBasePqAuth, TxBaseSigned,
};

use crate::{AccountConfigClaim, DelegationEffect, TxAuthError};

/// The authorized result of a Base transaction: its sender, its payer, the
/// delegation the execution layer must install, and the configurations a
/// configurable sender or payer authorized under.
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
    /// The configuration a configurable-account sender authorized under. Not
    /// yet checked against state.
    pub sender_config: Option<AccountConfigClaim>,
    /// The configuration a configurable-account payer authorized under. Not
    /// yet checked against state.
    pub payer_config: Option<AccountConfigClaim>,
}

impl AuthorizedTransaction {
    /// The configurable-account claims, sender first, that must be checked
    /// against state with [`AccountConfigClaim::check`] before the
    /// authorization stands.
    pub fn account_configs(&self) -> impl Iterator<Item = &AccountConfigClaim> {
        self.sender_config.iter().chain(self.payer_config.iter())
    }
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
/// is active, by a post-quantum key whose address is the account, or by the
/// owner signatures of a configurable account. A single key is the account's
/// own key, which authorizes everything the transaction type allows:
/// originating the transaction, paying for it, and delegating. A configurable
/// account's authorization also depends on the configuration hash stored for
/// it, which the caller checks with the returned [`AccountConfigClaim`].
///
/// `pq_auth` is whether `BaseFeature::PqTransactionAuth` is active where the
/// transaction is validated or executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct TransactionAuthorizer;

impl TransactionAuthorizer {
    /// Length of a raw secp256k1 signature, `r || s || v`.
    const K1_SIGNATURE_LEN: usize = 65;

    /// Authorizes `signed`, whose sender was resolved as `sender`.
    ///
    /// - [`Self::check`] runs first, so no signature work is done for a
    ///   malformed transaction;
    /// - a bare `sender_auth` recovers the sender; a named sender is
    ///   authenticated over the sender signature hash by
    ///   `K1_AUTHENTICATOR || sig` recovering to that address, a
    ///   [`TxBasePqAuth`] whose key controls that address, or a
    ///   [`TxBaseConfigAuth`] whose owners authorize it;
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
        let sender_config = Self::authenticate_sender(signed, sender)?;
        let sender = sender.account;

        let (payer, payer_config) = match tx.payer {
            None => (sender, None),
            Some(_) if tx.is_open_payer() => {
                let payer = TxBaseSigned::recover_raw_k1(
                    tx.payer_signature_hash(sender),
                    signed.payer_auth(),
                )
                .map_err(|_| TxAuthError::PayerRecovery)?;
                (payer, None)
            }
            Some(account) => (
                account,
                Self::authenticate_named(
                    account,
                    tx.payer_signature_hash(sender),
                    signed.payer_auth(),
                )?,
            ),
        };

        let delegation = Self::delegation(signed, sender)?;
        Ok(AuthorizedTransaction { sender, payer, delegation, sender_config, payer_config })
    }

    /// Authorizes only the sender of `signed`, whose sender was resolved as
    /// `sender`: [`Self::authorize`] without the payer, for a transaction whose
    /// payer has not signed yet.
    ///
    /// # Errors
    /// Returns the first [`TxAuthError`] of the sender's shape check or
    /// authentication.
    pub fn authorize_sender(
        signed: &TxBaseSigned,
        sender: ResolvedSender,
        pq_auth: bool,
    ) -> Result<Option<AccountConfigClaim>, TxAuthError> {
        sender.check_resolved_from(signed)?;
        Self::check_sender(signed, pq_auth)?;
        Self::authenticate_sender(signed, sender)
    }

    /// Checks the authentication shape of `signed` without verifying any
    /// signature: [`Self::check_sender`], then a payer blob that is absent for
    /// self-pay, a 65-byte signature for an open payer, and a well-formed named
    /// blob for a named payer.
    ///
    /// Gas estimation runs this in place of [`Self::authorize`], so a
    /// transaction it would reject is not priced.
    ///
    /// # Errors
    /// Returns [`TxAuthError::UnexpectedPayerAuth`],
    /// [`TxAuthError::PayerRecovery`] for an open payer signature of the wrong
    /// length, or an error of [`Self::check_sender`] or of a named payer's blob.
    pub fn check(signed: &TxBaseSigned, pq_auth: bool) -> Result<(), TxAuthError> {
        Self::check_sender(signed, pq_auth)?;
        let tx = signed.tx();
        let auth = signed.payer_auth();
        match tx.payer {
            None if !auth.is_empty() => Err(TxAuthError::UnexpectedPayerAuth),
            None => Ok(()),
            Some(_) if tx.is_open_payer() => {
                if auth.len() == Self::K1_SIGNATURE_LEN {
                    Ok(())
                } else {
                    Err(TxAuthError::PayerRecovery)
                }
            }
            Some(_) => Self::check_named(auth, pq_auth),
        }
    }

    /// Checks the shape of `sender_auth` without verifying any signature: a
    /// 65-byte signature for a bare sender, a well-formed named blob for a
    /// named one.
    ///
    /// # Errors
    /// Returns [`TxAuthError::SenderRecovery`] for a bare signature of the
    /// wrong length, or an error of the named blob (see [`Self::check`]).
    pub fn check_sender(signed: &TxBaseSigned, pq_auth: bool) -> Result<(), TxAuthError> {
        let auth = signed.sender_auth();
        if signed.tx().sender.is_some() {
            Self::check_named(auth, pq_auth)
        } else if auth.len() == Self::K1_SIGNATURE_LEN {
            Ok(())
        } else {
            Err(TxAuthError::SenderRecovery)
        }
    }

    /// Checks a named sender's or payer's `auth`: an exact-length
    /// `K1_AUTHENTICATOR || r || s || v`, or, when `pq_auth`, an exact-length
    /// [`TxBasePqAuth`] or a well-formed [`TxBaseConfigAuth`].
    fn check_named(auth: &[u8], pq_auth: bool) -> Result<(), TxAuthError> {
        if let Some(signature) = auth.strip_prefix(TxBaseConstants::K1_AUTHENTICATOR.as_slice()) {
            return if signature.len() == Self::K1_SIGNATURE_LEN {
                Ok(())
            } else {
                Err(TxAuthError::SignatureRecovery)
            };
        }
        let pq = TxBasePqAuth::scheme_of(auth).is_some();
        let config = TxBaseConfigAuth::is_selected_by(auth);
        if !pq_auth || !(pq || config) {
            return Err(TxAuthError::UnsupportedAuthenticator);
        }
        if pq && TxBasePqAuth::parse(auth).is_none() {
            return Err(TxAuthError::MalformedPqAuth);
        }
        if config && TxBaseConfigAuth::parse(auth).is_none() {
            return Err(TxAuthError::MalformedConfigAuth);
        }
        Ok(())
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

    /// Authenticates the sender of `signed`, whose shape has been checked. A
    /// recovered sender is already authenticated.
    fn authenticate_sender(
        signed: &TxBaseSigned,
        sender: ResolvedSender,
    ) -> Result<Option<AccountConfigClaim>, TxAuthError> {
        if sender.recovered {
            return Ok(None);
        }
        Self::authenticate_named(
            sender.account,
            signed.tx().sender_signature_hash(),
            signed.sender_auth(),
        )
    }

    /// Authenticates a named `account` from its `auth` over `hash`, which
    /// [`Self::check_named`] has already accepted. A post-quantum key must
    /// control `account` before its signature is verified, so a mismatched key
    /// costs no verification. Returns the configuration claim of a
    /// configurable account.
    fn authenticate_named(
        account: Address,
        hash: B256,
        auth: &[u8],
    ) -> Result<Option<AccountConfigClaim>, TxAuthError> {
        if let Some(pq) = TxBasePqAuth::parse(auth) {
            if pq.scheme.address(pq.public_key) != account {
                return Err(TxAuthError::SignerMismatch);
            }
            if !pq.scheme.verify(pq.public_key, &hash, pq.signature) {
                return Err(TxAuthError::SignatureRecovery);
            }
            return Ok(None);
        }
        if let Some(config_auth) = TxBaseConfigAuth::parse(auth) {
            return Self::authenticate_config(account, hash, &config_auth).map(Some);
        }
        Self::recover_named_k1(account, hash, auth)?;
        Ok(None)
    }

    /// Authenticates a configurable `account` from the owner signatures of
    /// `auth` over `hash`, without reading state (section 4 of
    /// `docs/pq/SPEC.md`, steps 1 and 3 to 5).
    ///
    /// Every signer is resolved to an owner (a post-quantum owner by its key's
    /// address, a secp256k1 owner by recovery) and the order and threshold
    /// rules are enforced before any post-quantum signature is verified.
    fn authenticate_config(
        account: Address,
        hash: B256,
        auth: &TxBaseConfigAuth<'_>,
    ) -> Result<AccountConfigClaim, TxAuthError> {
        let config = &auth.config;
        if config.version == 0 && config.account() != account {
            return Err(TxAuthError::ConfigAccountMismatch);
        }
        let digest = config.owner_digest(hash, account);

        let threshold = u16::from(config.threshold);
        let mut weight = 0u16;
        let mut previous = None;
        for signature in &auth.signatures {
            let owner = match signature {
                TxBaseOwnerSignature::Pq(pq) => pq.scheme.address(pq.public_key),
                TxBaseOwnerSignature::K1(signature) => {
                    TxBaseSigned::recover_raw_k1(digest, signature)
                        .map_err(|_| TxAuthError::SignatureRecovery)?
                }
            };
            let owner_weight = config.weight_of(owner).ok_or(TxAuthError::NotAnOwner)?;
            if weight >= threshold {
                return Err(TxAuthError::SuperfluousSignature);
            }
            match previous {
                Some(previous) if previous == owner => return Err(TxAuthError::DuplicateSigner),
                Some(previous) if previous > owner => {
                    return Err(TxAuthError::SignersNotAscending);
                }
                _ => {}
            }
            previous = Some(owner);
            weight += u16::from(owner_weight);
        }
        if weight < threshold {
            return Err(TxAuthError::ThresholdNotMet);
        }

        for signature in &auth.signatures {
            if let TxBaseOwnerSignature::Pq(pq) = signature
                && !pq.scheme.verify(pq.public_key, &digest, pq.signature)
            {
                return Err(TxAuthError::SignatureRecovery);
            }
        }
        Ok(AccountConfigClaim { account, config_hash: config.hash(), version: config.version })
    }

    /// Recovers `auth` (`K1_AUTHENTICATOR || r || s || v`) over `hash` and
    /// requires it to be `account`.
    fn recover_named_k1(account: Address, hash: B256, auth: &[u8]) -> Result<(), TxAuthError> {
        let Some(signature) = auth.strip_prefix(TxBaseConstants::K1_AUTHENTICATOR.as_slice())
        else {
            return Err(TxAuthError::UnsupportedAuthenticator);
        };
        let recovered = TxBaseSigned::recover_raw_k1(hash, signature)
            .map_err(|_| TxAuthError::SignatureRecovery)?;
        if recovered != account {
            return Err(TxAuthError::SignerMismatch);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::{Bytes, address, keccak256};
    use base_common_consensus::{TxBase, TxBaseAccountConfig, TxBaseAccountOwner};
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

    /// A configurable-account owner in the tests: a secp256k1 key or a
    /// post-quantum signer.
    enum Owner {
        K1(K256SigningKey),
        Pq(PqSigner),
    }

    impl Owner {
        fn address(&self) -> Address {
            match self {
                Self::K1(key) => addr(key),
                Self::Pq(signer) => signer.address(),
            }
        }

        /// The owner's proof over `digest`, in the single-key form.
        fn sign(&self, digest: B256) -> Vec<u8> {
            match self {
                Self::K1(key) => sig(key, digest),
                Self::Pq(signer) => pq_auth(signer, digest).to_vec(),
            }
        }
    }

    const SALT: B256 = B256::repeat_byte(0x5a);

    /// The configuration of `owners` (sorted), each of weight 1.
    fn config(owners: &[&Owner], threshold: u8, version: u64) -> TxBaseAccountConfig {
        let mut owners: Vec<TxBaseAccountOwner> = owners
            .iter()
            .map(|owner| TxBaseAccountOwner { owner: owner.address(), weight: 1 })
            .collect();
        owners.sort_by_key(|owner| owner.owner);
        TxBaseAccountConfig { salt: SALT, version, threshold, owners }
    }

    /// `rlp([SALT, version, 2, [[a, 1], [b, 1]]])` written out by hand for a
    /// version below 128, so the expected values do not come from the code
    /// under test.
    fn spec_two_of_two_rlp(version: u8, a: Address, b: Address) -> Vec<u8> {
        let version = if version == 0 { 0x80 } else { version };
        let owner = |owner: Address| [&[0xd6, 0x94][..], owner.as_slice(), &[0x01]].concat();
        let (low, high) = if a < b { (a, b) } else { (b, a) };
        [
            &[0xf8, 0x52, 0xa0][..],
            SALT.as_slice(),
            &[version, 0x02, 0xee],
            &owner(low),
            &owner(high),
        ]
        .concat()
    }

    fn spec_config_hash(encoded: &[u8]) -> B256 {
        keccak256([b"base:configurable-account:config".as_slice(), encoded].concat())
    }

    fn spec_owner_digest(signature_hash: B256, account: Address, version: u64) -> B256 {
        keccak256(
            [
                b"base:configurable-account:signature".as_slice(),
                signature_hash.as_slice(),
                account.as_slice(),
                &version.to_be_bytes(),
            ]
            .concat(),
        )
    }

    /// The signatures of `signers` over `digest`, in ascending owner order.
    fn sign_ascending(signers: &[&Owner], digest: B256) -> Vec<Vec<u8>> {
        let mut signers = signers.to_vec();
        signers.sort_by_key(|owner| owner.address());
        signers.iter().map(|owner| owner.sign(digest)).collect()
    }

    fn config_blob(config: &TxBaseAccountConfig, signatures: &[Vec<u8>]) -> Bytes {
        let signatures: Vec<&[u8]> = signatures.iter().map(Vec::as_slice).collect();
        Bytes::from(TxBaseConfigAuth::encode(config, &signatures))
    }

    /// A self-paid transaction from the configurable account of `config`,
    /// authorized by `signatures(sender_signature_hash, account)`.
    fn config_sender_tx(
        account: Address,
        config: &TxBaseAccountConfig,
        signatures: impl FnOnce(B256) -> Vec<Vec<u8>>,
    ) -> TxBaseSigned {
        named_sender_tx(account, |hash| config_blob(config, &signatures(hash)))
    }

    /// The owners of a 2-of-2 account: a secp256k1 key and a `scheme` key.
    fn two_owners(scheme: PqScheme) -> (Owner, Owner) {
        (Owner::K1(key(0x71)), Owner::Pq(PqSigner::from_seed(scheme, [0x72; 32])))
    }

    /// Spec test 1: a 2-of-2 secp256k1 + PQ account, both owners signing in
    /// ascending owner order, authorizes as sender and as payer. The claim
    /// carries the account, `config_hash` and version of the spec's formulas.
    #[test]
    fn two_of_two_configurable_account_authorizes() {
        let sender_key = key(0x70);
        for scheme in PqScheme::ALL {
            let (k1, pq) = two_owners(scheme);
            let encoded = spec_two_of_two_rlp(0, k1.address(), pq.address());
            let config_hash = spec_config_hash(&encoded);
            let account = Address::from_slice(&config_hash[12..]);
            let config = config(&[&k1, &pq], 2, 0);
            let expected = AccountConfigClaim { account, config_hash, version: 0 };

            let signed = config_sender_tx(account, &config, |hash| {
                sign_ascending(&[&k1, &pq], spec_owner_digest(hash, account, 0))
            });
            let authorized = authorize(&signed).unwrap();
            assert_eq!((authorized.sender, authorized.payer), (account, account));
            assert_eq!(authorized.sender_config, Some(expected), "{scheme:?}");
            assert_eq!(authorized.payer_config, None);
            assert_eq!(authorized.account_configs().collect::<Vec<_>>(), [&expected]);

            let payer = named_payer_tx(&sender_key, account, |hash| {
                config_blob(
                    &config,
                    &sign_ascending(&[&k1, &pq], spec_owner_digest(hash, account, 0)),
                )
            });
            let authorized = authorize(&payer).unwrap();
            assert_eq!((authorized.sender, authorized.payer), (addr(&sender_key), account));
            assert_eq!((authorized.sender_config, authorized.payer_config), (None, Some(expected)));
        }
    }

    /// Spec test 2: each way of signing wrongly is rejected with its own error.
    /// A signature over the wrong digest only fails to verify, so the plain
    /// signature hash and a stale version are both `SignatureRecovery` for the
    /// PQ owner.
    #[test]
    fn configurable_account_signature_rules() {
        let (k1, pq) = two_owners(PqScheme::Falcon512);
        let config = config(&[&k1, &pq], 2, 0);
        let account = config.account();
        let digest = |hash| spec_owner_digest(hash, account, 0);
        let (low, high) = if k1.address() < pq.address() { (&k1, &pq) } else { (&pq, &k1) };
        let reject = |signatures: &dyn Fn(B256) -> Vec<Vec<u8>>| {
            authorize(&config_sender_tx(account, &config, signatures)).unwrap_err()
        };

        assert_eq!(reject(&|hash| vec![low.sign(digest(hash))]), TxAuthError::ThresholdNotMet);
        assert_eq!(
            reject(&|hash| vec![high.sign(digest(hash)), low.sign(digest(hash))]),
            TxAuthError::SignersNotAscending
        );
        assert_eq!(
            reject(&|hash| vec![low.sign(digest(hash)), low.sign(digest(hash))]),
            TxAuthError::DuplicateSigner
        );
        let stranger = Owner::K1(key(0x7f));
        assert_eq!(
            reject(&|hash| sign_ascending(&[&stranger, &pq], digest(hash))),
            TxAuthError::NotAnOwner
        );
        assert_eq!(
            reject(&|hash| {
                let mut signatures = sign_ascending(&[&k1, &pq], digest(hash));
                let pq_index = usize::from(pq.address() > k1.address());
                signatures[pq_index] = pq.sign(hash);
                signatures
            }),
            TxAuthError::SignatureRecovery,
            "PQ owner signed the plain signature hash"
        );

        let third = Owner::K1(key(0x73));
        let two_of_three = self::config(&[&k1, &pq, &third], 2, 0);
        let account_3 = two_of_three.account();
        let signed = config_sender_tx(account_3, &two_of_three, |hash| {
            sign_ascending(&[&k1, &pq, &third], spec_owner_digest(hash, account_3, 0))
        });
        assert_eq!(authorize(&signed), Err(TxAuthError::SuperfluousSignature));

        let version_1 = TxBaseAccountConfig { version: 1, ..config.clone() };
        let signed = config_sender_tx(account, &version_1, |hash| {
            let mut signatures = sign_ascending(&[&k1, &pq], spec_owner_digest(hash, account, 1));
            let pq_index = usize::from(pq.address() > k1.address());
            signatures[pq_index] = pq.sign(spec_owner_digest(hash, account, 0));
            signatures
        });
        assert_eq!(authorize(&signed), Err(TxAuthError::SignatureRecovery), "version-0 signature");
        let signed = config_sender_tx(account, &version_1, |hash| {
            sign_ascending(&[&k1, &pq], spec_owner_digest(hash, account, 1))
        });
        assert_eq!(authorize(&signed).unwrap().sender_config.unwrap().version, 1);
    }

    /// Spec test 3: malformed configurations and blobs are rejected as
    /// malformed, before any signature is resolved or verified (the dummy
    /// signatures would otherwise fail as `SignatureRecovery`).
    #[test]
    fn malformed_configurable_account_blobs_are_rejected_before_signature_work() {
        let owner =
            |byte: u8, weight: u8| TxBaseAccountOwner { owner: Address::repeat_byte(byte), weight };
        let base = TxBaseAccountConfig {
            salt: SALT,
            version: 1,
            threshold: 1,
            owners: vec![owner(0x11, 1), owner(0x22, 1)],
        };
        let configs = [
            ("zero owners", TxBaseAccountConfig { owners: vec![], ..base.clone() }),
            (
                "49 owners",
                TxBaseAccountConfig {
                    owners: (1..=49).map(|byte| owner(byte, 1)).collect(),
                    ..base.clone()
                },
            ),
            (
                "unsorted",
                TxBaseAccountConfig {
                    owners: vec![owner(0x22, 1), owner(0x11, 1)],
                    ..base.clone()
                },
            ),
            (
                "duplicate",
                TxBaseAccountConfig {
                    owners: vec![owner(0x11, 1), owner(0x11, 1)],
                    ..base.clone()
                },
            ),
            (
                "zero address",
                TxBaseAccountConfig {
                    owners: vec![owner(0x00, 1), owner(0x11, 1)],
                    ..base.clone()
                },
            ),
            (
                "zero weight",
                TxBaseAccountConfig {
                    owners: vec![owner(0x11, 0), owner(0x22, 1)],
                    ..base.clone()
                },
            ),
            (
                "weights above 255",
                TxBaseAccountConfig {
                    owners: vec![owner(0x11, 200), owner(0x22, 56)],
                    ..base.clone()
                },
            ),
            ("threshold 0", TxBaseAccountConfig { threshold: 0, ..base.clone() }),
            (
                "threshold above the weight sum",
                TxBaseAccountConfig { threshold: 3, ..base.clone() },
            ),
        ];
        let account = Address::repeat_byte(0x99);
        let dummy = [vec![0x1b; 65]];
        for (case, config) in configs {
            let signed = named_sender_tx(account, |_| config_blob(&config, &dummy));
            assert_eq!(authorize(&signed), Err(TxAuthError::MalformedConfigAuth), "{case}");
        }
        let nine = named_sender_tx(account, |_| config_blob(&base, &vec![dummy[0].clone(); 9]));
        assert_eq!(authorize(&nine), Err(TxAuthError::MalformedConfigAuth), "9 signatures");
        let trailing = named_sender_tx(account, |_| {
            let mut blob = config_blob(&base, &dummy).to_vec();
            blob.push(0);
            Bytes::from(blob)
        });
        assert_eq!(authorize(&trailing), Err(TxAuthError::MalformedConfigAuth), "trailing bytes");
        assert_eq!(
            TransactionAuthorizer::check(&trailing, true),
            Err(TxAuthError::MalformedConfigAuth)
        );

        let wrong_account = named_sender_tx(account, |_| {
            config_blob(&TxBaseAccountConfig { version: 0, ..base.clone() }, &dummy)
        });
        assert_eq!(authorize(&wrong_account), Err(TxAuthError::ConfigAccountMismatch));
    }

    /// Spec test 4: owners who signed the sender signature hash do not
    /// authorize the same account as payer.
    #[test]
    fn configurable_sender_signatures_do_not_authorize_the_payer_role() {
        let sender_key = key(0x74);
        let (k1, pq) = two_owners(PqScheme::Falcon512);
        let config = config(&[&k1, &pq], 2, 0);
        let account = config.account();
        let tx = tx_with(None, Some(account), Vec::new());
        let sender_hash = tx.sender_signature_hash();
        let sender_auth = Bytes::from(sig(&sender_key, sender_hash));
        let payer_auth = config_blob(
            &config,
            &sign_ascending(&[&k1, &pq], spec_owner_digest(sender_hash, account, 0)),
        );
        let signed = TxBaseSigned::new(tx, sender_auth, payer_auth);
        assert_eq!(authorize(&signed), Err(TxAuthError::NotAnOwner));
    }

    /// Before `PqTransactionAuth` the configurable-account authenticator is
    /// unsupported, even when correctly signed.
    #[test]
    fn configurable_accounts_are_unsupported_before_activation() {
        let (k1, pq) = two_owners(PqScheme::Falcon512);
        let config = config(&[&k1, &pq], 2, 0);
        let account = config.account();
        let signed = config_sender_tx(account, &config, |hash| {
            sign_ascending(&[&k1, &pq], spec_owner_digest(hash, account, 0))
        });
        assert_eq!(
            TransactionAuthorizer::check(&signed, false),
            Err(TxAuthError::UnsupportedAuthenticator)
        );
        assert_eq!(authorize_at(&signed, false), Err(TxAuthError::UnsupportedAuthenticator));
    }

    /// The shape check rejects every wrong-length blob before any signature
    /// work: an open payer's signature and a named k1 blob of the wrong length.
    #[test]
    fn check_rejects_wrong_length_k1_blobs() {
        let sender_key = key(0x75);
        let open_tx = tx_with(None, Some(TxBaseConstants::OPEN_PAYER), Vec::new());
        let sender_auth = Bytes::from(sig(&sender_key, open_tx.sender_signature_hash()));
        let short_open = TxBaseSigned::new(open_tx, sender_auth, Bytes::from(vec![0x1b; 64]));
        assert_eq!(
            TransactionAuthorizer::check(&short_open, true),
            Err(TxAuthError::PayerRecovery)
        );

        let named = TxBaseSigned::new(
            tx_with(Some(addr(&sender_key)), None, Vec::new()),
            auth_blob(K1, &[0x1b; 66]),
            Bytes::new(),
        );
        assert_eq!(TransactionAuthorizer::check(&named, true), Err(TxAuthError::SignatureRecovery));

        let tx = tx_with(None, Some(addr(&key(0x76))), Vec::new());
        let sender_auth = Bytes::from(sig(&sender_key, tx.sender_signature_hash()));
        let named_payer = TxBaseSigned::new(tx, sender_auth, auth_blob(K1, &[0x1b; 64]));
        assert_eq!(
            TransactionAuthorizer::check(&named_payer, true),
            Err(TxAuthError::SignatureRecovery)
        );
    }

    /// A payer service authenticates the sender before the payer signs: a
    /// valid PQ or configurable sender is accepted with an empty `payer_auth`.
    #[test]
    fn authorize_sender_accepts_a_sender_whose_payer_has_not_signed() {
        let payer = Address::repeat_byte(0x55);
        let signer = pq_signer(PqScheme::Falcon512);
        let tx = tx_with(Some(signer.address()), Some(payer), Vec::new());
        let auth = pq_auth(&signer, tx.sender_signature_hash());
        let signed = TxBaseSigned::new(tx, auth, Bytes::new());
        let sender = ResolvedSender::resolve(&signed).unwrap();
        assert_eq!(TransactionAuthorizer::authorize_sender(&signed, sender, true), Ok(None));
        assert_eq!(
            TransactionAuthorizer::authorize_sender(&signed, sender, false),
            Err(TxAuthError::UnsupportedAuthenticator)
        );
        assert!(authorize(&signed).is_err(), "full authorization needs the payer");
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
