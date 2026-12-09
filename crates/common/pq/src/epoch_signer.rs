use std::{
    fmt,
    panic::{self, AssertUnwindSafe},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use alloy_primitives::B256;
use aws_lc_rs::error::Unspecified;

use crate::{EpochCertificate, EpochSignature, EpochXmss, PqSigner};

/// An epoch tree with its certificate and the count of leaves claimed so far.
///
/// The tree stays private: [`Self::sign`] is the only way to sign with it, so every signature
/// claims a fresh leaf.
#[derive(Debug)]
pub struct CertifiedEpoch {
    tree: EpochXmss,
    certificate: EpochCertificate,
    next_leaf: AtomicU32,
}

/// Builds and certifies an epoch with the signature of [`CertifiedEpoch::generate`].
pub type EpochBuilder = fn(&PqSigner, &[u8], u64, u64, u64) -> Result<CertifiedEpoch, Unspecified>;

/// A thread-safe epoch signer that keeps a certified epoch ready (`docs/pq/SPEC.md`, section 7.1).
///
/// Once half the leaves are claimed, or 60 seconds before the certificate expires, a background
/// thread builds and certifies the next epoch and swaps it in. Signing fails closed instead of
/// reusing a leaf, or signing outside the certificate's validity window, when the current epoch
/// runs out first. A failed or panicking build is retried on the next signature or
/// [`Self::refresh`]. [`Self::sign_renewing`] instead replaces an expired epoch synchronously, for
/// signers that may sit idle past the validity window.
#[derive(Debug)]
pub struct RotatingEpochSigner {
    root: Arc<PqSigner>,
    domain: &'static [u8],
    chain_id: u64,
    current: Arc<RwLock<Arc<CertifiedEpoch>>>,
    prebuilding: Arc<AtomicBool>,
    /// Serializes [`Self::sign_renewing`]'s synchronous rebuilds, so concurrent callers build once.
    renewing: Arc<Mutex<()>>,
    /// Builds each replacement epoch; [`CertifiedEpoch::generate`] except in tests that simulate
    /// a failing build.
    build_epoch: EpochBuilder,
}

/// Why an epoch signer refused to sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EpochSignerError {
    /// Every leaf of the current epoch is claimed and the next epoch is not ready yet.
    Exhausted,
    /// The current certificate does not cover the timestamp to sign at, normally because it
    /// expired, and the next epoch is not ready yet.
    Expired,
}

impl CertifiedEpoch {
    /// Builds a tree from fresh OS entropy, which is never persisted, and certifies it with
    /// `root` under `domain` and `chain_id` for `valid_from..=valid_until`.
    ///
    /// Fails if the OS random source does.
    ///
    /// # Panics
    ///
    /// If `root`'s scheme cannot certify epochs ([`crate::PqScheme::certifies_epochs`]).
    pub fn generate(
        root: &PqSigner,
        domain: &[u8],
        chain_id: u64,
        valid_from: u64,
        valid_until: u64,
    ) -> Result<Self, Unspecified> {
        assert!(root.scheme().certifies_epochs(), "{:?} cannot certify epochs", root.scheme());
        let mut secret_seed = [0; 32];
        let mut pub_seed = B256::ZERO;
        aws_lc_rs::rand::fill(&mut secret_seed)?;
        aws_lc_rs::rand::fill(pub_seed.as_mut_slice())?;
        let tree = EpochXmss::new(secret_seed, pub_seed);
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
        Ok(Self { tree, certificate, next_leaf: AtomicU32::new(0) })
    }

    /// The root key's certificate of this epoch's tree.
    pub const fn certificate(&self) -> &EpochCertificate {
        &self.certificate
    }

    /// Claims the next leaf, then signs `message` with it. Fails closed once every leaf is claimed,
    /// so no leaf ever signs twice, even across threads.
    pub fn sign(&self, message: &B256) -> Result<EpochSignature, EpochSignerError> {
        let leaf = self
            .next_leaf
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |next| {
                (next < EpochXmss::LEAVES).then_some(next + 1)
            })
            .map_err(|_| EpochSignerError::Exhausted)?;
        self.tree.sign(&self.certificate, leaf, message).ok_or(EpochSignerError::Exhausted)
    }

    /// Number of leaves claimed so far, at most [`EpochXmss::LEAVES`].
    pub fn leaves_claimed(&self) -> u32 {
        self.next_leaf.load(Ordering::Acquire)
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
    ///
    /// # Panics
    ///
    /// If the OS random source fails, or `root`'s scheme cannot certify epochs.
    pub fn new(root: Arc<PqSigner>, domain: &'static [u8], chain_id: u64) -> Self {
        let build_epoch = CertifiedEpoch::generate;
        let first = Self::build_current(build_epoch, &root, domain, chain_id)
            .expect("the OS random source is available");
        Self {
            root,
            domain,
            chain_id,
            current: Arc::new(RwLock::new(Arc::new(first))),
            prebuilding: Arc::new(AtomicBool::new(false)),
            renewing: Arc::new(Mutex::new(())),
            build_epoch,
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

    /// Signs `message` at the current wall-clock time; see [`Self::sign_for_timestamp`].
    pub fn sign(&self, message: &B256) -> Result<EpochSignature, EpochSignerError> {
        self.sign_for_timestamp(message, Self::now())
    }

    /// Signs `message`, which verifiers check at `timestamp` (a block's own timestamp), with a fresh
    /// leaf of the current epoch, then starts the next epoch's build when due.
    ///
    /// Refuses without claiming a leaf when the current certificate does not cover `timestamp`, so
    /// no leaf is spent on a signature verifiers reject.
    pub fn sign_for_timestamp(
        &self,
        message: &B256,
        timestamp: u64,
    ) -> Result<EpochSignature, EpochSignerError> {
        let epoch = self.current();
        let signature = if epoch.certificate.covers(timestamp) {
            epoch.sign(message)
        } else {
            Err(EpochSignerError::Expired)
        };
        self.rotate_if_due(&epoch, timestamp);
        signature
    }

    /// Starts the next epoch's build if the current one is due for rotation at `timestamp` or the
    /// wall clock, without signing. Call it while not signing, so an epoch that would expire while
    /// idle is replaced before the next signature is needed.
    pub fn refresh(&self, timestamp: u64) {
        self.rotate_if_due(&self.current(), timestamp);
    }

    /// Like [`Self::sign`], but when the current epoch has expired, for example because nothing
    /// was signed for longer than its validity window, builds and certifies a replacement on the
    /// calling thread and signs with that. A leaf shortage still fails closed with
    /// [`EpochSignerError::Exhausted`].
    pub fn sign_renewing(&self, message: &B256) -> Result<EpochSignature, EpochSignerError> {
        let now = Self::now();
        match self.sign_for_timestamp(message, now) {
            Err(EpochSignerError::Expired) => {
                self.renew_expired(now)?;
                self.sign_for_timestamp(message, now)
            }
            signed => signed,
        }
    }

    /// Replaces the current epoch with a freshly built one unless it, or a replacement another
    /// caller built meanwhile, covers `timestamp`.
    fn renew_expired(&self, timestamp: u64) -> Result<(), EpochSignerError> {
        let _renewing = self.renewing.lock().expect("the renew lock is never poisoned");
        if self.current().certificate.covers(timestamp) {
            return Ok(());
        }
        let next = Self::build_current(self.build_epoch, &self.root, self.domain, self.chain_id)
            .map_err(|_| EpochSignerError::Expired)?;
        *self.current.write().expect("the epoch lock is never poisoned") = Arc::new(next);
        Ok(())
    }

    fn rotate_if_due(&self, epoch: &Arc<CertifiedEpoch>, timestamp: u64) {
        let latest = timestamp.max(Self::now());
        if epoch.leaves_claimed() >= Self::ROTATE_AT_LEAF
            || latest.saturating_add(Self::ROTATE_BEFORE_EXPIRY_SECS)
                >= epoch.certificate.valid_until
        {
            self.prebuild_after(epoch);
        }
    }

    /// Starts building the epoch to replace `epoch` on a background thread, unless one is already
    /// building or `epoch` has already been replaced. A build that fails or panics leaves `epoch`
    /// in place and lets the next call try again.
    fn prebuild_after(&self, epoch: &Arc<CertifiedEpoch>) {
        if !Arc::ptr_eq(epoch, &self.current()) || self.prebuilding.swap(true, Ordering::AcqRel) {
            return;
        }
        let (root, domain, chain_id) = (Arc::clone(&self.root), self.domain, self.chain_id);
        let (current, prebuilding) = (Arc::clone(&self.current), Arc::clone(&self.prebuilding));
        let build_epoch = self.build_epoch;
        let spawned = std::thread::Builder::new().name("epoch-prebuild".into()).spawn(move || {
            let built = panic::catch_unwind(AssertUnwindSafe(|| {
                Self::build_current(build_epoch, &root, domain, chain_id)
            }));
            if let Ok(Ok(next)) = built {
                *current.write().expect("the epoch lock is never poisoned") = Arc::new(next);
            }
            prebuilding.store(false, Ordering::Release);
        });
        if spawned.is_err() {
            self.prebuilding.store(false, Ordering::Release);
        }
    }

    /// Builds an epoch valid from [`Self::BACKDATE_SECS`] ago for the longest accepted window.
    fn build_current(
        build_epoch: EpochBuilder,
        root: &PqSigner,
        domain: &[u8],
        chain_id: u64,
    ) -> Result<CertifiedEpoch, Unspecified> {
        let valid_from = Self::now().saturating_sub(Self::BACKDATE_SECS);
        let valid_until = valid_from + EpochCertificate::MAX_VALIDITY_SECS;
        build_epoch(root, domain, chain_id, valid_from, valid_until)
    }

    fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
    }
}

impl fmt::Display for EpochSignerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Exhausted => "every leaf of the current epoch is used and the next is not ready",
            Self::Expired => {
                "the current epoch does not cover the timestamp and the next is not ready"
            }
        })
    }
}

impl std::error::Error for EpochSignerError {}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashSet,
        time::{Duration, Instant},
    };

    use super::*;
    use crate::PqScheme;

    const CHAIN_ID: u64 = 8453;

    fn falcon_root() -> Arc<PqSigner> {
        Arc::new(PqSigner::from_seed(PqScheme::Falcon512, [9; 32]))
    }

    fn message(index: u32) -> B256 {
        B256::left_padding_from(&index.to_be_bytes())
    }

    fn block_signer() -> RotatingEpochSigner {
        RotatingEpochSigner::new(falcon_root(), EpochCertificate::BLOCK_DOMAIN, CHAIN_ID)
    }

    /// Polls `rotated` until it holds, failing after a generous bound on one epoch build.
    fn wait_until(mut rotated: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !rotated() {
            assert!(Instant::now() < deadline, "the next epoch never arrived");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_certified_epoch_signs_each_leaf_once_then_stays_exhausted() {
        let epoch = CertifiedEpoch::generate(
            &falcon_root(),
            EpochCertificate::BLOCK_DOMAIN,
            CHAIN_ID,
            0,
            EpochCertificate::MAX_VALIDITY_SECS,
        )
        .unwrap();
        let leaves: HashSet<u32> = (0..EpochXmss::LEAVES)
            .map(|index| epoch.sign(&message(index)).unwrap().leaf_index)
            .collect();
        assert_eq!(leaves.len(), EpochXmss::LEAVES as usize);

        // Refused claims never advance the counter, so it cannot wrap back to leaf 0.
        for index in 0..1_000 {
            assert_eq!(epoch.sign(&message(index)), Err(EpochSignerError::Exhausted));
            assert_eq!(epoch.leaves_claimed(), EpochXmss::LEAVES);
        }
    }

    #[test]
    fn rotation_continues_past_one_epoch_without_reusing_a_leaf() {
        let signer = block_signer();
        let first_root = signer.current().certificate().epoch_root;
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
        assert_ne!(signer.current().certificate().epoch_root, first_root);
    }

    #[test]
    fn a_timestamp_outside_the_certificate_claims_no_leaf_and_starts_rotation() {
        let signer = block_signer();
        let first = signer.current();
        let certificate = first.certificate();
        for timestamp in [certificate.valid_from - 1, certificate.valid_until + 1] {
            assert_eq!(
                signer.sign_for_timestamp(&message(0), timestamp),
                Err(EpochSignerError::Expired)
            );
        }
        assert_eq!(first.leaves_claimed(), 0);

        // Signing past `valid_until` started the replacement, which covers the current time.
        wait_until(|| !Arc::ptr_eq(&signer.current(), &first));
        let signature = signer.sign_for_timestamp(&message(1), RotatingEpochSigner::now()).unwrap();
        assert_ne!(signature.certificate.epoch_root, certificate.epoch_root);
    }

    #[test]
    fn a_failed_or_panicking_build_is_retried() {
        static BUILDS: AtomicU32 = AtomicU32::new(0);
        fn flaky_build(
            root: &PqSigner,
            domain: &[u8],
            chain_id: u64,
            valid_from: u64,
            valid_until: u64,
        ) -> Result<CertifiedEpoch, Unspecified> {
            match BUILDS.fetch_add(1, Ordering::SeqCst) {
                0 => Err(Unspecified),
                1 => panic!("simulated epoch build panic"),
                _ => CertifiedEpoch::generate(root, domain, chain_id, valid_from, valid_until),
            }
        }

        let mut signer = block_signer();
        signer.build_epoch = flaky_build;
        let first = signer.current();
        let expired = first.certificate().valid_until + 1;

        wait_until(|| {
            signer.refresh(expired);
            !Arc::ptr_eq(&signer.current(), &first)
        });
        assert!(BUILDS.load(Ordering::SeqCst) >= 3);
        assert!(signer.sign(&message(0)).is_ok());
    }

    #[test]
    fn sign_renewing_replaces_an_epoch_that_expired_while_idle() {
        let signer = block_signer();
        let expired = CertifiedEpoch::generate(
            signer.root(),
            EpochCertificate::BLOCK_DOMAIN,
            CHAIN_ID,
            0,
            EpochCertificate::MAX_VALIDITY_SECS,
        )
        .unwrap();
        let expired_root = expired.certificate().epoch_root;
        *signer.current.write().unwrap() = Arc::new(expired);

        let signature = signer.sign_renewing(&message(0)).unwrap();
        assert_ne!(signature.certificate.epoch_root, expired_root);
        assert!(signature.verify(
            EpochCertificate::BLOCK_DOMAIN,
            CHAIN_ID,
            RotatingEpochSigner::now(),
            &message(0)
        ));
    }
}
