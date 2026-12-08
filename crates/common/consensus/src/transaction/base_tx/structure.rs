//! Stateless structural rules for a Base transaction.
//!
//! Shared by pool admission and RPC simulation, so a request the pool would
//! reject as malformed is not priced or simulated either.

use super::{
    TxBaseConfigAuth, TxBaseConstants, TxBasePqAuth, TxBaseRecoveryAuth, TxBaseRegisteredKeyAuth,
    TxBaseSigned,
};

/// Why a Base transaction fails the stateless structural rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TxBaseStructuralError {
    /// More call phases than [`TxBaseConstants::MAX_CALL_PHASES_PER_TX`].
    #[error("call phase count exceeds maximum")]
    TooManyCallPhases,
    /// `sender_auth` has the wrong shape for its path, names an unknown
    /// authenticator, or has the wrong length for its authenticator.
    #[error("malformed sender authorization")]
    MalformedSenderAuth,
    /// `payer_auth` is missing, unexpected, or has the wrong shape for its mode.
    #[error("malformed payer authorization")]
    MalformedPayerAuth,
    /// More account changes than
    /// [`TxBaseConstants::MAX_ACCOUNT_CHANGES_PER_TX`].
    #[error("malformed account change")]
    MalformedAccountChange,
}

/// The stateless structural rules for a Base transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxBaseStructure;

impl TxBaseStructure {
    /// Length of a raw secp256k1 signature, `r || s || v`.
    const K1_SIGNATURE_LEN: usize = 65;

    /// Checks every structural rule: the call phase count, the sender and payer
    /// authorization shapes, and the account changes.
    pub fn validate(signed: &TxBaseSigned) -> Result<(), TxBaseStructuralError> {
        if signed.tx().calls.len() > TxBaseConstants::MAX_CALL_PHASES_PER_TX {
            return Err(TxBaseStructuralError::TooManyCallPhases);
        }
        Self::validate_sender_auth(signed)?;
        Self::validate_payer_auth(signed)?;
        Self::validate_account_changes(signed)
    }

    /// Checks `sender_auth` is a raw 65-byte signature when the sender is
    /// recovered, and a well-formed named auth blob or a well-formed
    /// [`TxBaseRecoveryAuth`] (valid for a sender only) when it is named.
    pub fn validate_sender_auth(signed: &TxBaseSigned) -> Result<(), TxBaseStructuralError> {
        let auth = signed.sender_auth();
        let well_formed = if signed.explicit_sender().is_none() {
            auth.len() == Self::K1_SIGNATURE_LEN
        } else {
            Self::is_named_auth(auth) || TxBaseRecoveryAuth::parse(auth).is_some()
        };
        if well_formed { Ok(()) } else { Err(TxBaseStructuralError::MalformedSenderAuth) }
    }

    /// Ensures `payer_auth` is present iff a `payer` is set. Open payer mode
    /// carries a raw 65-byte signature; a named payer carries a well-formed
    /// named auth blob.
    pub fn validate_payer_auth(signed: &TxBaseSigned) -> Result<(), TxBaseStructuralError> {
        let auth = signed.payer_auth();
        let well_formed = match signed.tx().payer {
            None => auth.is_empty(),
            Some(_) if signed.tx().is_open_payer() => auth.len() == Self::K1_SIGNATURE_LEN,
            Some(_) => Self::is_named_auth(auth),
        };
        if well_formed { Ok(()) } else { Err(TxBaseStructuralError::MalformedPayerAuth) }
    }

    /// Allows at most [`TxBaseConstants::MAX_ACCOUNT_CHANGES_PER_TX`] account
    /// changes.
    pub const fn validate_account_changes(
        signed: &TxBaseSigned,
    ) -> Result<(), TxBaseStructuralError> {
        if signed.tx().account_changes.len() > TxBaseConstants::MAX_ACCOUNT_CHANGES_PER_TX {
            return Err(TxBaseStructuralError::MalformedAccountChange);
        }
        Ok(())
    }

    /// Whether `auth` is `K1_AUTHENTICATOR || r || s || v`, a [`TxBasePqAuth`]
    /// of exact length, a [`TxBaseRegisteredKeyAuth`], or a well-formed
    /// [`TxBaseConfigAuth`].
    ///
    /// A post-quantum or configurable-account blob passes this shape check
    /// before `PqTransactionAuth` is active; authorization rejects it there.
    pub fn is_named_auth(auth: &[u8]) -> bool {
        auth.strip_prefix(TxBaseConstants::K1_AUTHENTICATOR.as_slice())
            .is_some_and(|signature| signature.len() == Self::K1_SIGNATURE_LEN)
            || TxBasePqAuth::parse(auth).is_some()
            || TxBaseRegisteredKeyAuth::parse(auth).is_some()
            || TxBaseConfigAuth::parse(auth).is_some()
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use alloy_primitives::{Address, Bytes};
    use base_common_pq::PqScheme;

    use super::*;
    use crate::TxBase;

    const ACCOUNT: Address = Address::repeat_byte(0xaa);

    /// `authenticator || payload_len filler bytes`.
    fn auth(authenticator: Address, payload_len: usize) -> Bytes {
        let mut blob = authenticator.to_vec();
        blob.resize(blob.len() + payload_len, 0xab);
        Bytes::from(blob)
    }

    fn exact_pq_auth(scheme: PqScheme) -> Bytes {
        auth(scheme.authenticator(), scheme.public_key_len() + scheme.signature_len())
    }

    fn named_sender(sender_auth: Bytes) -> TxBaseSigned {
        TxBaseSigned::new(
            TxBase { sender: Some(ACCOUNT), ..Default::default() },
            sender_auth,
            Bytes::new(),
        )
    }

    fn payer(payer: Address, payer_auth: Bytes) -> TxBaseSigned {
        TxBaseSigned::new(
            TxBase { payer: Some(payer), ..Default::default() },
            Bytes::from(Vec::from([0u8; 65])),
            payer_auth,
        )
    }

    /// The spec's blob lengths: 1583 bytes for Falcon-512 and 7792 for
    /// leanSPHINCS, both accepted for a named sender and a named payer.
    #[test]
    fn named_pq_auth_of_exact_length_is_well_formed() {
        for (scheme, len) in [(PqScheme::Falcon512, 1583), (PqScheme::LeanSphincs, 7792)] {
            let blob = exact_pq_auth(scheme);
            assert_eq!(blob.len(), len);
            assert_eq!(TxBaseStructure::validate(&named_sender(blob.clone())), Ok(()));
            assert_eq!(TxBaseStructure::validate(&payer(ACCOUNT, blob)), Ok(()));
        }
    }

    /// A Falcon-512 signature without its key (686 bytes) is the key-omitted
    /// form, well formed for a named sender and a named payer and never on a
    /// bare path. No other scheme has that form.
    #[test]
    fn key_omitted_falcon_auth_is_well_formed_on_named_paths_only() {
        let blob = auth(PqScheme::Falcon512.authenticator(), 666);
        assert_eq!(blob.len(), 686);
        assert_eq!(TxBaseStructure::validate(&named_sender(blob.clone())), Ok(()));
        assert_eq!(TxBaseStructure::validate(&payer(ACCOUNT, blob.clone())), Ok(()));
        assert_eq!(
            TxBaseStructure::validate(&TxBaseSigned::new(
                TxBase::default(),
                blob.clone(),
                Bytes::new()
            )),
            Err(TxBaseStructuralError::MalformedSenderAuth)
        );
        assert_eq!(
            TxBaseStructure::validate(&payer(TxBaseConstants::OPEN_PAYER, blob)),
            Err(TxBaseStructuralError::MalformedPayerAuth)
        );
        let lean =
            auth(PqScheme::LeanSphincs.authenticator(), PqScheme::LeanSphincs.signature_len());
        assert_eq!(
            TxBaseStructure::validate(&named_sender(lean)),
            Err(TxBaseStructuralError::MalformedSenderAuth)
        );
    }

    /// Any other length for a post-quantum authenticator is a structural error,
    /// e.g. a Falcon-512 blob carrying a 665-byte signature (1582 bytes).
    #[test]
    fn named_pq_auth_of_any_other_length_is_malformed() {
        for scheme in PqScheme::ALL {
            let exact = scheme.public_key_len() + scheme.signature_len();
            for len in [0, scheme.public_key_len(), exact - 1, exact + 1] {
                assert_eq!(
                    TxBaseStructure::validate(&named_sender(auth(scheme.authenticator(), len))),
                    Err(TxBaseStructuralError::MalformedSenderAuth),
                    "{scheme:?} sender payload of {len}"
                );
                assert_eq!(
                    TxBaseStructure::validate(&payer(ACCOUNT, auth(scheme.authenticator(), len))),
                    Err(TxBaseStructuralError::MalformedPayerAuth),
                    "{scheme:?} payer payload of {len}"
                );
            }
        }
    }

    /// The bare paths recover a secp256k1 key, so they never accept a
    /// post-quantum blob: an empty `sender` or the open payer is k1 only.
    #[test]
    fn bare_paths_reject_pq_auth() {
        for scheme in PqScheme::ALL {
            let bare_sender =
                TxBaseSigned::new(TxBase::default(), exact_pq_auth(scheme), Bytes::new());
            assert_eq!(
                TxBaseStructure::validate(&bare_sender),
                Err(TxBaseStructuralError::MalformedSenderAuth)
            );
            assert_eq!(
                TxBaseStructure::validate(&payer(
                    TxBaseConstants::OPEN_PAYER,
                    exact_pq_auth(scheme)
                )),
                Err(TxBaseStructuralError::MalformedPayerAuth)
            );
        }
    }

    /// A configurable-account blob is well formed only on the named paths, and
    /// only when it parses.
    #[test]
    fn config_auth_is_named_only_and_must_parse() {
        let config = crate::TxBaseAccountConfig {
            salt: alloy_primitives::B256::ZERO,
            version: 0,
            threshold: 1,
            owners: alloc::vec![crate::TxBaseAccountOwner { owner: ACCOUNT, weight: 1 }],
        };
        let blob = Bytes::from(TxBaseConfigAuth::encode(&config, &[&[0x1b; 65]]));
        assert_eq!(TxBaseStructure::validate(&named_sender(blob.clone())), Ok(()));
        assert_eq!(TxBaseStructure::validate(&payer(ACCOUNT, blob.clone())), Ok(()));
        assert_eq!(
            TxBaseStructure::validate(&TxBaseSigned::new(TxBase::default(), blob, Bytes::new())),
            Err(TxBaseStructuralError::MalformedSenderAuth)
        );
        let garbage = auth(TxBaseConstants::CONFIGURABLE_ACCOUNT_AUTHENTICATOR, 100);
        assert_eq!(
            TxBaseStructure::validate(&named_sender(garbage)),
            Err(TxBaseStructuralError::MalformedSenderAuth)
        );
    }

    /// A recovery blob is well formed for a named sender only: never for a
    /// payer or a bare sender.
    #[test]
    fn recovery_auth_is_named_sender_only() {
        let config = crate::TxBaseAccountConfig {
            salt: alloy_primitives::B256::ZERO,
            version: 0,
            threshold: 1,
            owners: alloc::vec![crate::TxBaseAccountOwner { owner: ACCOUNT, weight: 1 }],
        };
        let blob = Bytes::from(TxBaseRecoveryAuth::encode(1, &config, &[1, 2, 3]));
        assert_eq!(TxBaseStructure::validate(&named_sender(blob.clone())), Ok(()));
        assert_eq!(
            TxBaseStructure::validate(&payer(ACCOUNT, blob.clone())),
            Err(TxBaseStructuralError::MalformedPayerAuth)
        );
        assert_eq!(
            TxBaseStructure::validate(&TxBaseSigned::new(TxBase::default(), blob, Bytes::new())),
            Err(TxBaseStructuralError::MalformedSenderAuth)
        );
    }

    #[test]
    fn named_k1_auth_keeps_its_exact_shape() {
        let k1 = TxBaseConstants::K1_AUTHENTICATOR;
        assert_eq!(TxBaseStructure::validate(&named_sender(auth(k1, 65))), Ok(()));
        assert_eq!(
            TxBaseStructure::validate(&named_sender(auth(k1, 64))),
            Err(TxBaseStructuralError::MalformedSenderAuth)
        );
        assert_eq!(
            TxBaseStructure::validate(&named_sender(auth(Address::repeat_byte(0x05), 65))),
            Err(TxBaseStructuralError::MalformedSenderAuth)
        );
    }
}
