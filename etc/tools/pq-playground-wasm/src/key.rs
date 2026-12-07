use alloy_primitives::{Address, B256, Bytes};
use base_common_consensus::{TxBaseConstants, TxBaseSigned};
use base_common_pq::{PqScheme, PqSigner};
use coins_bip39::{English, Mnemonic};
use k256::ecdsa::SigningKey;
use serde::{Deserialize, Serialize};

use crate::PlaygroundError;

/// A signature scheme the playground can generate keys for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaygroundScheme {
    /// secp256k1, the scheme of every existing Ethereum account.
    Secp256k1,
    /// Falcon FN-DSA-512.
    Falcon512,
    /// leanSPHINCS.
    LeanSphincs,
}

/// A throwaway devnet key held in memory.
#[derive(Debug)]
pub enum PlaygroundKey {
    /// A secp256k1 key.
    Secp256k1(SigningKey),
    /// A Falcon-512 or leanSPHINCS key.
    Pq(PqSigner),
}

impl PlaygroundKey {
    /// Length of a secp256k1 `r || s || v` signature.
    pub const SECP256K1_SIGNATURE_LEN: usize = 65;

    /// Builds the verify-precompile address and input for this PQ key.
    pub fn precompile_input(&self, hash: B256) -> Result<(Address, Bytes), PlaygroundError> {
        let pq = self.pq()?;
        Ok((
            pq.scheme().authenticator(),
            [hash.as_slice(), pq.public_key(), &pq.sign(&hash)].concat().into(),
        ))
    }

    pub(super) fn tx_auth(&self, hash: Option<B256>, named: bool, corrupt: bool) -> Bytes {
        let mut signature =
            hash.map_or_else(|| vec![0; self.signature_len()].into(), |hash| self.sign(&hash));
        if corrupt {
            let mut bytes = signature.to_vec();
            bytes[0] ^= 1;
            signature = bytes.into();
        }
        match self {
            Self::Secp256k1(_) if named => {
                [TxBaseConstants::K1_AUTHENTICATOR.as_slice(), &signature].concat().into()
            }
            Self::Secp256k1(_) => signature,
            Self::Pq(signer) => {
                [signer.scheme().authenticator().as_slice(), signer.public_key(), &signature]
                    .concat()
                    .into()
            }
        }
    }

    /// The key for `scheme` derived from `seed`. A secp256k1 key uses `seed` as its secret scalar.
    ///
    /// # Errors
    /// [`PlaygroundError::InvalidSecp256k1Seed`] when a secp256k1 seed is zero or not below the curve
    /// order.
    pub fn from_seed(scheme: PlaygroundScheme, seed: [u8; 32]) -> Result<Self, PlaygroundError> {
        let pq = match scheme {
            PlaygroundScheme::Secp256k1 => {
                return SigningKey::from_slice(&seed)
                    .map(Self::Secp256k1)
                    .map_err(|_| PlaygroundError::InvalidSecp256k1Seed);
            }
            PlaygroundScheme::Falcon512 => PqScheme::Falcon512,
            PlaygroundScheme::LeanSphincs => PqScheme::LeanSphincs,
        };
        Ok(Self::Pq(PqSigner::from_seed(pq, seed)))
    }

    /// The secp256k1 key of a BIP-39 English `mnemonic` (no passphrase) at `m/44'/60'/0'/0/{index}`.
    ///
    /// # Errors
    /// [`PlaygroundError::Mnemonic`] when the phrase has unknown words, a wrong length or a bad checksum.
    pub fn from_mnemonic(mnemonic: &str, index: u32) -> Result<Self, PlaygroundError> {
        let phrase = mnemonic.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        let path = format!("m/44'/60'/0'/0/{index}");
        let key = Mnemonic::<English>::new_from_phrase(&phrase)
            .and_then(|mnemonic| mnemonic.derive_key(path.as_str(), None))
            .map_err(|error| PlaygroundError::Mnemonic(error.to_string()))?;
        Ok(Self::Secp256k1(AsRef::<SigningKey>::as_ref(&key).clone()))
    }

    /// The scheme this key signs under.
    pub const fn scheme(&self) -> PlaygroundScheme {
        match self {
            Self::Secp256k1(_) => PlaygroundScheme::Secp256k1,
            Self::Pq(signer) => match signer.scheme() {
                PqScheme::Falcon512 => PlaygroundScheme::Falcon512,
                PqScheme::LeanSphincs => PlaygroundScheme::LeanSphincs,
                PqScheme::SlhDsaSha2128s | PqScheme::P521 => {
                    panic!("the playground creates only Falcon-512 and leanSPHINCS keys")
                }
            },
        }
    }

    /// The account this key controls.
    pub fn address(&self) -> Address {
        match self {
            Self::Secp256k1(key) => Address::from_public_key(key.verifying_key()),
            Self::Pq(signer) => signer.address(),
        }
    }

    /// The public key: SEC1-compressed (33 bytes) for secp256k1, the scheme's encoding otherwise.
    pub fn public_key(&self) -> Bytes {
        match self {
            Self::Secp256k1(key) => {
                Bytes::copy_from_slice(key.verifying_key().to_encoded_point(true).as_bytes())
            }
            Self::Pq(signer) => Bytes::copy_from_slice(signer.public_key()),
        }
    }

    /// Exact length of a signature by this key.
    pub const fn signature_len(&self) -> usize {
        match self {
            Self::Secp256k1(_) => Self::SECP256K1_SIGNATURE_LEN,
            Self::Pq(signer) => signer.scheme().signature_len(),
        }
    }

    /// Signs `hash`: `r || s || v` with low `s` and `v` in `{27, 28}` for secp256k1.
    pub fn sign(&self, hash: &B256) -> Bytes {
        match self {
            Self::Secp256k1(key) => {
                let (signature, recovery_id) = key
                    .sign_prehash_recoverable(hash.as_slice())
                    .expect("a 32-byte prehash always signs");
                let mut out = signature.to_bytes().to_vec();
                out.push(recovery_id.to_byte() + 27);
                out.into()
            }
            Self::Pq(signer) => signer.sign(hash).into(),
        }
    }

    /// Whether `signature` is this key's signature over `hash`.
    pub fn verify(&self, hash: &B256, signature: &[u8]) -> bool {
        match self {
            Self::Secp256k1(_) => TxBaseSigned::recover_raw_k1(*hash, signature)
                .is_ok_and(|signer| signer == self.address()),
            Self::Pq(signer) => signer.scheme().verify(signer.public_key(), hash, signature),
        }
    }

    /// The PQ signer, for requests that need one.
    ///
    /// # Errors
    /// [`PlaygroundError::WrongScheme`] for a secp256k1 key.
    pub const fn pq(&self) -> Result<&PqSigner, PlaygroundError> {
        match self {
            Self::Pq(signer) => Ok(signer),
            Self::Secp256k1(_) => Err(PlaygroundError::WrongScheme(PlaygroundScheme::Secp256k1)),
        }
    }

    /// The secp256k1 key, for requests that need one.
    ///
    /// # Errors
    /// [`PlaygroundError::WrongScheme`] for a PQ key.
    pub const fn secp256k1(&self) -> Result<&SigningKey, PlaygroundError> {
        match self {
            Self::Secp256k1(key) => Ok(key),
            Self::Pq(_) => Err(PlaygroundError::WrongScheme(self.scheme())),
        }
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::address;

    use super::*;

    #[test]
    fn mnemonic_derives_the_standard_development_account() {
        let phrase = "test test test test test test test test test test test junk";
        let key = PlaygroundKey::from_mnemonic(phrase, 0).unwrap();
        assert_eq!(key.address(), address!("0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266"));
        let second = PlaygroundKey::from_mnemonic(phrase, 1).unwrap();
        assert_eq!(second.address(), address!("0x70997970C51812dc3A010C7d01b50e0d17dc79C8"));
    }

    #[test]
    fn mnemonic_with_a_bad_checksum_is_rejected() {
        let phrase = "test test test test test test test test test test test test";
        assert!(matches!(
            PlaygroundKey::from_mnemonic(phrase, 0),
            Err(PlaygroundError::Mnemonic(_))
        ));
    }

    #[test]
    fn every_scheme_signs_and_verifies() {
        for scheme in [
            PlaygroundScheme::Secp256k1,
            PlaygroundScheme::Falcon512,
            PlaygroundScheme::LeanSphincs,
        ] {
            let key = PlaygroundKey::from_seed(scheme, [7; 32]).unwrap();
            let hash = B256::repeat_byte(0xab);
            let mut signature = key.sign(&hash).to_vec();
            assert_eq!(key.scheme(), scheme);
            assert_eq!(signature.len(), key.signature_len());
            assert!(key.verify(&hash, &signature), "{scheme:?}");
            signature[10] ^= 1;
            assert!(!key.verify(&hash, &signature), "{scheme:?} corrupted");
        }
    }

    #[test]
    fn secp256k1_seed_outside_the_curve_order_is_rejected() {
        assert!(matches!(
            PlaygroundKey::from_seed(PlaygroundScheme::Secp256k1, [0xff; 32]),
            Err(PlaygroundError::InvalidSecp256k1Seed)
        ));
    }
}
