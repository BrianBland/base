use base_common_pq::PqScheme;
use revm::precompile::{
    Precompile, PrecompileFn, PrecompileHalt, PrecompileId, PrecompileOutput, PrecompileResult,
};

/// Stateless post-quantum verification precompiles.
#[derive(Debug)]
pub struct PqVerifyPrecompiles;

impl PqVerifyPrecompiles {
    /// Entries to install when post-quantum verification is enabled.
    pub fn entries() -> [Precompile; 12] {
        [
            (PqScheme::Falcon512, Self::run_falcon512 as PrecompileFn),
            (PqScheme::LeanSphincs, Self::run_leansphincs),
            (PqScheme::SlhDsaSha2128s, Self::run_slh_dsa_sha2_128s),
            (PqScheme::P521, Self::run_p521),
            (PqScheme::MlDsa44, Self::run_ml_dsa_44),
            (PqScheme::MlDsa65, Self::run_ml_dsa_65),
            (PqScheme::MlDsa87, Self::run_ml_dsa_87),
            (PqScheme::SlhDsaSha2128f, Self::run_slh_dsa_sha2_128f),
            (PqScheme::SlhDsaShake128s, Self::run_slh_dsa_shake_128s),
            (PqScheme::SlhDsaShake128f, Self::run_slh_dsa_shake_128f),
            (PqScheme::Faest128s, Self::run_faest_128s),
            (PqScheme::Faest128f, Self::run_faest_128f),
        ]
        .map(|(scheme, run)| {
            Precompile::new(
                PrecompileId::custom(scheme.verify_precompile_name()),
                scheme.authenticator(),
                run,
            )
        })
    }

    fn run_falcon512(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::Falcon512, input, gas_limit, reservoir)
    }

    fn run_leansphincs(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::LeanSphincs, input, gas_limit, reservoir)
    }

    fn run_slh_dsa_sha2_128s(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::SlhDsaSha2128s, input, gas_limit, reservoir)
    }

    fn run_p521(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::P521, input, gas_limit, reservoir)
    }

    fn run_ml_dsa_44(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::MlDsa44, input, gas_limit, reservoir)
    }

    fn run_ml_dsa_65(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::MlDsa65, input, gas_limit, reservoir)
    }

    fn run_ml_dsa_87(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::MlDsa87, input, gas_limit, reservoir)
    }

    fn run_slh_dsa_sha2_128f(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::SlhDsaSha2128f, input, gas_limit, reservoir)
    }

    fn run_slh_dsa_shake_128s(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::SlhDsaShake128s, input, gas_limit, reservoir)
    }

    fn run_slh_dsa_shake_128f(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::SlhDsaShake128f, input, gas_limit, reservoir)
    }

    fn run_faest_128s(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::Faest128s, input, gas_limit, reservoir)
    }

    fn run_faest_128f(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::Faest128f, input, gas_limit, reservoir)
    }

    fn run(scheme: PqScheme, input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        let cost = scheme.verify_precompile_gas();
        if cost > gas_limit {
            return Ok(PrecompileOutput::halt(PrecompileHalt::OutOfGas, reservoir));
        }
        Ok(PrecompileOutput::new(cost, scheme.verify_precompile_output(input), reservoir))
    }
}
