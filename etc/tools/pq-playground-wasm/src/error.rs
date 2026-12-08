use crate::PlaygroundScheme;

/// Why a playground request failed.
#[derive(Debug, thiserror::Error)]
pub enum PlaygroundError {
    /// No key was generated under this handle.
    #[error("unknown key {0}")]
    UnknownKey(usize),
    /// The key's scheme cannot be used for this request.
    #[error("a {0:?} key cannot be used here")]
    WrongScheme(PlaygroundScheme),
    /// No scheme has this name.
    #[error("unknown scheme {0:?}; expected one of {names}", names = PlaygroundScheme::ALL.map(PlaygroundScheme::name).join(", "))]
    UnknownScheme(String),
    /// The 32 bytes are not a valid secp256k1 secret scalar.
    #[error("the seed is not a valid secp256k1 secret key")]
    InvalidSecp256k1Seed,
    /// The mnemonic or the derivation failed.
    #[error("invalid mnemonic: {0}")]
    Mnemonic(String),
    /// The owner set, configuration encoding or version is invalid.
    #[error("invalid configurable account configuration")]
    InvalidConfig,
    /// Signers must be distinct owners and produce a proof of 1 to 8 signatures.
    #[error("invalid configurable account signer set")]
    InvalidConfigSigners,
    /// The signers reach the threshold without one of them, so the node would reject the proof
    /// (`SuperfluousSignature`, spec section 4).
    #[error(
        "signer set is not minimal: the threshold is still met without the signer of weight {0}, so the node would reject it as a superfluous signature"
    )]
    NonMinimalSigners(u16),
    /// The request is not valid JSON for any operation.
    #[error("invalid request: {0}")]
    Request(#[from] serde_json::Error),
}
