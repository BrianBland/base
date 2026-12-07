//! Why a recovery proof was rejected.

/// Why a recovery proof was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RecoveryError {
    /// The proof is empty, so it names no proof system.
    #[error("empty recovery proof")]
    EmptyProof,
    /// The proof-system byte names no allowed system.
    #[error("unknown recovery proof system {0}")]
    UnknownProofSystem(u8),
    /// The bytes are not a well-formed proof for the system.
    #[error("malformed recovery proof")]
    Malformed,
    /// The proof uses parameters the system's verifier does not accept.
    #[error("unsupported recovery proof parameters")]
    Parameters,
    /// The proof does not verify for the pinned program and the public values.
    #[error("recovery proof does not verify")]
    Invalid,
}
