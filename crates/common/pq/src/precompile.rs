use alloy_primitives::{B256, Bytes};

use crate::PqScheme;

impl PqScheme {
    /// Flat gas for Falcon-512 verification, set at `ECRECOVER` parity (docs/pq/MEASUREMENTS.md §2).
    pub const FALCON512_VERIFY_GAS: u64 = 3_000;
    /// Flat gas for leanSPHINCS verification, priced against `ECRECOVER` (docs/pq/MEASUREMENTS.md §2).
    pub const LEANSPHINCS_VERIFY_GAS: u64 = 17_000;
    /// Flat gas for the SLH-DSA-SHA2-128s verify precompile: `3,000 × t_worst / t_ecrecover` on the
    /// slower platform measured (docs/pq/MEASUREMENTS.md §2). Verification does a data-dependent
    /// number of hashes, so the measured time (about 2,143 hashes) is scaled to the 3,823-hash worst
    /// case, plus 2% for the sample: devbox `3,000 × 122.0 × 3,823 / 2,143 / 22.6 × 1.02 = 29,500`.
    pub const SLH_DSA_SHA2_128S_VERIFY_GAS: u64 = 30_000;
    /// Flat gas for the P-521 verify precompile: `3,000 × t_verify / t_ecrecover` on the slower
    /// platform measured (docs/pq/MEASUREMENTS.md §2), with the `aws-lc-rs` verifier native builds
    /// use: `3,000 × 217 / 16.3 = 39,900`.
    pub const P521_VERIFY_GAS: u64 = 40_000;
    /// Flat gas for the ML-DSA-44 verify precompile: devbox `3,000 × 21.5 / 22.6 = 2,850`, raised
    /// to the `ECRECOVER` floor. Verification does a fixed amount of work, so no worst-case factor.
    pub const ML_DSA_44_VERIFY_GAS: u64 = 3_000;
    /// Flat gas for the ML-DSA-65 verify precompile: devbox `3,000 × 34.5 / 22.6 = 4,580`, rounded
    /// up to a thousand.
    pub const ML_DSA_65_VERIFY_GAS: u64 = 5_000;
    /// Flat gas for the ML-DSA-87 verify precompile: devbox `3,000 × 54.8 / 22.6 = 7,270`, rounded
    /// up to a thousand.
    pub const ML_DSA_87_VERIFY_GAS: u64 = 8_000;
    /// Flat gas for the SLH-DSA-SHA2-128f verify precompile: the devbox's 400.6 µs (about 6,260
    /// hashes) scaled to the 11,540-hash worst case, plus 2%:
    /// `3,000 × 400.6 × 11,540 / 6,260 / 22.6 × 1.02 = 100,000`.
    pub const SLH_DSA_SHA2_128F_VERIFY_GAS: u64 = 100_000;
    /// Flat gas for the SLH-DSA-SHAKE-128s verify precompile: the devbox's 541 µs scaled like
    /// SHA2-128s, plus 2%: `3,000 × 541 × 3,823 / 2,143 / 22.6 × 1.02 = 130,700`.
    pub const SLH_DSA_SHAKE_128S_VERIFY_GAS: u64 = 131_000;
    /// Flat gas for the SLH-DSA-SHAKE-128f verify precompile: the devbox's 1,560 µs scaled like
    /// SHA2-128f, plus 2%: `3,000 × 1,560 × 11,540 / 6,260 / 22.6 × 1.02 = 389,400`.
    pub const SLH_DSA_SHAKE_128F_VERIFY_GAS: u64 = 390_000;
    /// Flat gas for the FAEST-128s verify precompile: the Mac is the slower platform (`faest` has no
    /// SIMD path on Apple Silicon): `3,000 × 12.35 ms / 16.3 µs = 2,273,000` (devbox 7.73 ms,
    /// 1,026,000). Verification does a fixed amount of work.
    pub const FAEST_128S_VERIFY_GAS: u64 = 2_273_000;
    /// Flat gas for the FAEST-128f verify precompile: Mac `3,000 × 3.25 ms / 16.3 µs = 599,000`
    /// (devbox 1.29 ms, 171,000).
    pub const FAEST_128F_VERIFY_GAS: u64 = 599_000;

    /// Name of the scheme's verify precompile.
    pub const fn verify_precompile_name(self) -> &'static str {
        match self {
            Self::Falcon512 => "FALCON512VERIFY",
            Self::LeanSphincs => "LEANSPHINCSVERIFY",
            Self::SlhDsaSha2128s => "SLHDSASHA2128SVERIFY",
            Self::P521 => "P521VERIFY",
            Self::MlDsa44 => "MLDSA44VERIFY",
            Self::MlDsa65 => "MLDSA65VERIFY",
            Self::MlDsa87 => "MLDSA87VERIFY",
            Self::SlhDsaSha2128f => "SLHDSASHA2128FVERIFY",
            Self::SlhDsaShake128s => "SLHDSASHAKE128SVERIFY",
            Self::SlhDsaShake128f => "SLHDSASHAKE128FVERIFY",
            Self::Faest128s => "FAEST128SVERIFY",
            Self::Faest128f => "FAEST128FVERIFY",
        }
    }

    /// Gas charged even if the precompile input is invalid.
    pub const fn verify_precompile_gas(self) -> u64 {
        match self {
            Self::Falcon512 => Self::FALCON512_VERIFY_GAS,
            Self::LeanSphincs => Self::LEANSPHINCS_VERIFY_GAS,
            Self::SlhDsaSha2128s => Self::SLH_DSA_SHA2_128S_VERIFY_GAS,
            Self::P521 => Self::P521_VERIFY_GAS,
            Self::MlDsa44 => Self::ML_DSA_44_VERIFY_GAS,
            Self::MlDsa65 => Self::ML_DSA_65_VERIFY_GAS,
            Self::MlDsa87 => Self::ML_DSA_87_VERIFY_GAS,
            Self::SlhDsaSha2128f => Self::SLH_DSA_SHA2_128F_VERIFY_GAS,
            Self::SlhDsaShake128s => Self::SLH_DSA_SHAKE_128S_VERIFY_GAS,
            Self::SlhDsaShake128f => Self::SLH_DSA_SHAKE_128F_VERIFY_GAS,
            Self::Faest128s => Self::FAEST_128S_VERIFY_GAS,
            Self::Faest128f => Self::FAEST_128F_VERIFY_GAS,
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
