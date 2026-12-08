//! Base transaction authorization: resolves the sender and payer by native
//! secp256k1 recovery, post-quantum verification, configurable-account owner
//! signatures or a seed-ownership recovery proof, and records the
//! transaction's delegation entry.

use alloy_primitives::{Address, B256};
use base_common_consensus::{
    AccountChange, Delegation, TxBase, TxBaseConfigAuth, TxBaseConstants, TxBaseOwnerSignature,
    TxBasePqAuth, TxBaseRecoveryAuth, TxBaseRegisteredKeyAuth, TxBaseSigned,
};

use crate::{AccountClaimKind, AccountConfigClaim, DelegationEffect, RegisteredKeys, TxAuthError};

/// The authenticators active where a transaction is validated or executed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TxAuthFeatures {
    /// `BaseFeature::PqTransactionAuth`: post-quantum and configurable-account
    /// authenticators.
    pub pq_auth: bool,
    /// `BaseFeature::PqAccountRecovery`: the recovery authenticator, and the
    /// retirement of a configured account's secp256k1 key.
    pub account_recovery: bool,
    /// The chain-wide `secp256k1` tripwire is tripped: no `secp256k1`
    /// signature authenticates a sender, a payer or a configurable-account
    /// owner (`docs/pq/SPEC.md` section 8.3).
    pub secp256k1_disabled: bool,
}

impl TxAuthFeatures {
    /// Whether this build can verify recovery proofs (the `pq-recovery` cargo
    /// feature). Without it a recovery is rejected as unsupported.
    pub const RECOVERY_VERIFIER_BUILT: bool = cfg!(feature = "pq-recovery");

    /// Whether a recovery authenticator is accepted.
    pub const fn recovery_accepted(&self) -> bool {
        self.account_recovery && Self::RECOVERY_VERIFIER_BUILT
    }

    /// Refuses a chain that schedules `PqAccountRecovery` when this build
    /// cannot verify recovery proofs: such a node would reject blocks that a
    /// node with the verifier accepts. A node checks this when it resolves its
    /// chain configuration, before it starts.
    ///
    /// # Errors
    /// Returns [`RecoveryVerifierMissing`] when `recovery_scheduled` and the
    /// verifier is not built.
    pub const fn require_recovery_verifier(
        recovery_scheduled: bool,
    ) -> Result<(), RecoveryVerifierMissing> {
        if recovery_scheduled && !Self::RECOVERY_VERIFIER_BUILT {
            Err(RecoveryVerifierMissing)
        } else {
            Ok(())
        }
    }
}

/// The chain schedules `PqAccountRecovery`, but this build cannot verify
/// recovery proofs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "the chain schedules PqAccountRecovery but this build cannot verify recovery proofs; \
     build with the `pq-recovery` feature of base-execution-base-tx"
)]
pub struct RecoveryVerifierMissing;

/// The authorized result of a Base transaction: its sender, its payer, the
/// delegation the execution layer must install, and the account state the
/// sender's and payer's authorization depends on.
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
    /// The state the sender's authorization depends on. Not yet checked.
    pub sender_config: Option<AccountConfigClaim>,
    /// The state the payer's authorization depends on. Not yet checked.
    pub payer_config: Option<AccountConfigClaim>,
}

impl AuthorizedTransaction {
    /// The account claims, sender first, that must be checked against state
    /// with [`AccountConfigClaim::check`] before the authorization stands.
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

    /// Resolves the payer of `signed` without authenticating a named payer:
    /// this sender for self-pay, the named payer, or the signer of an open
    /// payer's `payer_auth`, which its recovery authenticates.
    ///
    /// # Errors
    /// Returns [`TxAuthError::ResolvedSenderMismatch`] when this sender was
    /// resolved from a different transaction, and [`TxAuthError::PayerRecovery`]
    /// when an open payer's `payer_auth` does not recover a signer.
    pub fn resolve_payer(&self, signed: &TxBaseSigned) -> Result<ResolvedPayer, TxAuthError> {
        self.check_resolved_from(signed)?;
        let account =
            signed.resolved_payer(self.account).map_err(|_| TxAuthError::PayerRecovery)?;
        Ok(ResolvedPayer { sender: *self, account })
    }
}

/// The sender and payer accounts of a signed Base transaction, resolved but
/// not yet authenticated, except that an open payer's recovery is its
/// authentication: [`TransactionAuthorizer::authorize_with_payer`] does not
/// recover it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedPayer {
    sender: ResolvedSender,
    account: Address,
}

impl ResolvedPayer {
    /// The resolved payer account.
    pub const fn account(&self) -> Address {
        self.account
    }
}

/// Authorizes signed Base transactions.
///
/// Authorization never reads state: the registered public keys a key-omitted
/// blob needs are read by the caller into [`RegisteredKeys`] beforehand. Every
/// sender and payer is authenticated by
/// native secp256k1 recovery or, for a named account once `PqTransactionAuth`
/// is active, by a post-quantum key whose address is the account, or by the
/// owner signatures of a configurable account; a named sender may also, once
/// `PqAccountRecovery` is active, present a seed-ownership recovery proof. A
/// single key is the account's own key, which authorizes everything the
/// transaction type allows: originating the transaction, paying for it, and
/// delegating. Whether an authorization stands also depends on the account's
/// stored configuration hash, which the caller checks with the returned
/// [`AccountConfigClaim`]s, before verification with
/// [`Self::declared_claims`] and after it with
/// [`AuthorizedTransaction::account_configs`].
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
    /// - the payer is authenticated before the sender, so a recovery proof is
    ///   verified only once its payer has signed;
    /// - a bare `sender_auth` recovers the sender; a named sender is
    ///   authenticated over the sender signature hash by
    ///   `K1_AUTHENTICATOR || sig` recovering to that address, a
    ///   [`TxBasePqAuth`] whose key controls that address, a
    ///   [`TxBaseRegisteredKeyAuth`] verified under the key registered for
    ///   that address, a [`TxBaseConfigAuth`] whose owners authorize it, or a
    ///   [`TxBaseRecoveryAuth`] whose proof verifies for it;
    /// - an open payer is whoever signed `payer_auth`; a named payer is
    ///   authenticated like a named sender (but never by a recovery), over the
    ///   payer signature hash;
    /// - the delegation entry, if any, is recorded by [`Self::delegation`].
    ///
    /// No registered key is available here, so a key-omitted blob is
    /// [`TxAuthError::KeyNotRegistered`]; a caller with state uses
    /// [`Self::authorize_with_payer`].
    ///
    /// # Errors
    /// Returns the first [`TxAuthError`] encountered, including
    /// [`TxAuthError::ResolvedSenderMismatch`] for a `sender` resolved from a
    /// different transaction.
    pub fn authorize(
        signed: &TxBaseSigned,
        sender: ResolvedSender,
        features: TxAuthFeatures,
    ) -> Result<AuthorizedTransaction, TxAuthError> {
        sender.check_resolved_from(signed)?;
        Self::check(signed, features)?;
        Self::authorize_checked(
            signed,
            sender.resolve_payer(signed)?,
            features,
            &RegisteredKeys::default(),
        )
    }

    /// [`Self::authorize`] for a transaction whose payer the caller already
    /// resolved, so an open payer's signature is recovered only once, with
    /// the `keys` the caller loaded for its key-omitted blobs
    /// ([`RegisteredKeys::load`]).
    ///
    /// # Errors
    /// As [`Self::authorize`]; [`TxAuthError::ResolvedSenderMismatch`] when
    /// `payer` was resolved from a different transaction.
    pub fn authorize_with_payer(
        signed: &TxBaseSigned,
        payer: ResolvedPayer,
        features: TxAuthFeatures,
        keys: &RegisteredKeys,
    ) -> Result<AuthorizedTransaction, TxAuthError> {
        payer.sender.check_resolved_from(signed)?;
        Self::check(signed, features)?;
        Self::authorize_checked(signed, payer, features, keys)
    }

    /// Authorizes `signed`, whose shape has been checked and whose sender and
    /// payer were resolved from it.
    fn authorize_checked(
        signed: &TxBaseSigned,
        payer: ResolvedPayer,
        features: TxAuthFeatures,
        keys: &RegisteredKeys,
    ) -> Result<AuthorizedTransaction, TxAuthError> {
        let tx = signed.tx();
        let sender = payer.sender.account;

        // The payer first: its authentication is cheap, and a recovery
        // naming a payer that did not sign buys no proof verification.
        let payer_config = match tx.payer {
            None => None,
            Some(_) if tx.is_open_payer() => Self::k1_claim(payer.account, features),
            Some(account) => Self::authenticate_named(
                account,
                tx.payer_signature_hash(sender),
                signed.payer_auth(),
                features,
                keys,
            )?,
        };

        let sender_config = Self::authenticate_sender(signed, payer.sender, features, keys)?;
        let delegation = Self::delegation(signed, sender)?;
        Ok(AuthorizedTransaction {
            sender,
            payer: payer.account,
            delegation,
            sender_config,
            payer_config,
        })
    }

    /// Authorizes only the sender of `signed`, whose sender was resolved as
    /// `sender`: [`Self::authorize`] without the payer, for a transaction whose
    /// payer has not signed yet. Returns the claim on the sender's state. No
    /// registered key is available here, as in [`Self::authorize`].
    ///
    /// # Errors
    /// Returns the first [`TxAuthError`] of the sender's shape check or
    /// authentication.
    pub fn authorize_sender(
        signed: &TxBaseSigned,
        sender: ResolvedSender,
        features: TxAuthFeatures,
    ) -> Result<Option<AccountConfigClaim>, TxAuthError> {
        sender.check_resolved_from(signed)?;
        Self::check_sender(signed, features)?;
        Self::authenticate_sender(signed, sender, features, &RegisteredKeys::default())
    }

    /// The account claims, sender first, that the auth blobs of `signed`
    /// declare, without verifying any signature or proof: for a named sender
    /// or payer, its configurable-account configuration, its recovery, or
    /// (once `PqAccountRecovery` is active) its own secp256k1 key; for a bare
    /// sender, its secp256k1 key. An open payer is known only after recovery,
    /// so its claim is in [`AuthorizedTransaction::account_configs`] only.
    ///
    /// Checking these against state before [`Self::authorize`] lets a caller
    /// reject a stale configuration, a repeated recovery or a retired key
    /// before any verification. The shape must have passed [`Self::check`].
    ///
    /// `sender` is the resolved sender, or for gas estimation the simulated
    /// one.
    pub fn declared_claims(
        signed: &TxBaseSigned,
        sender: Address,
        features: TxAuthFeatures,
    ) -> impl Iterator<Item = AccountConfigClaim> {
        let tx = signed.tx();
        let sender_claim = if tx.sender.is_none() {
            Self::k1_claim(sender, features)
        } else {
            Self::declared_named_claim(sender, signed.sender_auth(), features)
        };
        let payer_claim = match tx.payer {
            Some(payer) if !tx.is_open_payer() => {
                Self::declared_named_claim(payer, signed.payer_auth(), features)
            }
            _ => None,
        };
        sender_claim.into_iter().chain(payer_claim)
    }

    /// The claim a named `account`'s well-formed `auth` declares.
    fn declared_named_claim(
        account: Address,
        auth: &[u8],
        features: TxAuthFeatures,
    ) -> Option<AccountConfigClaim> {
        if let Some(config_auth) = TxBaseConfigAuth::parse(auth) {
            return Some(Self::owners_claim(account, &config_auth));
        }
        if let Some(recovery) = TxBaseRecoveryAuth::parse(auth) {
            return Some(Self::recovery_claim(account, &recovery));
        }
        if auth.starts_with(TxBaseConstants::K1_AUTHENTICATOR.as_slice()) {
            return Self::k1_claim(account, features);
        }
        None
    }

    fn owners_claim(account: Address, auth: &TxBaseConfigAuth<'_>) -> AccountConfigClaim {
        AccountConfigClaim {
            account,
            config_hash: auth.config.hash(),
            kind: AccountClaimKind::Owners { version: auth.config.version },
        }
    }

    fn recovery_claim(account: Address, auth: &TxBaseRecoveryAuth<'_>) -> AccountConfigClaim {
        AccountConfigClaim {
            account,
            config_hash: auth.new_config.hash(),
            kind: AccountClaimKind::Recovery,
        }
    }

    /// The claim of an account authenticated by its own secp256k1 key: none
    /// before `PqAccountRecovery`, when no key can be retired.
    const fn k1_claim(account: Address, features: TxAuthFeatures) -> Option<AccountConfigClaim> {
        if features.account_recovery {
            Some(AccountConfigClaim::secp256k1_key(account))
        } else {
            None
        }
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
    /// length, or an error of [`Self::check_sender`] or of a named payer's blob
    /// (a recovery blob is [`TxAuthError::UnsupportedAuthenticator`] there).
    /// Once `secp256k1_disabled`, an open payer is
    /// [`TxAuthError::Secp256k1Disabled`].
    pub fn check(signed: &TxBaseSigned, features: TxAuthFeatures) -> Result<(), TxAuthError> {
        Self::check_sender(signed, features)?;
        let tx = signed.tx();
        let auth = signed.payer_auth();
        match tx.payer {
            None if !auth.is_empty() => Err(TxAuthError::UnexpectedPayerAuth),
            None => Ok(()),
            Some(_) if tx.is_open_payer() && features.secp256k1_disabled => {
                Err(TxAuthError::Secp256k1Disabled)
            }
            Some(_) if tx.is_open_payer() => {
                if auth.len() == Self::K1_SIGNATURE_LEN {
                    Ok(())
                } else {
                    Err(TxAuthError::PayerRecovery)
                }
            }
            Some(_) => Self::check_named(auth, features),
        }
    }

    /// Checks the shape of `sender_auth` without verifying any signature: a
    /// 65-byte signature for a bare sender, a well-formed named blob or (once
    /// recovery is accepted) a well-formed [`TxBaseRecoveryAuth`] for a named
    /// one.
    ///
    /// # Errors
    /// Returns [`TxAuthError::Secp256k1Disabled`] for a bare sender once
    /// `secp256k1_disabled`, [`TxAuthError::SenderRecovery`] for a bare
    /// signature of the wrong length, [`TxAuthError::MalformedRecoveryAuth`], or an error of the
    /// named blob (see [`Self::check`]).
    pub fn check_sender(
        signed: &TxBaseSigned,
        features: TxAuthFeatures,
    ) -> Result<(), TxAuthError> {
        let auth = signed.sender_auth();
        if signed.tx().sender.is_none() {
            if features.secp256k1_disabled {
                return Err(TxAuthError::Secp256k1Disabled);
            }
            return if auth.len() == Self::K1_SIGNATURE_LEN {
                Ok(())
            } else {
                Err(TxAuthError::SenderRecovery)
            };
        }
        if !TxBaseRecoveryAuth::is_selected_by(auth) {
            return Self::check_named(auth, features);
        }
        if !features.recovery_accepted() {
            return Err(TxAuthError::UnsupportedAuthenticator);
        }
        if TxBaseRecoveryAuth::parse(auth).is_none() {
            return Err(TxAuthError::MalformedRecoveryAuth);
        }
        Ok(())
    }

    /// Checks a named sender's or payer's `auth`: an exact-length
    /// `K1_AUTHENTICATOR || r || s || v`, or, when `pq_auth`, an exact-length
    /// [`TxBasePqAuth`] or [`TxBaseRegisteredKeyAuth`] or a well-formed
    /// [`TxBaseConfigAuth`]. Once `secp256k1_disabled`, neither the
    /// `secp256k1` blob nor a configuration blob carrying a `secp256k1` owner
    /// signature is accepted.
    fn check_named(auth: &[u8], features: TxAuthFeatures) -> Result<(), TxAuthError> {
        if let Some(signature) = auth.strip_prefix(TxBaseConstants::K1_AUTHENTICATOR.as_slice()) {
            if features.secp256k1_disabled {
                return Err(TxAuthError::Secp256k1Disabled);
            }
            return if signature.len() == Self::K1_SIGNATURE_LEN {
                Ok(())
            } else {
                Err(TxAuthError::SignatureRecovery)
            };
        }
        let pq = TxBasePqAuth::scheme_of(auth).is_some();
        let config = TxBaseConfigAuth::is_selected_by(auth);
        if !features.pq_auth || !(pq || config) {
            return Err(TxAuthError::UnsupportedAuthenticator);
        }
        if pq
            && TxBasePqAuth::parse(auth).is_none()
            && TxBaseRegisteredKeyAuth::parse(auth).is_none()
        {
            return Err(TxAuthError::MalformedPqAuth);
        }
        if config {
            let config_auth =
                TxBaseConfigAuth::parse(auth).ok_or(TxAuthError::MalformedConfigAuth)?;
            if features.secp256k1_disabled
                && config_auth
                    .signatures
                    .iter()
                    .any(|signature| matches!(signature, TxBaseOwnerSignature::K1(_)))
            {
                return Err(TxAuthError::Secp256k1Disabled);
            }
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
        features: TxAuthFeatures,
        keys: &RegisteredKeys,
    ) -> Result<Option<AccountConfigClaim>, TxAuthError> {
        if sender.recovered {
            return Ok(Self::k1_claim(sender.account, features));
        }
        if let Some(recovery) = TxBaseRecoveryAuth::parse(signed.sender_auth()) {
            return Self::authenticate_recovery(sender.account, signed.tx(), &recovery).map(Some);
        }
        Self::authenticate_named(
            sender.account,
            signed.tx().sender_signature_hash(),
            signed.sender_auth(),
            features,
            keys,
        )
    }

    /// Authenticates a named `account` from its `auth` over `hash`, which
    /// [`Self::check_named`] has already accepted. A post-quantum key must
    /// control `account` before its signature is verified, so a mismatched key
    /// costs no verification; a key-omitted blob uses the key registered for
    /// `account` in `keys`. Returns the claim on the account's state.
    fn authenticate_named(
        account: Address,
        hash: B256,
        auth: &[u8],
        features: TxAuthFeatures,
        keys: &RegisteredKeys,
    ) -> Result<Option<AccountConfigClaim>, TxAuthError> {
        // The two forms sign different digests, so neither can be rewritten
        // into the other by someone who does not hold the key.
        let pq = match (TxBasePqAuth::parse(auth), TxBaseRegisteredKeyAuth::parse(auth)) {
            (Some(pq), _) => Some((pq.scheme, pq.public_key, pq.signature, hash)),
            (None, Some(omitted)) => {
                let public_key =
                    keys.key_of(account, omitted.scheme).ok_or(TxAuthError::KeyNotRegistered)?;
                let digest = TxBaseRegisteredKeyAuth::signing_hash(hash);
                Some((omitted.scheme, public_key, omitted.signature, digest))
            }
            (None, None) => None,
        };
        if let Some((scheme, public_key, signature, digest)) = pq {
            if scheme.address(public_key) != account {
                return Err(TxAuthError::SignerMismatch);
            }
            if !scheme.verify(public_key, &digest, signature) {
                return Err(TxAuthError::SignatureRecovery);
            }
            return Ok(None);
        }
        if let Some(config_auth) = TxBaseConfigAuth::parse(auth) {
            return Self::authenticate_config(account, hash, &config_auth).map(Some);
        }
        Self::recover_named_k1(account, hash, auth)?;
        Ok(Self::k1_claim(account, features))
    }

    /// Authenticates a recovery of `account` by `tx`: the proof must verify
    /// for `(account, new_owner, tx.chain_id, hash_id)` under the program
    /// pinned for its proof system, where `new_owner` commits to the new
    /// configuration and to `tx`'s sender signature hash
    /// ([`TxBaseRecoveryAuth::new_owner`]).
    fn authenticate_recovery(
        account: Address,
        tx: &TxBase,
        auth: &TxBaseRecoveryAuth<'_>,
    ) -> Result<AccountConfigClaim, TxAuthError> {
        let claim = Self::recovery_claim(account, auth);
        Self::verify_recovery_proof(&claim, tx, auth)?;
        Ok(claim)
    }

    #[cfg(feature = "pq-recovery")]
    fn verify_recovery_proof(
        claim: &AccountConfigClaim,
        tx: &TxBase,
        auth: &TxBaseRecoveryAuth<'_>,
    ) -> Result<(), TxAuthError> {
        let public = base_common_pq_recovery::RecoveryPublicValues {
            account: claim.account,
            new_owner: TxBaseRecoveryAuth::new_owner(claim.config_hash, tx.sender_signature_hash()),
            chain_id: tx.chain_id,
            hash_id: auth.hash_id,
        };
        base_common_pq_recovery::RecoveryVerifier::verify(&public, auth.proof)
            .map_err(|_| TxAuthError::InvalidRecoveryProof)
    }

    #[cfg(not(feature = "pq-recovery"))]
    const fn verify_recovery_proof(
        _claim: &AccountConfigClaim,
        _tx: &TxBase,
        _auth: &TxBaseRecoveryAuth<'_>,
    ) -> Result<(), TxAuthError> {
        Err(TxAuthError::UnsupportedAuthenticator)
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
        let digest = config.owner_digest(hash, account);

        let threshold = u16::from(config.threshold);
        let mut weight = 0u16;
        let mut smallest_weight = u16::MAX;
        let mut previous = None;
        for signature in &auth.signatures {
            let owner = match signature {
                TxBaseOwnerSignature::Pq(pq) => pq.scheme.address(pq.public_key),
                TxBaseOwnerSignature::K1(signature) => {
                    TxBaseSigned::recover_raw_k1(digest, signature)
                        .map_err(|_| TxAuthError::SignatureRecovery)?
                }
            };
            let owner_weight = u16::from(config.weight_of(owner).ok_or(TxAuthError::NotAnOwner)?);
            match previous {
                Some(previous) if previous == owner => return Err(TxAuthError::DuplicateSigner),
                Some(previous) if previous > owner => {
                    return Err(TxAuthError::SignersNotAscending);
                }
                _ => {}
            }
            previous = Some(owner);
            weight += owner_weight;
            smallest_weight = smallest_weight.min(owner_weight);
        }
        if weight < threshold {
            return Err(TxAuthError::ThresholdNotMet);
        }
        // The signer set must be minimal: without its lightest signer (and so
        // without any one signer) it must fall short of the threshold, or a
        // third party could drop that signature and mint a second valid
        // transaction hash for the same signed body.
        if weight - smallest_weight >= threshold {
            return Err(TxAuthError::SuperfluousSignature);
        }

        for signature in &auth.signatures {
            if let TxBaseOwnerSignature::Pq(pq) = signature
                && !pq.scheme.verify(pq.public_key, &digest, pq.signature)
            {
                return Err(TxAuthError::SignatureRecovery);
            }
        }
        Ok(Self::owners_claim(account, auth))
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
    use base_common_pq::{PqKeyRegistry, PqScheme, PqSigner};
    use k256::ecdsa::SigningKey as K256SigningKey;

    use super::*;
    use crate::test_utils::{K1, addr, auth_blob, key, sig, tx_with};

    /// Resolves the sender of `signed` and authorizes it with
    /// `PqTransactionAuth` active.
    fn authorize(signed: &TxBaseSigned) -> Result<AuthorizedTransaction, TxAuthError> {
        authorize_at(signed, PQ)
    }

    /// `PqTransactionAuth` active, `PqAccountRecovery` not.
    const PQ: TxAuthFeatures =
        TxAuthFeatures { pq_auth: true, account_recovery: false, secp256k1_disabled: false };
    /// Neither feature active.
    const NONE: TxAuthFeatures =
        TxAuthFeatures { pq_auth: false, account_recovery: false, secp256k1_disabled: false };

    /// Resolves the sender of `signed` and authorizes it under `features`.
    fn authorize_at(
        signed: &TxBaseSigned,
        features: TxAuthFeatures,
    ) -> Result<AuthorizedTransaction, TxAuthError> {
        let sender = ResolvedSender::resolve(signed)?;
        TransactionAuthorizer::authorize(signed, sender, features)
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
            assert_eq!(TransactionAuthorizer::check(&short, PQ), Err(TxAuthError::MalformedPqAuth));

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
                    TransactionAuthorizer::check(&signed, NONE),
                    Err(TxAuthError::UnsupportedAuthenticator)
                );
                assert_eq!(authorize_at(&signed, NONE), Err(TxAuthError::UnsupportedAuthenticator));
            }
        }

        let k1_sender = addr(&sender_key);
        let k1 = named_sender_tx(k1_sender, |hash| auth_blob(K1, &sig(&sender_key, hash)));
        assert_eq!(authorize_at(&k1, NONE).unwrap().sender, k1_sender);
    }

    /// `FALCON512_AUTHENTICATOR || signature` for `signer` over `hash`: the
    /// key-omitted form.
    fn key_omitted_auth(signer: &PqSigner, hash: B256) -> Bytes {
        let digest = TxBaseRegisteredKeyAuth::signing_hash(hash);
        Bytes::from([signer.scheme().authenticator().as_slice(), &signer.sign(&digest)].concat())
    }

    /// The registered keys of `signed` in a state where each account of
    /// `entries` has the entry of the paired key.
    fn registered_keys(signed: &TxBaseSigned, entries: &[(Address, &PqSigner)]) -> RegisteredKeys {
        RegisteredKeys::load(signed, |entry_address| {
            Ok::<_, ()>(
                entries
                    .iter()
                    .find(|(account, _)| PqKeyRegistry::entry_address(*account) == entry_address)
                    .map(|(_, signer)| {
                        Bytes::from(PqKeyRegistry::entry_code(signer.scheme(), signer.public_key()))
                    })
                    .unwrap_or_default(),
            )
        })
        .unwrap()
    }

    fn authorize_with_keys(
        signed: &TxBaseSigned,
        features: TxAuthFeatures,
        keys: &RegisteredKeys,
    ) -> Result<AuthorizedTransaction, TxAuthError> {
        let payer = ResolvedSender::resolve(signed)?.resolve_payer(signed)?;
        TransactionAuthorizer::authorize_with_payer(signed, payer, features, keys)
    }

    /// The spec's key-omitted examples, as sender and as payer: a 686-byte
    /// Falcon-512 blob is accepted once the account's key is registered and is
    /// `KeyNotRegistered` without an entry; a flipped signature bit is a
    /// `SignatureRecovery`; an entry holding another account's key is a
    /// `SignerMismatch`.
    #[test]
    fn key_omitted_falcon_authentication_examples() {
        let signer = pq_signer(PqScheme::Falcon512);
        let other = PqSigner::from_seed(PqScheme::Falcon512, [0x5b; 32]);
        let account = signer.address();
        let sender_key = key(0x6b);

        let sender = named_sender_tx(account, |hash| key_omitted_auth(&signer, hash));
        let payer = named_payer_tx(&sender_key, account, |hash| key_omitted_auth(&signer, hash));
        assert_eq!(sender.sender_auth().len(), 686);
        assert_eq!(payer.payer_auth().len(), 686);
        for signed in [&sender, &payer] {
            assert_eq!(RegisteredKeys::accounts(signed).collect::<Vec<_>>(), [account]);
            let keys = registered_keys(signed, &[(account, &signer)]);
            let authorized = authorize_with_keys(signed, PQ, &keys).unwrap();
            assert_eq!(authorized.payer, account);
            assert_eq!(keys.require_all(), Ok(()));

            let unregistered = registered_keys(signed, &[]);
            assert_eq!(
                authorize_with_keys(signed, PQ, &unregistered),
                Err(TxAuthError::KeyNotRegistered)
            );
            assert_eq!(unregistered.require_all(), Err(TxAuthError::KeyNotRegistered));
            assert_eq!(authorize(signed), Err(TxAuthError::KeyNotRegistered), "no state");

            let mismatched = registered_keys(signed, &[(account, &other)]);
            assert_eq!(mismatched.require_all(), Err(TxAuthError::SignerMismatch));
            assert_eq!(
                authorize_with_keys(signed, PQ, &mismatched),
                Err(TxAuthError::SignerMismatch)
            );
        }

        let flipped = TxBaseSigned::new(
            sender.tx().clone(),
            flip_signature_bit(sender.sender_auth()),
            Bytes::new(),
        );
        let keys = registered_keys(&flipped, &[(account, &signer)]);
        assert_eq!(authorize_with_keys(&flipped, PQ, &keys), Err(TxAuthError::SignatureRecovery));
        let flipped_payer =
            named_payer_tx(&sender_key, account, |_| flip_signature_bit(payer.payer_auth()));
        let keys = registered_keys(&flipped_payer, &[(account, &signer)]);
        assert_eq!(
            authorize_with_keys(&flipped_payer, PQ, &keys),
            Err(TxAuthError::SignatureRecovery)
        );
    }

    /// Before `PqTransactionAuth` a key-omitted blob is unsupported, like any
    /// post-quantum blob, even with its key registered.
    /// A third party cannot convert one Falcon-512 form into the other: adding
    /// the registered key to a key-omitted blob, or stripping the key from a
    /// full-form one, leaves a signature made over the other form's digest.
    /// Either rewrite would change the transaction hash and what the account
    /// is charged.
    #[test]
    fn falcon_forms_are_not_interchangeable() {
        let signer = pq_signer(PqScheme::Falcon512);
        let account = signer.address();
        let sender_key = key(0x6b);
        let with_key = |omitted: &[u8]| {
            Bytes::from([&omitted[..20], signer.public_key(), &omitted[20..]].concat())
        };
        let without_key = |full: &[u8]| Bytes::from([&full[..20], &full[20 + 897..]].concat());

        let omitted = named_sender_tx(account, |hash| key_omitted_auth(&signer, hash));
        let full = named_sender_tx(account, |hash| pq_auth(&signer, hash));
        let omitted_payer =
            named_payer_tx(&sender_key, account, |hash| key_omitted_auth(&signer, hash));
        let full_payer = named_payer_tx(&sender_key, account, |hash| pq_auth(&signer, hash));
        let rewritten = [
            TxBaseSigned::new(omitted.tx().clone(), with_key(omitted.sender_auth()), Bytes::new()),
            TxBaseSigned::new(full.tx().clone(), without_key(full.sender_auth()), Bytes::new()),
            TxBaseSigned::new(
                omitted_payer.tx().clone(),
                omitted_payer.sender_auth().clone(),
                with_key(omitted_payer.payer_auth()),
            ),
            TxBaseSigned::new(
                full_payer.tx().clone(),
                full_payer.sender_auth().clone(),
                without_key(full_payer.payer_auth()),
            ),
        ];
        for signed in [&omitted, &full, &omitted_payer, &full_payer] {
            let keys = registered_keys(signed, &[(account, &signer)]);
            authorize_with_keys(signed, PQ, &keys).expect("the form its signer chose is valid");
        }
        for signed in &rewritten {
            let keys = registered_keys(signed, &[(account, &signer)]);
            assert_eq!(authorize_with_keys(signed, PQ, &keys), Err(TxAuthError::SignatureRecovery));
        }
    }

    #[test]
    fn key_omitted_authentication_is_unsupported_before_activation() {
        let signer = pq_signer(PqScheme::Falcon512);
        let sender = named_sender_tx(signer.address(), |hash| key_omitted_auth(&signer, hash));
        let keys = registered_keys(&sender, &[(signer.address(), &signer)]);
        assert_eq!(
            TransactionAuthorizer::check(&sender, NONE),
            Err(TxAuthError::UnsupportedAuthenticator)
        );
        assert_eq!(
            authorize_with_keys(&sender, NONE, &keys),
            Err(TxAuthError::UnsupportedAuthenticator)
        );
    }

    /// An owner's Falcon-512 signature inside a configurable-account blob
    /// must carry its key: the key-omitted form there is malformed, whatever
    /// the registry holds.
    #[test]
    fn key_omitted_owner_signature_is_malformed() {
        let signer = pq_signer(PqScheme::Falcon512);
        let config = TxBaseAccountConfig {
            salt: B256::ZERO,
            version: 0,
            threshold: 1,
            owners: vec![TxBaseAccountOwner { owner: signer.address(), weight: 1 }],
        };
        let account = config.account();
        let sender = named_sender_tx(account, |hash| {
            let digest = config.owner_digest(hash, account);
            let owner_signature = key_omitted_auth(&signer, digest);
            Bytes::from(TxBaseConfigAuth::encode(&config, &[&owner_signature]))
        });
        assert_eq!(
            TransactionAuthorizer::check(&sender, PQ),
            Err(TxAuthError::MalformedConfigAuth)
        );
        assert_eq!(RegisteredKeys::accounts(&sender).count(), 0);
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
            TransactionAuthorizer::check(&unsupported_sender, PQ),
            Err(TxAuthError::UnsupportedAuthenticator)
        );
        assert_eq!(authorize(&unsupported_sender), Err(TxAuthError::UnsupportedAuthenticator));

        let unsupported_payer = TxBaseSigned::new(
            tx_with(None, Some(payer), Vec::new()),
            Bytes::from(sig(&sender_key, B256::ZERO)),
            auth_blob(unsupported_authenticator, &[0; 64]),
        );
        assert_eq!(
            TransactionAuthorizer::check(&unsupported_payer, PQ),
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
            TransactionAuthorizer::check(&padded, PQ),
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
            let expected = AccountConfigClaim {
                account,
                config_hash,
                kind: AccountClaimKind::Owners { version: 0 },
            };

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
        assert_eq!(
            authorize(&signed).unwrap().sender_config.unwrap().kind,
            AccountClaimKind::Owners { version: 1 }
        );
    }

    /// The signer set must be minimal. With weights `[1, 2]` (the light owner
    /// first in address order) and threshold 2, both signatures together are
    /// superfluous, since the heavy one alone meets the threshold; otherwise a
    /// third party could strip the light signature and mint a second valid
    /// transaction hash.
    #[test]
    fn a_signature_that_can_be_stripped_is_superfluous() {
        let mut owners = [Owner::K1(key(0x75)), Owner::K1(key(0x76))];
        owners.sort_by_key(Owner::address);
        let [light, heavy] = &owners;
        let config = TxBaseAccountConfig {
            salt: SALT,
            version: 0,
            threshold: 2,
            owners: vec![
                TxBaseAccountOwner { owner: light.address(), weight: 1 },
                TxBaseAccountOwner { owner: heavy.address(), weight: 2 },
            ],
        };
        let account = config.account();
        let digest = |hash| spec_owner_digest(hash, account, 0);
        let both = config_sender_tx(account, &config, |hash| {
            vec![light.sign(digest(hash)), heavy.sign(digest(hash))]
        });
        assert_eq!(authorize(&both), Err(TxAuthError::SuperfluousSignature));
        let heavy_alone = config_sender_tx(account, &config, |hash| vec![heavy.sign(digest(hash))]);
        assert_eq!(authorize(&heavy_alone).unwrap().sender, account);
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
            TransactionAuthorizer::check(&trailing, PQ),
            Err(TxAuthError::MalformedConfigAuth)
        );

        let wrong_account = named_sender_tx(account, |_| {
            config_blob(&TxBaseAccountConfig { version: 0, ..base.clone() }, &dummy)
        });
        let sender = ResolvedSender::resolve(&wrong_account).unwrap();
        let claims: Vec<_> =
            TransactionAuthorizer::declared_claims(&wrong_account, sender.account(), PQ).collect();
        assert_eq!(
            claims.iter().map(|claim| claim.check(B256::ZERO)).collect::<Vec<_>>(),
            [Err(TxAuthError::ConfigAccountMismatch)],
            "a version-0 configuration that does not derive a new account fails its state check \
             before any signature work"
        );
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
            TransactionAuthorizer::check(&signed, NONE),
            Err(TxAuthError::UnsupportedAuthenticator)
        );
        assert_eq!(authorize_at(&signed, NONE), Err(TxAuthError::UnsupportedAuthenticator));
    }

    /// The shape check rejects every wrong-length blob before any signature
    /// work: an open payer's signature and a named k1 blob of the wrong length.
    #[test]
    fn check_rejects_wrong_length_k1_blobs() {
        let sender_key = key(0x75);
        let open_tx = tx_with(None, Some(TxBaseConstants::OPEN_PAYER), Vec::new());
        let sender_auth = Bytes::from(sig(&sender_key, open_tx.sender_signature_hash()));
        let short_open = TxBaseSigned::new(open_tx, sender_auth, Bytes::from(vec![0x1b; 64]));
        assert_eq!(TransactionAuthorizer::check(&short_open, PQ), Err(TxAuthError::PayerRecovery));

        let named = TxBaseSigned::new(
            tx_with(Some(addr(&sender_key)), None, Vec::new()),
            auth_blob(K1, &[0x1b; 66]),
            Bytes::new(),
        );
        assert_eq!(TransactionAuthorizer::check(&named, PQ), Err(TxAuthError::SignatureRecovery));

        let tx = tx_with(None, Some(addr(&key(0x76))), Vec::new());
        let sender_auth = Bytes::from(sig(&sender_key, tx.sender_signature_hash()));
        let named_payer = TxBaseSigned::new(tx, sender_auth, auth_blob(K1, &[0x1b; 64]));
        assert_eq!(
            TransactionAuthorizer::check(&named_payer, PQ),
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
        assert_eq!(TransactionAuthorizer::authorize_sender(&signed, sender, PQ), Ok(None));
        assert_eq!(
            TransactionAuthorizer::authorize_sender(&signed, sender, NONE),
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
            TransactionAuthorizer::authorize(&second, sender, PQ),
            Err(TxAuthError::ResolvedSenderMismatch)
        );
    }

    /// `PqTransactionAuth` and `PqAccountRecovery` active.
    const RECOVERY: TxAuthFeatures =
        TxAuthFeatures { pq_auth: true, account_recovery: true, secp256k1_disabled: false };

    /// Every authenticator active and the `secp256k1` tripwire tripped.
    const SECP256K1_DISABLED: TxAuthFeatures =
        TxAuthFeatures { secp256k1_disabled: true, ..RECOVERY };

    /// Once the tripwire is tripped, a bare `secp256k1` sender, a named
    /// `secp256k1` sender, an open payer and a named `secp256k1` payer are
    /// rejected by the shape check, so no signature is recovered: the
    /// signatures here are not even recoverable.
    #[test]
    fn the_tripwire_rejects_secp256k1_signers_before_recovery() {
        let unrecoverable = Bytes::from(vec![0u8; 65]);
        let pq = pq_signer(PqScheme::Falcon512);
        let pq_sender = |payer| {
            let tx = tx_with(Some(pq.address()), Some(payer), Vec::new());
            let sender_auth = pq_auth(&pq, tx.sender_signature_hash());
            (tx, sender_auth)
        };
        let bare =
            TxBaseSigned::new(tx_with(None, None, Vec::new()), unrecoverable.clone(), Bytes::new());
        let named = TxBaseSigned::new(
            tx_with(Some(Address::repeat_byte(0x11)), None, Vec::new()),
            auth_blob(K1, &unrecoverable),
            Bytes::new(),
        );
        let (tx, sender_auth) = pq_sender(TxBaseConstants::OPEN_PAYER);
        let open_payer = TxBaseSigned::new(tx, sender_auth, unrecoverable.clone());
        let (tx, sender_auth) = pq_sender(Address::repeat_byte(0x22));
        let named_payer = TxBaseSigned::new(tx, sender_auth, auth_blob(K1, &unrecoverable));

        for signed in [&bare, &named, &open_payer, &named_payer] {
            assert_eq!(
                TransactionAuthorizer::check(signed, SECP256K1_DISABLED),
                Err(TxAuthError::Secp256k1Disabled)
            );
        }
        assert_eq!(
            TransactionAuthorizer::check_sender(&bare, SECP256K1_DISABLED),
            Err(TxAuthError::Secp256k1Disabled)
        );
        assert_eq!(
            TransactionAuthorizer::authorize_sender(
                &named,
                ResolvedSender::resolve(&named).unwrap(),
                SECP256K1_DISABLED,
            ),
            Err(TxAuthError::Secp256k1Disabled)
        );
    }

    /// Once the tripwire is tripped a post-quantum sender still authorizes,
    /// and so does a configurable account whose supplied signatures are all
    /// post-quantum, even with a dormant `secp256k1` owner; any supplied
    /// `secp256k1` owner signature is rejected, as sender and as payer.
    #[test]
    fn the_tripwire_leaves_post_quantum_owners_usable() {
        let pq = pq_signer(PqScheme::Falcon512);
        let signed = named_sender_tx(pq.address(), |hash| pq_auth(&pq, hash));
        assert_eq!(authorize_at(&signed, SECP256K1_DISABLED).unwrap().sender, pq.address());

        let dormant = Owner::K1(key(0x73));
        let first = Owner::Pq(PqSigner::from_seed(PqScheme::Falcon512, [0x74; 32]));
        let second = Owner::Pq(PqSigner::from_seed(PqScheme::Falcon512, [0x75; 32]));
        let two_of_three = config(&[&dormant, &first, &second], 2, 0);
        let account = two_of_three.account();
        let digest = |hash| spec_owner_digest(hash, account, 0);
        let pq_only = config_sender_tx(account, &two_of_three, |hash| {
            sign_ascending(&[&first, &second], digest(hash))
        });
        assert_eq!(authorize_at(&pq_only, SECP256K1_DISABLED).unwrap().sender, account);
        let with_k1 = config_sender_tx(account, &two_of_three, |hash| {
            sign_ascending(&[&dormant, &first], digest(hash))
        });
        assert_eq!(authorize_at(&with_k1, SECP256K1_DISABLED), Err(TxAuthError::Secp256k1Disabled));

        let (k1, pq_owner) = two_owners(PqScheme::Falcon512);
        let two_of_two = config(&[&k1, &pq_owner], 2, 0);
        let account = two_of_two.account();
        let sponsor = pq_signer(PqScheme::Falcon512);
        let tx = tx_with(Some(sponsor.address()), Some(account), Vec::new());
        let payer_auth = config_blob(
            &two_of_two,
            &sign_ascending(
                &[&k1, &pq_owner],
                spec_owner_digest(tx.payer_signature_hash(sponsor.address()), account, 0),
            ),
        );
        let sender_auth = pq_auth(&sponsor, tx.sender_signature_hash());
        let paid = TxBaseSigned::new(tx, sender_auth, payer_auth);
        assert_eq!(authorize_at(&paid, SECP256K1_DISABLED), Err(TxAuthError::Secp256k1Disabled));
        assert_eq!(authorize_at(&paid, RECOVERY).unwrap().payer, account);
    }

    /// An open payer resolved ahead of authorization is the authorized payer,
    /// and a payer resolved from another transaction is refused.
    #[test]
    fn authorization_uses_a_payer_resolved_from_the_same_transaction() {
        let sender_key = key(0x62);
        let payer_key = key(0x63);
        let sender = addr(&sender_key);
        let open_payer = |nonce| {
            let tx = TxBase {
                nonce_sequence: nonce,
                ..tx_with(Some(sender), Some(TxBaseConstants::OPEN_PAYER), Vec::new())
            };
            let sender_auth = auth_blob(K1, &sig(&sender_key, tx.sender_signature_hash()));
            let payer_auth = Bytes::from(sig(&payer_key, tx.payer_signature_hash(sender)));
            TxBaseSigned::new(tx, sender_auth, payer_auth)
        };
        let (first, second) = (open_payer(0), open_payer(1));
        let payer = ResolvedSender::resolve(&first).unwrap().resolve_payer(&first).unwrap();
        assert_eq!(payer.account(), addr(&payer_key));
        let authorized = TransactionAuthorizer::authorize_with_payer(
            &first,
            payer,
            RECOVERY,
            &RegisteredKeys::default(),
        );
        assert_eq!(authorized.unwrap().payer, addr(&payer_key));
        assert_eq!(
            TransactionAuthorizer::authorize_with_payer(
                &second,
                payer,
                RECOVERY,
                &RegisteredKeys::default()
            ),
            Err(TxAuthError::ResolvedSenderMismatch)
        );
    }

    /// With `PqAccountRecovery` active, every account authenticated by its own
    /// secp256k1 key carries a claim that its key is not retired: a bare
    /// sender, a named k1 sender, an open payer and a named k1 payer. Before,
    /// none does.
    #[test]
    fn secp256k1_signers_claim_their_key_once_recovery_is_active() {
        let sender_key = key(0x60);
        let payer_key = key(0x61);
        let sender = addr(&sender_key);
        let payer = addr(&payer_key);
        let k1 = |account| AccountConfigClaim::secp256k1_key(account);

        let tx = tx_with(None, Some(payer), Vec::new());
        let sender_auth = Bytes::from(sig(&sender_key, tx.sender_signature_hash()));
        let payer_auth = auth_blob(K1, &sig(&payer_key, tx.payer_signature_hash(sender)));
        let named_payer = TxBaseSigned::new(tx, sender_auth, payer_auth);
        let resolved = ResolvedSender::resolve(&named_payer).unwrap();
        let declared: Vec<_> =
            TransactionAuthorizer::declared_claims(&named_payer, resolved.account(), RECOVERY)
                .collect();
        assert_eq!(declared, [k1(sender), k1(payer)]);
        let authorized = authorize_at(&named_payer, RECOVERY).unwrap();
        assert_eq!(
            authorized.account_configs().copied().collect::<Vec<_>>(),
            [k1(sender), k1(payer)]
        );
        assert_eq!(authorize_at(&named_payer, PQ).unwrap().account_configs().count(), 0);

        let tx = tx_with(Some(sender), Some(TxBaseConstants::OPEN_PAYER), Vec::new());
        let sender_auth = auth_blob(K1, &sig(&sender_key, tx.sender_signature_hash()));
        let payer_auth = Bytes::from(sig(&payer_key, tx.payer_signature_hash(sender)));
        let open_payer = TxBaseSigned::new(tx, sender_auth, payer_auth);
        let resolved = ResolvedSender::resolve(&open_payer).unwrap();
        let declared: Vec<_> =
            TransactionAuthorizer::declared_claims(&open_payer, resolved.account(), RECOVERY)
                .collect();
        assert_eq!(declared, [k1(sender)], "an open payer is known only after recovery");
        let authorized = authorize_at(&open_payer, RECOVERY).unwrap();
        assert_eq!(
            authorized.account_configs().copied().collect::<Vec<_>>(),
            [k1(sender), k1(payer)]
        );
    }

    /// A chain that schedules `PqAccountRecovery` is refused exactly when this
    /// build has no recovery verifier; a chain that does not is always
    /// accepted.
    #[test]
    fn a_chain_scheduling_recovery_needs_the_verifier() {
        assert_eq!(TxAuthFeatures::require_recovery_verifier(false), Ok(()));
        let expected =
            if cfg!(feature = "pq-recovery") { Ok(()) } else { Err(RecoveryVerifierMissing) };
        assert_eq!(TxAuthFeatures::require_recovery_verifier(true), expected);
    }

    /// Without the `pq-recovery` cargo feature a recovery is unsupported even
    /// once `PqAccountRecovery` is active.
    #[cfg(not(feature = "pq-recovery"))]
    #[test]
    fn recovery_is_unsupported_without_the_verifier() {
        let (k1, pq) = two_owners(PqScheme::Falcon512);
        let blob = TxBaseRecoveryAuth::encode(1, &config(&[&k1, &pq], 2, 0), &[1, 2, 3]);
        let signed = named_sender_tx(Address::repeat_byte(0x42), |_| Bytes::from(blob));
        assert_eq!(authorize_at(&signed, RECOVERY), Err(TxAuthError::UnsupportedAuthenticator));
    }

    /// Seed-ownership recovery against the real proof of
    /// `base_common_pq_recovery::test_utils::RecoveryFixture`.
    #[cfg(feature = "pq-recovery")]
    mod recovery {
        use alloy_primitives::U256;
        use base_common_pq_recovery::test_utils::RecoveryFixture;

        use super::*;

        /// The fixture's new configuration: 2-of-2 secp256k1 + Falcon-512.
        fn fixture_config() -> TxBaseAccountConfig {
            let k1 = Owner::K1(key(RecoveryFixture::K1_OWNER_KEY_BYTE));
            let falcon = Owner::Pq(PqSigner::from_seed(
                PqScheme::Falcon512,
                [RecoveryFixture::FALCON_OWNER_SEED_BYTE; 32],
            ));
            TxBaseAccountConfig { salt: RecoveryFixture::SALT, ..config(&[&k1, &falcon], 2, 0) }
        }

        /// A recovery with body `tx`.
        fn recovery_tx(
            tx: TxBase,
            hash_id: u8,
            config: &TxBaseAccountConfig,
            proof: &[u8],
        ) -> TxBaseSigned {
            let auth = TxBaseRecoveryAuth::encode(hash_id, config, proof);
            TxBaseSigned::new(tx, Bytes::from(auth), Bytes::new())
        }

        /// The fixture recovery with its body changed by `change`.
        fn changed_fixture_tx(change: impl FnOnce(&mut TxBase)) -> TxBaseSigned {
            let mut tx = RecoveryFixture::tx();
            change(&mut tx);
            recovery_tx(tx, RecoveryFixture::HASH_ID, &fixture_config(), RecoveryFixture::PROOF)
        }

        fn fixture_tx() -> TxBaseSigned {
            changed_fixture_tx(|_| {})
        }

        fn recovery_claim() -> AccountConfigClaim {
            AccountConfigClaim {
                account: RecoveryFixture::ACCOUNT,
                config_hash: RecoveryFixture::CONFIG_HASH,
                kind: AccountClaimKind::Recovery,
            }
        }

        /// A valid proof for `(sender, new_owner, chain_id, hash_id)`
        /// authorizes the sender, with a recovery claim declared before
        /// verification.
        #[test]
        fn a_valid_recovery_is_accepted_even_once_the_tripwire_is_tripped() {
            let authorized = authorize_at(&fixture_tx(), SECP256K1_DISABLED).unwrap();
            assert_eq!(authorized.sender_config, Some(recovery_claim()));
        }

        #[test]
        fn a_valid_recovery_is_accepted() {
            assert_eq!(fixture_config().hash(), RecoveryFixture::CONFIG_HASH);
            let signed = fixture_tx();
            let resolved = ResolvedSender::resolve(&signed).unwrap();
            let declared: Vec<_> =
                TransactionAuthorizer::declared_claims(&signed, resolved.account(), RECOVERY)
                    .collect();
            assert_eq!(declared, [recovery_claim()]);
            let authorized = authorize_at(&signed, RECOVERY).unwrap();
            assert_eq!(
                (authorized.sender, authorized.payer),
                (RecoveryFixture::ACCOUNT, RecoveryFixture::ACCOUNT)
            );
            assert_eq!(authorized.sender_config, Some(recovery_claim()));
        }

        /// Any public value other than the one the proof committed to rejects
        /// it: the sender, the chain id, the `hash_id` and the configuration.
        #[test]
        fn a_recovery_for_other_public_values_is_rejected() {
            let config = fixture_config();
            let other_config =
                TxBaseAccountConfig { salt: B256::repeat_byte(0x5f), ..config.clone() };
            let proof = RecoveryFixture::PROOF;
            let tx = RecoveryFixture::tx;
            let cases = [
                (
                    "sender",
                    recovery_tx(
                        TxBase { sender: Some(Address::repeat_byte(0x42)), ..tx() },
                        1,
                        &config,
                        proof,
                    ),
                ),
                (
                    "chain id",
                    recovery_tx(TxBase { chain_id: tx().chain_id + 1, ..tx() }, 1, &config, proof),
                ),
                ("hash_id", recovery_tx(tx(), 2, &config, proof)),
                ("new_config", recovery_tx(tx(), 1, &other_config, proof)),
            ];
            for (case, signed) in cases {
                assert_eq!(
                    authorize_at(&signed, RECOVERY),
                    Err(TxAuthError::InvalidRecoveryProof),
                    "{case}"
                );
            }
        }

        /// The proof authorizes one transaction body: the same proof in a
        /// transaction with other calls, nonce, fees, gas limit, payer,
        /// account changes or metadata is rejected.
        #[test]
        fn a_recovery_proof_does_not_authorize_another_body() {
            type Change = fn(&mut TxBase);
            let cases: [(&str, Change); 8] = [
                ("calls", |tx| tx.calls[0][0].value += U256::from(1)),
                ("nonce", |tx| tx.nonce_sequence += 1),
                ("priority fee", |tx| tx.max_priority_fee_per_gas += 1),
                ("max fee", |tx| tx.max_fee_per_gas += 1),
                ("gas limit", |tx| tx.gas_limit += 1),
                ("payer", |tx| tx.payer = Some(TxBaseConstants::OPEN_PAYER)),
                ("account changes", |tx| {
                    tx.account_changes = vec![AccountChange::Delegation(Delegation {
                        target: Address::repeat_byte(0x44),
                    })];
                }),
                ("metadata", |tx| tx.metadata = Bytes::from_static(&[1])),
            ];
            for (case, change) in cases {
                let mut signed = changed_fixture_tx(change);
                if signed.tx().is_open_payer() {
                    let tx = signed.tx().clone();
                    let payer_sig =
                        sig(&key(0x63), tx.payer_signature_hash(RecoveryFixture::ACCOUNT));
                    signed =
                        TxBaseSigned::new(tx, signed.sender_auth().clone(), Bytes::from(payer_sig));
                }
                assert_eq!(
                    authorize_at(&signed, RECOVERY),
                    Err(TxAuthError::InvalidRecoveryProof),
                    "{case}"
                );
            }
        }

        /// The payer is authenticated before the proof is verified: a
        /// recovery naming a payer that did not sign is rejected for the
        /// payer, not the proof.
        #[test]
        fn a_recoverys_payer_is_authenticated_before_its_proof() {
            let payer = key(0x64);
            let signed = changed_fixture_tx(|tx| tx.payer = Some(addr(&payer)));
            let wrong_signer =
                sig(&key(0x65), signed.tx().payer_signature_hash(RecoveryFixture::ACCOUNT));
            let k1_auth = Bytes::from([K1.as_slice(), &wrong_signer].concat());
            let signed =
                TxBaseSigned::new(signed.tx().clone(), signed.sender_auth().clone(), k1_auth);
            assert_eq!(authorize_at(&signed, RECOVERY), Err(TxAuthError::SignerMismatch));
        }

        #[test]
        fn a_corrupted_truncated_or_unknown_proof_is_rejected() {
            let config = fixture_config();
            let proof = RecoveryFixture::PROOF;
            let mut flipped = proof.to_vec();
            let middle = flipped.len() / 2;
            flipped[middle] ^= 1;
            let mut unknown_system = proof.to_vec();
            unknown_system[0] = 2;
            for (case, proof) in [
                ("flipped bit", flipped.as_slice()),
                ("truncated", &proof[..proof.len() - 1]),
                ("unknown system", unknown_system.as_slice()),
            ] {
                let signed = recovery_tx(RecoveryFixture::tx(), 1, &config, proof);
                assert_eq!(
                    authorize_at(&signed, RECOVERY),
                    Err(TxAuthError::InvalidRecoveryProof),
                    "{case}"
                );
            }
        }

        #[test]
        fn a_malformed_new_config_is_rejected_before_verification() {
            let malformed = TxBaseAccountConfig { threshold: 3, ..fixture_config() };
            let signed = recovery_tx(RecoveryFixture::tx(), 1, &malformed, RecoveryFixture::PROOF);
            assert_eq!(
                TransactionAuthorizer::check(&signed, RECOVERY),
                Err(TxAuthError::MalformedRecoveryAuth)
            );
            assert_eq!(authorize_at(&signed, RECOVERY), Err(TxAuthError::MalformedRecoveryAuth));
        }

        /// A recovery authenticates a sender only: as a named payer's auth it
        /// is unsupported.
        #[test]
        fn a_recovery_is_not_a_payer_auth() {
            let sender_key = key(0x62);
            let blob = Bytes::from(fixture_tx().sender_auth().to_vec());
            let signed = named_payer_tx(&sender_key, RecoveryFixture::ACCOUNT, |_| blob);
            assert_eq!(authorize_at(&signed, RECOVERY), Err(TxAuthError::UnsupportedAuthenticator));
        }

        #[test]
        fn a_recovery_is_unsupported_before_activation() {
            let signed = fixture_tx();
            assert_eq!(authorize_at(&signed, PQ), Err(TxAuthError::UnsupportedAuthenticator));
            assert_eq!(authorize_at(&signed, NONE), Err(TxAuthError::UnsupportedAuthenticator));
        }

        /// After recovery the new owners authorize the account, whose address
        /// their configuration does not derive: the claim holds against the
        /// stored hash.
        #[test]
        fn the_new_owners_authorize_the_recovered_account() {
            let config = fixture_config();
            let account = RecoveryFixture::ACCOUNT;
            assert_ne!(config.account(), account);
            let k1 = Owner::K1(key(RecoveryFixture::K1_OWNER_KEY_BYTE));
            let falcon = Owner::Pq(PqSigner::from_seed(
                PqScheme::Falcon512,
                [RecoveryFixture::FALCON_OWNER_SEED_BYTE; 32],
            ));
            let signed = config_sender_tx(account, &config, |hash| {
                sign_ascending(&[&k1, &falcon], spec_owner_digest(hash, account, 0))
            });
            let claim = authorize_at(&signed, RECOVERY).unwrap().sender_config.unwrap();
            assert_eq!(claim.check(RecoveryFixture::CONFIG_HASH), Ok(false));
            assert_eq!(claim.check(B256::ZERO), Err(TxAuthError::ConfigAccountMismatch));
        }
    }
}
