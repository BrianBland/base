use base_common_pq::PqScheme;
use revm::precompile::{
    Precompile, PrecompileHalt, PrecompileId, PrecompileOutput, PrecompileResult,
};

/// Stateless post-quantum verification precompiles.
#[derive(Debug)]
pub struct PqVerifyPrecompiles;

impl PqVerifyPrecompiles {
    /// Entries to install when post-quantum verification is enabled.
    pub fn entries() -> [Precompile; 2] {
        let falcon = PqScheme::Falcon512;
        let sphincs = PqScheme::LeanSphincs;
        [
            Precompile::new(
                PrecompileId::custom(falcon.verify_precompile_name()),
                falcon.authenticator(),
                Self::run_falcon512,
            ),
            Precompile::new(
                PrecompileId::custom(sphincs.verify_precompile_name()),
                sphincs.authenticator(),
                Self::run_leansphincs,
            ),
        ]
    }

    fn run_falcon512(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::Falcon512, input, gas_limit, reservoir)
    }

    fn run_leansphincs(input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        Self::run(PqScheme::LeanSphincs, input, gas_limit, reservoir)
    }

    fn run(scheme: PqScheme, input: &[u8], gas_limit: u64, reservoir: u64) -> PrecompileResult {
        let cost = scheme.verify_precompile_gas();
        if cost > gas_limit {
            return Ok(PrecompileOutput::halt(PrecompileHalt::OutOfGas, reservoir));
        }
        Ok(PrecompileOutput::new(cost, scheme.verify_precompile_output(input), reservoir))
    }
}
