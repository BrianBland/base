use alloy_primitives::{B256, Bytes};

use crate::PqScheme;

impl PqScheme {
    /// Flat gas for Falcon-512 verification, set at `ECRECOVER` parity (docs/pq/MEASUREMENTS.md §2).
    pub const FALCON512_VERIFY_GAS: u64 = 3_000;
    /// Flat gas for leanSPHINCS verification, priced against `ECRECOVER` (docs/pq/MEASUREMENTS.md §2).
    pub const LEANSPHINCS_VERIFY_GAS: u64 = 17_000;
    /// Flat gas for the SLH-DSA-SHA2-128s verify precompile: `3,000 × t_worst / t_ecrecover` on the
    /// slower platform measured (docs/pq/MEASUREMENTS.md §2). Verification does a data-dependent
    /// number of hashes, so the measured 524 µs (about 2,143 hashes) is scaled to the 3,823-hash
    /// worst case: `3,000 × 524 × 3,823 / 2,143 / 16.36 = 171,400`, plus margin for the sample.
    pub const SLH_DSA_SHA2_128S_VERIFY_GAS: u64 = 175_000;
    /// Flat gas for the P-521 verify precompile: `3,000 × t_verify / t_ecrecover` on the slower
    /// platform measured (docs/pq/MEASUREMENTS.md §2), with the `aws-lc-rs` verifier native builds
    /// use: `3,000 × 217 / 16.3 = 39,900`.
    pub const P521_VERIFY_GAS: u64 = 40_000;

    /// The identifier used by EVM precompile tables and metering.
    pub const fn verify_precompile_name(self) -> &'static str {
        match self {
            Self::Falcon512 => "FALCON512VERIFY",
            Self::LeanSphincs => "LEANSPHINCSVERIFY",
            Self::SlhDsaSha2128s => "SLHDSASHA2128SVERIFY",
            Self::P521 => "P521VERIFY",
        }
    }

    /// Gas charged even if the precompile input is invalid.
    pub const fn verify_precompile_gas(self) -> u64 {
        match self {
            Self::Falcon512 => Self::FALCON512_VERIFY_GAS,
            Self::LeanSphincs => Self::LEANSPHINCS_VERIFY_GAS,
            Self::SlhDsaSha2128s => Self::SLH_DSA_SHA2_128S_VERIFY_GAS,
            Self::P521 => Self::P521_VERIFY_GAS,
        }
    }

    /// Decodes `message || public_key || signature` and returns the EVM success word or no bytes.
    /// Callers must charge [`Self::verify_precompile_gas`] before calling this method.
    pub fn verify_precompile_output(self, input: &[u8]) -> Bytes {
        let Some((message, payload)) = input.split_first_chunk::<32>() else {
            return Bytes::new();
        };
        let Some((public_key, signature)) = payload.split_at_checked(self.public_key_len()) else {
            return Bytes::new();
        };
        if self.verify(public_key, &B256::from(*message), signature) {
            B256::with_last_byte(1).into()
        } else {
            Bytes::new()
        }
    }
}
