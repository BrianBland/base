use alloy_primitives::{Address, B256, Keccak256, address, hex};
#[cfg(all(feature = "std", not(target_family = "wasm")))]
use aws_lc_rs::signature::{
    ECDSA_P521_SHA512_FIXED, ML_DSA_44, ML_DSA_65, ML_DSA_87, UnparsedPublicKey,
};
use commonware_codec::{Copying, DecodeExt as _};
#[cfg(all(feature = "std", not(target_family = "wasm")))]
use commonware_cryptography::PublicKey as CommonwarePublicKey;
use commonware_cryptography::Verifier as CommonwareVerifier;
use commonware_cryptography_faest::{
    Faest128f, Faest128s, PublicKey as FaestPublicKey, Signature as FaestSignature,
    Variant as FaestVariant,
};
#[cfg(all(feature = "std", not(target_family = "wasm")))]
use commonware_cryptography_fn_dsa::{FnDsa512, PublicKey as FnDsaPublicKey};
#[cfg(all(feature = "std", not(target_family = "wasm")))]
use commonware_cryptography_ml_dsa::{
    MlDsa44 as CommonwareMlDsa44, MlDsa65 as CommonwareMlDsa65, MlDsa87 as CommonwareMlDsa87,
    PublicKey as MlDsaPublicKey,
};
#[cfg(all(feature = "std", not(target_family = "wasm")))]
use commonware_cryptography_slh_dsa::{
    PublicKey as SlhDsaPublicKey, SlhDsaSha2_128f, SlhDsaSha2_128s, SlhDsaShake128f,
    SlhDsaShake128s,
};
#[cfg(any(test, not(all(feature = "std", not(target_family = "wasm")))))]
use fips204::traits::{SerDes, Verifier as MlDsaVerifier};
use fips204::{ml_dsa_44, ml_dsa_65, ml_dsa_87};
use fn_dsa::{
    DOMAIN_NONE, FN_DSA_LOGN_512, HASH_ID_RAW, VerifyingKey, VerifyingKey512, signature_size,
    vrfy_key_size,
};
use lean_sphincs::{LeanSphincsPublicKey, LeanSphincsSignature, PUB_KEY_SIZE, SIG_SIZE};
#[cfg(any(test, not(all(feature = "std", not(target_family = "wasm")))))]
use p521::ecdsa::{
    Signature as P521Signature, VerifyingKey as P521VerifyingKey, signature::Verifier as _,
};
use slh_dsa::{
    ParameterSet, Sha2_128f, Sha2_128s, Shake128f, Shake128s, Signature as SlhDsaSignature,
    VerifyingKey as SlhDsaVerifyingKey,
};

const FALCON512_PUBLIC_KEY_LEN: usize = vrfy_key_size(FN_DSA_LOGN_512);
const FALCON512_SIGNATURE_LEN: usize = signature_size(FN_DSA_LOGN_512);
const _: () = assert!(FALCON512_PUBLIC_KEY_LEN == 897 && FALCON512_SIGNATURE_LEN == 666);
const _: () = assert!(PUB_KEY_SIZE == 32 && SIG_SIZE == 7740);
/// Every SLH-DSA-128 set: `PK.seed || PK.root`, 16 bytes each.
const SLH_DSA_128_PUBLIC_KEY_LEN: usize = 32;
const SLH_DSA_128S_SIGNATURE_LEN: usize = 7856;
const SLH_DSA_128F_SIGNATURE_LEN: usize = 17088;
const _: () = assert!(
    ml_dsa_44::PK_LEN == 1312
        && ml_dsa_44::SIG_LEN == 2420
        && ml_dsa_65::PK_LEN == 1952
        && ml_dsa_65::SIG_LEN == 3309
        && ml_dsa_87::PK_LEN == 2592
        && ml_dsa_87::SIG_LEN == 4627
);
/// Both FAEST-128 sets: the 16-byte AES input and its 16-byte output.
const FAEST_128_PUBLIC_KEY_LEN: usize = 32;
const FAEST_128S_SIGNATURE_LEN: usize = 4066;
const FAEST_128F_SIGNATURE_LEN: usize = 5170;
/// SEC1 compressed point: a `0x02`/`0x03` tag and the 66-byte x coordinate.
const P521_PUBLIC_KEY_LEN: usize = 67;
/// Fixed-size `r || s`, 66 bytes each.
const P521_SIGNATURE_LEN: usize = 132;
const P521_SCALAR_LEN: usize = P521_SIGNATURE_LEN / 2;
/// Order of the P-521 generator and its floor-divided half, encoded as big-endian scalars.
const P521_ORDER: [u8; P521_SCALAR_LEN] = hex!(
    "01ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
    "fa51868783bf2f966b7fcc0148f709a5d03bb5c9b8899c47aebb6fb71e91386409"
);
const P521_HALF_ORDER: [u8; P521_SCALAR_LEN] = hex!(
    "00ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
    "fd28c343c1df97cb35bfe600a47b84d2e81ddae4dc44ce23d75db7db8f489c3204"
);

/// A signature scheme accepted by Base besides secp256k1. Every variant is post-quantum except
/// [`Self::P521`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PqScheme {
    /// FN-DSA-512 (Falcon-512), signing a raw 32-byte message.
    Falcon512,
    /// leanSPHINCS over Keccak-256.
    LeanSphincs,
    /// SLH-DSA-SHA2-128s (FIPS 205), pure signing with an empty context.
    SlhDsaSha2128s,
    /// ECDSA over NIST P-521 with SHA-512, low-`s` only. Classical: **not** post-quantum.
    P521,
    /// ML-DSA-44 (FIPS 204), pure signing with an empty context.
    MlDsa44,
    /// ML-DSA-65 (FIPS 204), pure signing with an empty context.
    MlDsa65,
    /// ML-DSA-87 (FIPS 204), pure signing with an empty context.
    MlDsa87,
    /// SLH-DSA-SHA2-128f (FIPS 205), pure signing with an empty context.
    SlhDsaSha2128f,
    /// SLH-DSA-SHAKE-128s (FIPS 205), pure signing with an empty context.
    SlhDsaShake128s,
    /// SLH-DSA-SHAKE-128f (FIPS 205), pure signing with an empty context.
    SlhDsaShake128f,
    /// FAEST-128s v3 (NIST additional signatures round 3) under Base's FAEST profile: it signs
    /// [`Self::FAEST_NAMESPACE`] and the message as `union_unique(namespace, message)`.
    Faest128s,
    /// FAEST-128f v3 (NIST additional signatures round 3) under Base's FAEST profile, like
    /// [`Self::Faest128s`].
    Faest128f,
}

impl PqScheme {
    /// Namespace of every FAEST signature: Base's FAEST v3 profile signs
    /// `commonware_utils::union_unique(FAEST_NAMESPACE, message) = 0x00 || message` (a zero-length
    /// varint prefix), Commonware's encoding with an empty namespace.
    pub const FAEST_NAMESPACE: &'static [u8] = b"";

    /// Every supported scheme, in the order of their wire ids.
    pub const ALL: [Self; 12] = [
        Self::Falcon512,
        Self::LeanSphincs,
        Self::SlhDsaSha2128s,
        Self::P521,
        Self::MlDsa44,
        Self::MlDsa65,
        Self::MlDsa87,
        Self::SlhDsaSha2128f,
        Self::SlhDsaShake128s,
        Self::SlhDsaShake128f,
        Self::Faest128s,
        Self::Faest128f,
    ];

    /// Whether the scheme may sign unsafe blocks directly on consensus p2p: Falcon-512, leanSPHINCS,
    /// ML-DSA and the SLH-DSA sets. FAEST and P-521 are refused by the block-signature encoding and
    /// the sequencer's key selection; FAEST may still certify epoch trees
    /// ([`Self::certifies_epochs`]).
    pub const fn signs_blocks(self) -> bool {
        !matches!(self, Self::P521 | Self::Faest128s | Self::Faest128f)
    }

    /// Whether the scheme is one of the four SLH-DSA-128 sets (FIPS 205), which
    /// [`crate::PqSigner::from_seed_with_threads`] signs on a thread pool with the `mach205`
    /// feature.
    pub const fn is_slh_dsa(self) -> bool {
        matches!(
            self,
            Self::SlhDsaSha2128s
                | Self::SlhDsaSha2128f
                | Self::SlhDsaShake128s
                | Self::SlhDsaShake128f
        )
    }

    /// Whether the scheme may certify an epoch tree that signs unsafe blocks or p2p handshakes
    /// (section 7.1): every post-quantum scheme. Signing happens once per epoch, off the critical
    /// path, so slow signers qualify.
    pub const fn certifies_epochs(self) -> bool {
        !matches!(self, Self::P521)
    }

    /// Authenticator selector, which is also the address of the scheme's verify precompile.
    pub const fn authenticator(self) -> Address {
        match self {
            Self::Falcon512 => address!("0x0000000000000000000000000000000000000201"),
            Self::LeanSphincs => address!("0x0000000000000000000000000000000000000202"),
            Self::SlhDsaSha2128s => address!("0x0000000000000000000000000000000000000203"),
            Self::P521 => address!("0x0000000000000000000000000000000000000205"),
            Self::MlDsa44 => address!("0x0000000000000000000000000000000000000206"),
            Self::MlDsa65 => address!("0x0000000000000000000000000000000000000207"),
            Self::MlDsa87 => address!("0x0000000000000000000000000000000000000208"),
            Self::SlhDsaSha2128f => address!("0x0000000000000000000000000000000000000209"),
            Self::SlhDsaShake128s => address!("0x000000000000000000000000000000000000020a"),
            Self::SlhDsaShake128f => address!("0x000000000000000000000000000000000000020b"),
            Self::Faest128s => address!("0x000000000000000000000000000000000000020c"),
            Self::Faest128f => address!("0x000000000000000000000000000000000000020d"),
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
            Self::SlhDsaSha2128s => 0x03,
            Self::P521 => 0x05,
            Self::MlDsa44 => 0x06,
            Self::MlDsa65 => 0x07,
            Self::MlDsa87 => 0x08,
            Self::SlhDsaSha2128f => 0x09,
            Self::SlhDsaShake128s => 0x0a,
            Self::SlhDsaShake128f => 0x0b,
            Self::Faest128s => 0x0c,
            Self::Faest128f => 0x0d,
        }
    }

    /// The scheme whose wire identifier is `id`, if any.
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            0x01 => Some(Self::Falcon512),
            0x02 => Some(Self::LeanSphincs),
            0x03 => Some(Self::SlhDsaSha2128s),
            0x05 => Some(Self::P521),
            0x06 => Some(Self::MlDsa44),
            0x07 => Some(Self::MlDsa65),
            0x08 => Some(Self::MlDsa87),
            0x09 => Some(Self::SlhDsaSha2128f),
            0x0a => Some(Self::SlhDsaShake128s),
            0x0b => Some(Self::SlhDsaShake128f),
            0x0c => Some(Self::Faest128s),
            0x0d => Some(Self::Faest128f),
            _ => None,
        }
    }

    /// Exact length of an encoded public key, in bytes.
    pub const fn public_key_len(self) -> usize {
        match self {
            Self::Falcon512 => FALCON512_PUBLIC_KEY_LEN,
            Self::LeanSphincs => PUB_KEY_SIZE,
            Self::SlhDsaSha2128s
            | Self::SlhDsaSha2128f
            | Self::SlhDsaShake128s
            | Self::SlhDsaShake128f => SLH_DSA_128_PUBLIC_KEY_LEN,
            Self::P521 => P521_PUBLIC_KEY_LEN,
            Self::MlDsa44 => ml_dsa_44::PK_LEN,
            Self::MlDsa65 => ml_dsa_65::PK_LEN,
            Self::MlDsa87 => ml_dsa_87::PK_LEN,
            Self::Faest128s | Self::Faest128f => FAEST_128_PUBLIC_KEY_LEN,
        }
    }

    /// Exact length of an encoded signature, in bytes.
    pub const fn signature_len(self) -> usize {
        match self {
            Self::Falcon512 => FALCON512_SIGNATURE_LEN,
            Self::LeanSphincs => SIG_SIZE,
            Self::SlhDsaSha2128s | Self::SlhDsaShake128s => SLH_DSA_128S_SIGNATURE_LEN,
            Self::SlhDsaSha2128f | Self::SlhDsaShake128f => SLH_DSA_128F_SIGNATURE_LEN,
            Self::P521 => P521_SIGNATURE_LEN,
            Self::MlDsa44 => ml_dsa_44::SIG_LEN,
            Self::MlDsa65 => ml_dsa_65::SIG_LEN,
            Self::MlDsa87 => ml_dsa_87::SIG_LEN,
            Self::Faest128s => FAEST_128S_SIGNATURE_LEN,
            Self::Faest128f => FAEST_128F_SIGNATURE_LEN,
        }
    }

    /// True only if both lengths are exact and the signature verifies. Never panics on any input.
    pub fn verify(self, public_key: &[u8], message: &B256, signature: &[u8]) -> bool {
        if public_key.len() != self.public_key_len() || signature.len() != self.signature_len() {
            return false;
        }
        let message = message.as_slice();
        match self {
            Self::Falcon512 => VerifyingKey512::decode(public_key)
                .is_some_and(|key| key.verify(signature, &DOMAIN_NONE, &HASH_ID_RAW, message)),
            Self::LeanSphincs => {
                let (Ok(public_key), Ok(message), Ok(signature)) = (
                    public_key.try_into(),
                    message.try_into(),
                    <&[u8; SIG_SIZE]>::try_from(signature),
                ) else {
                    return false;
                };
                lean_sphincs::verify(
                    &LeanSphincsPublicKey::from_bytes(public_key),
                    message,
                    &LeanSphincsSignature::from_bytes(signature),
                )
            }
            Self::SlhDsaSha2128s => {
                Self::verify_slh_dsa::<Sha2_128s>(public_key, message, signature)
            }
            Self::SlhDsaSha2128f => {
                Self::verify_slh_dsa::<Sha2_128f>(public_key, message, signature)
            }
            Self::SlhDsaShake128s => {
                Self::verify_slh_dsa::<Shake128s>(public_key, message, signature)
            }
            Self::SlhDsaShake128f => {
                Self::verify_slh_dsa::<Shake128f>(public_key, message, signature)
            }
            Self::P521 => Self::verify_p521(public_key, message, signature),
            Self::MlDsa44 | Self::MlDsa65 | Self::MlDsa87 => {
                self.verify_ml_dsa(public_key, message, signature)
            }
            Self::Faest128s => Self::verify_faest::<Faest128s>(public_key, message, signature),
            Self::Faest128f => Self::verify_faest::<Faest128f>(public_key, message, signature),
        }
    }

    /// Verifies a [`crate::PqSigner::sign_namespaced`] signature with Commonware: a pure,
    /// empty-context signature over `union_unique(namespace, message)` under ML-DSA, FN-DSA or an
    /// SLH-DSA-128 set. False for every other scheme, a wrong length, or a bad signature. Never
    /// panics on any input.
    #[cfg(all(feature = "std", not(target_family = "wasm")))]
    pub fn verify_namespaced(
        self,
        public_key: &[u8],
        namespace: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> bool {
        if public_key.len() != self.public_key_len() || signature.len() != self.signature_len() {
            return false;
        }
        let args = (public_key, namespace, message, signature);
        match self {
            Self::Falcon512 => Self::verify_commonware::<FnDsaPublicKey<FnDsa512>>(args),
            Self::MlDsa44 => Self::verify_commonware::<MlDsaPublicKey<CommonwareMlDsa44>>(args),
            Self::MlDsa65 => Self::verify_commonware::<MlDsaPublicKey<CommonwareMlDsa65>>(args),
            Self::MlDsa87 => Self::verify_commonware::<MlDsaPublicKey<CommonwareMlDsa87>>(args),
            Self::SlhDsaSha2128s => {
                Self::verify_commonware::<SlhDsaPublicKey<SlhDsaSha2_128s>>(args)
            }
            Self::SlhDsaSha2128f => {
                Self::verify_commonware::<SlhDsaPublicKey<SlhDsaSha2_128f>>(args)
            }
            Self::SlhDsaShake128s => {
                Self::verify_commonware::<SlhDsaPublicKey<SlhDsaShake128s>>(args)
            }
            Self::SlhDsaShake128f => {
                Self::verify_commonware::<SlhDsaPublicKey<SlhDsaShake128f>>(args)
            }
            _ => false,
        }
    }

    /// Decodes a Commonware public key and signature from their raw standard encodings and
    /// verifies `(namespace, message)`.
    #[cfg(all(feature = "std", not(target_family = "wasm")))]
    fn verify_commonware<K: CommonwarePublicKey>(
        (public_key, namespace, message, signature): (&[u8], &[u8], &[u8], &[u8]),
    ) -> bool {
        let (Ok(public_key), Ok(signature)) = (
            K::decode(Copying(public_key)),
            <K as CommonwareVerifier>::Signature::decode(Copying(signature)),
        ) else {
            return false;
        };
        public_key.verify(namespace, message, &signature)
    }

    /// FAEST v3 verification under Base's profile ([`Self::FAEST_NAMESPACE`]).
    fn verify_faest<V: FaestVariant>(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
        let (Ok(public_key), Ok(signature)) = (
            FaestPublicKey::<V>::decode(Copying(public_key)),
            FaestSignature::<V>::decode(Copying(signature)),
        ) else {
            return false;
        };
        public_key.verify(Self::FAEST_NAMESPACE, message, &signature)
    }

    /// Pure SLH-DSA verification with an empty context.
    fn verify_slh_dsa<P: ParameterSet>(
        public_key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> bool {
        let (Ok(public_key), Ok(signature)) = (
            SlhDsaVerifyingKey::<P>::try_from(public_key),
            SlhDsaSignature::<P>::try_from(signature),
        ) else {
            return false;
        };
        public_key.try_verify_with_context(message, &[], &signature).is_ok()
    }

    /// Native `std` builds verify ML-DSA with `aws-lc-rs`, pure with an empty context; the others
    /// use `fips204`. Callers have checked both lengths.
    #[cfg(all(feature = "std", not(target_family = "wasm")))]
    fn verify_ml_dsa(self, public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
        let algorithm = match self {
            Self::MlDsa44 => &ML_DSA_44,
            Self::MlDsa65 => &ML_DSA_65,
            Self::MlDsa87 => &ML_DSA_87,
            _ => return false,
        };
        UnparsedPublicKey::new(algorithm, public_key).verify(message, signature).is_ok()
    }

    #[cfg(not(all(feature = "std", not(target_family = "wasm"))))]
    fn verify_ml_dsa(self, public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
        self.verify_ml_dsa_fips204(public_key, message, signature)
    }

    /// `fips204` ML-DSA verification, pure with an empty context.
    #[cfg(any(test, not(all(feature = "std", not(target_family = "wasm")))))]
    fn verify_ml_dsa_fips204(self, public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
        match self {
            Self::MlDsa44 => {
                Self::fips204_verify::<ml_dsa_44::PublicKey>(public_key, message, signature)
            }
            Self::MlDsa65 => {
                Self::fips204_verify::<ml_dsa_65::PublicKey>(public_key, message, signature)
            }
            Self::MlDsa87 => {
                Self::fips204_verify::<ml_dsa_87::PublicKey>(public_key, message, signature)
            }
            _ => false,
        }
    }

    #[cfg(any(test, not(all(feature = "std", not(target_family = "wasm")))))]
    fn fips204_verify<K>(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool
    where
        K: SerDes + MlDsaVerifier,
        K::ByteArray: for<'a> TryFrom<&'a [u8]>,
        <K as MlDsaVerifier>::Signature: for<'a> TryFrom<&'a [u8]>,
    {
        let (Ok(public_key), Ok(signature)) = (
            K::ByteArray::try_from(public_key),
            <K as MlDsaVerifier>::Signature::try_from(signature),
        ) else {
            return false;
        };
        K::try_from_bytes(public_key).is_ok_and(|key| key.verify(message, &signature, &[]))
    }

    fn verify_p521(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
        // SEC1 compact points have the same length but are not compressed points.
        if !matches!(public_key[0], 0x02 | 0x03) {
            return false;
        }
        let (r, s) = signature.split_at(P521_SCALAR_LEN);
        let zero = &[0; P521_SCALAR_LEN][..];
        if r == zero || r >= P521_ORDER.as_slice() || s == zero || s > P521_HALF_ORDER.as_slice() {
            return false;
        }

        Self::verify_p521_checked(public_key, message, signature)
    }

    /// Native `std` builds verify with `aws-lc-rs`, about three times faster than the `p521`
    /// crate the other builds use.
    #[cfg(all(feature = "std", not(target_family = "wasm")))]
    fn verify_p521_checked(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
        UnparsedPublicKey::new(&ECDSA_P521_SHA512_FIXED, public_key)
            .verify(message, signature)
            .is_ok()
    }

    #[cfg(not(all(feature = "std", not(target_family = "wasm"))))]
    fn verify_p521_checked(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
        let (Ok(key), Ok(signature)) =
            (P521VerifyingKey::from_sec1_bytes(public_key), P521Signature::from_slice(signature))
        else {
            return false;
        };
        key.verify(message, &signature).is_ok()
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
    use alloy_primitives::{hex, keccak256};
    use slh_dsa::signature::Keypair;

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
        assert_eq!(
            PqScheme::SlhDsaSha2128s.authenticator(),
            address!("0x0000000000000000000000000000000000000203")
        );
        assert_eq!(
            PqScheme::P521.authenticator(),
            address!("0x0000000000000000000000000000000000000205")
        );
        for (scheme, id, address) in [
            (PqScheme::MlDsa44, 0x06, address!("0x0000000000000000000000000000000000000206")),
            (PqScheme::MlDsa65, 0x07, address!("0x0000000000000000000000000000000000000207")),
            (PqScheme::MlDsa87, 0x08, address!("0x0000000000000000000000000000000000000208")),
            (
                PqScheme::SlhDsaSha2128f,
                0x09,
                address!("0x0000000000000000000000000000000000000209"),
            ),
            (
                PqScheme::SlhDsaShake128s,
                0x0a,
                address!("0x000000000000000000000000000000000000020a"),
            ),
            (
                PqScheme::SlhDsaShake128f,
                0x0b,
                address!("0x000000000000000000000000000000000000020b"),
            ),
            (PqScheme::Faest128s, 0x0c, address!("0x000000000000000000000000000000000000020c")),
            (PqScheme::Faest128f, 0x0d, address!("0x000000000000000000000000000000000000020d")),
        ] {
            assert_eq!(scheme.id(), id, "{scheme:?}");
            assert_eq!(scheme.authenticator(), address, "{scheme:?}");
        }
        assert_eq!(PqScheme::from_authenticator(Address::ZERO), None);
        assert_eq!(
            PqScheme::from_authenticator(address!("0x0000000000000000000000000000000000000204")),
            None
        );
        assert_eq!(PqScheme::from_id(0x00), None);
        assert_eq!(PqScheme::from_id(0x04), None);
        assert_eq!(PqScheme::from_id(0x0e), None);
        assert_eq!(PqScheme::from_id(0x10), None);
    }

    #[test]
    fn lengths_match_the_schemes() {
        assert_eq!(PqScheme::Falcon512.public_key_len(), 897);
        assert_eq!(PqScheme::Falcon512.signature_len(), 666);
        assert_eq!(PqScheme::LeanSphincs.public_key_len(), 32);
        assert_eq!(PqScheme::LeanSphincs.signature_len(), 7740);
        assert_eq!(PqScheme::SlhDsaSha2128s.public_key_len(), 32);
        assert_eq!(PqScheme::SlhDsaSha2128s.signature_len(), 7856);
        assert_eq!(PqScheme::P521.public_key_len(), 67);
        assert_eq!(PqScheme::P521.signature_len(), 132);
        for (scheme, public_key_len, signature_len) in [
            (PqScheme::MlDsa44, 1312, 2420),
            (PqScheme::MlDsa65, 1952, 3309),
            (PqScheme::MlDsa87, 2592, 4627),
            (PqScheme::SlhDsaSha2128f, 32, 17088),
            (PqScheme::SlhDsaShake128s, 32, 7856),
            (PqScheme::SlhDsaShake128f, 32, 17088),
            (PqScheme::Faest128s, 32, 4066),
            (PqScheme::Faest128f, 32, 5170),
        ] {
            assert_eq!(scheme.public_key_len(), public_key_len, "{scheme:?}");
            assert_eq!(scheme.signature_len(), signature_len, "{scheme:?}");
        }
    }

    #[test]
    fn every_scheme_but_faest_and_p521_signs_blocks() {
        let refused: Vec<_> = PqScheme::ALL.into_iter().filter(|s| !s.signs_blocks()).collect();
        assert_eq!(refused, [PqScheme::P521, PqScheme::Faest128s, PqScheme::Faest128f]);
    }

    #[test]
    fn only_post_quantum_schemes_certify_epochs() {
        let not_certifying: Vec<_> =
            PqScheme::ALL.into_iter().filter(|s| !s.certifies_epochs()).collect();
        assert_eq!(not_certifying, [PqScheme::P521]);
    }

    #[test]
    fn every_scheme_derives_its_own_address() {
        let key = [7u8; 67];
        for scheme in PqScheme::ALL {
            for other in PqScheme::ALL.into_iter().filter(|other| *other != scheme) {
                assert_ne!(scheme.address(&key), other.address(&key), "{scheme:?} {other:?}");
            }
        }
    }

    /// `(message, public_key, signature)` of a committed known-answer vector.
    type KnownAnswer = (B256, Vec<u8>, Vec<u8>);

    fn known_answer(vector: &str) -> KnownAnswer {
        let mut lines = vector.lines().map(|line| hex::decode(line).unwrap());
        let mut next = || lines.next().unwrap();
        (B256::from_slice(&next()), next(), next())
    }

    fn known_answers() -> [(PqScheme, KnownAnswer); 3] {
        let mut lean = include_str!("../testdata/lean_sphincs_known_answer.hex").lines();
        let mut next = || hex::decode(lean.next().unwrap()).unwrap();
        let lean_message = B256::from(core::array::from_fn(|i| (7 * i + 3) as u8));
        [
            (PqScheme::LeanSphincs, (lean_message, next(), next())),
            (
                PqScheme::SlhDsaSha2128s,
                known_answer(include_str!("../testdata/slh_dsa_sha2_128s_known_answer.hex")),
            ),
            (PqScheme::P521, known_answer(include_str!("../testdata/p521_known_answer.hex"))),
        ]
    }

    #[test]
    fn known_answers_verify_only_under_their_scheme() {
        for (scheme, (message, public_key, signature)) in known_answers() {
            assert!(scheme.verify(&public_key, &message, &signature), "{scheme:?}");
            let mut other_message = message;
            other_message[0] ^= 1;
            assert!(!scheme.verify(&public_key, &other_message, &signature), "{scheme:?} message");
            for other in PqScheme::ALL.into_iter().filter(|other| *other != scheme) {
                assert!(
                    !other.verify(&public_key, &message, &signature),
                    "{scheme:?} as {other:?}"
                );
            }
        }
    }

    /// FIPS 205 known answer: the NIST ACVP `SLH-DSA-keyGen-FIPS205` vector for SLH-DSA-SHA2-128s
    /// (test group 1, case 1) gives the public key of three seeds. The committed signature of
    /// `m[i] = 7 i + 3` under that key is `openssl` 4.0.3's deterministic pure SLH-DSA signature with
    /// an empty context, an implementation independent of `slh-dsa`.
    #[test]
    fn slh_dsa_known_answer() {
        let (message, public_key, signature) =
            known_answer(include_str!("../testdata/slh_dsa_sha2_128s_known_answer.hex"));
        let acvp_public_key = slh_dsa::SigningKey::<Sha2_128s>::slh_keygen_internal(
            &hex!("1010A04FBDBBE331EF54E52B4E58BCB0"),
            &hex!("0A7334AC5998AF386CD155D989D6246C"),
            &hex!("50DB57E8F03F02B7C670E4611F07C8CF"),
        )
        .verifying_key()
        .to_bytes()
        .to_vec();
        assert_eq!(
            acvp_public_key,
            hex!("50DB57E8F03F02B7C670E4611F07C8CF3C91E93CD3E8586312337465D64B2056")
        );
        assert_eq!(public_key, acvp_public_key);
        assert!(PqScheme::SlhDsaSha2128s.verify(&public_key, &message, &signature));
    }

    /// The RFC 6979 A.2.7 P-521 key. Its SHA-512 signature of `"sample"` from the RFC verifies, and
    /// the committed vector is `openssl` 4.0.3's deterministic (RFC 6979) SHA-512 signature of
    /// `m[i] = 7 i + 3` under that key, with `s` replaced by `n - s` to make it low.
    #[test]
    fn p521_known_answer() {
        let (message, public_key, signature) =
            known_answer(include_str!("../testdata/p521_known_answer.hex"));
        let key = P521VerifyingKey::from_sec1_bytes(&public_key).unwrap();
        let uncompressed = key.to_encoded_point(false);
        assert_eq!(
            uncompressed.x().unwrap().as_slice(),
            hex!(
                "01894550D0785932E00EAA23B694F213F8C3121F86DC97A04E5A7167DB4E5BCD371123D46E45DB6B5D5370A7F20FB633155D38FFA16D2BD761DCAC474B9A2F5023A4"
            )
        );
        let sample = P521Signature::from_slice(&hex!(
            "00C328FAFCBD79DD77850370C46325D987CB525569FB63C5D3BC53950E6D4C5F174E25A1EE9017B5D450606ADD152B534931D7D4E8455CC91F9B15BF05EC36E377FA"
            "00617CCE7CF5064806C467F678D3B4080D6F1CC50AF26CA209417308281B68AF282623EAA63E5B5C0723D8B8C37FF0777B1A20F8CCB1DCCC43997F1EE0E44DA4A67A"
        ))
        .unwrap();
        assert!(key.verify(b"sample", &sample).is_ok());
        assert!(PqScheme::P521.verify(&public_key, &message, &signature));
    }

    #[test]
    fn p521_rejects_the_high_s_twin() {
        let (message, public_key, signature) =
            known_answer(include_str!("../testdata/p521_known_answer.hex"));
        let low = P521Signature::from_slice(&signature).unwrap();
        let twin = P521Signature::from_scalars(low.r(), -*low.s()).unwrap();
        let key = P521VerifyingKey::from_sec1_bytes(&public_key).unwrap();
        assert!(
            key.verify(message.as_slice(), &twin).is_ok(),
            "the twin is a valid ECDSA signature"
        );
        assert!(!PqScheme::P521.verify(&public_key, &message, &twin.to_bytes()));
    }

    #[test]
    fn p521_rejects_an_uncompressed_key() {
        let (message, public_key, signature) =
            known_answer(include_str!("../testdata/p521_known_answer.hex"));
        let uncompressed =
            P521VerifyingKey::from_sec1_bytes(&public_key).unwrap().to_encoded_point(false);
        assert!(!PqScheme::P521.verify(uncompressed.as_bytes(), &message, &signature));
    }

    #[test]
    fn p521_rejects_a_compact_key() {
        let (message, public_key, signature) =
            known_answer(include_str!("../testdata/p521_known_answer.hex"));
        let mut compact = public_key;
        compact[0] = 0x05;
        // The parser itself takes the compact form (and may resolve it to this very key).
        assert!(P521VerifyingKey::from_sec1_bytes(&compact).is_ok());
        assert!(!PqScheme::P521.verify(&compact, &message, &signature));
    }

    #[cfg(all(feature = "std", not(target_family = "wasm")))]
    fn p521_rustcrypto_reference(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
        if public_key.len() != 67 || !matches!(public_key[0], 0x02 | 0x03) {
            return false;
        }
        let (Ok(key), Ok(sig)) =
            (P521VerifyingKey::from_sec1_bytes(public_key), P521Signature::from_slice(signature))
        else {
            return false;
        };
        sig.normalize_s().is_none() && key.verify(message, &sig).is_ok()
    }

    #[cfg(all(feature = "std", not(target_family = "wasm")))]
    #[test]
    fn p521_generated_signatures_and_mutations_match_rustcrypto() {
        const ORDER: [u8; 66] = hex!(
            "01ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
            "fa51868783bf2f966b7fcc0148f709a5d03bb5c9b8899c47aebb6fb71e91386409"
        );
        let mut below_order = ORDER;
        below_order[65] -= 1;
        let mut above_order = ORDER;
        above_order[65] += 1;
        let scalar_boundaries = [[0; 66], ORDER, below_order, above_order, [0xff; 66]];
        let scheme = PqScheme::P521;
        for i in 0..=255usize {
            let signer = crate::PqSigner::from_seed(scheme, [i as u8; 32]);
            let key: [u8; 67] = signer.public_key().try_into().unwrap();
            let message = keccak256((i as u64).to_be_bytes());
            let signature: [u8; 132] = signer.sign(&message).try_into().unwrap();
            let compare = |label, key: &[u8], message: &B256, signature: &[u8]| {
                let accepted = scheme.verify(key, message, signature);
                assert_eq!(
                    accepted,
                    p521_rustcrypto_reference(key, message.as_slice(), signature),
                    "seed {i}, {label}",
                );
                accepted
            };
            assert!(compare("original", &key, &message, &signature));

            let mut mutated_key = key;
            mutated_key[1 + i % 66] ^= 1 << (i % 8);
            compare("key bit", &mutated_key, &message, &signature);
            let mut mutated_sig = signature;
            mutated_sig[i % 132] ^= 1 << (i % 8);
            compare("sig bit", &key, &message, &mutated_sig);
            let mut mutated_msg = message;
            mutated_msg[i % 32] ^= 1 << (i % 8);
            compare("message bit", &key, &mutated_msg, &signature);

            for scalar in &scalar_boundaries {
                let mut mutated_sig = signature;
                mutated_sig[..66].copy_from_slice(scalar);
                compare("r boundary", &key, &message, &mutated_sig);
                mutated_sig = signature;
                mutated_sig[66..].copy_from_slice(scalar);
                compare("s boundary", &key, &message, &mutated_sig);
            }

            let low = P521Signature::from_slice(&signature).unwrap();
            let twin = P521Signature::from_scalars(low.r(), -*low.s()).unwrap();
            assert!(!compare("high s", &key, &message, &twin.to_bytes()));
            for tag in [0, 1, 4, 5, 6, 7, 0xff] {
                mutated_key = key;
                mutated_key[0] = tag;
                assert!(!compare("wrong tag", &mutated_key, &message, &signature));
            }

            let mut off_curve = [0; 67];
            off_curve[0] = key[0];
            off_curve[66] = 3;
            assert!(P521VerifyingKey::from_sec1_bytes(&off_curve).is_err());
            assert!(!compare("off curve", &off_curve, &message, &signature));

            let mut noncanonical_x = [0xff; 67];
            noncanonical_x[0] = key[0];
            noncanonical_x[1] = 1;
            assert!(!compare("x = field modulus", &noncanonical_x, &message, &signature));
        }
    }

    #[cfg(all(feature = "std", not(target_family = "wasm")))]
    #[test]
    fn p521_wycheproof_matches_rustcrypto_and_expected_results() {
        let vectors = include_str!("../testdata/p521_wycheproof.txt");
        for line in vectors.lines().filter(|line| !line.starts_with('#')) {
            let [id, result, key, message, signature]: [&str; 5] =
                line.split(',').collect::<Vec<_>>().try_into().unwrap();
            let expected = match result {
                "valid" => true,
                "invalid" => false,
                _ => panic!("unknown Wycheproof result: {result}"),
            };
            let key = hex::decode(key).unwrap();
            let message = hex::decode(message).unwrap();
            let signature = hex::decode(signature).unwrap();
            assert_eq!(PqScheme::verify_p521(&key, &message, &signature), expected, "tcId {id}");
            assert_eq!(
                p521_rustcrypto_reference(&key, &message, &signature),
                expected,
                "RustCrypto tcId {id}",
            );
        }
    }

    /// One NIST ACVP vector set per ML-DSA level, from `usnistgov/ACVP-Server`
    /// `gen-val/json-files` (`internalProjection.json`, pure external interface), one value per line:
    /// a `keyGen` seed and public key; a deterministic `sigGen` public key, private key, message and
    /// signature with an empty context; a valid `sigVer` public key, message, context and
    /// signature; an invalid `sigVer` public key, message and signature with an empty context.
    /// The cases are, for ML-DSA-44, -65 and -87: `keyGen` tcId 1, 26, 51; `sigGen` tcId 8, 45, 66;
    /// valid `sigVer` tcId 3, 32, 63; invalid `sigVer` tcId 6, 40, 72.
    fn ml_dsa_acvp(scheme: PqScheme) -> Vec<Vec<u8>> {
        let vectors = match scheme {
            PqScheme::MlDsa44 => include_str!("../testdata/ml_dsa_44_acvp.hex"),
            PqScheme::MlDsa65 => include_str!("../testdata/ml_dsa_65_acvp.hex"),
            PqScheme::MlDsa87 => include_str!("../testdata/ml_dsa_87_acvp.hex"),
            _ => unreachable!("not an ML-DSA scheme"),
        };
        vectors.lines().map(|line| hex::decode(line).unwrap()).collect()
    }

    const ML_DSA: [PqScheme; 3] = [PqScheme::MlDsa44, PqScheme::MlDsa65, PqScheme::MlDsa87];

    /// Both verifiers, which must agree on every input; returns their common answer.
    fn verify_ml_dsa_both(scheme: PqScheme, key: &[u8], message: &[u8], signature: &[u8]) -> bool {
        let reference = scheme.verify_ml_dsa_fips204(key, message, signature);
        assert_eq!(scheme.verify_ml_dsa(key, message, signature), reference, "{scheme:?}");
        reference
    }

    #[test]
    fn ml_dsa_acvp_key_generation() {
        use fips204::traits::KeyGen;

        for scheme in ML_DSA {
            let vectors = ml_dsa_acvp(scheme);
            let seed: [u8; 32] = vectors[0].as_slice().try_into().unwrap();
            let public_key = match scheme {
                PqScheme::MlDsa44 => ml_dsa_44::KG::keygen_from_seed(&seed).0.into_bytes().to_vec(),
                PqScheme::MlDsa65 => ml_dsa_65::KG::keygen_from_seed(&seed).0.into_bytes().to_vec(),
                _ => ml_dsa_87::KG::keygen_from_seed(&seed).0.into_bytes().to_vec(),
            };
            assert_eq!(public_key, vectors[1], "{scheme:?}");
        }
    }

    #[test]
    fn ml_dsa_acvp_signatures() {
        use fips204::traits::{SerDes, Verifier};

        for scheme in ML_DSA {
            let vectors = ml_dsa_acvp(scheme);
            let (key, message, signature) = (&vectors[2], &vectors[4], &vectors[5]);
            assert!(verify_ml_dsa_both(scheme, key, message, signature), "{scheme:?} sigGen");
            let mut mutated = signature.clone();
            mutated[0] ^= 1;
            assert!(!verify_ml_dsa_both(scheme, key, message, &mutated), "{scheme:?} mutated");

            // The valid `sigVer` vector has a context, which only `fips204` takes.
            let (key, message, context, signature) =
                (&vectors[6], &vectors[7], &vectors[8], &vectors[9]);
            assert!(!context.is_empty());
            let accepted = match scheme {
                PqScheme::MlDsa44 => {
                    ml_dsa_44::PublicKey::try_from_bytes(key.as_slice().try_into().unwrap())
                        .unwrap()
                        .verify(message, signature.as_slice().try_into().unwrap(), context)
                }
                PqScheme::MlDsa65 => {
                    ml_dsa_65::PublicKey::try_from_bytes(key.as_slice().try_into().unwrap())
                        .unwrap()
                        .verify(message, signature.as_slice().try_into().unwrap(), context)
                }
                _ => ml_dsa_87::PublicKey::try_from_bytes(key.as_slice().try_into().unwrap())
                    .unwrap()
                    .verify(message, signature.as_slice().try_into().unwrap(), context),
            };
            assert!(accepted, "{scheme:?} sigVer");
            assert!(!verify_ml_dsa_both(scheme, key, message, signature), "{scheme:?} no context");

            let (key, message, signature) = (&vectors[10], &vectors[11], &vectors[12]);
            assert!(!verify_ml_dsa_both(scheme, key, message, signature), "{scheme:?} sigVer");
        }
    }

    /// `aws-lc-rs` (native `std` builds) and `fips204` (every other build) agree on generated
    /// signatures and on mutations of the key, signature and message.
    #[cfg(feature = "std")]
    #[test]
    fn ml_dsa_generated_signatures_and_mutations_match_fips204() {
        for scheme in ML_DSA {
            for i in 0..=63usize {
                let signer = crate::PqSigner::from_seed(scheme, [i as u8; 32]);
                let key = signer.public_key().to_vec();
                let message = keccak256((i as u64).to_be_bytes());
                let signature = signer.sign(&message);
                assert!(verify_ml_dsa_both(scheme, &key, message.as_slice(), &signature));
                assert!(scheme.verify(&key, &message, &signature));

                let mut mutated_key = key.clone();
                mutated_key[(97 * i) % key.len()] ^= 1 << (i % 8);
                verify_ml_dsa_both(scheme, &mutated_key, message.as_slice(), &signature);
                for index in [i, (131 * i) % signature.len(), signature.len() - 1 - i] {
                    let mut mutated_sig = signature.clone();
                    mutated_sig[index] ^= 1 << (i % 8);
                    verify_ml_dsa_both(scheme, &key, message.as_slice(), &mutated_sig);
                }
                // The hint encoding at the end of a signature must be canonical.
                let mut hints = signature.clone();
                *hints.last_mut().unwrap() = 0xff;
                verify_ml_dsa_both(scheme, &key, message.as_slice(), &hints);
                let mut mutated_msg = message;
                mutated_msg[i % 32] ^= 1 << (i % 8);
                assert!(!verify_ml_dsa_both(scheme, &key, mutated_msg.as_slice(), &signature));
                for filler in [0x00, 0xff] {
                    let junk = vec![filler; signature.len()];
                    assert!(!verify_ml_dsa_both(scheme, &key, message.as_slice(), &junk));
                }
            }
        }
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
