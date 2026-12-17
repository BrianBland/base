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
/// Like the sequencer's block key (section 7), the root key either signs each handshake directly
/// (any scheme that [`PqScheme::signs_blocks`]) or certifies rotating [`crate::EpochXmss`] trees
/// under [`EpochCertificate::P2P_DOMAIN`] whose one-time leaves sign handshakes (any post-quantum
/// scheme, required for FAEST).
#[derive(Debug)]
pub enum PqPeerIdentity {
    /// The root key signs each handshake.
    Direct(Arc<PqSigner>),
    /// The root key certifies the epoch trees that sign handshakes.
    Epoch(RotatingEpochSigner),
}

impl PqPeerIdentity {
    /// Domain prefix of [`Self::node_id_of`].
    pub const NODE_ID_DOMAIN: &'static [u8] = b"base:p2p-node-id:v1";
    /// Namespace of a direct handshake signature under a scheme that
    /// [`Self::signs_namespaced`]: the signature covers `union_unique(SIGNATURE_NAMESPACE, message)`
    /// ([`PqSigner::sign_namespaced`]). Also the `/base/pq-transport/2` transcript domain.
    pub const SIGNATURE_NAMESPACE: &'static [u8] = b"base:pq-transport:v2";
    /// Bundle tag of an epoch signature: `0x10 || EpochSignature::encode(..)`. A direct bundle's tag
    /// is its root scheme's id instead, `scheme_id(1) || root_pk || sig`; no scheme that signs
    /// directly has id `0x10`.
    pub const EPOCH_TAG: u8 = 0x10;
    /// Longest bundle of any identity: the direct or epoch signature under the root scheme with
    /// the longest key and signature.
    pub const MAX_BUNDLE_LEN: usize = {
        let mut max = 0;
        let mut index = 0;
        while index < PqScheme::ALL.len() {
            let scheme = PqScheme::ALL[index];
            if Self::supports(scheme) && 1 + EpochSignature::encoded_len(scheme) > max {
                max = 1 + EpochSignature::encoded_len(scheme);
            }
            if Self::signs_directly(scheme) && Self::direct_bundle_len(scheme) > max {
                max = Self::direct_bundle_len(scheme);
            }
            index += 1;
        }
        max
    };

    /// The identity of `root`: signing directly, or certifying epoch trees for `chain_id` when
    /// `epoch` is set (building and certifying the first one synchronously). `None` for a scheme
    /// that cannot identify peers (P-521, which is not post-quantum) and for direct signing with
    /// a scheme that cannot sign directly (FAEST).
    pub fn new(root: Arc<PqSigner>, chain_id: u64, epoch: bool) -> Option<Self> {
        let scheme = root.scheme();
        if epoch {
            Self::supports(scheme).then(|| {
                Self::Epoch(RotatingEpochSigner::new(root, EpochCertificate::P2P_DOMAIN, chain_id))
            })
        } else {
            Self::signs_directly(scheme).then(|| Self::Direct(root))
        }
    }

    /// [`Self::new`] with the root key [`PqSigner::from_seed`] derives.
    pub fn from_seed(scheme: PqScheme, seed: [u8; 32], chain_id: u64, epoch: bool) -> Option<Self> {
        Self::new(Arc::new(PqSigner::from_seed(scheme, seed)), chain_id, epoch)
    }

    /// A seed from the OS random source, for an identity that lasts until restart.
    ///
    /// # Panics
    ///
    /// If the OS random source fails.
    pub fn random_seed() -> [u8; 32] {
        let mut seed = [0; 32];
        aws_lc_rs::rand::fill(&mut seed).expect("the OS random source is available");
        seed
    }

    /// Whether `scheme` may identify a peer through epoch trees: every post-quantum scheme.
    pub const fn supports(scheme: PqScheme) -> bool {
        scheme.certifies_epochs()
    }

    /// Whether `scheme` may sign handshakes directly: the schemes that sign blocks directly.
    pub const fn signs_directly(scheme: PqScheme) -> bool {
        scheme.signs_blocks()
    }

    /// Whether a direct signature under `scheme` covers [`Self::SIGNATURE_NAMESPACE`] and is
    /// verified with Commonware: ML-DSA, FN-DSA and the SLH-DSA-128 sets. leanSPHINCS, the other
    /// direct scheme, signs the raw message.
    pub const fn signs_namespaced(scheme: PqScheme) -> bool {
        Self::signs_directly(scheme) && !matches!(scheme, PqScheme::LeanSphincs)
    }

    /// Length of a direct bundle under `scheme`: `scheme_id(1) || root_pk || sig`.
    pub const fn direct_bundle_len(scheme: PqScheme) -> usize {
        1 + scheme.public_key_len() + scheme.signature_len()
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
                let mut bundle = Vec::with_capacity(Self::direct_bundle_len(root.scheme()));
                bundle.push(root.scheme().id());
                bundle.extend_from_slice(root.public_key());
                let signature = root
                    .sign_namespaced(Self::SIGNATURE_NAMESPACE, message.as_slice())
                    .unwrap_or_else(|| root.sign(message));
                bundle.extend_from_slice(&signature);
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
/// Each inbound `/base/pq-transport/2` handshake costs a hash-based identity one of the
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
    /// `scheme_id(1) || root_pk || sig`: a signature by the root key, under a scheme that
    /// [`PqPeerIdentity::signs_directly`].
    Direct {
        /// The root key's scheme.
        scheme: PqScheme,
        /// The root public key.
        public_key: Bytes,
        /// The signature.
        signature: Bytes,
    },
    /// `0x10 || EpochSignature::encode(..)`: a leaf signature of an epoch the root certified.
    Epoch(Box<EpochSignature>),
}

impl PqPeerBundle {
    /// Splits a bundle at its root scheme's exact lengths without verifying anything. Returns
    /// `None` for an unknown tag, a scheme that cannot sign directly, or any other length.
    pub fn decode(bundle: &[u8]) -> Option<Self> {
        let (&tag, body) = bundle.split_first()?;
        if tag == PqPeerIdentity::EPOCH_TAG {
            return match EpochSignature::decode(body) {
                Ok((signature, [])) => Some(Self::Epoch(Box::new(signature))),
                _ => None,
            };
        }
        let scheme = PqScheme::from_id(tag).filter(|&s| PqPeerIdentity::signs_directly(s))?;
        if bundle.len() != PqPeerIdentity::direct_bundle_len(scheme) {
            return None;
        }
        let (public_key, signature) = body.split_at(scheme.public_key_len());
        Some(Self::Direct {
            scheme,
            public_key: Bytes::copy_from_slice(public_key),
            signature: Bytes::copy_from_slice(signature),
        })
    }

    /// The root key's scheme.
    pub const fn scheme(&self) -> PqScheme {
        match self {
            Self::Direct { scheme, .. } => *scheme,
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
            Self::Direct { scheme, public_key, signature }
                if PqPeerIdentity::signs_namespaced(*scheme) =>
            {
                scheme.verify_namespaced(
                    public_key,
                    PqPeerIdentity::SIGNATURE_NAMESPACE,
                    message.as_slice(),
                    signature,
                )
            }
            Self::Direct { scheme, public_key, signature } => {
                scheme.verify(public_key, message, signature)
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
            PqPeerIdentity::from_seed(PqScheme::LeanSphincs, [3; 32], CHAIN_ID, true).unwrap()
        })
    }

    fn falcon() -> PqPeerIdentity {
        PqPeerIdentity::from_seed(PqScheme::Falcon512, [1; 32], CHAIN_ID, false).unwrap()
    }

    fn direct_schemes() -> impl Iterator<Item = PqScheme> {
        PqScheme::ALL.into_iter().filter(|&scheme| PqPeerIdentity::signs_directly(scheme))
    }

    #[test]
    fn identities_sign_directly_or_through_epochs_as_their_scheme_allows() {
        for epoch in [false, true] {
            assert!(PqPeerIdentity::from_seed(PqScheme::P521, [1; 32], CHAIN_ID, epoch).is_none());
        }
        assert!(matches!(falcon(), PqPeerIdentity::Direct(_)));
        assert!(matches!(lean_sphincs(), PqPeerIdentity::Epoch(_)));
        assert!(PqPeerIdentity::from_seed(PqScheme::Faest128f, [1; 32], CHAIN_ID, false).is_none());
        assert!(matches!(
            PqPeerIdentity::from_seed(PqScheme::Faest128f, [1; 32], CHAIN_ID, true),
            Some(PqPeerIdentity::Epoch(_))
        ));
        let expected = [
            PqScheme::Falcon512,
            PqScheme::LeanSphincs,
            PqScheme::SlhDsaSha2128s,
            PqScheme::MlDsa44,
            PqScheme::MlDsa65,
            PqScheme::MlDsa87,
            PqScheme::SlhDsaSha2128f,
            PqScheme::SlhDsaShake128s,
            PqScheme::SlhDsaShake128f,
        ];
        assert_eq!(direct_schemes().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn node_id_commits_to_the_scheme_and_root_key() {
        let falcon = falcon();
        let public_key = falcon.root().public_key();
        let mut preimage = PqPeerIdentity::NODE_ID_DOMAIN.to_vec();
        preimage.push(0x01);
        preimage.extend_from_slice(public_key);
        assert_eq!(falcon.node_id(), alloy_primitives::keccak256(preimage));
        assert_ne!(falcon.node_id(), PqPeerIdentity::node_id_of(PqScheme::LeanSphincs, public_key));
    }

    /// The Falcon-512 bundle keeps its original encoding, `0x01 || root_pk(897) || sig(666)`: the
    /// direct tag is the scheme id, and Falcon-512's is `0x01`.
    #[test]
    fn the_falcon_bundle_keeps_its_encoding() {
        let falcon = falcon();
        let bundle = falcon.sign_bundle(&MESSAGE).unwrap();
        assert_eq!(bundle.len(), 1 + 897 + 666);
        assert_eq!(bundle[0], 0x01);
        assert_eq!(&bundle[1..898], falcon.root().public_key());
    }

    #[test]
    fn direct_bundles_verify_to_the_signers_node_id_under_every_direct_scheme() {
        for scheme in direct_schemes() {
            let identity = PqPeerIdentity::from_seed(scheme, [1; 32], CHAIN_ID, false).unwrap();
            let bundle = identity.sign_bundle(&MESSAGE).unwrap();
            assert_eq!(bundle.len(), PqPeerIdentity::direct_bundle_len(scheme), "{scheme:?}");
            assert!(bundle.len() <= PqPeerIdentity::MAX_BUNDLE_LEN, "{scheme:?}");
            assert_eq!(bundle[0], scheme.id(), "{scheme:?}");
            assert_eq!(
                verified(&bundle, CHAIN_ID, now(), &MESSAGE),
                Some((scheme, identity.node_id())),
                "{scheme:?}"
            );
            // Direct signatures carry no chain id: the handshake binds it into the message.
            assert!(verified(&bundle, CHAIN_ID, now(), &B256::ZERO).is_none(), "{scheme:?}");

            let mut tampered = bundle.clone();
            *tampered.last_mut().unwrap() ^= 1;
            let mut extended = bundle.clone();
            extended.push(0);
            for malformed in [&bundle[..bundle.len() - 1], &tampered, &extended] {
                assert!(verified(malformed, CHAIN_ID, now(), &MESSAGE).is_none(), "{scheme:?}");
            }
        }
    }

    /// Existing seeds keep their root keys, so their `PqNodeId`s, across the move to
    /// `/base/pq-transport/2`: the ids of `[1; 32]` as `/base/pq-transport/1` derived them, for every
    /// post-quantum root scheme (FAEST through epoch identities).
    #[test]
    fn existing_seeds_keep_their_node_ids() {
        use alloy_primitives::b256;

        for (scheme, node_id) in [
            (
                PqScheme::Falcon512,
                b256!("0x70f01639bff92afb2c931b6dcca627b74da21abbabfef4f20ee4620bfa2e9e6c"),
            ),
            (
                PqScheme::LeanSphincs,
                b256!("0x3964711c30dc34f9541bed0241b74e199437869804f153d5d30b5f148e6db5f8"),
            ),
            (
                PqScheme::SlhDsaSha2128s,
                b256!("0x0e6c81c63c170854bc48cb85a449743d61e2422418be17f5ee9447030430ae77"),
            ),
            (
                PqScheme::MlDsa44,
                b256!("0xf981d5ff4a135088c83950501123eea10700d5c2ff580517edc345adb12d7fda"),
            ),
            (
                PqScheme::MlDsa65,
                b256!("0xe213ccc031f1ec9f0c50c06902c8bd854658e2f21f74d69fbd51fb8ee5d2d19c"),
            ),
            (
                PqScheme::MlDsa87,
                b256!("0xb40dacc9451695a1ae2dc522dee002516f2ebea96dede654e1df684ea377a7ec"),
            ),
            (
                PqScheme::SlhDsaSha2128f,
                b256!("0x070c6e0631cdea9dc12f38b78f339f34be8837630b8a1453eb1f1ca54d3960c4"),
            ),
            (
                PqScheme::SlhDsaShake128s,
                b256!("0xd5ae3218b039ffbbd3e8c5e10ce5aa149f664e12d65acfa3d3c6a0f57fad6245"),
            ),
            (
                PqScheme::SlhDsaShake128f,
                b256!("0x45691aa1df73121c2759f8bc1c593d630e5f9d60df38685344d5fa0808c44653"),
            ),
        ] {
            let identity = PqPeerIdentity::from_seed(scheme, [1; 32], CHAIN_ID, false).unwrap();
            assert_eq!(identity.node_id(), node_id, "{scheme:?}");
        }
        for (scheme, public_key_hash) in [
            (
                PqScheme::Faest128s,
                b256!("0xd8c6596b85d6040c99828547e921c0ebd6e29cf44b02715d65033fb6f064bbab"),
            ),
            (
                PqScheme::Faest128f,
                b256!("0x5ea60ab18906e8d2e2f609431c4a89d00e7dbdc00c7e6e72ab13c09bad920a8a"),
            ),
        ] {
            let root = PqSigner::from_seed(scheme, [1; 32]);
            assert_eq!(
                alloy_primitives::keccak256(root.public_key()),
                public_key_hash,
                "{scheme:?}"
            );
        }
    }

    /// A namespaced direct signature covers `base:pq-transport:v2`: it does not verify as a
    /// signature of the raw message (what `/base/pq-transport/1` signed) or under another
    /// namespace. leanSPHINCS still signs the raw message.
    #[test]
    fn namespaced_direct_signatures_cover_the_transport_namespace() {
        for scheme in direct_schemes() {
            let root = PqSigner::from_seed(scheme, [1; 32]);
            let bundle = PqPeerIdentity::Direct(Arc::new(PqSigner::from_seed(scheme, [1; 32])))
                .sign_bundle(&MESSAGE)
                .unwrap();
            let signature = &bundle[1 + scheme.public_key_len()..];
            let raw = scheme.verify(root.public_key(), &MESSAGE, signature);
            assert_eq!(raw, !PqPeerIdentity::signs_namespaced(scheme), "{scheme:?}");
            if PqPeerIdentity::signs_namespaced(scheme) {
                assert!(scheme.verify_namespaced(
                    root.public_key(),
                    PqPeerIdentity::SIGNATURE_NAMESPACE,
                    MESSAGE.as_slice(),
                    signature
                ));
                assert!(!scheme.verify_namespaced(
                    root.public_key(),
                    b"base:pq-transport:v1",
                    MESSAGE.as_slice(),
                    signature
                ));
            }
        }
    }

    /// A tag that is not a direct scheme's id is rejected even with a body of that scheme's exact
    /// lengths: unknown ids, P-521 (not post-quantum) and FAEST (epoch signing only).
    #[test]
    fn bundles_tagged_with_unknown_or_non_direct_schemes_are_rejected() {
        assert!(!PqPeerIdentity::signs_directly(
            PqScheme::from_id(PqPeerIdentity::EPOCH_TAG).unwrap_or(PqScheme::P521)
        ));
        for scheme in [PqScheme::P521, PqScheme::Faest128s, PqScheme::Faest128f] {
            let mut bundle = vec![0; PqPeerIdentity::direct_bundle_len(scheme)];
            bundle[0] = scheme.id();
            assert!(PqPeerBundle::decode(&bundle).is_none(), "{scheme:?}");
        }
        let falcon_bundle = falcon().sign_bundle(&MESSAGE).unwrap();
        for tag in (0..=u8::MAX).filter(|&tag| {
            tag != PqPeerIdentity::EPOCH_TAG
                && PqScheme::from_id(tag)
                    .is_none_or(|scheme| !PqPeerIdentity::signs_directly(scheme))
        }) {
            let mut bundle = falcon_bundle.clone();
            bundle[0] = tag;
            assert!(PqPeerBundle::decode(&bundle).is_none(), "tag {tag:#04x}");
        }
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
        let mut epoch_with_trailing = lean_sphincs().sign_bundle(&MESSAGE).unwrap();
        epoch_with_trailing.push(0);
        for malformed in [&[][..], &[PqPeerIdentity::EPOCH_TAG], &epoch_with_trailing] {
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
