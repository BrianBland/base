use alloy_primitives::{Address, B256, Keccak256, address};
use fn_dsa::{
    DOMAIN_NONE, FN_DSA_LOGN_512, HASH_ID_RAW, VerifyingKey, VerifyingKey512, signature_size,
    vrfy_key_size,
};
use lean_sphincs::{LeanSphincsPublicKey, LeanSphincsSignature, PUB_KEY_SIZE, SIG_SIZE};

const FALCON512_PUBLIC_KEY_LEN: usize = vrfy_key_size(FN_DSA_LOGN_512);
const FALCON512_SIGNATURE_LEN: usize = signature_size(FN_DSA_LOGN_512);
const _: () = assert!(FALCON512_PUBLIC_KEY_LEN == 897 && FALCON512_SIGNATURE_LEN == 666);
const _: () = assert!(PUB_KEY_SIZE == 32 && SIG_SIZE == 7740);

/// A post-quantum signature scheme accepted by Base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PqScheme {
    /// FN-DSA-512 (Falcon-512), signing a raw 32-byte message.
    Falcon512,
    /// leanSPHINCS over Keccak-256.
    LeanSphincs,
}

impl PqScheme {
    /// Every supported scheme.
    pub const ALL: [Self; 2] = [Self::Falcon512, Self::LeanSphincs];

    /// Authenticator selector, which is also the address of the scheme's verify precompile.
    pub const fn authenticator(self) -> Address {
        match self {
            Self::Falcon512 => address!("0x0000000000000000000000000000000000000201"),
            Self::LeanSphincs => address!("0x0000000000000000000000000000000000000202"),
        }
    }

    /// The scheme whose authenticator is `address`, if any.
    pub fn from_authenticator(address: Address) -> Option<Self> {
        Self::ALL.into_iter().find(|scheme| scheme.authenticator() == address)
    }

    /// One-byte identifier used on the p2p wire.
    pub const fn id(self) -> u8 {
        match self {
            Self::Falcon512 => 0x01,
            Self::LeanSphincs => 0x02,
        }
    }

    /// The scheme whose wire identifier is `id`, if any.
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            0x01 => Some(Self::Falcon512),
            0x02 => Some(Self::LeanSphincs),
            _ => None,
        }
    }

    /// Exact length of an encoded public key, in bytes.
    pub const fn public_key_len(self) -> usize {
        match self {
            Self::Falcon512 => FALCON512_PUBLIC_KEY_LEN,
            Self::LeanSphincs => PUB_KEY_SIZE,
        }
    }

    /// Exact length of an encoded signature, in bytes.
    pub const fn signature_len(self) -> usize {
        match self {
            Self::Falcon512 => FALCON512_SIGNATURE_LEN,
            Self::LeanSphincs => SIG_SIZE,
        }
    }

    /// True only if both lengths are exact and the signature verifies. Never panics on any input.
    pub fn verify(self, public_key: &[u8], message: &B256, signature: &[u8]) -> bool {
        if public_key.len() != self.public_key_len() || signature.len() != self.signature_len() {
            return false;
        }
        match self {
            Self::Falcon512 => VerifyingKey512::decode(public_key).is_some_and(|key| {
                key.verify(signature, &DOMAIN_NONE, &HASH_ID_RAW, message.as_slice())
            }),
            Self::LeanSphincs => {
                let (Ok(public_key), Ok(signature)) =
                    (public_key.try_into(), <&[u8; SIG_SIZE]>::try_from(signature))
                else {
                    return false;
                };
                lean_sphincs::verify(
                    &LeanSphincsPublicKey::from_bytes(public_key),
                    &message.0,
                    &LeanSphincsSignature::from_bytes(signature),
                )
            }
        }
    }

    /// `keccak256(authenticator || public_key)[12..]`. The scheme is part of the preimage so one key
    /// cannot be reinterpreted under another scheme.
    pub fn address(self, public_key: &[u8]) -> Address {
        let mut hasher = Keccak256::new();
        hasher.update(self.authenticator());
        hasher.update(public_key);
        Address::from_word(hasher.finalize())
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::keccak256;

    use super::*;

    #[test]
    fn selectors_round_trip() {
        for scheme in PqScheme::ALL {
            assert_eq!(PqScheme::from_authenticator(scheme.authenticator()), Some(scheme));
            assert_eq!(PqScheme::from_id(scheme.id()), Some(scheme));
        }
        assert_eq!(
            PqScheme::Falcon512.authenticator(),
            address!("0x0000000000000000000000000000000000000201")
        );
        assert_eq!(
            PqScheme::LeanSphincs.authenticator(),
            address!("0x0000000000000000000000000000000000000202")
        );
        assert_eq!(PqScheme::from_authenticator(Address::ZERO), None);
        assert_eq!(PqScheme::from_id(0x00), None);
        assert_eq!(PqScheme::from_id(0x03), None);
    }

    #[test]
    fn lengths_match_the_schemes() {
        assert_eq!(PqScheme::Falcon512.public_key_len(), 897);
        assert_eq!(PqScheme::Falcon512.signature_len(), 666);
        assert_eq!(PqScheme::LeanSphincs.public_key_len(), 32);
        assert_eq!(PqScheme::LeanSphincs.signature_len(), 7740);
    }

    #[test]
    fn address_commits_to_the_scheme() {
        let key = [7u8; 32];
        let falcon = PqScheme::Falcon512.address(&key);
        let sphincs = PqScheme::LeanSphincs.address(&key);
        assert_ne!(falcon, sphincs);

        let mut preimage = PqScheme::LeanSphincs.authenticator().to_vec();
        preimage.extend_from_slice(&key);
        assert_eq!(sphincs.as_slice(), &keccak256(&preimage)[12..]);
    }

    #[test]
    fn verify_rejects_malformed_input_without_panicking() {
        for scheme in PqScheme::ALL {
            let message = B256::repeat_byte(1);
            let signature = vec![0u8; scheme.signature_len()];
            assert!(!scheme.verify(&[], &message, &signature));
            assert!(!scheme.verify(&vec![0u8; scheme.public_key_len()], &message, &signature));
            assert!(!scheme.verify(&vec![0xff; scheme.public_key_len()], &message, &[0xff; 666]));
            assert!(!scheme.verify(&vec![0xff; scheme.public_key_len()], &message, &[]));
        }
    }
}
