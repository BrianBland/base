//! Post-quantum authentication of a named Base transaction sender or payer.

use alloy_primitives::{Address, B256, keccak256};
use base_common_pq::{PqKeyRegistry, PqScheme};

/// A named sender's or payer's auth blob that selects a post-quantum scheme:
/// `authenticator(20) || public_key || signature`, with the public key and
/// signature exactly the lengths of [`Self::scheme`].
///
/// The key controls the account [`PqScheme::address`] of `public_key`, and the
/// signature is over the same signature hash a secp256k1 signature would sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxBasePqAuth<'a> {
    /// The scheme selected by the authenticator.
    pub scheme: PqScheme,
    /// The encoded public key, [`PqScheme::public_key_len`] bytes.
    pub public_key: &'a [u8],
    /// The encoded signature, [`PqScheme::signature_len`] bytes.
    pub signature: &'a [u8],
}

impl<'a> TxBasePqAuth<'a> {
    /// The post-quantum scheme the leading 20 bytes of `auth` select, whatever
    /// the length of the rest of the blob.
    pub fn scheme_of(auth: &[u8]) -> Option<PqScheme> {
        let authenticator = auth.get(..Address::len_bytes())?;
        PqScheme::from_authenticator(Address::from_slice(authenticator))
    }

    /// Splits `auth` into its scheme, public key and signature. Returns `None`
    /// when `auth` selects no post-quantum scheme, or when the payload after the
    /// authenticator is not exactly `public_key || signature` for that scheme.
    pub fn parse(auth: &'a [u8]) -> Option<Self> {
        let scheme = Self::scheme_of(auth)?;
        let payload = auth.get(Address::len_bytes()..)?;
        if payload.len() != scheme.public_key_len() + scheme.signature_len() {
            return None;
        }
        let (public_key, signature) = payload.split_at(scheme.public_key_len());
        Some(Self { scheme, public_key, signature })
    }
}

/// A named sender's or payer's auth blob that omits its public key:
/// `authenticator(20) || signature`, for a scheme whose keys the key registry
/// holds ([`PqKeyRegistry::SCHEME`], Falcon-512). The key is the one registered
/// for the named account. An owner's signature inside a configurable-account
/// blob never takes this form.
///
/// The signature is over [`Self::signing_hash`] of the role's signature hash,
/// not the hash itself, so a signature made for one form is invalid in the
/// other: nobody can add or strip the (public) key of someone else's
/// transaction, which would change its hash and its gas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxBaseRegisteredKeyAuth<'a> {
    /// The scheme selected by the authenticator.
    pub scheme: PqScheme,
    /// The encoded signature, [`PqScheme::signature_len`] bytes.
    pub signature: &'a [u8],
}

impl<'a> TxBaseRegisteredKeyAuth<'a> {
    /// Domain of [`Self::signing_hash`].
    pub const SIGNING_DOMAIN: &'static [u8] = b"base:registered-key-auth:v1";

    /// `keccak256(SIGNING_DOMAIN || signature_hash)`: what a key-omitted
    /// signature signs, for the sender's or the payer's `signature_hash`.
    pub fn signing_hash(signature_hash: B256) -> B256 {
        keccak256([Self::SIGNING_DOMAIN, signature_hash.as_slice()].concat())
    }

    /// Splits `auth` into its scheme and signature. Returns `None` unless
    /// `auth` selects the registry's scheme and the payload after the
    /// authenticator is exactly one signature.
    pub fn parse(auth: &'a [u8]) -> Option<Self> {
        let scheme = TxBasePqAuth::scheme_of(auth).filter(|s| *s == PqKeyRegistry::SCHEME)?;
        let signature = auth.get(Address::len_bytes()..)?;
        (signature.len() == scheme.signature_len()).then_some(Self { scheme, signature })
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    fn blob(authenticator: Address, payload_len: usize) -> Vec<u8> {
        let mut blob = authenticator.to_vec();
        blob.resize(blob.len() + payload_len, 0xab);
        blob
    }

    #[test]
    fn parses_only_exact_lengths_for_each_scheme() {
        for scheme in PqScheme::ALL {
            let exact = scheme.public_key_len() + scheme.signature_len();
            let auth = blob(scheme.authenticator(), exact);
            let parsed = TxBasePqAuth::parse(&auth).expect("exact length parses");
            assert_eq!(parsed.scheme, scheme);
            assert_eq!(parsed.public_key, &auth[20..20 + scheme.public_key_len()]);
            assert_eq!(parsed.signature, &auth[20 + scheme.public_key_len()..]);

            for len in [0, exact - 1, exact + 1] {
                let auth = blob(scheme.authenticator(), len);
                assert_eq!(TxBasePqAuth::scheme_of(&auth), Some(scheme));
                assert_eq!(TxBasePqAuth::parse(&auth), None, "{scheme:?} payload of {len}");
            }
        }
    }

    /// The spec's key-omitted form: a 686-byte Falcon-512 blob. No other
    /// scheme and no other length has it, and it is not a full-form blob.
    #[test]
    fn only_a_falcon_signature_alone_is_the_key_omitted_form() {
        let auth = blob(PqScheme::Falcon512.authenticator(), 666);
        assert_eq!(auth.len(), 686);
        let parsed = TxBaseRegisteredKeyAuth::parse(&auth).expect("key-omitted form");
        assert_eq!(parsed.scheme, PqScheme::Falcon512);
        assert_eq!(parsed.signature, &auth[20..]);
        assert_eq!(TxBasePqAuth::parse(&auth), None);

        for len in [665, 667, 897 + 666] {
            let auth = blob(PqScheme::Falcon512.authenticator(), len);
            assert_eq!(TxBaseRegisteredKeyAuth::parse(&auth), None, "payload of {len}");
        }
        for scheme in PqScheme::ALL.into_iter().filter(|scheme| *scheme != PqKeyRegistry::SCHEME) {
            let auth = blob(scheme.authenticator(), scheme.signature_len());
            assert_eq!(TxBaseRegisteredKeyAuth::parse(&auth), None, "{scheme:?}");
        }
    }

    #[test]
    fn signing_hash_follows_the_spec_formula() {
        let hash = B256::repeat_byte(0x33);
        let expected =
            keccak256([b"base:registered-key-auth:v1".as_slice(), hash.as_slice()].concat());
        assert_eq!(TxBaseRegisteredKeyAuth::signing_hash(hash), expected);
        assert_ne!(TxBaseRegisteredKeyAuth::signing_hash(hash), hash);
    }

    #[test]
    fn other_authenticators_and_short_blobs_select_no_scheme() {
        let k1 = blob(crate::TxBaseConstants::K1_AUTHENTICATOR, 65);
        assert_eq!(TxBasePqAuth::scheme_of(&k1), None);
        assert_eq!(TxBasePqAuth::parse(&k1), None);
        let truncated = &PqScheme::Falcon512.authenticator()[..19];
        assert_eq!(TxBasePqAuth::scheme_of(truncated), None);
        assert_eq!(TxBasePqAuth::scheme_of(&[]), None);
    }
}
