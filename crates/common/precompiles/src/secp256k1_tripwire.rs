//! The optional chain-wide `secp256k1` and `ecrecover` tripwire (`docs/pq/SPEC.md` section 8.3).

use alloc::rc::Rc;
use core::cell::Cell;

use alloy_evm::precompiles::DynPrecompile;
use alloy_primitives::{Address, Bytes, U256};
use revm::precompile::{
    EthPrecompileOutput, EthPrecompileResult, PrecompileHalt, PrecompileId, call_eth_precompile,
    secp256k1, u64_to_address,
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

    /// The `ecrecover` precompile of a block where `PqSecp256k1Tripwire` is active: standard
    /// `ECRECOVER` while `tripwire` is untripped, [`Self::disabled_ecrecover`] once it is.
    ///
    /// It is stateful, so Reth's cross-block precompile cache, keyed only by address, spec and
    /// input, never caches it: the same input recovers a signer before the latch is set and
    /// nothing after it, under the same spec.
    pub fn ecrecover_precompile(tripwire: Secp256k1TripwireSwitch) -> DynPrecompile {
        DynPrecompile::new_stateful(PrecompileId::EcRec, move |input| {
            let run = if tripwire.is_disabled() {
                Self::disabled_ecrecover
            } else {
                secp256k1::ec_recover_run
            };
            Ok(call_eth_precompile(run, input.data, input.gas, input.reservoir))
        })
    }

    /// The `ecrecover` precompile once the tripwire is tripped: it charges
    /// [`Self::ECRECOVER_GAS`] and returns empty output, `ECRECOVER`'s invalid-signature result,
    /// without any elliptic-curve work.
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

/// Whether the `secp256k1` tripwire is tripped for the block an EVM is executing, shared by
/// the EVM and the precompiles installed for it so both follow the EVM to a new block.
///
/// Clones share one state. It is not `Send`: an EVM and its precompiles live on one thread.
#[derive(Debug, Clone, Default)]
pub struct Secp256k1TripwireSwitch(Rc<Cell<bool>>);

impl Secp256k1TripwireSwitch {
    /// A switch that is tripped when `disabled`.
    pub fn new(disabled: bool) -> Self {
        Self(Rc::new(Cell::new(disabled)))
    }

    /// Whether `secp256k1` is disabled.
    pub fn is_disabled(&self) -> bool {
        self.0.get()
    }

    /// Sets whether `secp256k1` is disabled, for every clone of this switch.
    pub fn set_disabled(&self, disabled: bool) {
        self.0.set(disabled);
    }
}

#[cfg(test)]
mod tests {
    use core::convert::Infallible;

    use super::*;

    #[test]
    fn disabled_ecrecover_charges_the_base_cost_and_recovers_nothing() {
        assert_eq!(
            Secp256k1Tripwire::disabled_ecrecover(&[0xab; 128], 3_000),
            Ok(EthPrecompileOutput::new(Secp256k1Tripwire::ECRECOVER_GAS, Bytes::new()))
        );
        assert_eq!(
            Secp256k1Tripwire::disabled_ecrecover(&[], 2_999),
            Err(PrecompileHalt::OutOfGas)
        );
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
