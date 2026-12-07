//! Post-quantum authentication of a named Base transaction sender or payer.

use alloy_primitives::Address;
use base_common_pq::PqScheme;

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
