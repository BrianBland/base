use alloy_primitives::{Address, B256, Keccak256, address, hex};
#[cfg(all(feature = "std", not(target_family = "wasm")))]
use aws_lc_rs::signature::{ECDSA_P521_SHA512_FIXED, UnparsedPublicKey};
use fn_dsa::{
    DOMAIN_NONE, FN_DSA_LOGN_512, HASH_ID_RAW, VerifyingKey, VerifyingKey512, signature_size,
    vrfy_key_size,
};
use lean_sphincs::{LeanSphincsPublicKey, LeanSphincsSignature, PUB_KEY_SIZE, SIG_SIZE};
#[cfg(any(test, not(all(feature = "std", not(target_family = "wasm")))))]
use p521::ecdsa::{
    Signature as P521Signature, VerifyingKey as P521VerifyingKey, signature::Verifier as _,
};
use slh_dsa::{Sha2_128s, Signature as SlhDsaSignature, VerifyingKey as SlhDsaVerifyingKey};

const FALCON512_PUBLIC_KEY_LEN: usize = vrfy_key_size(FN_DSA_LOGN_512);
const FALCON512_SIGNATURE_LEN: usize = signature_size(FN_DSA_LOGN_512);
const _: () = assert!(FALCON512_PUBLIC_KEY_LEN == 897 && FALCON512_SIGNATURE_LEN == 666);
const _: () = assert!(PUB_KEY_SIZE == 32 && SIG_SIZE == 7740);
const SLH_DSA_SHA2_128S_PUBLIC_KEY_LEN: usize = 32;
const SLH_DSA_SHA2_128S_SIGNATURE_LEN: usize = 7856;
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
}

impl PqScheme {
    /// Every supported scheme.
    pub const ALL: [Self; 4] =
        [Self::Falcon512, Self::LeanSphincs, Self::SlhDsaSha2128s, Self::P521];

    /// Whether the scheme may sign unsafe blocks on consensus p2p. Only Falcon-512 and leanSPHINCS
    /// do: a scheme must be stateless and fast to sign to become a sequencer key, and every other
    /// scheme is refused by the block-signature encoding and the sequencer's key selection.
    pub const fn signs_blocks(self) -> bool {
        match self {
            Self::Falcon512 | Self::LeanSphincs => true,
            Self::SlhDsaSha2128s | Self::P521 => false,
        }
    }

    /// Whether the scheme may certify an epoch tree that signs unsafe blocks or p2p handshakes
    /// (section 7.1): every post-quantum scheme. Signing happens once per epoch, off the critical
    /// path, so slow signers qualify.
    pub const fn certifies_epochs(self) -> bool {
        match self {
            Self::Falcon512 | Self::LeanSphincs | Self::SlhDsaSha2128s => true,
            Self::P521 => false,
        }
    }

    /// Authenticator selector, which is also the address of the scheme's verify precompile.
    pub const fn authenticator(self) -> Address {
        match self {
            Self::Falcon512 => address!("0x0000000000000000000000000000000000000201"),
            Self::LeanSphincs => address!("0x0000000000000000000000000000000000000202"),
            Self::SlhDsaSha2128s => address!("0x0000000000000000000000000000000000000203"),
            Self::P521 => address!("0x0000000000000000000000000000000000000205"),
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
        }
    }

    /// The scheme whose wire identifier is `id`, if any.
    pub const fn from_id(id: u8) -> Option<Self> {
        match id {
            0x01 => Some(Self::Falcon512),
            0x02 => Some(Self::LeanSphincs),
            0x03 => Some(Self::SlhDsaSha2128s),
            0x05 => Some(Self::P521),
            _ => None,
        }
    }

    /// Exact length of an encoded public key, in bytes.
    pub const fn public_key_len(self) -> usize {
        match self {
            Self::Falcon512 => FALCON512_PUBLIC_KEY_LEN,
            Self::LeanSphincs => PUB_KEY_SIZE,
            Self::SlhDsaSha2128s => SLH_DSA_SHA2_128S_PUBLIC_KEY_LEN,
            Self::P521 => P521_PUBLIC_KEY_LEN,
        }
    }

    /// Exact length of an encoded signature, in bytes.
    pub const fn signature_len(self) -> usize {
        match self {
            Self::Falcon512 => FALCON512_SIGNATURE_LEN,
            Self::LeanSphincs => SIG_SIZE,
            Self::SlhDsaSha2128s => SLH_DSA_SHA2_128S_SIGNATURE_LEN,
            Self::P521 => P521_SIGNATURE_LEN,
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
            Self::SlhDsaSha2128s => {
                let (Ok(public_key), Ok(signature)) = (
                    SlhDsaVerifyingKey::<Sha2_128s>::try_from(public_key),
                    SlhDsaSignature::<Sha2_128s>::try_from(signature),
                ) else {
                    return false;
                };
                public_key.try_verify_with_context(message.as_slice(), &[], &signature).is_ok()
            }
            Self::P521 => Self::verify_p521(public_key, message.as_slice(), signature),
        }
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
        assert_eq!(PqScheme::from_authenticator(Address::ZERO), None);
        assert_eq!(
            PqScheme::from_authenticator(address!("0x0000000000000000000000000000000000000204")),
            None
        );
        assert_eq!(PqScheme::from_id(0x00), None);
        assert_eq!(PqScheme::from_id(0x04), None);
        assert_eq!(PqScheme::from_id(0x06), None);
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
    }

    #[test]
    fn only_falcon_and_lean_sphincs_sign_blocks() {
        let signing: Vec<_> = PqScheme::ALL.into_iter().filter(|s| s.signs_blocks()).collect();
        assert_eq!(signing, [PqScheme::Falcon512, PqScheme::LeanSphincs]);
    }

    #[test]
    fn only_post_quantum_schemes_certify_epochs() {
        let certifying: Vec<_> =
            PqScheme::ALL.into_iter().filter(|s| s.certifies_epochs()).collect();
        assert_eq!(
            certifying,
            [PqScheme::Falcon512, PqScheme::LeanSphincs, PqScheme::SlhDsaSha2128s]
        );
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
