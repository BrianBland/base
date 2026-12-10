use std::fmt;

use alloy_primitives::{Address, B256};
use fn_dsa::{
    CryptoRng, DOMAIN_NONE, FN_DSA_LOGN_512, HASH_ID_RAW, KeyPairGenerator, KeyPairGenerator512,
    RngCore, RngError, SHAKE256, SigningKey, SigningKey512, sign_key_size,
};
use p521::ecdsa::{
    SigningKey as P521SigningKey, VerifyingKey as P521VerifyingKey, signature::RandomizedSigner,
};
use slh_dsa::{Sha2_128s, SigningKey as SlhDsaSigningKey};

use crate::PqScheme;

const FALCON512_KEYGEN_TAG: &[u8] = b"base-pq/falcon512/keygen";
const FALCON512_SIGN_TAG: &[u8] = b"base-pq/falcon512/sign";
const SLH_DSA_SHA2_128S_KEYGEN_TAG: &[u8] = b"base-pq/slh-dsa-sha2-128s/keygen";
const P521_KEYGEN_TAG: &[u8] = b"base-pq/p521/keygen";
const P521_SIGN_TAG: &[u8] = b"base-pq/p521/sign";

/// A local signing key (behind the `std` feature).
///
/// The secret material is never printed: `Debug` shows only the scheme and public key.
pub struct PqSigner {
    scheme: PqScheme,
    /// FN-DSA: the encoded signing key. leanSPHINCS: the 32-byte `SK.seed`. SLH-DSA: the 64-byte
    /// FIPS 205 private key. P-521: the 66-byte secret scalar.
    secret: Vec<u8>,
    public_key: Vec<u8>,
    /// SLH-DSA only: the same key in `mach205`'s form, which signs several times faster than
    /// `slh-dsa` with byte-identical output.
    #[cfg(feature = "mach205")]
    mach205: Option<Box<mach205::slh::SlhSigningKey<mach205::params::Sha2_128s>>>,
}

impl PqSigner {
    /// Deterministic: the same scheme and seed always give the same public key.
    pub fn from_seed(scheme: PqScheme, seed: [u8; 32]) -> Self {
        let (secret, public_key) = match scheme {
            PqScheme::Falcon512 => {
                let mut secret = vec![0; sign_key_size(FN_DSA_LOGN_512)];
                let mut public_key = vec![0; scheme.public_key_len()];
                KeyPairGenerator512::default().keygen(
                    FN_DSA_LOGN_512,
                    &mut ShakeRng::new(&[FALCON512_KEYGEN_TAG, &seed]),
                    &mut secret,
                    &mut public_key,
                );
                (secret, public_key)
            }
            PqScheme::LeanSphincs => {
                (seed.to_vec(), lean_sphincs::key_gen(&seed).to_bytes().to_vec())
            }
            PqScheme::SlhDsaSha2128s => {
                // FIPS 205 Algorithm 21 draws SK.seed, SK.prf, then PK.seed from the random source.
                let [mut sk_seed, mut sk_prf, mut pk_seed] = [[0; 16]; 3];
                let mut rng = ShakeRng::new(&[SLH_DSA_SHA2_128S_KEYGEN_TAG, &seed]);
                for part in [&mut sk_seed, &mut sk_prf, &mut pk_seed] {
                    rng.fill_bytes(part);
                }
                #[cfg(feature = "mach205")]
                {
                    let key =
                        mach205::slh::SlhSigningKey::keygen_parallel(sk_seed, sk_prf, pk_seed);
                    return Self {
                        scheme,
                        secret: key.sk_bytes().to_vec(),
                        public_key: key.pk_bytes().to_vec(),
                        mach205: Some(Box::new(key)),
                    };
                }
                #[cfg(not(feature = "mach205"))]
                {
                    use slh_dsa::signature::Keypair as _;

                    let key = SlhDsaSigningKey::<Sha2_128s>::slh_keygen_internal(
                        &sk_seed, &sk_prf, &pk_seed,
                    );
                    (key.to_bytes().to_vec(), key.verifying_key().to_bytes().to_vec())
                }
            }
            PqScheme::P521 => {
                let key = P521SigningKey::random(&mut ShakeRng::new(&[P521_KEYGEN_TAG, &seed]));
                (
                    key.to_bytes().to_vec(),
                    P521VerifyingKey::from(&key).to_encoded_point(true).as_bytes().to_vec(),
                )
            }
        };
        Self {
            scheme,
            secret,
            public_key,
            #[cfg(feature = "mach205")]
            mach205: None,
        }
    }

    /// The scheme this key signs under.
    pub const fn scheme(&self) -> PqScheme {
        self.scheme
    }

    /// The encoded public key, exactly [`PqScheme::public_key_len`] bytes.
    pub fn public_key(&self) -> &[u8] {
        &self.public_key
    }

    /// The account address of this key, see [`PqScheme::address`].
    pub fn address(&self) -> Address {
        self.scheme.address(&self.public_key)
    }

    /// Signs `message`, returning exactly [`PqScheme::signature_len`] bytes. Deterministic per key and
    /// message.
    pub fn sign(&self, message: &B256) -> Vec<u8> {
        match self.scheme {
            PqScheme::Falcon512 => {
                let mut signature = vec![0; self.scheme.signature_len()];
                SigningKey512::decode(&self.secret)
                    .expect("the signing key was produced by key generation")
                    .sign(
                        &mut ShakeRng::new(&[FALCON512_SIGN_TAG, &self.secret, message.as_slice()]),
                        &DOMAIN_NONE,
                        &HASH_ID_RAW,
                        message.as_slice(),
                        &mut signature,
                    )
                    .expect("signing a raw message into a buffer of the exact size succeeds");
                signature
            }
            PqScheme::LeanSphincs => {
                let secret =
                    self.secret.as_slice().try_into().expect("a leanSPHINCS secret is 32 bytes");
                lean_sphincs::sign(secret, &message.0).to_bytes().to_vec()
            }
            PqScheme::SlhDsaSha2128s => {
                #[cfg(feature = "mach205")]
                if let Some(key) = &self.mach205 {
                    // Pure, deterministic (`opt_rand = PK.seed`) signing with an empty context.
                    return key.sign_single_thread(&[], message.as_slice(), None);
                }
                SlhDsaSigningKey::<Sha2_128s>::try_from(self.secret.as_slice())
                    .expect("the private key was produced by key generation")
                    // `None` selects deterministic (not hedged) signing.
                    .try_sign_with_context(message.as_slice(), &[], None)
                    .expect("an empty context is valid")
                    .to_bytes()
                    .to_vec()
            }
            PqScheme::P521 => {
                let signature = P521SigningKey::from_slice(&self.secret)
                    .expect("the secret scalar was produced by key generation")
                    .sign_with_rng(
                        &mut ShakeRng::new(&[P521_SIGN_TAG, &self.secret, message.as_slice()]),
                        message.as_slice(),
                    );
                signature.normalize_s().unwrap_or(signature).to_bytes().to_vec()
            }
        }
    }
}

impl fmt::Debug for PqSigner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PqSigner")
            .field("scheme", &self.scheme)
            .field("address", &self.address())
            .finish_non_exhaustive()
    }
}

/// Deterministic random source for FN-DSA: the SHAKE256 output stream of its seed parts.
///
/// FN-DSA takes its randomness from an RNG; feeding it this stream is how [`PqSigner`] makes key
/// generation reproducible from a seed and signing deterministic per message.
pub struct ShakeRng(SHAKE256);

impl ShakeRng {
    /// Absorbs the concatenation of `parts` and switches to output mode.
    pub fn new(parts: &[&[u8]]) -> Self {
        let mut shake = SHAKE256::new();
        for part in parts {
            shake.inject(part);
        }
        shake.flip();
        Self(shake)
    }
}

impl fmt::Debug for ShakeRng {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShakeRng").finish_non_exhaustive()
    }
}

impl CryptoRng for ShakeRng {}

impl RngCore for ShakeRng {
    fn next_u32(&mut self) -> u32 {
        let mut bytes = [0; 4];
        self.fill_bytes(&mut bytes);
        u32::from_le_bytes(bytes)
    }

    fn next_u64(&mut self) -> u64 {
        let mut bytes = [0; 8];
        self.fill_bytes(&mut bytes);
        u64::from_le_bytes(bytes)
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        self.0.extract(dest);
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), RngError> {
        self.fill_bytes(dest);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::hex;

    use super::*;

    const SEED: [u8; 32] = [42; 32];

    fn flip_bit(bytes: &[u8], index: usize) -> Vec<u8> {
        let mut flipped = bytes.to_vec();
        flipped[index] ^= 1;
        flipped
    }

    #[test]
    fn signature_verifies() {
        for scheme in PqScheme::ALL {
            let signer = PqSigner::from_seed(scheme, SEED);
            let message = B256::repeat_byte(0xab);
            let signature = signer.sign(&message);
            assert_eq!(signer.scheme(), scheme);
            assert_eq!(signer.public_key().len(), scheme.public_key_len());
            assert_eq!(signature.len(), scheme.signature_len());
            assert!(scheme.verify(signer.public_key(), &message, &signature), "{scheme:?}");
        }
    }

    #[test]
    fn tampered_input_fails_verification() {
        for scheme in PqScheme::ALL {
            let signer = PqSigner::from_seed(scheme, SEED);
            let public_key = signer.public_key();
            let message = B256::repeat_byte(0xab);
            let signature = signer.sign(&message);

            let mut flipped_message = message;
            flipped_message[31] ^= 1;
            assert!(!scheme.verify(public_key, &flipped_message, &signature), "{scheme:?} message");
            for index in [0, signature.len() / 2, signature.len() - 1] {
                let flipped = flip_bit(&signature, index);
                assert!(!scheme.verify(public_key, &message, &flipped), "{scheme:?} sig[{index}]");
            }
            for index in [1, public_key.len() - 1] {
                let flipped = flip_bit(public_key, index);
                assert!(!scheme.verify(&flipped, &message, &signature), "{scheme:?} pk[{index}]");
            }
            let truncated = &signature[..signature.len() - 1];
            assert!(!scheme.verify(public_key, &message, truncated), "{scheme:?} truncated");
            let mut extended = signature.clone();
            extended.push(0);
            assert!(!scheme.verify(public_key, &message, &extended), "{scheme:?} extended");
            assert!(!scheme.verify(&[], &message, &signature), "{scheme:?} empty key");
        }
    }

    #[test]
    fn from_seed_is_deterministic() {
        for scheme in PqScheme::ALL {
            let signer = PqSigner::from_seed(scheme, SEED);
            assert_eq!(signer.public_key(), PqSigner::from_seed(scheme, SEED).public_key());
            assert_ne!(signer.public_key(), PqSigner::from_seed(scheme, [43; 32]).public_key());
            assert_eq!(signer.address(), scheme.address(signer.public_key()));
        }
    }

    #[test]
    fn signature_does_not_verify_under_the_other_scheme() {
        let message = B256::repeat_byte(0xcd);
        for (signing, other) in [
            (PqScheme::Falcon512, PqScheme::LeanSphincs),
            (PqScheme::LeanSphincs, PqScheme::Falcon512),
        ] {
            let signer = PqSigner::from_seed(signing, SEED);
            let other_signer = PqSigner::from_seed(other, SEED);
            let signature = signer.sign(&message);
            assert!(!other.verify(signer.public_key(), &message, &signature));
            assert!(!other.verify(other_signer.public_key(), &message, &signature));
        }
    }

    /// Upstream known answer: `SK.seed[i] = 37 i + 11` signing `m[i] = 7 i + 3`. Copied from
    /// leanVM `crates/lean_sphincs/tests/lean_sphincs/known_answer.hex` at rev
    /// `b813e6792f81be77b6b6bef8baae539a0426fe48` (public key, then signature).
    #[test]
    fn lean_sphincs_known_answer() {
        let mut lines = include_str!("../testdata/lean_sphincs_known_answer.hex").lines();
        let mut next = || hex::decode(lines.next().unwrap()).unwrap();
        let (public_key, signature) = (next(), next());
        let seed = core::array::from_fn(|i| (37 * i + 11) as u8);
        let message = B256::from(core::array::from_fn(|i| (7 * i + 3) as u8));

        let signer = PqSigner::from_seed(PqScheme::LeanSphincs, seed);
        assert_eq!(signer.public_key(), public_key.as_slice());
        assert_eq!(signer.sign(&message), signature);
        assert!(PqScheme::LeanSphincs.verify(&public_key, &message, &signature));
    }

    /// The `slh-dsa` key derivation and deterministic signatures are byte-identical to `fips205`,
    /// which earlier releases used, so existing seeds keep their keys and addresses.
    #[test]
    fn slh_dsa_matches_fips205() {
        use fips205::{
            slh_dsa_sha2_128s,
            traits::{KeyGen, SerDes, Signer},
        };

        let signer = PqSigner::from_seed(PqScheme::SlhDsaSha2128s, SEED);
        let (public_key, secret) =
            slh_dsa_sha2_128s::KG::try_keygen_with_rng(&mut ShakeRng::new(&[
                SLH_DSA_SHA2_128S_KEYGEN_TAG,
                &SEED,
            ]))
            .unwrap();
        assert_eq!(signer.public_key(), public_key.into_bytes());
        assert_eq!(signer.secret, secret.clone().into_bytes());

        let message = B256::repeat_byte(0xcd);
        let reference = secret
            .try_sign_with_rng(&mut ShakeRng::new(&[]), message.as_slice(), &[], false)
            .unwrap();
        assert_eq!(signer.sign(&message), reference);
    }

    /// `mach205` key generation and signing are byte-identical to `slh-dsa`, and `slh-dsa` (which
    /// all verification uses) accepts its signatures.
    #[cfg(feature = "mach205")]
    #[test]
    fn mach205_matches_slh_dsa() {
        use slh_dsa::signature::Keypair as _;

        for seed_byte in [0, 1, 42, 0xff] {
            let signer = PqSigner::from_seed(PqScheme::SlhDsaSha2128s, [seed_byte; 32]);
            assert!(signer.mach205.is_some());
            let reference =
                SlhDsaSigningKey::<Sha2_128s>::try_from(signer.secret.as_slice()).unwrap();
            assert_eq!(signer.public_key(), reference.verifying_key().to_bytes().as_slice());

            for message in [B256::ZERO, B256::repeat_byte(0xcd), B256::repeat_byte(seed_byte)] {
                let signature = signer.sign(&message);
                let expected = reference
                    .try_sign_with_context(message.as_slice(), &[], None)
                    .unwrap()
                    .to_bytes();
                assert_eq!(signature, expected.as_slice());
                assert!(PqScheme::SlhDsaSha2128s.verify(signer.public_key(), &message, &signature));
            }
        }
    }

    #[test]
    fn debug_omits_secret_material() {
        for scheme in PqScheme::ALL {
            let signer = PqSigner::from_seed(scheme, SEED);
            let debug = format!("{signer:?}");
            let secret_prefix = format!("{:?}", &signer.secret[..8]);
            let secret_prefix = secret_prefix.trim_end_matches(']');
            assert!(!debug.contains(secret_prefix), "{scheme:?}: {debug}");
        }
    }
}
