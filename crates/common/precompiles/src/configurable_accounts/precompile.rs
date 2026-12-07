//! Precompile entry point for configurable accounts.

use alloy_evm::precompiles::PrecompilesMap;
use base_common_genesis::BaseUpgrade;

use crate::{ConfigurableAccountsStorage, UpgradeGatedStorageFeatures, macros::base_precompile};

/// Entry point for the configurable-account precompile.
///
/// Only installed once `PqTransactionAuth` is active (see
/// `BasePrecompiles::install_with_observer`); before that its address is an
/// empty account.
#[derive(Debug, Default, Clone, Copy)]
pub struct ConfigurableAccounts;

impl ConfigurableAccounts {
    /// Installs the precompile, gated to the storage features active at
    /// `upgrade`.
    pub fn install(precompiles: &mut PrecompilesMap, upgrade: BaseUpgrade) {
        let storage_features = UpgradeGatedStorageFeatures::from_upgrade(upgrade);
        let precompile = base_precompile!(
            "ConfigurableAccounts",
            storage_features: storage_features,
            |ctx, calldata| ConfigurableAccountsStorage::new(ctx).dispatch(ctx, calldata),
        );
        precompiles.extend_precompiles(core::iter::once((
            ConfigurableAccountsStorage::ADDRESS,
            precompile,
        )));
    }
}
