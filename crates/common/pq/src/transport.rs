use std::fmt;

use alloy_primitives::B256;
use aws_lc_rs::{
    aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    hkdf::{HKDF_SHA256, KeyType, Salt},
};
use commonware_codec::{Copying, DecodeExt as _};
use commonware_cryptography::Kem as _;
use commonware_cryptography_ml_kem::{
    Ciphertext, DecapsulationKey, EncapsulationKey, MlKem768 as CommonwareMlKem768,
};
use commonware_utils::sys_rng;

/// ML-KEM-768 (FIPS 203) through Commonware's aws-lc-backed implementation: the post-quantum half
/// of the hybrid key exchange of `/base/pq-transport/2` (`docs/pq/SPEC.md`, section 7.2).
#[derive(Debug, Clone, Copy)]
pub struct MlKem768;

/// An ephemeral ML-KEM-768 decapsulation key. Never leaves memory, and decapsulates once.
pub struct MlKem768DecapsulationKey(DecapsulationKey<CommonwareMlKem768>);

/// Why a [`PqFrameCipher`] refused a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PqFrameError {
    /// The 64-bit frame counter is used up; the connection must close rather than reuse a nonce.
    SequenceExhausted,
    /// The frame is not authentic: wrong key, direction, sequence number, header, or ciphertext.
    Authentication,
}

/// One direction of a `/base/pq-transport/2` session: `ChaCha20-Poly1305` with nonce
/// `iv_prefix(4) || seq(8 BE)`, where `seq` counts this direction's frames from zero.
///
/// The sender and receiver each count frames, so a dropped, replayed, or reordered frame fails to
/// open. Each direction has its own key, so a frame reflected back to its sender fails too.
pub struct PqFrameCipher {
    key: LessSafeKey,
    iv_prefix: [u8; 4],
    next_seq: u64,
}

/// Output length of one direction's HKDF expansion: a 32-byte key and a 4-byte IV prefix.
#[derive(Debug, Clone, Copy)]
pub struct PqDirectionKeyLen;

impl MlKem768 {
    /// Encapsulation key length, in bytes.
    pub const ENCAPSULATION_KEY_LEN: usize = 1_184;
    /// Ciphertext length, in bytes.
    pub const CIPHERTEXT_LEN: usize = 1_088;
    /// Shared secret length, in bytes.
    pub const SHARED_SECRET_LEN: usize = 32;

    /// Generates a fresh key pair and returns the decapsulation key with the encoded encapsulation
    /// key.
    ///
    /// # Panics
    ///
    /// If the OS random source fails.
    pub fn generate() -> (MlKem768DecapsulationKey, Vec<u8>) {
        let (key, encapsulation_key) = CommonwareMlKem768::generate(sys_rng());
        (MlKem768DecapsulationKey(key), encapsulation_key.as_ref().to_vec())
    }

    /// Encapsulates a fresh shared secret to `encapsulation_key`, returning the ciphertext and the
    /// secret, or `None` if the key is malformed (wrong length or failing the FIPS 203 modulus
    /// check).
    ///
    /// # Panics
    ///
    /// If the OS random source fails.
    pub fn encapsulate(
        encapsulation_key: &[u8],
    ) -> Option<(Vec<u8>, [u8; Self::SHARED_SECRET_LEN])> {
        let key =
            EncapsulationKey::<CommonwareMlKem768>::decode(Copying(encapsulation_key)).ok()?;
        let (ciphertext, secret) = CommonwareMlKem768::encapsulate(sys_rng(), &key)?;
        Some((ciphertext.as_ref().to_vec(), secret.expose(|secret| *secret)))
    }
}

impl MlKem768DecapsulationKey {
    /// Decapsulates `ciphertext`, consuming the key, or `None` if it has the wrong length.
    ///
    /// ML-KEM rejects implicitly: a well-formed but tampered ciphertext yields an unrelated secret,
    /// which then fails every frame's authentication.
    pub fn decapsulate(self, ciphertext: &[u8]) -> Option<[u8; MlKem768::SHARED_SECRET_LEN]> {
        let ciphertext = Ciphertext::<CommonwareMlKem768>::decode(Copying(ciphertext)).ok()?;
        let secret = CommonwareMlKem768::decapsulate(self.0, &ciphertext)?;
        Some(secret.expose(|secret| *secret))
    }
}

impl fmt::Debug for MlKem768DecapsulationKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MlKem768DecapsulationKey").finish_non_exhaustive()
    }
}

impl KeyType for PqDirectionKeyLen {
    fn len(&self) -> usize {
        32 + 4
    }
}

impl PqFrameCipher {
    /// Length of the authentication tag appended to each sealed frame.
    pub const TAG_LEN: usize = 16;
    /// HKDF info of the initiator-to-responder direction.
    pub const INITIATOR_TO_RESPONDER: &'static [u8] = b"i2r";
    /// HKDF info of the responder-to-initiator direction.
    pub const RESPONDER_TO_INITIATOR: &'static [u8] = b"r2i";

    /// Derives both directions from the ML-KEM shared secret with
    /// `HKDF-SHA256(salt = transcript_hash, ikm = shared_secret)` and returns
    /// `(initiator_to_responder, responder_to_initiator)`.
    pub fn derive_pair(shared_secret: &[u8], transcript_hash: &B256) -> (Self, Self) {
        let prk = Salt::new(HKDF_SHA256, transcript_hash.as_slice()).extract(shared_secret);
        let direction = |info: &[u8]| {
            let mut okm = [0; 36];
            prk.expand(&[info], PqDirectionKeyLen)
                .and_then(|okm_out| okm_out.fill(&mut okm))
                .expect("36 bytes is within the HKDF-SHA256 output limit");
            let (key, iv_prefix) = okm.split_at(32);
            Self {
                key: LessSafeKey::new(
                    UnboundKey::new(&CHACHA20_POLY1305, key).expect("a 32-byte ChaCha20 key"),
                ),
                iv_prefix: iv_prefix.try_into().expect("4 bytes"),
                next_seq: 0,
            }
        };
        (direction(Self::INITIATOR_TO_RESPONDER), direction(Self::RESPONDER_TO_INITIATOR))
    }

    /// Encrypts `in_out` in place under the next sequence number, authenticating `aad`, and appends
    /// the tag.
    pub fn seal(&mut self, aad: &[u8], in_out: &mut Vec<u8>) -> Result<(), PqFrameError> {
        let nonce = self.next_nonce()?;
        self.key
            .seal_in_place_append_tag(nonce, Aad::from(aad), in_out)
            .map_err(|_| PqFrameError::Authentication)
    }

    /// Decrypts `in_out` (ciphertext followed by the tag) in place under the next sequence number
    /// and returns the plaintext.
    pub fn open<'a>(
        &mut self,
        aad: &[u8],
        in_out: &'a mut [u8],
    ) -> Result<&'a mut [u8], PqFrameError> {
        let nonce = self.next_nonce()?;
        self.key
            .open_in_place(nonce, Aad::from(aad), in_out)
            .map_err(|_| PqFrameError::Authentication)
    }

    fn next_nonce(&mut self) -> Result<Nonce, PqFrameError> {
        if self.next_seq == u64::MAX {
            return Err(PqFrameError::SequenceExhausted);
        }
        let mut nonce = [0; NONCE_LEN];
        nonce[..4].copy_from_slice(&self.iv_prefix);
        nonce[4..].copy_from_slice(&self.next_seq.to_be_bytes());
        self.next_seq += 1;
        Ok(Nonce::assume_unique_for_key(nonce))
    }
}

impl fmt::Debug for PqFrameCipher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PqFrameCipher").field("next_seq", &self.next_seq).finish_non_exhaustive()
    }
}

impl fmt::Display for PqFrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::SequenceExhausted => "the frame sequence number is exhausted",
            Self::Authentication => "frame authentication failed",
        })
    }
}

impl std::error::Error for PqFrameError {}

#[cfg(test)]
mod tests {
    use super::*;

    const TRANSCRIPT: B256 = B256::repeat_byte(7);

    fn ciphers() -> (PqFrameCipher, PqFrameCipher) {
        PqFrameCipher::derive_pair(&[0; 32], &TRANSCRIPT)
    }

    #[test]
    fn decapsulation_recovers_the_encapsulated_secret_and_rejects_bad_lengths() {
        let (decapsulation_key, encapsulation_key) = MlKem768::generate();
        assert_eq!(encapsulation_key.len(), MlKem768::ENCAPSULATION_KEY_LEN);
        let (ciphertext, secret) = MlKem768::encapsulate(&encapsulation_key).unwrap();
        assert_eq!(ciphertext.len(), MlKem768::CIPHERTEXT_LEN);
        assert_eq!(secret.len(), MlKem768::SHARED_SECRET_LEN);
        assert_eq!(decapsulation_key.decapsulate(&ciphertext), Some(secret));

        // Each key decapsulates once, so every further check takes a fresh one.
        let (decapsulation_key, encapsulation_key) = MlKem768::generate();
        let (ciphertext, secret) = MlKem768::encapsulate(&encapsulation_key).unwrap();
        let mut tampered = ciphertext.clone();
        tampered[0] ^= 1;
        assert_ne!(decapsulation_key.decapsulate(&tampered), Some(secret));
        let (decapsulation_key, _) = MlKem768::generate();
        assert_eq!(decapsulation_key.decapsulate(&ciphertext[1..]), None);
        assert!(MlKem768::encapsulate(&encapsulation_key[1..]).is_none());
    }

    /// The Commonware backend interoperates with the `aws-lc-rs` ML-KEM-768 the transport used
    /// before: either side's ciphertext decapsulates to the same secret under the other.
    #[test]
    fn ml_kem_interoperates_with_aws_lc_rs() {
        use aws_lc_rs::kem::{
            Ciphertext as AwsCiphertext, DecapsulationKey as AwsDecapsulationKey,
            EncapsulationKey as AwsEncapsulationKey, ML_KEM_768,
        };

        let aws_key = AwsDecapsulationKey::generate(&ML_KEM_768).unwrap();
        let aws_encapsulation_key = aws_key.encapsulation_key().unwrap().key_bytes().unwrap();
        let (ciphertext, secret) = MlKem768::encapsulate(aws_encapsulation_key.as_ref()).unwrap();
        let aws_secret = aws_key.decapsulate(AwsCiphertext::from(ciphertext.as_slice())).unwrap();
        assert_eq!(aws_secret.as_ref(), secret);

        let (decapsulation_key, encapsulation_key) = MlKem768::generate();
        let (aws_ciphertext, aws_secret) =
            AwsEncapsulationKey::new(&ML_KEM_768, &encapsulation_key)
                .unwrap()
                .encapsulate()
                .unwrap();
        assert_eq!(
            decapsulation_key.decapsulate(aws_ciphertext.as_ref()),
            Some(<[u8; 32]>::try_from(aws_secret.as_ref()).unwrap())
        );
    }

    #[test]
    fn a_sealed_frame_opens_once_in_order_and_in_its_own_direction_only() {
        let (mut sender, _) = ciphers();
        let (mut receiver, mut reverse) = ciphers();
        let mut first = b"first".to_vec();
        sender.seal(b"hdr", &mut first).unwrap();
        assert_eq!(first.len(), b"first".len() + PqFrameCipher::TAG_LEN);
        let mut second = b"second".to_vec();
        sender.seal(b"hdr", &mut second).unwrap();

        assert_eq!(reverse.open(b"hdr", &mut first.clone()), Err(PqFrameError::Authentication));
        let (mut fresh, _) = ciphers();
        assert_eq!(fresh.open(b"hdr", &mut second.clone()), Err(PqFrameError::Authentication));

        assert_eq!(receiver.open(b"hdr", &mut first.clone()).unwrap(), b"first");
        assert_eq!(receiver.open(b"hdr", &mut first), Err(PqFrameError::Authentication));
    }

    #[test]
    fn a_tampered_frame_or_header_fails_to_open() {
        let (mut sender, _) = ciphers();
        let mut frame = b"payload".to_vec();
        sender.seal(b"hdr", &mut frame).unwrap();

        let mut tampered = frame.clone();
        tampered[0] ^= 1;
        let (mut receiver, _) = ciphers();
        assert_eq!(receiver.open(b"hdr", &mut tampered), Err(PqFrameError::Authentication));
        let (mut receiver, _) = ciphers();
        assert_eq!(receiver.open(b"other", &mut frame), Err(PqFrameError::Authentication));
    }

    #[test]
    fn the_counter_fails_closed_before_wrapping() {
        let (mut cipher, _) = ciphers();
        cipher.next_seq = u64::MAX - 1;
        cipher.seal(b"", &mut b"last".to_vec()).unwrap();
        assert_eq!(cipher.seal(b"", &mut b"wrap".to_vec()), Err(PqFrameError::SequenceExhausted));
    }

    #[test]
    fn an_empty_frame_seals_to_a_bare_tag_and_opens_once() {
        let (mut sender, _) = ciphers();
        let (mut receiver, _) = ciphers();
        let mut close = Vec::new();
        sender.seal(b"hdr", &mut close).unwrap();
        assert_eq!(close.len(), PqFrameCipher::TAG_LEN);
        assert_eq!(receiver.open(b"hdr", &mut close.clone()).unwrap(), b"");
        assert_eq!(receiver.open(b"hdr", &mut close), Err(PqFrameError::Authentication));
    }
}
