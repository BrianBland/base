use std::{
    fmt,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use alloy_primitives::B256;

use crate::{EpochCertificate, EpochSignature, EpochXmss, PqSigner};

/// An epoch tree with its certificate and the count of leaves claimed so far.
#[derive(Debug)]
pub struct CertifiedEpoch {
    /// The epoch tree.
    pub tree: EpochXmss,
    /// The root key's certificate of [`Self::tree`].
    pub certificate: EpochCertificate,
    next_leaf: AtomicU32,
}

/// A thread-safe epoch signer that keeps a certified epoch ready (`docs/pq/SPEC.md`, section 7.1).
///
/// Once half the leaves are claimed, or 60 seconds before the certificate expires, a background
/// thread builds and certifies the next epoch and swaps it in. Signing fails closed instead of
/// reusing a leaf when the current epoch runs out first.
#[derive(Debug)]
pub struct RotatingEpochSigner {
    root: Arc<PqSigner>,
    domain: &'static [u8],
    chain_id: u64,
    current: Arc<RwLock<Arc<CertifiedEpoch>>>,
    prebuilding: Arc<AtomicBool>,
}

/// Why an epoch signer refused to sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EpochSignerError {
    /// Every leaf of the current epoch is claimed and the next epoch is not ready yet.
    Exhausted,
    /// The current certificate has expired and the next epoch is not ready yet.
    Expired,
}

impl CertifiedEpoch {
    /// Builds a tree from fresh OS entropy, which is never persisted, and certifies it with
    /// `root` under `domain` and `chain_id` for `valid_from..=valid_until`.
    ///
    /// # Panics
    ///
    /// If `root`'s scheme cannot certify epochs ([`crate::PqScheme::certifies_epochs`]), or the OS
    /// random source fails.
    pub fn generate(
        root: &PqSigner,
        domain: &[u8],
        chain_id: u64,
        valid_from: u64,
        valid_until: u64,
    ) -> Self {
        assert!(root.scheme().certifies_epochs(), "{:?} cannot certify epochs", root.scheme());
        let mut seeds = [0; 64];
        aws_lc_rs::rand::fill(&mut seeds).expect("the OS random source is available");
        let (secret_seed, pub_seed) = seeds.split_at(32);
        let tree =
            EpochXmss::new(secret_seed.try_into().expect("32 bytes"), B256::from_slice(pub_seed));
        let mut certificate = EpochCertificate {
            root_scheme: root.scheme(),
            root_public_key: root.public_key().to_vec().into(),
            signature: Default::default(),
            valid_from,
            valid_until,
            pub_seed: tree.pub_seed(),
            epoch_root: tree.root(),
        };
        certificate.signature = root.sign(&certificate.digest(domain, chain_id)).into();
        Self { tree, certificate, next_leaf: AtomicU32::new(0) }
    }

    /// Claims the next leaf, then signs `message` with it. Fails closed once every leaf is claimed,
    /// so no leaf ever signs twice, even across threads.
    pub fn sign(&self, message: &B256) -> Result<EpochSignature, EpochSignerError> {
        let leaf = self.next_leaf.fetch_add(1, Ordering::Relaxed);
        self.tree.sign(&self.certificate, leaf, message).ok_or(EpochSignerError::Exhausted)
    }

    /// Number of leaf claims so far, including refused claims past the last leaf.
    pub fn leaves_claimed(&self) -> u32 {
        self.next_leaf.load(Ordering::Relaxed)
    }
}

impl RotatingEpochSigner {
    /// Claimed leaves at which the next epoch starts building.
    pub const ROTATE_AT_LEAF: u32 = EpochXmss::LEAVES / 2;
    /// Seconds before `valid_until` at which the next epoch starts building.
    pub const ROTATE_BEFORE_EXPIRY_SECS: u64 = 60;
    /// How far `valid_from` reaches back, so a message timestamped slightly before the epoch was
    /// built is still covered.
    pub const BACKDATE_SECS: u64 = 60;

    /// Builds and certifies the first epoch synchronously; see [`CertifiedEpoch::generate`].
    pub fn new(root: Arc<PqSigner>, domain: &'static [u8], chain_id: u64) -> Self {
        let first = Self::generate_epoch(&root, domain, chain_id);
        Self {
            root,
            domain,
            chain_id,
            current: Arc::new(RwLock::new(Arc::new(first))),
            prebuilding: Arc::new(AtomicBool::new(false)),
        }
    }

    /// The long-term key that certifies every epoch.
    pub fn root(&self) -> &PqSigner {
        &self.root
    }

    /// The epoch currently signing.
    pub fn current(&self) -> Arc<CertifiedEpoch> {
        Arc::clone(&self.current.read().expect("the epoch lock is never poisoned"))
    }

    /// Signs `message` with a fresh leaf of the current epoch, starting the next epoch's build when
    /// due.
    pub fn sign(&self, message: &B256) -> Result<EpochSignature, EpochSignerError> {
        let epoch = self.current();
        let now = Self::now();
        if now > epoch.certificate.valid_until {
            self.prebuild_after(&epoch);
            return Err(EpochSignerError::Expired);
        }
        let signature = epoch.sign(message);
        if epoch.leaves_claimed() >= Self::ROTATE_AT_LEAF
            || now + Self::ROTATE_BEFORE_EXPIRY_SECS >= epoch.certificate.valid_until
        {
            self.prebuild_after(&epoch);
        }
        signature
    }

    /// Starts building the epoch to replace `epoch` on a background thread, unless one is already
    /// building or `epoch` has already been replaced.
    fn prebuild_after(&self, epoch: &Arc<CertifiedEpoch>) {
        if !Arc::ptr_eq(epoch, &self.current()) || self.prebuilding.swap(true, Ordering::AcqRel) {
            return;
        }
        let (root, domain, chain_id) = (Arc::clone(&self.root), self.domain, self.chain_id);
        let (current, prebuilding) = (Arc::clone(&self.current), Arc::clone(&self.prebuilding));
        std::thread::spawn(move || {
            let next = Arc::new(Self::generate_epoch(&root, domain, chain_id));
            *current.write().expect("the epoch lock is never poisoned") = next;
            prebuilding.store(false, Ordering::Release);
        });
    }

    fn generate_epoch(root: &PqSigner, domain: &[u8], chain_id: u64) -> CertifiedEpoch {
        let valid_from = Self::now().saturating_sub(Self::BACKDATE_SECS);
        let valid_until = valid_from + EpochCertificate::MAX_VALIDITY_SECS;
        CertifiedEpoch::generate(root, domain, chain_id, valid_from, valid_until)
    }

    fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
    }
}

impl fmt::Display for EpochSignerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Exhausted => "every leaf of the current epoch is used and the next is not ready",
            Self::Expired => "the current epoch has expired and the next is not ready",
        })
    }
}

impl std::error::Error for EpochSignerError {}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, time::Duration};

    use super::*;
    use crate::PqScheme;

    const CHAIN_ID: u64 = 8453;

    fn falcon_root() -> Arc<PqSigner> {
        Arc::new(PqSigner::from_seed(PqScheme::Falcon512, [9; 32]))
    }

    fn message(index: u32) -> B256 {
        B256::left_padding_from(&index.to_be_bytes())
    }

    #[test]
    fn a_certified_epoch_signs_each_leaf_once_then_fails_closed() {
        let epoch = CertifiedEpoch::generate(
            &falcon_root(),
            EpochCertificate::BLOCK_DOMAIN,
            CHAIN_ID,
            0,
            EpochCertificate::MAX_VALIDITY_SECS,
        );
        let leaves: HashSet<u32> = (0..EpochXmss::LEAVES)
            .map(|index| epoch.sign(&message(index)).unwrap().leaf_index)
            .collect();
        assert_eq!(leaves.len(), EpochXmss::LEAVES as usize);

        for index in 0..3 {
            assert_eq!(epoch.sign(&message(index)), Err(EpochSignerError::Exhausted));
        }
    }

    #[test]
    fn rotation_continues_past_one_epoch_without_reusing_a_leaf() {
        let signer =
            RotatingEpochSigner::new(falcon_root(), EpochCertificate::BLOCK_DOMAIN, CHAIN_ID);
        let first_root = signer.current().certificate.epoch_root;
        let mut used = HashSet::new();
        let mut signed = 0;
        let mut attempts = 0;
        while signed < EpochXmss::LEAVES + EpochXmss::LEAVES / 4 {
            attempts += 1;
            assert!(attempts < 1_000_000, "the next epoch never arrived");
            match signer.sign(&message(signed)) {
                Ok(signature) => {
                    let certificate = &signature.certificate;
                    assert!(
                        used.insert((certificate.epoch_root, signature.leaf_index)),
                        "leaf {} reused",
                        signature.leaf_index
                    );
                    if signature.leaf_index % 256 == 0 {
                        assert!(signature.verify(
                            EpochCertificate::BLOCK_DOMAIN,
                            CHAIN_ID,
                            RotatingEpochSigner::now(),
                            &message(signed)
                        ));
                    }
                    signed += 1;
                }
                // The next epoch is still building: waiting is the documented fail-closed path.
                Err(EpochSignerError::Exhausted) => std::thread::sleep(Duration::from_millis(10)),
                Err(error) => panic!("{error}"),
            }
        }
        assert_ne!(signer.current().certificate.epoch_root, first_root);
    }
}
