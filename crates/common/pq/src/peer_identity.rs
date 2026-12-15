use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use alloy_primitives::{B256, Bytes, Keccak256};

use crate::{
    EpochCertificate, EpochSignature, EpochSignerError, PqScheme, PqSigner, RotatingEpochSigner,
};

/// A node's post-quantum consensus p2p identity (`docs/pq/SPEC.md`, section 7.2).
///
/// Falcon-512 signs each handshake directly. Every other post-quantum root key certifies rotating
/// [`crate::EpochXmss`] trees under [`EpochCertificate::P2P_DOMAIN`] and a one-time leaf signs each
/// handshake: the hash-based and FAEST schemes sign too slowly for the handshake path, and the
/// direct bundle format is Falcon-512's alone.
#[derive(Debug)]
pub enum PqPeerIdentity {
    /// Falcon-512 signs each handshake with the root key.
    Direct(Arc<PqSigner>),
    /// Any other post-quantum root certifies the epoch trees that sign handshakes.
    Epoch(RotatingEpochSigner),
}

impl PqPeerIdentity {
    /// Domain prefix of [`Self::node_id_of`].
    pub const NODE_ID_DOMAIN: &'static [u8] = b"base:p2p-node-id:v1";
    /// Bundle tag of a direct Falcon-512 signature: `0x01 || root_pk(897) || sig(666)`.
    pub const DIRECT_TAG: u8 = 0x01;
    /// Bundle tag of an epoch signature: `0x10 || EpochSignature::encode(..)`.
    pub const EPOCH_TAG: u8 = 0x10;
    /// Length of a direct Falcon-512 bundle.
    pub const DIRECT_BUNDLE_LEN: usize =
        1 + PqScheme::Falcon512.public_key_len() + PqScheme::Falcon512.signature_len();
    /// Longest bundle of any identity scheme: the epoch signature under the root scheme with the
    /// longest key and signature.
    pub const MAX_BUNDLE_LEN: usize = {
        let mut max = Self::DIRECT_BUNDLE_LEN;
        let mut index = 0;
        while index < PqScheme::ALL.len() {
            let scheme = PqScheme::ALL[index];
            if Self::supports(scheme) && 1 + EpochSignature::encoded_len(scheme) > max {
                max = 1 + EpochSignature::encoded_len(scheme);
            }
            index += 1;
        }
        max
    };

    /// Derives the identity of `scheme` from `seed`, or `None` for a scheme that cannot identify
    /// peers (P-521, which is not post-quantum). Hash-based identities build and certify their
    /// first epoch for `chain_id` synchronously.
    pub fn from_seed(scheme: PqScheme, seed: [u8; 32], chain_id: u64) -> Option<Self> {
        Self::supports(scheme).then(|| {
            let root = Arc::new(PqSigner::from_seed(scheme, seed));
            match scheme {
                PqScheme::Falcon512 => Self::Direct(root),
                _ => Self::Epoch(RotatingEpochSigner::new(
                    root,
                    EpochCertificate::P2P_DOMAIN,
                    chain_id,
                )),
            }
        })
    }

    /// Like [`Self::from_seed`], with a seed from the OS random source: the identity lasts until
    /// restart.
    ///
    /// # Panics
    ///
    /// If the OS random source fails.
    pub fn ephemeral(scheme: PqScheme, chain_id: u64) -> Option<Self> {
        let mut seed = [0; 32];
        aws_lc_rs::rand::fill(&mut seed).expect("the OS random source is available");
        Self::from_seed(scheme, seed, chain_id)
    }

    /// Whether `scheme` may identify a peer: every post-quantum scheme.
    pub const fn supports(scheme: PqScheme) -> bool {
        scheme.certifies_epochs()
    }

    /// The long-term root key.
    pub fn root(&self) -> &PqSigner {
        match self {
            Self::Direct(root) => root,
            Self::Epoch(signer) => signer.root(),
        }
    }

    /// The root key's scheme.
    pub fn scheme(&self) -> PqScheme {
        self.root().scheme()
    }

    /// This identity's `PqNodeId`, see [`Self::node_id_of`].
    pub fn node_id(&self) -> B256 {
        Self::node_id_of(self.scheme(), self.root().public_key())
    }

    /// `PqNodeId = keccak256("base:p2p-node-id:v1" || scheme_id(1) || root_pk)`.
    pub fn node_id_of(scheme: PqScheme, root_public_key: &[u8]) -> B256 {
        let mut hasher = Keccak256::new();
        hasher.update(Self::NODE_ID_DOMAIN);
        hasher.update([scheme.id()]);
        hasher.update(root_public_key);
        hasher.finalize()
    }

    /// Signs `message` and returns the wire bundle carrying the signature and the root key, which
    /// [`PqPeerBundle`] decodes. A hash-based identity whose epoch expired while idle renews it
    /// first ([`RotatingEpochSigner::sign_renewing`]), so a quiet node still completes its next
    /// handshake.
    pub fn sign_bundle(&self, message: &B256) -> Result<Vec<u8>, EpochSignerError> {
        match self {
            Self::Direct(root) => {
                let mut bundle = Vec::with_capacity(Self::DIRECT_BUNDLE_LEN);
                bundle.push(Self::DIRECT_TAG);
                bundle.extend_from_slice(root.public_key());
                bundle.extend_from_slice(&root.sign(message));
                Ok(bundle)
            }
            Self::Epoch(signer) => {
                let signature = signer.sign_renewing(message)?;
                let mut bundle = Vec::with_capacity(1 + EpochSignature::encoded_len(self.scheme()));
                bundle.push(Self::EPOCH_TAG);
                signature.encode(&mut bundle);
                Ok(bundle)
            }
        }
    }
}

/// A token bucket bounding how fast unauthenticated peers can spend one-time epoch leaves.
///
/// Each inbound `/base/pq-transport/1` handshake costs a hash-based identity one of the
/// [`crate::EpochXmss::LEAVES`] leaves of its current epoch. Without a bound, a connection flood
/// would claim them faster than [`RotatingEpochSigner`] builds the next epoch, and every
/// handshake, including legitimate ones, would fail until it caught up.
#[derive(Debug)]
pub struct PqLeafRateLimit {
    /// Available tokens and when they were last refilled.
    bucket: Mutex<(f64, Instant)>,
}

impl PqLeafRateLimit {
    /// Leaves that may be spent back to back.
    pub const BURST: f64 = 32.0;
    /// Leaves per second the bucket refills at: half an epoch lasts 64 seconds, far longer than
    /// building the next one.
    pub const LEAVES_PER_SECOND: f64 = 8.0;

    /// A full bucket at `now`.
    pub const fn new(now: Instant) -> Self {
        Self { bucket: Mutex::new((Self::BURST, now)) }
    }

    /// Takes one token at `now`, or returns `false` if none is left.
    pub fn try_acquire(&self, now: Instant) -> bool {
        let mut bucket = self.bucket.lock().expect("the leaf rate limit is never poisoned");
        let refill =
            now.saturating_duration_since(bucket.1).as_secs_f64() * Self::LEAVES_PER_SECOND;
        bucket.0 = (bucket.0 + refill).min(Self::BURST);
        bucket.1 = bucket.1.max(now);
        if bucket.0 < 1.0 {
            return false;
        }
        bucket.0 -= 1.0;
        true
    }
}

/// A decoded [`PqPeerIdentity::sign_bundle`] bundle: a signature with the root key that made it,
/// directly or through an epoch certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PqPeerBundle {
    /// `0x01 || root_pk(897) || sig(666)`: a Falcon-512 signature by the root key.
    Direct {
        /// The Falcon-512 root public key.
        public_key: Bytes,
        /// The Falcon-512 signature.
        signature: Bytes,
    },
    /// `0x10 || EpochSignature::encode(..)`: a leaf signature of an epoch the root certified.
    Epoch(Box<EpochSignature>),
}

impl PqPeerBundle {
    /// Splits a bundle at its root scheme's exact lengths without verifying anything. Returns
    /// `None` for an unknown tag or any other length.
    pub fn decode(bundle: &[u8]) -> Option<Self> {
        let (&tag, body) = bundle.split_first()?;
        match tag {
            PqPeerIdentity::DIRECT_TAG => {
                let scheme = PqScheme::Falcon512;
                if body.len() != scheme.public_key_len() + scheme.signature_len() {
                    return None;
                }
                let (public_key, signature) = body.split_at(scheme.public_key_len());
                Some(Self::Direct {
                    public_key: Bytes::copy_from_slice(public_key),
                    signature: Bytes::copy_from_slice(signature),
                })
            }
            PqPeerIdentity::EPOCH_TAG => match EpochSignature::decode(body) {
                Ok((signature, [])) => Some(Self::Epoch(Box::new(signature))),
                _ => None,
            },
            _ => None,
        }
    }

    /// The root key's scheme.
    pub const fn scheme(&self) -> PqScheme {
        match self {
            Self::Direct { .. } => PqScheme::Falcon512,
            Self::Epoch(signature) => signature.certificate.root_scheme,
        }
    }

    /// The claimed signer's `PqNodeId`, see [`PqPeerIdentity::node_id_of`]. Authentic only once
    /// [`Self::verify`] holds.
    pub fn node_id(&self) -> B256 {
        let root_public_key = match self {
            Self::Direct { public_key, .. } => public_key,
            Self::Epoch(signature) => &signature.certificate.root_public_key,
        };
        PqPeerIdentity::node_id_of(self.scheme(), root_public_key)
    }

    /// Whether the bundle signs `message`. An epoch bundle must also be certified under
    /// [`EpochCertificate::P2P_DOMAIN`] and `chain_id` with a certificate covering `now` (Unix
    /// seconds).
    pub fn verify(&self, chain_id: u64, now: u64, message: &B256) -> bool {
        match self {
            Self::Direct { public_key, signature } => {
                PqScheme::Falcon512.verify(public_key, message, signature)
            }
            Self::Epoch(signature) => {
                signature.verify(EpochCertificate::P2P_DOMAIN, chain_id, now, message)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use super::*;

    const CHAIN_ID: u64 = 8453;
    const MESSAGE: B256 = B256::repeat_byte(0x5a);

    fn now() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
    }

    /// The scheme and `PqNodeId` of a bundle that decodes and verifies.
    fn verified(
        bundle: &[u8],
        chain_id: u64,
        now: u64,
        message: &B256,
    ) -> Option<(PqScheme, B256)> {
        let bundle = PqPeerBundle::decode(bundle)?;
        bundle.verify(chain_id, now, message).then(|| (bundle.scheme(), bundle.node_id()))
    }

    fn lean_sphincs() -> &'static PqPeerIdentity {
        static IDENTITY: OnceLock<PqPeerIdentity> = OnceLock::new();
        IDENTITY.get_or_init(|| {
            PqPeerIdentity::from_seed(PqScheme::LeanSphincs, [3; 32], CHAIN_ID).unwrap()
        })
    }

    #[test]
    fn only_post_quantum_schemes_identify_peers() {
        assert!(PqPeerIdentity::from_seed(PqScheme::P521, [1; 32], CHAIN_ID).is_none());
        assert!(matches!(
            PqPeerIdentity::from_seed(PqScheme::Falcon512, [1; 32], CHAIN_ID),
            Some(PqPeerIdentity::Direct(_))
        ));
        assert!(matches!(lean_sphincs(), PqPeerIdentity::Epoch(_)));
    }

    #[test]
    fn node_id_commits_to_the_scheme_and_root_key() {
        let falcon = PqPeerIdentity::from_seed(PqScheme::Falcon512, [1; 32], CHAIN_ID).unwrap();
        let public_key = falcon.root().public_key();
        let mut preimage = PqPeerIdentity::NODE_ID_DOMAIN.to_vec();
        preimage.push(0x01);
        preimage.extend_from_slice(public_key);
        assert_eq!(falcon.node_id(), alloy_primitives::keccak256(preimage));
        assert_ne!(falcon.node_id(), PqPeerIdentity::node_id_of(PqScheme::LeanSphincs, public_key));
    }

    #[test]
    fn direct_bundle_verifies_to_the_signers_node_id() {
        let falcon = PqPeerIdentity::from_seed(PqScheme::Falcon512, [1; 32], CHAIN_ID).unwrap();
        let bundle = falcon.sign_bundle(&MESSAGE).unwrap();
        assert_eq!(bundle.len(), PqPeerIdentity::DIRECT_BUNDLE_LEN);
        assert_eq!(
            verified(&bundle, CHAIN_ID, now(), &MESSAGE),
            Some((PqScheme::Falcon512, falcon.node_id()))
        );
        // Direct signatures carry no chain id: the handshake binds it into the message.
        assert!(verified(&bundle, CHAIN_ID, now(), &B256::ZERO).is_none());
    }

    #[test]
    fn epoch_bundle_verifies_only_for_its_chain_and_window() {
        let identity = lean_sphincs();
        let bundle = identity.sign_bundle(&MESSAGE).unwrap();
        assert!(bundle.len() <= PqPeerIdentity::MAX_BUNDLE_LEN);
        assert_eq!(bundle[0], PqPeerIdentity::EPOCH_TAG);
        assert_eq!(
            verified(&bundle, CHAIN_ID, now(), &MESSAGE),
            Some((PqScheme::LeanSphincs, identity.node_id()))
        );
        assert!(verified(&bundle, CHAIN_ID + 1, now(), &MESSAGE).is_none());
        let expired = now() + 2 * EpochCertificate::MAX_VALIDITY_SECS;
        assert!(verified(&bundle, CHAIN_ID, expired, &MESSAGE).is_none());
    }

    #[test]
    fn malformed_bundles_are_rejected() {
        let falcon = PqPeerIdentity::from_seed(PqScheme::Falcon512, [1; 32], CHAIN_ID).unwrap();
        let bundle = falcon.sign_bundle(&MESSAGE).unwrap();
        let mut tampered = bundle.clone();
        *tampered.last_mut().unwrap() ^= 1;
        let mut extended = bundle.clone();
        extended.push(0);
        let mut unknown_tag = bundle.clone();
        unknown_tag[0] = 0x02;
        let mut epoch_with_trailing = lean_sphincs().sign_bundle(&MESSAGE).unwrap();
        epoch_with_trailing.push(0);
        for malformed in [
            &[][..],
            &bundle[..bundle.len() - 1],
            &tampered,
            &extended,
            &unknown_tag,
            &epoch_with_trailing,
        ] {
            assert!(verified(malformed, CHAIN_ID, now(), &MESSAGE).is_none());
        }
    }

    #[test]
    fn the_leaf_rate_limit_allows_a_burst_then_refills_at_its_rate() {
        let start = Instant::now();
        let limit = PqLeafRateLimit::new(start);
        assert!((0..32).all(|_| limit.try_acquire(start)));
        assert!(!limit.try_acquire(start));

        let one_leaf_later = start + std::time::Duration::from_millis(125);
        assert!(limit.try_acquire(one_leaf_later));
        assert!(!limit.try_acquire(one_leaf_later));

        let much_later = start + std::time::Duration::from_secs(3_600);
        assert_eq!((0..100).filter(|_| limit.try_acquire(much_later)).count(), 32);
    }
}
