//! The optional chain-wide `secp256k1` and `ecrecover` tripwire (`docs/pq/SPEC.md` section 8.3).

use alloy_evm::precompiles::DynPrecompile;
use alloy_primitives::{Address, Bytes, U256};
use revm::precompile::{
    EthPrecompileOutput, EthPrecompileResult, PrecompileFn, PrecompileHalt, PrecompileId,
    PrecompileResult, call_eth_precompile, u64_to_address,
};

use crate::{ActivationFeature, ActivationRegistryStorage};

/// The chain-wide `secp256k1` tripwire.
///
/// Once tripped, `secp256k1` authenticates nothing on L2: classical transactions, `secp256k1`
/// Base transaction signers, `secp256k1` configurable-account owner signatures and B-20 `permit`
/// signatures are rejected, and the `ecrecover` precompile recovers nothing. A block is affected
/// when `PqSecp256k1Tripwire` is active at its timestamp and either the chain's scheduled tripwire
/// time has been reached or its **parent** state has the activation registry latch set. Reading
/// the parent state once before the block's first transaction makes an activation in block `N`
/// take effect from block `N + 1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Secp256k1Tripwire;

impl Secp256k1Tripwire {
    /// Gas the disabled `ecrecover` precompile charges: `ECRECOVER`'s base cost.
    pub const ECRECOVER_GAS: u64 = 3_000;

    /// Address of the `ecrecover` precompile.
    pub const ECRECOVER_ADDRESS: Address = u64_to_address(1);

    /// The `ecrecover` precompile once the tripwire is tripped: it charges
    /// [`Self::ECRECOVER_GAS`] and returns empty output, `ECRECOVER`'s invalid-signature result,
    /// without any elliptic-curve work.
    pub fn disabled_ecrecover_precompile() -> DynPrecompile {
        DynPrecompile::from((PrecompileId::EcRec, Self::run_disabled_ecrecover as PrecompileFn))
    }

    /// Runs the disabled `ecrecover` precompile.
    pub fn run_disabled_ecrecover(
        input: &[u8],
        gas_limit: u64,
        reservoir: u64,
    ) -> PrecompileResult {
        Ok(call_eth_precompile(Self::disabled_ecrecover, input, gas_limit, reservoir))
    }

    /// The disabled `ecrecover` as an Ethereum precompile function.
    pub const fn disabled_ecrecover(_input: &[u8], gas_limit: u64) -> EthPrecompileResult {
        if gas_limit < Self::ECRECOVER_GAS {
            return Err(PrecompileHalt::OutOfGas);
        }
        Ok(EthPrecompileOutput::new(Self::ECRECOVER_GAS, Bytes::new()))
    }

    /// The activation registry slot of the [`ActivationFeature::Secp256k1Tripwire`] latch.
    pub fn latch_slot() -> U256 {
        ActivationRegistryStorage::feature_slot(ActivationFeature::Secp256k1Tripwire.id())
    }

    /// Whether `secp256k1` is disabled for a block where `PqSecp256k1Tripwire` is `active` and
    /// whose scheduled tripwire time is `scheduled_time_reached`, reading the latch from the
    /// block's parent state with `read_storage(address, slot)` only when neither decides it.
    ///
    /// # Errors
    /// Returns the error of `read_storage`; a failed read never counts as "not tripped".
    pub fn is_disabled<E>(
        active: bool,
        scheduled_time_reached: bool,
        read_storage: impl FnOnce(Address, U256) -> Result<U256, E>,
    ) -> Result<bool, E> {
        if !active {
            return Ok(false);
        }
        if scheduled_time_reached {
            return Ok(true);
        }
        Ok(!read_storage(ActivationRegistryStorage::ADDRESS, Self::latch_slot())?.is_zero())
    }
}

#[cfg(test)]
mod tests {
    use core::convert::Infallible;

    use super::*;

    #[test]
    fn disabled_ecrecover_charges_the_base_cost_and_recovers_nothing() {
        let output = Secp256k1Tripwire::run_disabled_ecrecover(&[0xab; 128], 3_000, 0).unwrap();
        assert!(output.halt_reason().is_none());
        assert_eq!(output.gas_used, Secp256k1Tripwire::ECRECOVER_GAS);
        assert!(output.bytes.is_empty());

        let starved = Secp256k1Tripwire::run_disabled_ecrecover(&[], 2_999, 0).unwrap();
        assert_eq!(starved.halt_reason(), Some(&PrecompileHalt::OutOfGas));
    }

    #[test]
    fn the_latch_is_read_only_when_it_decides() {
        let unread = |_, _| -> Result<U256, Infallible> { panic!("the latch must not be read") };
        assert_eq!(Secp256k1Tripwire::is_disabled(false, true, unread), Ok(false));
        assert_eq!(Secp256k1Tripwire::is_disabled(true, true, unread), Ok(true));

        let latch = |set: bool| {
            move |address, slot| {
                assert_eq!(address, ActivationRegistryStorage::ADDRESS);
                assert_eq!(slot, Secp256k1Tripwire::latch_slot());
                Ok::<_, Infallible>(U256::from(set))
            }
        };
        assert_eq!(Secp256k1Tripwire::is_disabled(true, false, latch(true)), Ok(true));
        assert_eq!(Secp256k1Tripwire::is_disabled(true, false, latch(false)), Ok(false));
        assert_eq!(
            Secp256k1Tripwire::is_disabled(true, false, |_, _| Err("unreadable")),
            Err("unreadable")
        );
    }
}
