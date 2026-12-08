use std::sync::Arc;

use base_common_chains::{BaseFeature, ChainConfig, Upgrades};
use base_execution_base_tx::{RecoveryVerifierMissing, TxAuthFeatures};
use base_execution_chainspec::BaseChainSpec;
use reth_cli::chainspec::{ChainSpecParser, parse_genesis};
use reth_ethereum_forks::ForkCondition;

/// Base chain specification parser.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct BaseChainSpecParser;

impl ChainSpecParser for BaseChainSpecParser {
    type ChainSpec = BaseChainSpec;

    const SUPPORTED_CHAINS: &'static [&'static str] = ChainConfig::SUPPORTED_NAMES;

    fn parse(s: &str) -> eyre::Result<Arc<Self::ChainSpec>> {
        chain_value_parser(s)
    }
}

/// Clap value parser for [`BaseChainSpec`]s.
///
/// The value parser matches either a known chain, the path
/// to a json file, or a json formatted string in-memory. The json needs to be a Genesis struct.
///
/// A chain that schedules `PqAccountRecovery` is refused when this build cannot verify recovery
/// proofs ([`TxAuthFeatures::require_recovery_verifier`]), so no running node disagrees on it.
pub fn chain_value_parser(s: &str) -> eyre::Result<Arc<BaseChainSpec>, eyre::Error> {
    resolve_chain(s, TxAuthFeatures::require_recovery_verifier)
}

fn resolve_chain(
    s: &str,
    check_verifier: impl FnOnce(bool) -> Result<(), RecoveryVerifierMissing>,
) -> eyre::Result<Arc<BaseChainSpec>> {
    let spec = match BaseChainSpec::parse_chain(s) {
        Some(base_chain_spec) => base_chain_spec,
        None => Arc::new(BaseChainSpec::try_from_genesis(parse_genesis(s)?)?),
    };
    let recovery_scheduled = spec
        .fork_condition(BaseFeature::PqAccountRecovery.activation_upgrade())
        != ForkCondition::Never;
    check_verifier(recovery_scheduled)?;
    Ok(spec)
}

#[cfg(test)]
mod tests {
    use reth_chainspec::EthChainSpec;
    use rstest::rstest;

    use super::*;

    #[test]
    fn parse_known_chain_spec() {
        for &chain in BaseChainSpecParser::SUPPORTED_CHAINS {
            assert!(
                <BaseChainSpecParser as ChainSpecParser>::parse(chain).is_ok(),
                "Failed to parse {chain}"
            );
        }
    }

    #[test]
    fn resolving_a_recovery_chain_requires_the_verifier() {
        let scheduled = r#"{"config":{"chainId":8453,"base":{"zenith":1000000}}}"#;
        let unscheduled = r#"{"config":{"chainId":8453}}"#;
        let missing = |scheduled| {
            if scheduled { Err(RecoveryVerifierMissing) } else { Ok(()) }
        };
        assert!(chain_value_parser(scheduled).is_ok());
        assert!(chain_value_parser(unscheduled).is_ok());
        let error = resolve_chain(scheduled, missing).unwrap_err();
        assert!(error.downcast_ref::<RecoveryVerifierMissing>().is_some(), "{error}");
        assert!(resolve_chain(unscheduled, missing).is_ok());
    }

    #[rstest]
    #[case("mainnet", 8453)]
    #[case("base", 8453)]
    #[case("sepolia", 84532)]
    #[case("base-sepolia", 84532)]
    #[case("base_sepolia", 84532)]
    #[case("zeronet", 763360)]
    #[case("base-zeronet", 763360)]
    #[case("dev", 84538453)]
    fn parse_chain_id(#[case] chain: &str, #[case] expected_id: u64) {
        let spec = BaseChainSpecParser::parse(chain).unwrap();
        assert_eq!(spec.chain().id(), expected_id);
    }
}
