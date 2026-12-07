//! ABI dispatch for the configurable-account precompile.

use alloy_primitives::Bytes;
use alloy_sol_types::SolCall;
use base_precompile_storage::{BasePrecompileError, PrecompileResult, StorageCtx};

use crate::{
    CALLDATA_WORD_GAS, ConfigurableAccountsStorage,
    IConfigurableAccounts::{self, IConfigurableAccountsCalls as C},
    macros::decode_precompile_call,
};

impl ConfigurableAccountsStorage<'_> {
    /// ABI-dispatches configurable-account calldata, charging
    /// [`CALLDATA_WORD_GAS`] per input word on top of the metered storage
    /// access and hashing.
    pub fn dispatch(&mut self, ctx: StorageCtx<'_>, calldata: &[u8]) -> PrecompileResult {
        if !ctx.call_value().is_zero() {
            return ctx
                .error_result(BasePrecompileError::revert(IConfigurableAccounts::NonPayable {}));
        }
        let calldata_cost = (calldata.len() as u64).div_ceil(32).saturating_mul(CALLDATA_WORD_GAS);
        if let Err(error) = ctx.deduct_gas(calldata_cost) {
            return ctx.error_result(error);
        }
        let output = self.inner(ctx.caller(), calldata);
        ctx.result_output(output, |output| output)
    }

    fn inner(
        &mut self,
        caller: alloy_primitives::Address,
        calldata: &[u8],
    ) -> base_precompile_storage::Result<Bytes> {
        match decode_precompile_call!(calldata, IConfigurableAccounts::IConfigurableAccountsCalls) {
            C::getConfigHash(call) => {
                Ok(IConfigurableAccounts::getConfigHashCall::abi_encode_returns(
                    &self.config_hash(call.account)?,
                )
                .into())
            }
            C::deriveAccount(call) => {
                let account = self.derive_account(call.salt, call.threshold, &call.owners)?;
                Ok(IConfigurableAccounts::deriveAccountCall::abi_encode_returns(&account).into())
            }
            C::updateConfig(call) => {
                self.update_config(caller, &call.currentConfig, call.threshold, &call.owners)?;
                Ok(Bytes::new())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};

    use alloy_primitives::{Address, B256, address};
    use alloy_sol_types::{SolCall, SolError};
    use base_common_consensus::{TxBaseAccountConfig, TxBaseAccountOwner};
    use base_precompile_storage::{HashMapStorageProvider, StorageCtx};

    use crate::{ConfigurableAccountsStorage, IConfigurableAccounts};

    const OWNER_A: Address = address!("0x00000000000000000000000000000000000000a1");
    const OWNER_B: Address = address!("0x00000000000000000000000000000000000000b2");

    fn owners(entries: &[(Address, u8)]) -> Vec<IConfigurableAccounts::Owner> {
        entries
            .iter()
            .map(|&(owner, weight)| IConfigurableAccounts::Owner { owner, weight })
            .collect()
    }

    fn genesis() -> TxBaseAccountConfig {
        TxBaseAccountConfig {
            salt: B256::repeat_byte(0x5a),
            version: 0,
            threshold: 2,
            owners: vec![
                TxBaseAccountOwner { owner: OWNER_A, weight: 1 },
                TxBaseAccountOwner { owner: OWNER_B, weight: 1 },
            ],
        }
    }

    fn call(storage: &mut HashMapStorageProvider, calldata: &[u8]) -> (bool, Vec<u8>) {
        let output = StorageCtx::enter(storage, |ctx| {
            ConfigurableAccountsStorage::new(ctx).dispatch(ctx, calldata)
        })
        .expect("no fatal error");
        (output.is_revert(), output.bytes.to_vec())
    }

    /// A storage whose `account` already transacted under `genesis()`.
    fn initialized(account: Address) -> HashMapStorageProvider {
        let mut storage = HashMapStorageProvider::new(1);
        StorageCtx::enter(&mut storage, |ctx| {
            ConfigurableAccountsStorage::new(ctx)
                .initialize_config_hash(account, genesis().hash())
                .unwrap();
        });
        storage
    }

    #[test]
    fn derive_account_matches_the_spec_formula() {
        let mut storage = HashMapStorageProvider::new(1);
        let calldata = IConfigurableAccounts::deriveAccountCall {
            salt: genesis().salt,
            threshold: 2,
            owners: owners(&[(OWNER_A, 1), (OWNER_B, 1)]),
        }
        .abi_encode();
        let (reverted, output) = call(&mut storage, &calldata);
        assert!(!reverted);
        let account =
            IConfigurableAccounts::deriveAccountCall::abi_decode_returns(&output).unwrap();
        assert_eq!(account, Address::from_slice(&genesis().hash()[12..]));

        let threshold_too_high = IConfigurableAccounts::deriveAccountCall {
            salt: genesis().salt,
            threshold: 3,
            owners: owners(&[(OWNER_A, 1), (OWNER_B, 1)]),
        }
        .abi_encode();
        let (reverted, output) = call(&mut storage, &threshold_too_high);
        assert!(reverted);
        assert_eq!(output, IConfigurableAccounts::InvalidConfig {}.abi_encode());
    }

    /// An owner array longer than the limit reverts with `InvalidConfig`, even
    /// with weights whose sum would overflow 16 bits.
    #[test]
    fn derive_account_rejects_too_many_owners_without_panicking() {
        let mut storage = HashMapStorageProvider::new(1);
        let many = (1..=258u16)
            .map(|i| (Address::left_padding_from(&i.to_be_bytes()), u8::MAX))
            .collect::<Vec<_>>();
        let calldata = IConfigurableAccounts::deriveAccountCall {
            salt: genesis().salt,
            threshold: 1,
            owners: owners(&many),
        }
        .abi_encode();
        let (reverted, output) = call(&mut storage, &calldata);
        assert!(reverted);
        assert_eq!(output, IConfigurableAccounts::InvalidConfig {}.abi_encode());
    }

    /// `updateConfig` stores the hash of the next version, emits
    /// `ConfigUpdated`, and is refused to any other caller or for a stale
    /// configuration.
    #[test]
    fn update_config_requires_the_account_and_its_current_config() {
        let account = genesis().account();
        let mut storage = initialized(account);
        let next_owners = owners(&[(OWNER_A, 1)]);
        let update = |current: &TxBaseAccountConfig| {
            IConfigurableAccounts::updateConfigCall {
                currentConfig: current.encoded().into(),
                threshold: 1,
                owners: next_owners.clone(),
            }
            .abi_encode()
        };

        storage.set_caller(Address::repeat_byte(0x99));
        let (reverted, output) = call(&mut storage, &update(&genesis()));
        assert!(reverted);
        assert_eq!(output, IConfigurableAccounts::NotConfigurableAccount {}.abi_encode());

        storage.set_caller(account);
        let (reverted, _) = call(&mut storage, &update(&genesis()));
        assert!(!reverted);
        let next = TxBaseAccountConfig {
            version: 1,
            threshold: 1,
            owners: vec![TxBaseAccountOwner { owner: OWNER_A, weight: 1 }],
            ..genesis()
        };
        let get = IConfigurableAccounts::getConfigHashCall { account }.abi_encode();
        let (_, output) = call(&mut storage, &get);
        assert_eq!(
            IConfigurableAccounts::getConfigHashCall::abi_decode_returns(&output).unwrap(),
            next.hash()
        );
        let events = storage.get_events(ConfigurableAccountsStorage::ADDRESS);
        assert_eq!(events.len(), 1);

        let (reverted, output) = call(&mut storage, &update(&genesis()));
        assert!(reverted, "the version-0 configuration is stale");
        assert_eq!(output, IConfigurableAccounts::ConfigMismatch {}.abi_encode());
    }
}
