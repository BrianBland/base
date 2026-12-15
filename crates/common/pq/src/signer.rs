use std::fmt;

use alloy_primitives::{Address, B256};
use faest::{
    ByteEncoding, FAEST128fSignature, FAEST128fSigningKey, FAEST128sSignature, FAEST128sSigningKey,
    Keypair as _, Signer as _,
};
use fips204::{
    ml_dsa_44, ml_dsa_65, ml_dsa_87,
    traits::{KeyGen, SerDes, Signer as MlDsaSigner},
};
use fn_dsa::{
    CryptoRng, DOMAIN_NONE, FN_DSA_LOGN_512, HASH_ID_RAW, KeyPairGenerator, KeyPairGenerator512,
    RngCore, RngError, SHAKE256, SigningKey, SigningKey512, sign_key_size,
};
use p521::ecdsa::{
    SigningKey as P521SigningKey, VerifyingKey as P521VerifyingKey, signature::RandomizedSigner,
};
use slh_dsa::{
    ParameterSet, Sha2_128f, Sha2_128s, Shake128f, Shake128s, SigningKey as SlhDsaSigningKey,
};

use crate::PqScheme;

const FALCON512_KEYGEN_TAG: &[u8] = b"base-pq/falcon512/keygen";
const FALCON512_SIGN_TAG: &[u8] = b"base-pq/falcon512/sign";
const SLH_DSA_SHA2_128S_KEYGEN_TAG: &[u8] = b"base-pq/slh-dsa-sha2-128s/keygen";
const SLH_DSA_SHA2_128F_KEYGEN_TAG: &[u8] = b"base-pq/slh-dsa-sha2-128f/keygen";
const SLH_DSA_SHAKE_128S_KEYGEN_TAG: &[u8] = b"base-pq/slh-dsa-shake-128s/keygen";
const SLH_DSA_SHAKE_128F_KEYGEN_TAG: &[u8] = b"base-pq/slh-dsa-shake-128f/keygen";
const P521_KEYGEN_TAG: &[u8] = b"base-pq/p521/keygen";
const P521_SIGN_TAG: &[u8] = b"base-pq/p521/sign";
const ML_DSA_44_KEYGEN_TAG: &[u8] = b"base-pq/ml-dsa-44/keygen";
const ML_DSA_65_KEYGEN_TAG: &[u8] = b"base-pq/ml-dsa-65/keygen";
const ML_DSA_87_KEYGEN_TAG: &[u8] = b"base-pq/ml-dsa-87/keygen";
const FAEST_128S_KEYGEN_TAG: &[u8] = b"base-pq/faest-128s/keygen";
const FAEST_128F_KEYGEN_TAG: &[u8] = b"base-pq/faest-128f/keygen";
/// FIPS 204 deterministic signing: the per-signature randomness `rnd` is all zeros.
const ML_DSA_DETERMINISTIC_RND: [u8; 32] = [0; 32];

/// Top hypertree layers [`PqSigner::from_seed_with_threads`] caches for the SLH-DSA-128s sets
/// (`d = 7` layers of 512 leaves): the depth `mach205`'s benchmarks measure as fastest.
#[cfg(feature = "mach205")]
const SLH_DSA_128S_CACHE_DEPTH: usize = 2;
/// Top hypertree layers [`PqSigner::from_seed_with_threads`] caches for the SLH-DSA-128f sets
/// (`d = 22` layers of 8 leaves): the depth `mach205`'s benchmarks measure as fastest.
#[cfg(feature = "mach205")]
const SLH_DSA_128F_CACHE_DEPTH: usize = 5;

/// `mach205` signing of a message with a key it captured: pure, deterministic, empty context.
#[cfg(feature = "mach205")]
type Mach205Sign = Box<dyn Fn(&[u8]) -> Vec<u8> + Send + Sync>;

/// A local signing key (behind the `std` feature).
///
/// The secret material is never printed: `Debug` shows only the scheme and public key.
pub struct PqSigner {
    scheme: PqScheme,
    /// FN-DSA: the encoded signing key. leanSPHINCS: the 32-byte `SK.seed`. SLH-DSA: the 64-byte
    /// FIPS 205 private key. ML-DSA: the FIPS 204 encoded private key. FAEST: the 32-byte secret
    /// key, `owf_input || owf_key`. P-521: the 66-byte secret scalar.
    secret: Vec<u8>,
    public_key: Vec<u8>,
    /// SLH-DSA only: signing with the same key in `mach205`'s form, several times faster than
    /// `slh-dsa` with byte-identical output: single-threaded from [`Self::from_seed`], on a
    /// persistent thread pool with a cached hypertree from [`Self::from_seed_with_threads`].
    #[cfg(feature = "mach205")]
    mach205: Option<Mach205Sign>,
}

impl PqSigner {
    /// Default thread count of [`Self::from_seed_with_threads`].
    pub const DEFAULT_SIGN_THREADS: usize = 8;
    /// Whether this build signs SLH-DSA with `mach205` (the `mach205` feature) rather than
    /// `slh-dsa`. Signatures are byte-identical either way.
    pub const FAST_SLH_DSA: bool = cfg!(feature = "mach205");

    /// Deterministic: the same scheme and seed always give the same public key.
    pub fn from_seed(scheme: PqScheme, seed: [u8; 32]) -> Self {
        Self::from_seed_inner(scheme, seed, None)
    }

    /// Like [`Self::from_seed`], for a key that signs often (each block or handshake): with the
    /// `mach205` feature, an SLH-DSA key signs on a persistent pool of `sign_threads` threads (0
    /// or 1 signs on the calling thread) with the top hypertree layers cached. Building them takes
    /// one to several hundred milliseconds here, once, so signing skips those layers. Same key and
    /// byte-identical signatures as [`Self::from_seed`]; every other scheme, or a build without
    /// `mach205`, ignores `sign_threads`.
    pub fn from_seed_with_threads(scheme: PqScheme, seed: [u8; 32], sign_threads: usize) -> Self {
        Self::from_seed_inner(scheme, seed, Some(sign_threads))
    }

    fn from_seed_inner(scheme: PqScheme, seed: [u8; 32], sign_threads: Option<usize>) -> Self {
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
            PqScheme::SlhDsaSha2128s
            | PqScheme::SlhDsaSha2128f
            | PqScheme::SlhDsaShake128s
            | PqScheme::SlhDsaShake128f => {
                return Self::slh_dsa_from_seed(scheme, &seed, sign_threads);
            }
            PqScheme::P521 => {
                let key = P521SigningKey::random(&mut ShakeRng::new(&[P521_KEYGEN_TAG, &seed]));
                (
                    key.to_bytes().to_vec(),
                    P521VerifyingKey::from(&key).to_encoded_point(true).as_bytes().to_vec(),
                )
            }
            PqScheme::MlDsa44 => Self::ml_dsa_keygen::<ml_dsa_44::KG>(ML_DSA_44_KEYGEN_TAG, &seed),
            PqScheme::MlDsa65 => Self::ml_dsa_keygen::<ml_dsa_65::KG>(ML_DSA_65_KEYGEN_TAG, &seed),
            PqScheme::MlDsa87 => Self::ml_dsa_keygen::<ml_dsa_87::KG>(ML_DSA_87_KEYGEN_TAG, &seed),
            PqScheme::Faest128s => {
                let secret = Self::faest_secret(FAEST_128S_KEYGEN_TAG, &seed);
                let key = FAEST128sSigningKey::try_from(secret.as_slice())
                    .expect("key generation draws a valid FAEST key");
                (secret.to_vec(), key.verifying_key().to_vec())
            }
            PqScheme::Faest128f => {
                let secret = Self::faest_secret(FAEST_128F_KEYGEN_TAG, &seed);
                let key = FAEST128fSigningKey::try_from(secret.as_slice())
                    .expect("key generation draws a valid FAEST key");
                (secret.to_vec(), key.verifying_key().to_vec())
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

    /// SLH-DSA key generation: FIPS 205 Algorithm 21 draws `SK.seed`, `SK.prf`, then `PK.seed`
    /// from the random source, here the scheme's tagged SHAKE256 stream of `seed`.
    fn slh_dsa_from_seed(scheme: PqScheme, seed: &[u8; 32], sign_threads: Option<usize>) -> Self {
        let tag = match scheme {
            PqScheme::SlhDsaSha2128s => SLH_DSA_SHA2_128S_KEYGEN_TAG,
            PqScheme::SlhDsaSha2128f => SLH_DSA_SHA2_128F_KEYGEN_TAG,
            PqScheme::SlhDsaShake128s => SLH_DSA_SHAKE_128S_KEYGEN_TAG,
            _ => SLH_DSA_SHAKE_128F_KEYGEN_TAG,
        };
        let [mut sk_seed, mut sk_prf, mut pk_seed] = [[0; 16]; 3];
        let mut rng = ShakeRng::new(&[tag, seed]);
        for part in [&mut sk_seed, &mut sk_prf, &mut pk_seed] {
            rng.fill_bytes(part);
        }
        #[cfg(feature = "mach205")]
        {
            let (secret, public_key, sign) =
                Self::mach205_keygen(scheme, sk_seed, sk_prf, pk_seed, sign_threads);
            Self { scheme, secret, public_key, mach205: Some(sign) }
        }
        #[cfg(not(feature = "mach205"))]
        {
            // `slh-dsa` signs on the calling thread only.
            let _ = sign_threads;
            let (secret, public_key) = match scheme {
                PqScheme::SlhDsaSha2128s => {
                    Self::slh_dsa_keygen::<Sha2_128s>(&sk_seed, &sk_prf, &pk_seed)
                }
                PqScheme::SlhDsaSha2128f => {
                    Self::slh_dsa_keygen::<Sha2_128f>(&sk_seed, &sk_prf, &pk_seed)
                }
                PqScheme::SlhDsaShake128s => {
                    Self::slh_dsa_keygen::<Shake128s>(&sk_seed, &sk_prf, &pk_seed)
                }
                _ => Self::slh_dsa_keygen::<Shake128f>(&sk_seed, &sk_prf, &pk_seed),
            };
            Self { scheme, secret, public_key }
        }
    }

    /// The `mach205` form of an SLH-DSA key: its FIPS 205 private and public keys and a signing
    /// closure, single-threaded without `sign_threads`, else on a persistent pool with a cached
    /// hypertree.
    #[cfg(feature = "mach205")]
    fn mach205_keygen(
        scheme: PqScheme,
        sk_seed: [u8; 16],
        sk_prf: [u8; 16],
        pk_seed: [u8; 16],
        sign_threads: Option<usize>,
    ) -> (Vec<u8>, Vec<u8>, Mach205Sign) {
        use std::sync::{Mutex, PoisonError};

        use mach205::{
            params::{Sha2_128f as Mach128f, Sha2_128s as Mach128s},
            pool::FastPool,
            slh::{CachedHypertree, SlhSigningKey},
            slh_shake::{CachedHypertreeShake, ShakeSigningKey},
        };

        // `mach205` names one geometry type per size; the key type selects SHA2 or SHAKE. The
        // pool runs one job at a time, so concurrent signers take turns on its lock.
        macro_rules! keygen {
            ($key:ty, $cache:ident, $depth:expr, |$k:ident, $pool:ident, $m:ident, $c:ident| $sign:expr) => {{
                let key = <$key>::keygen_parallel(sk_seed, sk_prf, pk_seed);
                let (secret, public_key) = (key.sk_bytes().to_vec(), key.pk_bytes().to_vec());
                let sign: Mach205Sign = match sign_threads {
                    None => Box::new(move |message| key.sign_single_thread(&[], message, None)),
                    Some(threads) => {
                        let pool = FastPool::new(threads.max(1));
                        // A one-thread pool would build the cache serially; `build` uses a
                        // temporary pool of up to ten threads instead.
                        let cache = if threads > 1 {
                            $cache::build_with_pool(&key, $depth, &pool)
                        } else {
                            $cache::build(&key, $depth)
                        };
                        let pool = Mutex::new(pool);
                        Box::new(move |$m: &[u8]| {
                            let $pool = pool.lock().unwrap_or_else(PoisonError::into_inner);
                            let ($k, $c) = (&key, &cache);
                            $sign
                        })
                    }
                };
                (secret, public_key, sign)
            }};
        }

        match scheme {
            PqScheme::SlhDsaSha2128s => keygen!(
                SlhSigningKey::<Mach128s>,
                CachedHypertree,
                SLH_DSA_128S_CACHE_DEPTH,
                |key, pool, message, cache| key.sign_fast_pool_cached(
                    &pool,
                    &[],
                    message,
                    None,
                    cache
                )
            ),
            PqScheme::SlhDsaSha2128f => keygen!(
                SlhSigningKey::<Mach128f>,
                CachedHypertree,
                SLH_DSA_128F_CACHE_DEPTH,
                |key, pool, message, cache| key.sign_fast_pool_cached(
                    &pool,
                    &[],
                    message,
                    None,
                    cache
                )
            ),
            PqScheme::SlhDsaShake128s => keygen!(
                ShakeSigningKey::<Mach128s>,
                CachedHypertreeShake,
                SLH_DSA_128S_CACHE_DEPTH,
                |key, pool, message, cache| key.sign_fast_pool(
                    &pool,
                    &[],
                    message,
                    None,
                    Some(cache)
                )
            ),
            _ => keygen!(
                ShakeSigningKey::<Mach128f>,
                CachedHypertreeShake,
                SLH_DSA_128F_CACHE_DEPTH,
                |key, pool, message, cache| key.sign_fast_pool(
                    &pool,
                    &[],
                    message,
                    None,
                    Some(cache)
                )
            ),
        }
    }

    #[cfg(not(feature = "mach205"))]
    fn slh_dsa_keygen<P: ParameterSet>(
        sk_seed: &[u8],
        sk_prf: &[u8],
        pk_seed: &[u8],
    ) -> (Vec<u8>, Vec<u8>) {
        let key = SlhDsaSigningKey::<P>::slh_keygen_internal(sk_seed, sk_prf, pk_seed);
        (key.to_bytes().to_vec(), key.verifying_key().to_bytes().to_vec())
    }

    /// ML-DSA key generation from the 32-byte seed `ξ` (FIPS 204 Algorithm 6), drawn from the
    /// scheme's tagged SHAKE256 stream of `seed`.
    fn ml_dsa_keygen<K>(tag: &[u8], seed: &[u8; 32]) -> (Vec<u8>, Vec<u8>)
    where
        K: KeyGen,
        K::PublicKey: SerDes,
        K::PrivateKey: SerDes,
        <K::PublicKey as SerDes>::ByteArray: AsRef<[u8]>,
        <K::PrivateKey as SerDes>::ByteArray: AsRef<[u8]>,
    {
        let mut xi = [0; 32];
        ShakeRng::new(&[tag, seed]).fill_bytes(&mut xi);
        let (public_key, secret) = K::keygen_from_seed(&xi);
        (secret.into_bytes().as_ref().to_vec(), public_key.into_bytes().as_ref().to_vec())
    }

    /// FAEST key generation, drawing like the `faest` crate's own: the 16-byte AES key until its
    /// first byte's two low bits are not both set (FAEST requires it), then the 16-byte AES input.
    fn faest_secret(tag: &[u8], seed: &[u8; 32]) -> [u8; 32] {
        let mut rng = ShakeRng::new(&[tag, seed]);
        let mut owf_key = [0; 16];
        loop {
            rng.fill_bytes(&mut owf_key);
            if owf_key[0] & 0b11 != 0b11 {
                break;
            }
        }
        let mut secret = [0; 32];
        rng.fill_bytes(&mut secret[..16]);
        secret[16..].copy_from_slice(&owf_key);
        secret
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
            PqScheme::SlhDsaSha2128s => self.sign_slh_dsa::<Sha2_128s>(message),
            PqScheme::SlhDsaSha2128f => self.sign_slh_dsa::<Sha2_128f>(message),
            PqScheme::SlhDsaShake128s => self.sign_slh_dsa::<Shake128s>(message),
            PqScheme::SlhDsaShake128f => self.sign_slh_dsa::<Shake128f>(message),
            PqScheme::P521 => {
                let signature = P521SigningKey::from_slice(&self.secret)
                    .expect("the secret scalar was produced by key generation")
                    .sign_with_rng(
                        &mut ShakeRng::new(&[P521_SIGN_TAG, &self.secret, message.as_slice()]),
                        message.as_slice(),
                    );
                signature.normalize_s().unwrap_or(signature).to_bytes().to_vec()
            }
            PqScheme::MlDsa44 => self.sign_ml_dsa::<ml_dsa_44::PrivateKey>(message.as_slice()),
            PqScheme::MlDsa65 => self.sign_ml_dsa::<ml_dsa_65::PrivateKey>(message.as_slice()),
            PqScheme::MlDsa87 => self.sign_ml_dsa::<ml_dsa_87::PrivateKey>(message.as_slice()),
            PqScheme::Faest128s => {
                let signature: FAEST128sSignature =
                    FAEST128sSigningKey::try_from(self.secret.as_slice())
                        .expect("the secret key was produced by key generation")
                        .sign(message.as_slice());
                signature.as_ref().to_vec()
            }
            PqScheme::Faest128f => {
                let signature: FAEST128fSignature =
                    FAEST128fSigningKey::try_from(self.secret.as_slice())
                        .expect("the secret key was produced by key generation")
                        .sign(message.as_slice());
                signature.as_ref().to_vec()
            }
        }
    }

    /// Pure, deterministic (`opt_rand = PK.seed`) SLH-DSA signing with an empty context.
    fn sign_slh_dsa<P: ParameterSet>(&self, message: &B256) -> Vec<u8> {
        #[cfg(feature = "mach205")]
        if let Some(sign) = &self.mach205 {
            return sign(message.as_slice());
        }
        SlhDsaSigningKey::<P>::try_from(self.secret.as_slice())
            .expect("the private key was produced by key generation")
            // `None` selects deterministic (not hedged) signing.
            .try_sign_with_context(message.as_slice(), &[], None)
            .expect("an empty context is valid")
            .to_bytes()
            .to_vec()
    }

    /// Pure, deterministic ML-DSA signing with an empty context.
    fn sign_ml_dsa<K>(&self, message: &[u8]) -> Vec<u8>
    where
        K: SerDes + MlDsaSigner,
        K::ByteArray: for<'a> TryFrom<&'a [u8]>,
        K::Signature: AsRef<[u8]>,
    {
        let Ok(secret) = K::ByteArray::try_from(self.secret.as_slice()) else {
            unreachable!("the private key was produced by key generation");
        };
        K::try_from_bytes(secret)
            .expect("the private key was produced by key generation")
            .try_sign_with_seed(&ML_DSA_DETERMINISTIC_RND, message, &[])
            .expect("an empty context is valid")
            .as_ref()
            .to_vec()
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
    use alloy_primitives::{hex, keccak256};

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
    /// which earlier releases used for SLH-DSA-SHA2-128s, so existing seeds keep their keys and
    /// addresses; the other SLH-DSA sets are checked against it the same way.
    #[test]
    fn slh_dsa_matches_fips205() {
        use fips205::traits::{KeyGen, SerDes, Signer};

        macro_rules! check {
            ($scheme:expr, $tag:expr, $set:ident) => {{
                let signer = PqSigner::from_seed($scheme, SEED);
                let (public_key, secret) =
                    fips205::$set::KG::try_keygen_with_rng(&mut ShakeRng::new(&[$tag, &SEED]))
                        .unwrap();
                assert_eq!(signer.public_key(), public_key.into_bytes(), "{:?}", $scheme);
                assert_eq!(signer.secret, secret.clone().into_bytes(), "{:?}", $scheme);

                let message = B256::repeat_byte(0xcd);
                let reference = secret
                    .try_sign_with_rng(&mut ShakeRng::new(&[]), message.as_slice(), &[], false)
                    .unwrap();
                assert_eq!(signer.sign(&message), reference, "{:?}", $scheme);
            }};
        }

        check!(PqScheme::SlhDsaSha2128s, SLH_DSA_SHA2_128S_KEYGEN_TAG, slh_dsa_sha2_128s);
        check!(PqScheme::SlhDsaSha2128f, SLH_DSA_SHA2_128F_KEYGEN_TAG, slh_dsa_sha2_128f);
        check!(PqScheme::SlhDsaShake128s, SLH_DSA_SHAKE_128S_KEYGEN_TAG, slh_dsa_shake_128s);
        check!(PqScheme::SlhDsaShake128f, SLH_DSA_SHAKE_128F_KEYGEN_TAG, slh_dsa_shake_128f);
    }

    /// Signing an NIST ACVP deterministic `sigGen` vector's private key (pure, empty context; see
    /// `scheme.rs`) reproduces its signature, and key generation derives `ξ` from the tagged seed.
    #[test]
    fn ml_dsa_signing_matches_acvp_and_fips204() {
        use fips204::traits::KeyGen;

        for (scheme, vectors, tag) in [
            (
                PqScheme::MlDsa44,
                include_str!("../testdata/ml_dsa_44_acvp.hex"),
                ML_DSA_44_KEYGEN_TAG,
            ),
            (
                PqScheme::MlDsa65,
                include_str!("../testdata/ml_dsa_65_acvp.hex"),
                ML_DSA_65_KEYGEN_TAG,
            ),
            (
                PqScheme::MlDsa87,
                include_str!("../testdata/ml_dsa_87_acvp.hex"),
                ML_DSA_87_KEYGEN_TAG,
            ),
        ] {
            let vectors: Vec<_> = vectors.lines().map(|line| hex::decode(line).unwrap()).collect();
            let (secret, message, signature) = (&vectors[3], &vectors[4], &vectors[5]);
            let signer = PqSigner { secret: secret.clone(), ..PqSigner::from_seed(scheme, SEED) };
            // The vector's message is not 32 bytes, so it is signed below `sign`.
            let acvp = match scheme {
                PqScheme::MlDsa44 => signer.sign_ml_dsa::<ml_dsa_44::PrivateKey>(message),
                PqScheme::MlDsa65 => signer.sign_ml_dsa::<ml_dsa_65::PrivateKey>(message),
                _ => signer.sign_ml_dsa::<ml_dsa_87::PrivateKey>(message),
            };
            assert_eq!(&acvp, signature, "{scheme:?}");

            let mut xi = [0; 32];
            ShakeRng::new(&[tag, &SEED]).fill_bytes(&mut xi);
            let expected = match scheme {
                PqScheme::MlDsa44 => ml_dsa_44::KG::keygen_from_seed(&xi).0.into_bytes().to_vec(),
                PqScheme::MlDsa65 => ml_dsa_65::KG::keygen_from_seed(&xi).0.into_bytes().to_vec(),
                _ => ml_dsa_87::KG::keygen_from_seed(&xi).0.into_bytes().to_vec(),
            };
            assert_eq!(PqSigner::from_seed(scheme, SEED).public_key(), expected, "{scheme:?}");
        }
    }

    /// Regression vector: the `faest` crate's own tests check the NIST submission known answers,
    /// and this pins the key derivation from a seed and the deterministic signature, so a change
    /// in either (or in the crate's output) fails here.
    #[test]
    fn faest_signatures_are_deterministic_and_pinned() {
        let message = B256::repeat_byte(0xcd);
        for (scheme, public_key, signature_hash) in [
            (
                PqScheme::Faest128s,
                hex!("a3f6976e276b5c91be1248c4721a5ebc3cce2ece626479c6b1186b7e33ca4588"),
                hex!("4182655445510d9e5294de44ab2b821f89a525d47f853d5465d684a377a19e61"),
            ),
            (
                PqScheme::Faest128f,
                hex!("9ec24e2608ff268320bff31b1a1f2143b5ee803b398709650911669e494691bb"),
                hex!("3efbf5ae6dbeb8b0b1072042a596c925d6135448e4ffd14ddb88c75b9e141c15"),
            ),
        ] {
            let signer = PqSigner::from_seed(scheme, SEED);
            assert_eq!(signer.public_key(), public_key, "{scheme:?}");
            let signature = signer.sign(&message);
            assert_eq!(signature, signer.sign(&message), "{scheme:?}");
            assert_eq!(keccak256(&signature), signature_hash, "{scheme:?}");
        }
    }

    /// `mach205` key generation and signing are byte-identical to `slh-dsa`, and `slh-dsa` (which
    /// all verification uses) accepts its signatures, for every SLH-DSA set.
    #[cfg(feature = "mach205")]
    #[test]
    fn mach205_matches_slh_dsa() {
        fn check<P: ParameterSet>(scheme: PqScheme) {
            for seed_byte in [0, 1, 42, 0xff] {
                let signer = PqSigner::from_seed(scheme, [seed_byte; 32]);
                assert!(signer.mach205.is_some());
                let reference = SlhDsaSigningKey::<P>::try_from(signer.secret.as_slice()).unwrap();
                assert_eq!(
                    signer.public_key(),
                    reference.verifying_key().to_bytes().as_slice(),
                    "{scheme:?}"
                );

                for message in [B256::ZERO, B256::repeat_byte(0xcd), B256::repeat_byte(seed_byte)] {
                    let signature = signer.sign(&message);
                    let expected = reference
                        .try_sign_with_context(message.as_slice(), &[], None)
                        .unwrap()
                        .to_bytes();
                    assert_eq!(signature, expected.as_slice(), "{scheme:?}");
                    assert!(scheme.verify(signer.public_key(), &message, &signature));
                }
            }
        }

        check::<Sha2_128s>(PqScheme::SlhDsaSha2128s);
        check::<Sha2_128f>(PqScheme::SlhDsaSha2128f);
        check::<Shake128s>(PqScheme::SlhDsaShake128s);
        check::<Shake128f>(PqScheme::SlhDsaShake128f);
    }

    /// The pooled, cached `mach205` signer gives the same key and byte-identical signatures as
    /// `slh-dsa` for every SLH-DSA set at any thread count, including the single-thread setting.
    #[cfg(feature = "mach205")]
    #[test]
    fn mach205_pooled_signing_matches_slh_dsa_at_any_thread_count() {
        fn check<P: ParameterSet>(scheme: PqScheme) {
            let reference = PqSigner::from_seed(scheme, SEED);
            let key = SlhDsaSigningKey::<P>::try_from(reference.secret.as_slice()).unwrap();
            let messages = [B256::ZERO, B256::repeat_byte(0xcd)];
            let expected: Vec<_> = messages
                .iter()
                .map(|message| {
                    key.try_sign_with_context(message.as_slice(), &[], None).unwrap().to_bytes()
                })
                .collect();
            for threads in [0, 1, 4] {
                let signer = PqSigner::from_seed_with_threads(scheme, SEED, threads);
                assert_eq!(signer.public_key(), reference.public_key(), "{scheme:?}");
                for (message, expected) in messages.iter().zip(&expected) {
                    let signature = signer.sign(message);
                    assert_eq!(signature, expected.as_slice(), "{scheme:?} {threads} threads");
                }
            }
        }

        check::<Sha2_128s>(PqScheme::SlhDsaSha2128s);
        check::<Sha2_128f>(PqScheme::SlhDsaSha2128f);
        check::<Shake128s>(PqScheme::SlhDsaShake128s);
        check::<Shake128f>(PqScheme::SlhDsaShake128f);
    }

    /// The pooled signer is shared across threads (handshakes sign concurrently): concurrent
    /// signatures stay correct.
    #[cfg(feature = "mach205")]
    #[test]
    fn mach205_pooled_signer_signs_concurrently() {
        let signer = PqSigner::from_seed_with_threads(PqScheme::SlhDsaSha2128f, SEED, 2);
        let reference = PqSigner::from_seed(PqScheme::SlhDsaSha2128f, SEED);
        std::thread::scope(|scope| {
            for byte in 0..4 {
                let (signer, reference) = (&signer, &reference);
                scope.spawn(move || {
                    let message = B256::repeat_byte(byte);
                    assert_eq!(signer.sign(&message), reference.sign(&message));
                });
            }
        });
    }

    /// Without pooled signing to set up, the thread count changes nothing.
    #[test]
    fn from_seed_with_threads_gives_the_same_key_for_every_other_scheme() {
        for scheme in PqScheme::ALL.into_iter().filter(|scheme| !scheme.is_slh_dsa()) {
            let signer = PqSigner::from_seed_with_threads(scheme, SEED, 4);
            let reference = PqSigner::from_seed(scheme, SEED);
            assert_eq!(signer.public_key(), reference.public_key(), "{scheme:?}");
            let message = B256::repeat_byte(0xcd);
            assert_eq!(signer.sign(&message), reference.sign(&message), "{scheme:?}");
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
