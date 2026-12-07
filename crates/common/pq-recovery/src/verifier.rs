//! The allowed recovery programs and the proof verifier.

use alloy_primitives::{B256, b256};
use risc0_zkvm::{InnerReceipt, Receipt, ReceiptClaim, SuccinctReceipt, sha::Digest};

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
    const SUCCINCT_HASHFN: &'static str = "poseidon2";

    /// The program pinned for proof-system byte `system`.
    pub fn program(system: u8) -> Option<RecoveryProgram> {
        Self::ALLOWED.iter().copied().find(|program| program.system == system)
    }

    /// Accepts iff `proof` (`system || proof bytes`) shows that the program
    /// pinned for its system committed exactly `public`.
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

    /// Accepts iff `bytes` is a borsh-encoded succinct receipt that program
    /// `image_id` halted normally after committing exactly `public`. Only
    /// succinct receipts are accepted: composite receipts leak the execution
    /// length and are not randomised, and Groth16 receipts are not post-quantum.
    fn verify_risc0_succinct(
        image_id: B256,
        public: &RecoveryPublicValues,
        bytes: &[u8],
    ) -> Result<(), RecoveryError> {
        let receipt: SuccinctReceipt<ReceiptClaim> =
            borsh::from_slice(bytes).map_err(|_| RecoveryError::Malformed)?;
        if receipt.hashfn != Self::SUCCINCT_HASHFN {
            return Err(RecoveryError::Parameters);
        }
        let image_id = Digest::try_from(image_id.as_slice()).map_err(|_| RecoveryError::Invalid)?;
        Receipt::new(InnerReceipt::Succinct(receipt), public.to_bytes().to_vec())
            .verify(image_id)
            .map_err(|_| RecoveryError::Invalid)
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
}
