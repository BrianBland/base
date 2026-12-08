//! Errors returned by transaction authorization.

/// Reason a transaction's sender or payer could not be authorized.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TxAuthError {
    /// The EOA-path sender signature was malformed or did not recover (wrong
    /// length, or a non-canonical upper-half `s` rejected by the checked
    /// recovery). Applies only when `tx.sender` is `None`.
    #[error("EOA sender signature could not be recovered")]
    SenderRecovery,

    /// The open-payer `payer_auth` was malformed or did not recover. Applies
    /// only in open payer mode.
    #[error("open payer signature could not be recovered")]
    PayerRecovery,

    /// The [`crate::ResolvedSender`] passed to the authorizer was resolved from
    /// a different transaction.
    #[error("sender was resolved from a different transaction")]
    ResolvedSenderMismatch,

    /// A self-paid transaction (`payer == None`) carries a non-empty
    /// `payer_auth`. The sender's signature does not cover `payer_auth`, so
    /// accepting one would let a relayer change the transaction hash and raise
    /// the sender's L1 data fee.
    #[error("self-paid transaction carries a payer_auth")]
    UnexpectedPayerAuth,

    /// A named sender or payer selects an authenticator other than
    /// [`K1_AUTHENTICATOR`](base_common_consensus::TxBaseConstants::K1_AUTHENTICATOR),
    /// a post-quantum one, the configurable-account one and (for a sender) the
    /// recovery one, or one of the latter before its feature is active, or the
    /// recovery one in a build without the `pq-recovery` cargo feature.
    #[error("unsupported authenticator")]
    UnsupportedAuthenticator,

    /// A named sender or payer's post-quantum auth blob is not exactly
    /// `authenticator || public_key || signature` for its scheme, nor
    /// `authenticator || signature` for a scheme the key registry holds.
    #[error("malformed post-quantum authorization")]
    MalformedPqAuth,

    /// A named sender or payer's auth blob omits its public key, and no key
    /// is registered for the account in the key registry.
    #[error("no public key is registered for the account")]
    KeyNotRegistered,

    /// A named sender or payer's native secp256k1 signature was malformed or
    /// did not recover, or a post-quantum signature (its own or an owner's)
    /// did not verify.
    #[error("signature could not be recovered or verified")]
    SignatureRecovery,

    /// A named sender or payer's signature recovered to, or its post-quantum
    /// public key controls, a different address than the one named.
    #[error("signature does not recover to the named account")]
    SignerMismatch,

    /// A named sender or payer's configurable-account auth blob is malformed:
    /// bad RLP, trailing bytes, a configuration outside the limits, no or more
    /// than eight signatures, or a signature of the wrong length.
    #[error("malformed configurable-account authorization")]
    MalformedConfigAuth,

    /// A version-0 configuration does not derive the named account, which has
    /// no stored configuration hash.
    #[error("configuration does not derive the named account")]
    ConfigAccountMismatch,

    /// A configurable-account signature resolves to an address that is not an
    /// owner, including a secp256k1 signature over the wrong digest.
    #[error("signer is not an owner of the configurable account")]
    NotAnOwner,

    /// Two configurable-account signatures resolve to the same owner.
    #[error("owner signed twice")]
    DuplicateSigner,

    /// Configurable-account signatures are not in ascending owner order.
    #[error("signatures are not in ascending owner order")]
    SignersNotAscending,

    /// The signer set is not minimal: without one of its signers (its lightest)
    /// it still meets the threshold.
    #[error("superfluous signature: the threshold is met without one signer")]
    SuperfluousSignature,

    /// The signers' weights do not reach the threshold.
    #[error("signer weights do not reach the threshold")]
    ThresholdNotMet,

    /// The configuration does not match the configuration hash stored for the
    /// account: a stale configuration, or a first transaction whose
    /// configuration is not version 0.
    #[error("configuration does not match the stored configuration hash")]
    StaleAccountConfig,

    /// A recovery auth blob is malformed: bad RLP, trailing bytes, an unknown
    /// `hash_id`, a configuration outside the limits, or an empty or oversized
    /// proof.
    #[error("malformed recovery authorization")]
    MalformedRecoveryAuth,

    /// A recovery proof names no allowed proof system or does not verify for
    /// the sender, the new configuration, the chain and the `hash_id`.
    #[error("recovery proof does not verify")]
    InvalidRecoveryProof,

    /// A recovery of an account that already has a stored configuration hash.
    #[error("account already has a configuration")]
    AccountAlreadyConfigured,

    /// A recovery of an account that has code, an EIP-7702 delegation
    /// included: code trusting the old key would still act for the account.
    #[error("a recovered account must have no code")]
    RecoveryAccountHasCode,

    /// A secp256k1 signature by an account that has a stored configuration
    /// hash: its secp256k1 key no longer authorizes anything.
    #[error("the account's secp256k1 key is retired")]
    RetiredSecp256k1Key,

    /// A `secp256k1` signature (a bare or named `secp256k1` sender or payer, an
    /// open payer, or a configurable-account owner's) once the chain-wide
    /// `secp256k1` tripwire is tripped.
    #[error("secp256k1 authentication is disabled")]
    Secp256k1Disabled,

    /// More than [`base_common_consensus::TxBaseConstants::MAX_ACCOUNT_CHANGES_PER_TX`]
    /// account changes in a single transaction.
    #[error("at most one delegation entry is allowed")]
    MultipleDelegations,
}
