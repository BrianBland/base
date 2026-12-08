//! The allowed recovery programs and the proof verifier.

use std::panic::{AssertUnwindSafe, catch_unwind};

use alloy_primitives::{B256, b256};
use risc0_zkvm::{
    InnerReceipt, Receipt, ReceiptClaim, SuccinctReceipt, SuccinctReceiptVerifierParameters,
    VerifierContext, sha::Digest,
};

use crate::{RecoveryError, RecoveryPublicValues};

/// A proof system and the identifier of the one program it may prove, for a
/// zkVM the guest's image ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryProgram {
    /// The proof-system byte that leads a recovery proof.
    pub system: u8,
    /// The program identifier pinned for the system.
    pub program_id: B256,
}

/// Verifies recovery proofs against [`Self::ALLOWED`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryVerifier;

impl RecoveryVerifier {
    /// Proof-system byte of a RISC Zero 3.1 succinct receipt.
    pub const RISC0_SUCCINCT_V3: u8 = 1;
    /// Image ID of the seed-recovery guest in `etc/tools/pq-recovery-prover`.
    ///
    /// It comes from a local, non-reproducible build (macOS arm64, risc0
    /// toolchain rustc 1.91.1, `cargo build --release`). It must be regenerated
    /// by a reproducible build (`cargo risczero build`) before any real use.
    pub const RISC0_SEED_RECOVERY_IMAGE_ID: B256 =
        b256!("0xb3401a8bfa8aa00ce0a136d18d9be1e3615e8724160a1063c9f25d28c6a1d1cf");
    /// The accepted `(system, program_id)` pairs.
    pub const ALLOWED: &'static [RecoveryProgram] = &[RecoveryProgram {
        system: Self::RISC0_SUCCINCT_V3,
        program_id: Self::RISC0_SEED_RECOVERY_IMAGE_ID,
    }];
    /// Hash function of the succinct receipts the CPU prover produces.
    const SUCCINCT_HASHFN: &[u8] = b"poseidon2";
    /// Depth of the control-inclusion Merkle proof of a succinct receipt
    /// (RISC Zero's `ALLOWED_CODE_MERKLE_DEPTH`).
    const CONTROL_INCLUSION_DEPTH: u32 = 8;
    /// The `BabyBear` modulus: every seal word and Poseidon2 digest word is a
    /// field element below it.
    const BABY_BEAR_P: u32 = 15 * (1 << 27) + 1;
    /// `MaybePruned::Pruned`: the prover prunes the claim to its digest.
    const PRUNED_CLAIM_TAG: u8 = 1;

    /// The program pinned for proof-system byte `system`.
    pub fn program(system: u8) -> Option<RecoveryProgram> {
        Self::ALLOWED.iter().copied().find(|program| program.system == system)
    }

    /// Accepts iff `proof` (`system || proof bytes`) shows that the program
    /// pinned for its system committed exactly `public`.
    ///
    /// Verification reads no environment variable, and a panic inside the
    /// proof system is a rejection.
    ///
    /// # Errors
    /// [`RecoveryError::EmptyProof`], [`RecoveryError::UnknownProofSystem`] for a
    /// system without a pinned program, and otherwise the system's rejection.
    pub fn verify(public: &RecoveryPublicValues, proof: &[u8]) -> Result<(), RecoveryError> {
        let (&system, bytes) = proof.split_first().ok_or(RecoveryError::EmptyProof)?;
        let program = Self::program(system).ok_or(RecoveryError::UnknownProofSystem(system))?;
        match program.system {
            Self::RISC0_SUCCINCT_V3 => {
                Self::verify_risc0_succinct(program.program_id, public, bytes)
            }
            _ => Err(RecoveryError::UnknownProofSystem(system)),
        }
    }

    /// Accepts iff `bytes` is a borsh-encoded succinct receipt, with its claim
    /// pruned, that program `image_id` halted normally after committing
    /// exactly `public`. Only succinct receipts are accepted: composite
    /// receipts leak the execution length and are not randomised, and Groth16
    /// receipts are not post-quantum.
    fn verify_risc0_succinct(
        image_id: B256,
        public: &RecoveryPublicValues,
        bytes: &[u8],
    ) -> Result<(), RecoveryError> {
        Self::check_succinct_layout(bytes)?;
        let receipt: SuccinctReceipt<ReceiptClaim> =
            borsh::from_slice(bytes).map_err(|_| RecoveryError::Malformed)?;
        let image_id = Digest::try_from(image_id.as_slice()).map_err(|_| RecoveryError::Invalid)?;
        let receipt = Receipt::new(InnerReceipt::Succinct(receipt), public.to_bytes().to_vec());
        // Built field by field rather than with `VerifierContext::default()`,
        // which reads `RISC0_DEV_MODE` (and panics on it under
        // `disable-dev-mode`).
        let context = VerifierContext::empty()
            .with_suites(VerifierContext::default_hash_suites())
            .with_succinct_verifier_parameters(SuccinctReceiptVerifierParameters::default());
        match catch_unwind(AssertUnwindSafe(|| receipt.verify_with_context(&context, image_id))) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) | Err(_) => Err(RecoveryError::Invalid),
        }
    }

    /// Checks the borsh layout of a succinct receipt before it is decoded, so
    /// that every declared length is backed by input bytes and RISC Zero only
    /// sees values it handles without panicking:
    /// `seal: u32 len || len × u32`, `control_id: 8 × u32`, `claim: Pruned(8 ×
    /// u32)`, `hashfn: u32 len || "poseidon2"`, `verifier_parameters: 8 × u32`,
    /// `control_inclusion_proof: u32 index || u32 depth (8) || depth × 8 ×
    /// u32`, and nothing after. Seal words, the control id and the inclusion
    /// digests must be reduced `BabyBear` elements.
    fn check_succinct_layout(bytes: &[u8]) -> Result<(), RecoveryError> {
        let mut reader = LayoutReader(bytes);
        let seal_len = reader.u32()? as usize;
        reader.field_elements(seal_len)?;
        reader.field_elements(8)?;
        if reader.take(1)? != [Self::PRUNED_CLAIM_TAG] {
            return Err(RecoveryError::Malformed);
        }
        reader.take(32)?;
        if reader.u32()? as usize != Self::SUCCINCT_HASHFN.len()
            || reader.take(Self::SUCCINCT_HASHFN.len())? != Self::SUCCINCT_HASHFN
        {
            return Err(RecoveryError::Parameters);
        }
        reader.take(32)?;
        if reader.u32()? >= 1 << Self::CONTROL_INCLUSION_DEPTH
            || reader.u32()? != Self::CONTROL_INCLUSION_DEPTH
        {
            return Err(RecoveryError::Malformed);
        }
        reader.field_elements(Self::CONTROL_INCLUSION_DEPTH as usize * 8)?;
        if !reader.0.is_empty() {
            return Err(RecoveryError::Malformed);
        }
        Ok(())
    }
}

/// The unread rest of a receipt whose layout is being checked.
struct LayoutReader<'a>(&'a [u8]);

impl<'a> LayoutReader<'a> {
    const fn take(&mut self, len: usize) -> Result<&'a [u8], RecoveryError> {
        if len > self.0.len() {
            return Err(RecoveryError::Malformed);
        }
        let (taken, rest) = self.0.split_at(len);
        self.0 = rest;
        Ok(taken)
    }

    fn u32(&mut self) -> Result<u32, RecoveryError> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    /// Reads `count` little-endian words, each a reduced `BabyBear` element.
    fn field_elements(&mut self, count: usize) -> Result<(), RecoveryError> {
        let len = count.checked_mul(4).ok_or(RecoveryError::Malformed)?;
        let words = self.take(len)?;
        let reduced = words.chunks_exact(4).all(|word| {
            u32::from_le_bytes([word[0], word[1], word[2], word[3]]) < RecoveryVerifier::BABY_BEAR_P
        });
        if reduced { Ok(()) } else { Err(RecoveryError::Malformed) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_utils::RecoveryFixture;

    #[test]
    fn the_fixture_proof_verifies() {
        assert_eq!(
            RecoveryVerifier::verify(&RecoveryFixture::public_values(), RecoveryFixture::PROOF),
            Ok(())
        );
    }

    /// The proof binds every public value: changing any of them rejects it.
    #[test]
    fn every_public_value_is_bound() {
        let honest = RecoveryFixture::public_values();
        let mut account = honest;
        account.account.0[19] ^= 1;
        let mut new_owner = honest;
        new_owner.new_owner.0[0] ^= 1;
        let chain_id = RecoveryPublicValues { chain_id: honest.chain_id + 1, ..honest };
        let hash_id = RecoveryPublicValues { hash_id: 2, ..honest };
        for (case, public) in [
            ("account", account),
            ("new_owner", new_owner),
            ("chain_id", chain_id),
            ("hash_id", hash_id),
        ] {
            assert_eq!(
                RecoveryVerifier::verify(&public, RecoveryFixture::PROOF),
                Err(RecoveryError::Invalid),
                "{case}"
            );
        }
    }

    #[test]
    fn corrupted_truncated_and_unknown_proofs_are_rejected() {
        let public = RecoveryFixture::public_values();
        let proof = RecoveryFixture::PROOF;
        let mut flipped = proof.to_vec();
        let middle = flipped.len() / 2;
        flipped[middle] ^= 1;
        assert!(RecoveryVerifier::verify(&public, &flipped).is_err(), "flipped bit");
        assert!(RecoveryVerifier::verify(&public, &proof[..proof.len() - 1]).is_err(), "truncated");
        let mut unknown = proof.to_vec();
        unknown[0] = 2;
        assert_eq!(
            RecoveryVerifier::verify(&public, &unknown),
            Err(RecoveryError::UnknownProofSystem(2))
        );
        assert_eq!(RecoveryVerifier::verify(&public, &[]), Err(RecoveryError::EmptyProof));
        assert_eq!(RecoveryVerifier::verify(&public, &[1]), Err(RecoveryError::Malformed));
    }

    /// A control-inclusion sibling digest word that is not a reduced field
    /// element is rejected, where RISC Zero's Poseidon2 would assert.
    #[test]
    fn a_non_canonical_sibling_digest_is_rejected() {
        let public = RecoveryFixture::public_values();
        let mut proof = RecoveryFixture::PROOF.to_vec();
        // The last 32 bytes are the topmost sibling digest of the inclusion
        // proof, eight little-endian words.
        let at = proof.len() - 32;
        proof[at..at + 4].copy_from_slice(&RecoveryVerifier::BABY_BEAR_P.to_le_bytes());
        assert_eq!(RecoveryVerifier::verify(&public, &proof), Err(RecoveryError::Malformed));
    }

    #[test]
    fn a_control_inclusion_index_outside_the_tree_is_rejected() {
        let mut proof = RecoveryFixture::PROOF.to_vec();
        let index_offset = proof.len() - 8 * 32 - 8;
        proof[index_offset + 1] |= 1;
        assert_eq!(
            RecoveryVerifier::verify(&RecoveryFixture::public_values(), &proof),
            Err(RecoveryError::Malformed)
        );
    }

    thread_local! {
        static LARGEST_ALLOCATION: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    /// Records, per thread, the largest allocation requested.
    struct LargestAllocation;

    // SAFETY: forwards every call to the system allocator unchanged.
    unsafe impl std::alloc::GlobalAlloc for LargestAllocation {
        unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
            let _ = LARGEST_ALLOCATION
                .try_with(|largest| largest.set(largest.get().max(layout.size())));
            // SAFETY: the caller's contract for `layout` is passed on unchanged.
            unsafe { std::alloc::System.alloc(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
            // SAFETY: `ptr` was allocated by `System` with `layout`, through `alloc` above.
            unsafe { std::alloc::System.dealloc(ptr, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: LargestAllocation = LargestAllocation;

    /// A short proof that declares a 1-MiB internal string is rejected without
    /// allocating anywhere near the declared length.
    #[test]
    fn a_huge_declared_length_is_rejected_before_allocation() {
        let mut proof = vec![RecoveryVerifier::RISC0_SUCCINCT_V3];
        proof.extend_from_slice(&0u32.to_le_bytes()); // empty seal
        proof.extend_from_slice(&[0; 32]); // control id
        proof.push(1); // pruned claim
        proof.extend_from_slice(&[0; 32]); // claim digest
        proof.extend_from_slice(&(1u32 << 20).to_le_bytes()); // hashfn length
        proof.extend_from_slice(&[b'a'; 64]);
        LARGEST_ALLOCATION.with(|largest| largest.set(0));
        assert!(RecoveryVerifier::verify(&RecoveryFixture::public_values(), &proof).is_err());
        let largest = LARGEST_ALLOCATION.with(core::cell::Cell::get);
        assert!(largest < 4096, "allocated {largest} bytes for a {}-byte proof", proof.len());
    }

    /// Verification ignores `RISC0_DEV_MODE`: with it set, the fixture still
    /// verifies and a corrupted proof is still rejected, without a panic. The
    /// test reruns itself in a child process with the variable set, so the
    /// shared test process's environment is never mutated.
    #[test]
    fn verification_ignores_risc0_dev_mode() {
        const CHILD: &str = "BASE_RECOVERY_DEV_MODE_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "verifier::tests::verification_ignores_risc0_dev_mode",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env("RISC0_DEV_MODE", "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}");
            return;
        }
        assert_eq!(std::env::var("RISC0_DEV_MODE").as_deref(), Ok("1"));
        let public = RecoveryFixture::public_values();
        assert_eq!(RecoveryVerifier::verify(&public, RecoveryFixture::PROOF), Ok(()));
        let mut flipped = RecoveryFixture::PROOF.to_vec();
        flipped[1000] ^= 1;
        assert!(RecoveryVerifier::verify(&public, &flipped).is_err());
    }
}
