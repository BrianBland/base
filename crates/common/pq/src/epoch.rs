use alloc::vec::Vec;

use alloy_primitives::{B256, Bytes, Keccak256, keccak256};
use sha2::{Digest, Sha256};

use crate::PqScheme;

/// An in-memory epoch tree of one-time WOTS+ keys (`docs/pq/SPEC.md`, section 7.1): a height-10
/// Merkle tree over 1,024 leaves, each a key of 67 SHA-256 Winternitz chains with `W = 16`.
///
/// Every leaf may sign at most one message: signing two messages with the same leaf reveals enough
/// chain values to forge. [`crate::CertifiedEpoch`] enforces this by claiming each leaf once.
/// The tree is never persisted, so a restart builds a new one from fresh entropy.
pub struct EpochXmss {
    secret_seed: [u8; 32],
    pub_seed: B256,
    /// `levels[0]` holds the leaf public keys and `levels[HEIGHT]` the single root.
    levels: Vec<Vec<B256>>,
}

/// The certificate binding an epoch root to the long-term key whose address is the expected
/// signer: `cert_sig` is the root key's signature over [`Self::digest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EpochCertificate {
    /// The long-term scheme, one for which [`PqScheme::certifies_epochs`] holds.
    pub root_scheme: PqScheme,
    /// The long-term public key, exactly [`PqScheme::public_key_len`] bytes.
    pub root_public_key: Bytes,
    /// The long-term key's signature over [`Self::digest`], exactly [`PqScheme::signature_len`]
    /// bytes.
    pub signature: Bytes,
    /// First second (Unix time) at which the epoch may sign.
    pub valid_from: u64,
    /// Last second (Unix time) at which the epoch may sign.
    pub valid_until: u64,
    /// The epoch tree's public hash seed.
    pub pub_seed: B256,
    /// The epoch tree's Merkle root.
    pub epoch_root: B256,
}

/// One signature of an epoch tree leaf, with the certificate of its tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EpochSignature {
    /// The certificate of the tree that signed.
    pub certificate: EpochCertificate,
    /// The one-time leaf that signed, below [`EpochXmss::LEAVES`] when valid.
    pub leaf_index: u32,
    /// The per-signature randomizer `r` mixed into the message digest.
    pub randomizer: B256,
    /// One chain value per WOTS+ chain, each the digest digit's number of steps from the secret.
    pub wots: [B256; EpochXmss::CHAINS],
    /// The sibling at each tree level, from the leaf up.
    pub auth_path: [B256; EpochXmss::HEIGHT],
}

/// Why [`EpochSignature::decode`] rejected its input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EpochDecodeError {
    /// The root scheme identifier is unknown, or names a scheme that cannot certify epochs.
    UnknownRootScheme(u8),
    /// The input ends before the last field for its root scheme.
    Truncated,
    /// The leaf is outside the tree, or the validity window is inverted or longer than
    /// [`EpochCertificate::MAX_VALIDITY_SECS`]: invalid at every timestamp.
    OutOfBounds,
}

impl EpochXmss {
    /// Tree height.
    pub const HEIGHT: usize = 10;
    /// Number of one-time leaves.
    pub const LEAVES: u32 = 1 << Self::HEIGHT;
    /// WOTS+ chains per leaf: 64 message digits and 3 checksum digits.
    pub const CHAINS: usize = Self::MESSAGE_DIGITS + 3;

    const MESSAGE_DIGITS: usize = 64;
    /// Steps from a chain's secret start to its public top (`W - 1`).
    const CHAIN_STEPS: u8 = 15;

    const SECRET_TAG: u8 = 0x00;
    const CHAIN_TAG: u8 = 0x01;
    const LEAF_TAG: u8 = 0x02;
    const NODE_TAG: u8 = 0x03;
    const RANDOMIZER_TAG: u8 = 0x04;
    const DIGEST_TAG: u8 = 0x05;

    /// Builds the whole tree: about 1.1 million SHA-256 compressions.
    pub fn new(secret_seed: [u8; 32], pub_seed: B256) -> Self {
        let leaves = (0..Self::LEAVES)
            .map(|leaf| {
                let tops = core::array::from_fn(|chain| {
                    Self::chain(
                        &pub_seed,
                        leaf,
                        chain as u32,
                        0..Self::CHAIN_STEPS,
                        Self::chain_secret(&secret_seed, leaf, chain as u32),
                    )
                });
                Self::leaf_public_key(&pub_seed, leaf, &tops)
            })
            .collect();
        let mut levels: Vec<Vec<B256>> = Vec::with_capacity(Self::HEIGHT + 1);
        levels.push(leaves);
        for level in 0..Self::HEIGHT {
            let parents = levels[level]
                .chunks_exact(2)
                .enumerate()
                .map(|(index, pair)| {
                    Self::node(&pub_seed, level as u32, index as u32, &pair[0], &pair[1])
                })
                .collect();
            levels.push(parents);
        }
        Self { secret_seed, pub_seed, levels }
    }

    /// The Merkle root, certified as `epoch_root`.
    pub fn root(&self) -> B256 {
        self.levels[Self::HEIGHT][0]
    }

    /// The public hash seed, certified as `pub_seed`.
    pub const fn pub_seed(&self) -> B256 {
        self.pub_seed
    }

    /// Signs `message` with `leaf` under `certificate`, which must certify this tree. Returns
    /// `None` for a leaf outside the tree.
    ///
    /// The caller must never sign twice with the same leaf; see [`crate::CertifiedEpoch::sign`].
    pub fn sign(
        &self,
        certificate: &EpochCertificate,
        leaf: u32,
        message: &B256,
    ) -> Option<EpochSignature> {
        if leaf >= Self::LEAVES {
            return None;
        }
        debug_assert_eq!(certificate.epoch_root, self.root(), "the certificate is of this tree");
        let randomizer = Self::sha256(&[
            &[Self::RANDOMIZER_TAG],
            &self.secret_seed,
            &leaf.to_be_bytes(),
            message.as_slice(),
        ]);
        let digits = Self::digits(&randomizer, &self.pub_seed, &self.root(), leaf, message);
        let wots = core::array::from_fn(|chain| {
            Self::chain(
                &self.pub_seed,
                leaf,
                chain as u32,
                0..digits[chain],
                Self::chain_secret(&self.secret_seed, leaf, chain as u32),
            )
        });
        let auth_path =
            core::array::from_fn(|level| self.levels[level][(leaf as usize >> level) ^ 1]);
        Some(EpochSignature {
            certificate: certificate.clone(),
            leaf_index: leaf,
            randomizer,
            wots,
            auth_path,
        })
    }

    fn sha256(parts: &[&[u8]]) -> B256 {
        let mut hasher = Sha256::new();
        for part in parts {
            hasher.update(part);
        }
        B256::from(<[u8; 32]>::from(hasher.finalize()))
    }

    fn chain_secret(secret_seed: &[u8; 32], leaf: u32, chain: u32) -> B256 {
        Self::sha256(&[&[Self::SECRET_TAG], secret_seed, &leaf.to_be_bytes(), &chain.to_be_bytes()])
    }

    /// Applies chain steps `steps` (each `s` in `0..15`) to `value`.
    fn chain(
        pub_seed: &B256,
        leaf: u32,
        chain: u32,
        steps: core::ops::Range<u8>,
        mut value: B256,
    ) -> B256 {
        for step in steps {
            value = Self::sha256(&[
                &[Self::CHAIN_TAG],
                pub_seed.as_slice(),
                &leaf.to_be_bytes(),
                &chain.to_be_bytes(),
                &u32::from(step).to_be_bytes(),
                value.as_slice(),
            ]);
        }
        value
    }

    fn leaf_public_key(pub_seed: &B256, leaf: u32, tops: &[B256; Self::CHAINS]) -> B256 {
        let mut hasher = Sha256::new();
        hasher.update([Self::LEAF_TAG]);
        hasher.update(pub_seed);
        hasher.update(leaf.to_be_bytes());
        for top in tops {
            hasher.update(top);
        }
        B256::from(<[u8; 32]>::from(hasher.finalize()))
    }

    /// The parent of two nodes at `level` (`0..HEIGHT`, leaves at 0); `index` is the parent's
    /// position within level `level + 1`.
    fn node(pub_seed: &B256, level: u32, index: u32, left: &B256, right: &B256) -> B256 {
        Self::sha256(&[
            &[Self::NODE_TAG],
            pub_seed.as_slice(),
            &level.to_be_bytes(),
            &index.to_be_bytes(),
            left.as_slice(),
            right.as_slice(),
        ])
    }

    /// The 67 base-16 digits signed by a leaf: the 64 nibbles of the randomized message digest, high
    /// nibble first, then the 3-nibble big-endian checksum `sum(15 - digit)`.
    fn digits(
        randomizer: &B256,
        pub_seed: &B256,
        epoch_root: &B256,
        leaf: u32,
        message: &B256,
    ) -> [u8; Self::CHAINS] {
        let digest = Self::sha256(&[
            &[Self::DIGEST_TAG],
            randomizer.as_slice(),
            pub_seed.as_slice(),
            epoch_root.as_slice(),
            &leaf.to_be_bytes(),
            message.as_slice(),
        ]);
        let mut digits = [0; Self::CHAINS];
        for (index, byte) in digest.iter().enumerate() {
            digits[2 * index] = byte >> 4;
            digits[2 * index + 1] = byte & 0x0f;
        }
        let checksum: u16 = digits[..Self::MESSAGE_DIGITS]
            .iter()
            .map(|digit| u16::from(Self::CHAIN_STEPS - digit))
            .sum();
        digits[Self::MESSAGE_DIGITS] = (checksum >> 8) as u8;
        digits[Self::MESSAGE_DIGITS + 1] = (checksum >> 4) as u8 & 0x0f;
        digits[Self::MESSAGE_DIGITS + 2] = checksum as u8 & 0x0f;
        digits
    }
}

impl core::fmt::Debug for EpochXmss {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("EpochXmss").field("root", &self.root()).finish_non_exhaustive()
    }
}

impl EpochCertificate {
    /// Certification domain of unsafe block signing epochs (section 7.1).
    pub const BLOCK_DOMAIN: &'static [u8] = b"base:block-epoch-cert:v1";
    /// Certification domain of consensus p2p identity epochs (section 7.2).
    pub const P2P_DOMAIN: &'static [u8] = b"base:p2p-epoch-cert:v1";
    /// Longest accepted validity window, `valid_until - valid_from`, in seconds.
    pub const MAX_VALIDITY_SECS: u64 = 7_200;

    /// `keccak256(domain || chain_id(8 BE) || root_scheme(1) || height(1) || valid_from(8 BE) ||
    /// valid_until(8 BE) || pub_seed || epoch_root)`, the message the root key signs.
    pub fn digest(&self, domain: &[u8], chain_id: u64) -> B256 {
        let mut hasher = Keccak256::new();
        hasher.update(domain);
        hasher.update(chain_id.to_be_bytes());
        hasher.update([self.root_scheme.id(), EpochXmss::HEIGHT as u8]);
        hasher.update(self.valid_from.to_be_bytes());
        hasher.update(self.valid_until.to_be_bytes());
        hasher.update(self.pub_seed);
        hasher.update(self.epoch_root);
        hasher.finalize()
    }

    /// Whether `timestamp` is inside a [valid](Self::has_valid_window) validity window.
    pub const fn covers(&self, timestamp: u64) -> bool {
        self.has_valid_window() && self.valid_from <= timestamp && timestamp <= self.valid_until
    }

    /// Whether the validity window is not inverted and at most [`Self::MAX_VALIDITY_SECS`] long.
    pub const fn has_valid_window(&self) -> bool {
        self.valid_from <= self.valid_until
            && self.valid_until - self.valid_from <= Self::MAX_VALIDITY_SECS
    }

    /// Whether the root scheme certifies epochs and the root signature over [`Self::digest`]
    /// verifies. Costs one verification of the root scheme.
    pub fn verify(&self, domain: &[u8], chain_id: u64) -> bool {
        self.root_scheme.certifies_epochs()
            && self.root_scheme.verify(
                &self.root_public_key,
                &self.digest(domain, chain_id),
                &self.signature,
            )
    }

    /// `keccak256` of the encoded certificate fields, including the root signature: identifies a
    /// verified certificate in a cache.
    pub fn fingerprint(&self) -> B256 {
        let mut encoded = Vec::with_capacity(self.encoded_len());
        self.encode(&mut encoded);
        keccak256(encoded)
    }

    /// Whether [`EpochSignature::encode`] produces bytes [`EpochSignature::decode`] reads back: the
    /// root scheme certifies epochs and the root key and signature have its exact lengths.
    pub fn is_encodable(&self) -> bool {
        self.root_scheme.certifies_epochs()
            && self.root_public_key.len() == self.root_scheme.public_key_len()
            && self.signature.len() == self.root_scheme.signature_len()
    }

    fn encoded_len(&self) -> usize {
        1 + self.root_public_key.len() + self.signature.len() + 8 + 8 + 32 + 32
    }

    fn encode(&self, buf: &mut Vec<u8>) {
        buf.push(self.root_scheme.id());
        buf.extend_from_slice(&self.root_public_key);
        buf.extend_from_slice(&self.signature);
        buf.extend_from_slice(&self.valid_from.to_be_bytes());
        buf.extend_from_slice(&self.valid_until.to_be_bytes());
        buf.extend_from_slice(self.pub_seed.as_slice());
        buf.extend_from_slice(self.epoch_root.as_slice());
    }
}

impl EpochSignature {
    /// Encoded length after the certificate: `leaf_idx(4) || r(32) || wots(67 * 32) ||
    /// auth_path(10 * 32)`.
    const LEAF_PART_LEN: usize = 4 + 32 + 32 * EpochXmss::CHAINS + 32 * EpochXmss::HEIGHT;

    /// Exact encoded length for a root scheme.
    pub const fn encoded_len(root_scheme: PqScheme) -> usize {
        1 + root_scheme.public_key_len()
            + root_scheme.signature_len()
            + 8
            + 8
            + 32
            + 32
            + Self::LEAF_PART_LEN
    }

    /// Appends `root_scheme(1) || root_pk || cert_sig || valid_from(8 BE) || valid_until(8 BE) ||
    /// pub_seed(32) || epoch_root(32) || leaf_idx(4 BE) || r(32) || wots(2144) || auth_path(320)`.
    ///
    /// Decodes back only if [`EpochCertificate::is_encodable`] holds.
    pub fn encode(&self, buf: &mut Vec<u8>) {
        self.certificate.encode(buf);
        buf.extend_from_slice(&self.leaf_index.to_be_bytes());
        buf.extend_from_slice(self.randomizer.as_slice());
        for value in self.wots.iter().chain(&self.auth_path) {
            buf.extend_from_slice(value.as_slice());
        }
    }

    /// Decodes [`Self::encode`] from the start of `data`, returning the signature and the remaining
    /// bytes. Splits at the root scheme's exact lengths and rejects a leaf or validity window that
    /// is out of bounds at every timestamp, but performs no hashing or verification.
    pub fn decode(data: &[u8]) -> Result<(Self, &[u8]), EpochDecodeError> {
        let (&scheme_id, _) = data.split_first().ok_or(EpochDecodeError::Truncated)?;
        let root_scheme = PqScheme::from_id(scheme_id)
            .filter(|scheme| scheme.certifies_epochs())
            .ok_or(EpochDecodeError::UnknownRootScheme(scheme_id))?;
        let (encoded, rest) = data
            .split_at_checked(Self::encoded_len(root_scheme))
            .ok_or(EpochDecodeError::Truncated)?;
        let mut reader = &encoded[1..];
        let root_public_key =
            Bytes::copy_from_slice(Self::take(&mut reader, root_scheme.public_key_len()));
        let signature =
            Bytes::copy_from_slice(Self::take(&mut reader, root_scheme.signature_len()));
        let valid_from = u64::from_be_bytes(Self::take_array(&mut reader));
        let valid_until = u64::from_be_bytes(Self::take_array(&mut reader));
        let pub_seed = B256::from(Self::take_array(&mut reader));
        let epoch_root = B256::from(Self::take_array(&mut reader));
        let leaf_index = u32::from_be_bytes(Self::take_array(&mut reader));
        let randomizer = B256::from(Self::take_array(&mut reader));
        let wots = core::array::from_fn(|_| B256::from(Self::take_array(&mut reader)));
        let auth_path = core::array::from_fn(|_| B256::from(Self::take_array(&mut reader)));
        let signature = Self {
            certificate: EpochCertificate {
                root_scheme,
                root_public_key,
                signature,
                valid_from,
                valid_until,
                pub_seed,
                epoch_root,
            },
            leaf_index,
            randomizer,
            wots,
            auth_path,
        };
        if signature.leaf_index >= EpochXmss::LEAVES || !signature.certificate.has_valid_window() {
            return Err(EpochDecodeError::OutOfBounds);
        }
        Ok((signature, rest))
    }

    const fn take<'a>(reader: &mut &'a [u8], len: usize) -> &'a [u8] {
        let (field, rest) = reader.split_at(len);
        *reader = rest;
        field
    }

    fn take_array<const N: usize>(reader: &mut &[u8]) -> [u8; N] {
        Self::take(reader, N).try_into().expect("a slice of length N")
    }

    /// The checks that need no hashing: the leaf is inside the tree and the certificate
    /// [covers](EpochCertificate::covers) `timestamp`.
    pub const fn is_within_bounds(&self, timestamp: u64) -> bool {
        self.leaf_index < EpochXmss::LEAVES && self.certificate.covers(timestamp)
    }

    /// Whether the leaf signature of `message` hashes up to the certified `epoch_root`. Does not
    /// verify the certificate.
    pub fn verify_leaf(&self, message: &B256) -> bool {
        if self.leaf_index >= EpochXmss::LEAVES {
            return false;
        }
        let pub_seed = &self.certificate.pub_seed;
        let digits = EpochXmss::digits(
            &self.randomizer,
            pub_seed,
            &self.certificate.epoch_root,
            self.leaf_index,
            message,
        );
        let tops = core::array::from_fn(|chain| {
            EpochXmss::chain(
                pub_seed,
                self.leaf_index,
                chain as u32,
                digits[chain]..EpochXmss::CHAIN_STEPS,
                self.wots[chain],
            )
        });
        let mut node = EpochXmss::leaf_public_key(pub_seed, self.leaf_index, &tops);
        for (level, sibling) in self.auth_path.iter().enumerate() {
            let index = self.leaf_index >> level;
            let (left, right) = if index & 1 == 0 { (&node, sibling) } else { (sibling, &node) };
            node = EpochXmss::node(pub_seed, level as u32, index >> 1, left, right);
        }
        node == self.certificate.epoch_root
    }

    /// Full uncached verification: bounds at `timestamp`, the certificate under `domain` and
    /// `chain_id`, then the leaf signature of `message`.
    pub fn verify(&self, domain: &[u8], chain_id: u64, timestamp: u64, message: &B256) -> bool {
        self.is_within_bounds(timestamp)
            && self.certificate.verify(domain, chain_id)
            && self.verify_leaf(message)
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use std::sync::OnceLock;

    use super::*;
    use crate::PqSigner;

    const CHAIN_ID: u64 = 8453;
    const TIMESTAMP: u64 = 1_700_000_000;
    const MESSAGE: B256 = B256::repeat_byte(0xab);

    /// Building a tree is about a million hashes, so the tests share one.
    fn tree() -> &'static EpochXmss {
        static TREE: OnceLock<EpochXmss> = OnceLock::new();
        TREE.get_or_init(|| EpochXmss::new([1; 32], B256::repeat_byte(2)))
    }

    fn certificate(root: &PqSigner) -> EpochCertificate {
        let mut certificate = EpochCertificate {
            root_scheme: root.scheme(),
            root_public_key: root.public_key().to_vec().into(),
            signature: Bytes::new(),
            valid_from: TIMESTAMP - 60,
            valid_until: TIMESTAMP - 60 + EpochCertificate::MAX_VALIDITY_SECS,
            pub_seed: tree().pub_seed(),
            epoch_root: tree().root(),
        };
        certificate.signature =
            root.sign(&certificate.digest(EpochCertificate::BLOCK_DOMAIN, CHAIN_ID)).into();
        certificate
    }

    fn falcon_signature(leaf: u32) -> EpochSignature {
        let root = PqSigner::from_seed(PqScheme::Falcon512, [3; 32]);
        tree().sign(&certificate(&root), leaf, &MESSAGE).unwrap()
    }

    fn verifies(signature: &EpochSignature) -> bool {
        signature.verify(EpochCertificate::BLOCK_DOMAIN, CHAIN_ID, TIMESTAMP, &MESSAGE)
    }

    #[test]
    fn signatures_round_trip_and_verify_under_every_root_scheme() {
        for (scheme, encoded_len) in [
            (PqScheme::Falcon512, 4_144),
            (PqScheme::LeanSphincs, 10_353),
            (PqScheme::SlhDsaSha2128s, 10_469),
            (PqScheme::MlDsa44, 6_313),
            (PqScheme::MlDsa65, 7_842),
            (PqScheme::MlDsa87, 9_800),
            (PqScheme::SlhDsaSha2128f, 19_701),
            (PqScheme::SlhDsaShake128s, 10_469),
            (PqScheme::SlhDsaShake128f, 19_701),
            (PqScheme::Faest128s, 6_679),
            (PqScheme::Faest128f, 7_783),
        ] {
            let root = PqSigner::from_seed(scheme, [3; 32]);
            let signature = tree().sign(&certificate(&root), 7, &MESSAGE).unwrap();
            assert!(verifies(&signature), "{scheme:?}");

            let mut encoded = Vec::new();
            signature.encode(&mut encoded);
            assert_eq!(encoded.len(), encoded_len, "{scheme:?}");
            assert_eq!(EpochSignature::encoded_len(scheme), encoded_len, "{scheme:?}");
            encoded.extend_from_slice(b"rest");
            assert_eq!(EpochSignature::decode(&encoded), Ok((signature, &b"rest"[..])));
        }
    }

    #[test]
    fn every_leaf_signs_independently() {
        for leaf in [0, 1, 512, EpochXmss::LEAVES - 1] {
            assert!(verifies(&falcon_signature(leaf)), "leaf {leaf}");
        }
    }

    #[test]
    fn tampering_with_any_field_fails_verification() {
        let valid = falcon_signature(300);
        assert!(verifies(&valid));
        let flip = |value: &mut B256| value[17] ^= 1;
        type Tamper = fn(&mut EpochSignature);
        let tampered: [(&str, Tamper); 9] = [
            ("r", |s| s.randomizer[0] ^= 1),
            ("wots", |s| s.wots[40][31] ^= 1),
            ("auth_path", |s| s.auth_path[9][0] ^= 1),
            ("leaf_index", |s| s.leaf_index ^= 1),
            ("cert_sig", |s| {
                let mut signature = s.certificate.signature.to_vec();
                signature[100] ^= 1;
                s.certificate.signature = signature.into();
            }),
            ("pub_seed", |s| s.certificate.pub_seed[0] ^= 1),
            ("epoch_root", |s| s.certificate.epoch_root[0] ^= 1),
            ("valid_until", |s| s.certificate.valid_until -= 1),
            ("valid_from", |s| s.certificate.valid_from += 1),
        ];
        for (field, tamper) in tampered {
            let mut signature = valid.clone();
            tamper(&mut signature);
            assert!(!verifies(&signature), "{field}");
        }

        let mut message = MESSAGE;
        flip(&mut message);
        assert!(!valid.verify(EpochCertificate::BLOCK_DOMAIN, CHAIN_ID, TIMESTAMP, &message));
        assert!(!valid.verify(EpochCertificate::BLOCK_DOMAIN, CHAIN_ID + 1, TIMESTAMP, &MESSAGE));
        assert!(!valid.verify(EpochCertificate::P2P_DOMAIN, CHAIN_ID, TIMESTAMP, &MESSAGE));
    }

    #[test]
    fn signatures_outside_the_tree_or_validity_window_are_rejected() {
        let root = PqSigner::from_seed(PqScheme::Falcon512, [3; 32]);
        let certificate = certificate(&root);
        assert_eq!(tree().sign(&certificate, EpochXmss::LEAVES, &MESSAGE), None);

        let valid = falcon_signature(0);
        let mut beyond = valid.clone();
        beyond.leaf_index = EpochXmss::LEAVES;
        assert!(!beyond.is_within_bounds(TIMESTAMP));
        assert!(!beyond.verify_leaf(&MESSAGE));

        let (from, until) = (certificate.valid_from, certificate.valid_until);
        for timestamp in [from, TIMESTAMP, until] {
            assert!(valid.is_within_bounds(timestamp), "{timestamp}");
        }
        for timestamp in [from - 1, until + 1] {
            assert!(!valid.is_within_bounds(timestamp), "{timestamp}");
            assert!(!valid.verify(EpochCertificate::BLOCK_DOMAIN, CHAIN_ID, timestamp, &MESSAGE));
        }

        let too_long = EpochCertificate {
            valid_until: from + EpochCertificate::MAX_VALIDITY_SECS + 1,
            ..certificate.clone()
        };
        assert!(!too_long.covers(TIMESTAMP));
        let inverted = EpochCertificate { valid_from: until, valid_until: from, ..certificate };
        assert!(!inverted.covers(from) && !inverted.covers(until));
    }

    #[test]
    fn decode_rejects_unknown_root_schemes_and_truncated_input() {
        let mut encoded = Vec::new();
        falcon_signature(0).encode(&mut encoded);

        assert_eq!(EpochSignature::decode(&[]), Err(EpochDecodeError::Truncated));
        assert_eq!(
            EpochSignature::decode(&encoded[..encoded.len() - 1]),
            Err(EpochDecodeError::Truncated)
        );
        for scheme_id in [0x00, PqScheme::P521.id(), 0x04, 0x10, 0xff] {
            encoded[0] = scheme_id;
            assert_eq!(
                EpochSignature::decode(&encoded),
                Err(EpochDecodeError::UnknownRootScheme(scheme_id))
            );
        }
    }

    #[test]
    fn decode_rejects_bounds_invalid_at_every_timestamp() {
        let valid = falcon_signature(0);
        let (from, until) = (valid.certificate.valid_from, valid.certificate.valid_until);
        type Tamper = fn(&mut EpochSignature, u64, u64);
        let out_of_bounds: [Tamper; 3] = [
            |s, _, _| s.leaf_index = EpochXmss::LEAVES,
            |s, from, until| (s.certificate.valid_from, s.certificate.valid_until) = (until, from),
            |s, from, _| s.certificate.valid_until = from + EpochCertificate::MAX_VALIDITY_SECS + 1,
        ];
        for tamper in out_of_bounds {
            let mut signature = valid.clone();
            tamper(&mut signature, from, until);
            let mut encoded = Vec::new();
            signature.encode(&mut encoded);
            assert_eq!(EpochSignature::decode(&encoded), Err(EpochDecodeError::OutOfBounds));
        }
    }

    /// Known answer derived independently from the section 7.1 formulas by
    /// `testdata/epoch_kat.py`, with synthetic root key and signature bytes.
    #[test]
    fn signing_matches_the_independently_derived_known_answer() {
        let hex = |value: &str| B256::from_slice(&alloy_primitives::hex::decode(value).unwrap());
        let certificate = EpochCertificate {
            root_scheme: PqScheme::Falcon512,
            root_public_key: vec![0x11; PqScheme::Falcon512.public_key_len()].into(),
            signature: vec![0x22; PqScheme::Falcon512.signature_len()].into(),
            valid_from: TIMESTAMP - 60,
            valid_until: TIMESTAMP - 60 + EpochCertificate::MAX_VALIDITY_SECS,
            pub_seed: tree().pub_seed(),
            epoch_root: tree().root(),
        };
        assert_eq!(
            certificate.epoch_root,
            hex("a54691a12b15b885639d306c944e72f55ee070cb42589099458f21acbdf5b8d5")
        );
        assert_eq!(
            certificate.digest(EpochCertificate::BLOCK_DOMAIN, CHAIN_ID),
            hex("ce7d6cc0c8e18e240bd253ed6e3910669b0af9b6fc886a1813111a81c7d9b211")
        );

        let signature = tree().sign(&certificate, 5, &MESSAGE).unwrap();
        assert_eq!(
            signature.randomizer,
            hex("beddc0251eb34baab16d87ac9ad4aee5ccd46161336f90b6646d16acedf45e52")
        );
        assert_eq!(
            signature.wots[0],
            hex("4aa69d8c557157d9afbeb891f7d7a9f2ecf309d8491b1de21f6d64d39f8fac10")
        );
        assert_eq!(
            signature.auth_path[9],
            hex("0c25853609ede2701ee9e17a85cd0b6e5c796c64e6e02939777f333769a5d224")
        );
        let mut encoded = Vec::new();
        signature.encode(&mut encoded);
        assert_eq!(encoded.len(), 4_144);
        assert_eq!(
            EpochXmss::sha256(&[&encoded]),
            hex("0931c994718e0aef761fb732dc442f606b705f9070dd0c721a653f957afe110e")
        );
        assert!(signature.verify_leaf(&MESSAGE));
    }

    #[test]
    fn debug_omits_the_secret_seed() {
        let debug = format!("{:?}", tree());
        assert!(!debug.contains("[1, 1, 1") && !debug.contains("01010101"), "{debug}");
    }
}
