//! Storage layout of the configurable-account precompile.

use alloc::vec::Vec;

use alloy_primitives::{Address, B256, U256};
use base_common_consensus::{TxBaseAccountConfig, TxBaseAccountOwner, TxBaseConstants};
use base_precompile_macros::contract;
use base_precompile_storage::{BasePrecompileError, Handler, Mapping, Result, StorageKey};

use crate::IConfigurableAccounts;

/// Persistent configuration hashes of configurable accounts.
///
/// Mirrors a Solidity contract with the layout:
///
/// ```solidity
/// contract ConfigurableAccounts {
///     mapping(address => bytes32) configHashOf;  // slot 0 of namespace base.configurable_accounts
/// }
/// ```
///
/// `config_hash_of[account]` is zero until the account's first included
/// transaction, which the Base transaction execution layer records with
/// [`Self::initialize_config_hash`]. After that only the account itself can
/// change it, through `updateConfig`.
#[contract(addr = Self::ADDRESS)]
#[namespace("base.configurable_accounts")]
pub struct ConfigurableAccountsStorage {
    /// Configuration hash keyed by account.
    pub config_hash_of: Mapping<Address, B256>,
}

impl ConfigurableAccountsStorage<'_> {
    /// Configurable-account precompile address, also the configurable-account
    /// authenticator selector.
    pub const ADDRESS: Address = TxBaseConstants::CONFIGURABLE_ACCOUNT_AUTHENTICATOR;

    /// The storage slot of `config_hash_of[account]`, for readers that do not
    /// instantiate the precompile.
    pub fn config_hash_slot(account: Address) -> U256 {
        account.mapping_slot(slots::NAMESPACE_ROOT)
    }

    /// The stored configuration hash of `account`, zero before its first
    /// transaction.
    pub fn config_hash(&self, account: Address) -> Result<B256> {
        self.config_hash_of.at(&account).read()
    }

    /// Records `config_hash` for `account` on its first included transaction.
    ///
    /// Intended for the Base transaction execution layer; not reachable
    /// through ABI dispatch. Emits no log: the write is a protocol write.
    pub fn initialize_config_hash(&mut self, account: Address, config_hash: B256) -> Result<()> {
        self.__initialize()?;
        self.config_hash_of.at_mut(&account).write(config_hash)
    }

    /// The well-formed configuration `[salt, version, threshold, owners]`.
    ///
    /// # Errors
    /// [`IConfigurableAccounts::InvalidConfig`] when it is not well formed.
    pub fn config(
        salt: B256,
        version: u64,
        threshold: u8,
        owners: &[IConfigurableAccounts::Owner],
    ) -> Result<TxBaseAccountConfig> {
        if owners.len() > TxBaseAccountConfig::MAX_OWNERS {
            return Err(BasePrecompileError::revert(IConfigurableAccounts::InvalidConfig {}));
        }
        let owners = owners
            .iter()
            .map(|owner| TxBaseAccountOwner { owner: owner.owner, weight: owner.weight })
            .collect::<Vec<_>>();
        let config = TxBaseAccountConfig { salt, version, threshold, owners };
        if config.is_well_formed() {
            Ok(config)
        } else {
            Err(BasePrecompileError::revert(IConfigurableAccounts::InvalidConfig {}))
        }
    }

    /// The hash of `config`, with the hashing metered.
    pub fn metered_hash(&self, config: &TxBaseAccountConfig) -> Result<B256> {
        self.storage.metered_keccak256(&config.hash_preimage())
    }

    /// The account controlled by the version-0 configuration
    /// `[salt, 0, threshold, owners]`.
    ///
    /// # Errors
    /// [`IConfigurableAccounts::InvalidConfig`] for a malformed owner set or
    /// threshold.
    pub fn derive_account(
        &self,
        salt: B256,
        threshold: u8,
        owners: &[IConfigurableAccounts::Owner],
    ) -> Result<Address> {
        let hash = self.metered_hash(&Self::config(salt, 0, threshold, owners)?)?;
        Ok(Address::from_slice(&hash[12..]))
    }

    /// Replaces `account`'s configuration `current` (RLP-encoded) with
    /// `[salt, version + 1, threshold, owners]` and emits `ConfigUpdated`.
    /// `account` is the caller, so only the account can change its own
    /// configuration.
    ///
    /// # Errors
    /// - [`IConfigurableAccounts::NotConfigurableAccount`]: `account` has no
    ///   stored configuration hash.
    /// - [`IConfigurableAccounts::InvalidConfig`]: `current` does not decode to a
    ///   well-formed configuration, the version would overflow, or the new
    ///   owner set or threshold is malformed.
    /// - [`IConfigurableAccounts::ConfigMismatch`]: `current` does not hash to
    ///   the stored hash.
    pub fn update_config(
        &mut self,
        account: Address,
        current: &[u8],
        threshold: u8,
        owners: &[IConfigurableAccounts::Owner],
    ) -> Result<TxBaseAccountConfig> {
        let stored = self.config_hash(account)?;
        if stored.is_zero() {
            return Err(BasePrecompileError::revert(
                IConfigurableAccounts::NotConfigurableAccount {},
            ));
        }
        let current = TxBaseAccountConfig::decode_exact(current)
            .ok_or_else(|| BasePrecompileError::revert(IConfigurableAccounts::InvalidConfig {}))?;
        if self.metered_hash(&current)? != stored {
            return Err(BasePrecompileError::revert(IConfigurableAccounts::ConfigMismatch {}));
        }
        let version = current
            .version
            .checked_add(1)
            .ok_or_else(|| BasePrecompileError::revert(IConfigurableAccounts::InvalidConfig {}))?;
        let next = Self::config(current.salt, version, threshold, owners)?;
        let next_hash = self.metered_hash(&next)?;
        self.config_hash_of.at_mut(&account).write(next_hash)?;
        self.emit_event(IConfigurableAccounts::ConfigUpdated {
            account,
            salt: next.salt,
            version: next.version,
            threshold: next.threshold,
            owners: owners.to_vec(),
        })?;
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::address;
    use base_precompile_storage::{HashMapStorageProvider, StorageCtx};

    use super::*;

    const ACCOUNT: Address = address!("0x1111111111111111111111111111111111111111");

    /// The shared slot derivation matches the macro-generated layout, and the
    /// namespace root is the ERC-7201 root of `base.configurable_accounts`.
    #[test]
    fn config_hash_slot_matches_handler_chain() {
        let id_hash =
            U256::from_be_bytes(alloy_primitives::keccak256("base.configurable_accounts").0);
        let root = U256::from_be_bytes(
            alloy_primitives::keccak256((id_hash - U256::from(1u64)).to_be_bytes::<32>()).0,
        ) & !U256::from(0xffu64);
        assert_eq!(slots::NAMESPACE_ROOT, root);

        let mut storage = HashMapStorageProvider::new(1);
        StorageCtx::enter(&mut storage, |ctx| {
            let accounts = ConfigurableAccountsStorage::new(ctx);
            assert_eq!(
                ConfigurableAccountsStorage::config_hash_slot(ACCOUNT),
                accounts.config_hash_of.at(&ACCOUNT).slot()
            );
        });
    }
}
