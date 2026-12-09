use alloy_evm::{Database, EvmEnv, EvmFactory, precompiles::PrecompilesMap};
use alloy_primitives::Address;
use base_common_precompiles::Secp256k1TripwireSwitch;
use revm::{
    Context, Inspector,
    context::{BlockEnv, DBErrorMarker, TxEnv},
    context_interface::result::EVMError,
    inspector::NoOpInspector,
};

use crate::{
    BaseContext, BaseEvm, BaseHaltReason, BaseSpecId, BaseTransaction, BaseTransactionError,
    Builder, DefaultBase,
};

/// Factory that produces [`BaseEvm`] instances backed by a [`PrecompilesMap`].
///
/// Base precompiles are eagerly flattened into a [`PrecompilesMap`] on construction so that
/// precompile dispatch is a single hash-map lookup rather than a spec-aware branch on every call.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct BaseEvmFactory {
    /// Activation registry admin address.
    activation_admin_address: Option<Address>,
    /// Timestamp from which the chain-wide `secp256k1` tripwire is scheduled, if any.
    secp256k1_tripwire_time: Option<u64>,
}

impl BaseEvmFactory {
    /// Creates a new [`BaseEvmFactory`] with the given activation registry admin address.
    pub const fn new(activation_admin_address: Option<Address>) -> Self {
        Self { activation_admin_address, secp256k1_tripwire_time: None }
    }

    /// Returns this factory with the chain's scheduled `secp256k1` tripwire time
    /// ([`base_common_chains::Upgrades::secp256k1_tripwire_time`]).
    #[must_use]
    pub const fn with_secp256k1_tripwire_time(
        mut self,
        secp256k1_tripwire_time: Option<u64>,
    ) -> Self {
        self.secp256k1_tripwire_time = secp256k1_tripwire_time;
        self
    }

    /// Returns the activation registry admin address.
    pub const fn activation_admin_address(&self) -> Option<Address> {
        self.activation_admin_address
    }

    /// Returns this factory with the activation registry admin address set.
    #[must_use]
    pub const fn with_activation_admin_address(
        mut self,
        activation_admin_address: Option<Address>,
    ) -> Self {
        self.set_activation_admin_address(activation_admin_address);
        self
    }

    /// Sets the activation registry admin address.
    pub const fn set_activation_admin_address(
        &mut self,
        activation_admin_address: Option<Address>,
    ) {
        self.activation_admin_address = activation_admin_address;
    }
}

impl Default for BaseEvmFactory {
    fn default() -> Self {
        Self::new(None)
    }
}

impl EvmFactory for BaseEvmFactory {
    type Evm<DB: Database, I: Inspector<BaseContext<DB>>> = BaseEvm<DB, I, PrecompilesMap>;
    type Context<DB: Database> = BaseContext<DB>;
    type Tx = BaseTransaction<TxEnv>;
    type Error<DBError: DBErrorMarker> = EVMError<DBError, BaseTransactionError>;
    type HaltReason = BaseHaltReason;
    type Spec = BaseSpecId;
    type BlockEnv = BlockEnv;
    type Precompiles = PrecompilesMap;

    fn create_evm<DB: Database>(
        &self,
        db: DB,
        input: EvmEnv<BaseSpecId>,
    ) -> Self::Evm<DB, NoOpInspector> {
        let mut evm = self.create_evm_with_inspector(db, input, NoOpInspector {});
        evm.inspect = false;
        evm
    }

    fn create_evm_with_inspector<DB: Database, I: Inspector<Self::Context<DB>>>(
        &self,
        db: DB,
        input: EvmEnv<BaseSpecId>,
        inspector: I,
    ) -> Self::Evm<DB, I> {
        let context =
            Context::base().with_db(db).with_block(input.block_env).with_cfg(input.cfg_env);
        let secp256k1_tripwire = Secp256k1TripwireSwitch::default();
        let precompiles =
            context.precompiles_for_node(self.activation_admin_address, secp256k1_tripwire.clone());
        context
            .build_with_inspector_and_precompiles(inspector, precompiles)
            .with_secp256k1_tripwire(secp256k1_tripwire, self.secp256k1_tripwire_time)
    }
}

#[cfg(test)]
mod tests {
    use alloy_evm::{
        EvmEnv, EvmInternals,
        precompiles::{Precompile, PrecompileInput},
    };
    use alloy_primitives::{B256, Bytes, U256, keccak256};
    use base_common_precompiles::{ActivationRegistryStorage, Secp256k1Tripwire};
    use k256::ecdsa::SigningKey;
    use revm::{
        ExecuteEvm, SystemCallEvm,
        bytecode::Bytecode,
        context::{BlockEnv, CfgEnv, tx::TxEnvBuilder},
        context_interface::{
            result::EVMError,
            transaction::{Authorization, RecoveredAuthority, RecoveredAuthorization},
        },
        database::{EmptyDB, InMemoryDB},
        database_interface::DBErrorMarker,
        inspector::NoOpInspector,
        state::AccountInfo,
    };

    use super::*;
    use crate::{BaseHandler, BaseUpgrade};

    fn secp256k1_disabled_error<E>() -> EVMError<E, BaseTransactionError> {
        EVMError::Transaction(BaseTransactionError::base_tx(
            BaseHandler::<(), (), ()>::SECP256K1_DISABLED,
        ))
    }

    fn deposit() -> BaseTransaction<TxEnv> {
        BaseTransaction::builder()
            .base(TxEnvBuilder::new().gas_limit(100_000))
            .source_hash(B256::repeat_byte(1))
            .build_fill()
    }

    fn default_env() -> EvmEnv<BaseSpecId> {
        EvmEnv::new(CfgEnv::new_with_spec(BaseSpecId::new(BaseUpgrade::Beryl)), BlockEnv::default())
    }

    fn env_at(upgrade: BaseUpgrade, timestamp: u64) -> EvmEnv<BaseSpecId> {
        let block_env = BlockEnv { timestamp: U256::from(timestamp), ..Default::default() };
        EvmEnv::new(CfgEnv::new_with_spec(BaseSpecId::new(upgrade)), block_env)
    }

    /// A parent state whose activation registry latch is `latched`.
    fn parent_state(latched: bool) -> InMemoryDB {
        let mut db = InMemoryDB::default();
        db.insert_account_storage(
            ActivationRegistryStorage::ADDRESS,
            Secp256k1Tripwire::latch_slot(),
            U256::from(latched),
        )
        .unwrap();
        db
    }

    /// `ecrecover` input for a valid signature by a fixed key, and the key's address word.
    fn ecrecover_input() -> (Bytes, Bytes) {
        let key = SigningKey::from_slice(&[0x42; 32]).unwrap();
        let digest = B256::repeat_byte(0x11);
        let (signature, recid) = key.sign_prehash_recoverable(digest.as_slice()).unwrap();
        let mut input = digest.to_vec();
        input.extend_from_slice(&U256::from(27 + recid.to_byte()).to_be_bytes::<32>());
        input.extend_from_slice(&signature.to_bytes());
        let point = key.verifying_key().to_encoded_point(false);
        let mut word = [0u8; 32];
        word[12..].copy_from_slice(&keccak256(&point.as_bytes()[1..])[12..]);
        (input.into(), Bytes::copy_from_slice(&word))
    }

    /// Runs the installed `ecrecover` precompile of `evm`, returning its output and gas used.
    fn run_ecrecover<DB: Database>(
        evm: &mut BaseEvm<DB, NoOpInspector>,
        input: &[u8],
    ) -> (Bytes, u64) {
        let (precompiles, ctx) = (&mut evm.inner.precompiles, &mut evm.inner.ctx);
        let output = precompiles
            .get(&Secp256k1Tripwire::ECRECOVER_ADDRESS)
            .unwrap()
            .call(PrecompileInput {
                data: input,
                gas: 100_000,
                caller: Address::ZERO,
                value: U256::ZERO,
                is_static: false,
                target_address: Secp256k1Tripwire::ECRECOVER_ADDRESS,
                bytecode_address: Secp256k1Tripwire::ECRECOVER_ADDRESS,
                reservoir: 0,
                internals: EvmInternals::from_context(ctx),
            })
            .unwrap();
        (output.bytes, output.gas_used)
    }

    #[test]
    fn create_evm_has_inspect_false() {
        let factory = BaseEvmFactory::default();
        let evm = factory.create_evm(EmptyDB::default(), default_env());
        assert!(!evm.inspect);
    }

    #[test]
    fn create_evm_with_inspector_has_inspect_true() {
        let factory = BaseEvmFactory::default();
        let evm =
            factory.create_evm_with_inspector(EmptyDB::default(), default_env(), NoOpInspector {});
        assert!(evm.inspect);
    }

    /// The tripwire is tripped from Zenith by the parent state's latch or by the scheduled time,
    /// and never before Zenith.
    #[test]
    fn the_tripwire_follows_the_parent_latch_and_the_schedule_from_zenith() {
        let unscheduled = BaseEvmFactory::default();
        let scheduled = BaseEvmFactory::default().with_secp256k1_tripwire_time(Some(100));
        let disabled = |factory: BaseEvmFactory, latched, upgrade, timestamp| {
            factory
                .create_evm(parent_state(latched), env_at(upgrade, timestamp))
                .secp256k1_disabled()
        };

        assert!(disabled(unscheduled, true, BaseUpgrade::Zenith, 0));
        assert!(!disabled(unscheduled, false, BaseUpgrade::Zenith, 0));
        assert!(!disabled(unscheduled, true, BaseUpgrade::Everest, 0));
        assert!(!disabled(scheduled, false, BaseUpgrade::Zenith, 99));
        assert!(disabled(scheduled, false, BaseUpgrade::Zenith, 100));
        assert!(!disabled(scheduled, false, BaseUpgrade::Everest, 100));
    }

    /// Once tripped, `ecrecover` charges its base cost and recovers nothing.
    #[test]
    fn a_tripped_ecrecover_recovers_nothing() {
        let (input, signer) = ecrecover_input();
        let factory = BaseEvmFactory::default();

        let mut enabled = factory.create_evm(parent_state(false), env_at(BaseUpgrade::Zenith, 0));
        assert_eq!(run_ecrecover(&mut enabled, &input), (signer, 3_000));

        let mut tripped = factory.create_evm(parent_state(true), env_at(BaseUpgrade::Zenith, 0));
        assert_eq!(
            run_ecrecover(&mut tripped, &input),
            (Bytes::new(), Secp256k1Tripwire::ECRECOVER_GAS)
        );
    }

    /// Once tripped, classical transactions are invalid unless the nonce check is disabled
    /// (unsigned simulations); deposits are unaffected.
    #[test]
    fn a_tripped_block_rejects_classical_transactions() {
        let tx = |tx_type: u8| {
            BaseTransaction::builder()
                .base(TxEnvBuilder::new().tx_type(Some(tx_type)).gas_limit(100_000).gas_price(0))
                .enveloped_tx(Some(Bytes::from_static(&[0x02])))
                .build_fill()
        };
        let disabled = EVMError::Transaction(BaseTransactionError::base_tx(
            BaseHandler::<(), (), ()>::SECP256K1_DISABLED,
        ));
        let factory = BaseEvmFactory::default();

        for tx_type in 0..=4 {
            let mut evm = factory.create_evm(parent_state(true), env_at(BaseUpgrade::Zenith, 0));
            assert_eq!(evm.transact_one(tx(tx_type)).unwrap_err(), disabled, "type {tx_type}");
        }
        let mut evm = factory.create_evm(parent_state(false), env_at(BaseUpgrade::Zenith, 0));
        assert!(evm.transact_one(tx(2)).is_ok());

        let mut env = env_at(BaseUpgrade::Zenith, 0);
        env.cfg_env.disable_nonce_check = true;
        let mut simulation = factory.create_evm(parent_state(true), env);
        assert!(simulation.transact_one(tx(2)).is_ok());
        let mut eth_call_env = env_at(BaseUpgrade::Zenith, 0);
        eth_call_env.cfg_env.disable_fee_charge = true;
        let mut eth_call = factory.create_evm(parent_state(true), eth_call_env);
        assert!(eth_call.transact_one(tx(2)).is_ok());

        let deposit = BaseTransaction::builder()
            .base(TxEnvBuilder::new().gas_limit(100_000))
            .source_hash(B256::repeat_byte(1))
            .build_fill();
        let mut evm = factory.create_evm(parent_state(true), env_at(BaseUpgrade::Zenith, 0));
        assert!(evm.transact_one(deposit).is_ok());
    }

    #[derive(Debug, PartialEq, Eq)]
    struct LatchUnreadable;

    impl core::fmt::Display for LatchUnreadable {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            f.write_str("latch unreadable")
        }
    }

    impl core::error::Error for LatchUnreadable {}

    impl DBErrorMarker for LatchUnreadable {}

    /// A parent state whose storage cannot be read.
    #[derive(Debug, Default)]
    struct UnreadableStorage(InMemoryDB);

    impl revm::Database for UnreadableStorage {
        type Error = LatchUnreadable;

        fn basic(&mut self, address: Address) -> Result<Option<AccountInfo>, Self::Error> {
            Ok(self.0.basic(address).expect("infallible"))
        }

        fn code_by_hash(&mut self, code_hash: B256) -> Result<Bytecode, Self::Error> {
            Ok(self.0.code_by_hash(code_hash).expect("infallible"))
        }

        fn storage(&mut self, _address: Address, _index: U256) -> Result<U256, Self::Error> {
            Err(LatchUnreadable)
        }

        fn block_hash(&mut self, number: u64) -> Result<B256, Self::Error> {
            Ok(self.0.block_hash(number).expect("infallible"))
        }
    }

    /// A latch that cannot be read trips the tripwire and fails every later transaction and
    /// system call: the first with the database error, the rest with a sticky refusal.
    #[test]
    fn an_unreadable_latch_refuses_every_call() {
        let mut evm = BaseEvmFactory::default()
            .create_evm(UnreadableStorage::default(), env_at(BaseUpgrade::Zenith, 0));
        assert!(evm.secp256k1_disabled());
        assert_eq!(evm.transact_one(deposit()).unwrap_err(), EVMError::Database(LatchUnreadable));
        let unreadable = EVMError::Custom(
            BaseEvm::<UnreadableStorage, NoOpInspector>::SECP256K1_LATCH_UNREADABLE.into(),
        );
        assert_eq!(evm.transact_one(deposit()).unwrap_err(), unreadable);
        assert_eq!(
            evm.system_call_one_with_caller(
                Address::ZERO,
                Address::repeat_byte(0x42),
                Bytes::new()
            )
            .unwrap_err(),
            unreadable
        );
    }

    /// The public builders resolve the tripwire from the context's parent state like the
    /// factory does.
    #[test]
    fn build_base_on_a_latched_parent_trips_the_tripwire() {
        let (input, _) = ecrecover_input();
        let context = |latched| {
            let env = env_at(BaseUpgrade::Zenith, 0);
            Context::base()
                .with_db(parent_state(latched))
                .with_block(env.block_env)
                .with_cfg(env.cfg_env)
        };

        let mut evm = context(true).build_base().with_inspector(NoOpInspector {});
        assert!(evm.secp256k1_disabled());
        assert_eq!(run_ecrecover(&mut evm, &input).0, Bytes::new());
        assert!(context(true).build_with_inspector(NoOpInspector {}).secp256k1_disabled());
        assert!(!context(false).build_base().secp256k1_disabled());
    }

    /// Moving an EVM from block `N` to `N + 1` picks up a latch committed in block `N` and a
    /// scheduled tripwire time reached at `N + 1`, for transactions and `ecrecover` alike.
    #[test]
    fn set_block_resolves_the_tripwire_of_the_next_block() {
        let (input, signer) = ecrecover_input();
        let mut latched = BaseEvmFactory::default()
            .create_evm(parent_state(false), env_at(BaseUpgrade::Zenith, 0));
        assert_eq!(run_ecrecover(&mut latched, &input).0, signer);
        latched
            .ctx_mut()
            .journaled_state
            .database
            .insert_account_storage(
                ActivationRegistryStorage::ADDRESS,
                Secp256k1Tripwire::latch_slot(),
                U256::ONE,
            )
            .unwrap();
        latched.set_block(env_at(BaseUpgrade::Zenith, 1).block_env);
        assert!(latched.secp256k1_disabled());
        assert_eq!(run_ecrecover(&mut latched, &input).0, Bytes::new());

        let mut scheduled = BaseEvmFactory::default()
            .with_secp256k1_tripwire_time(Some(100))
            .create_evm(parent_state(false), env_at(BaseUpgrade::Zenith, 99));
        assert_eq!(run_ecrecover(&mut scheduled, &input).0, signer);
        scheduled.set_block(env_at(BaseUpgrade::Zenith, 100).block_env);
        let classical = BaseTransaction::builder()
            .base(TxEnvBuilder::new().tx_type(Some(2)).gas_limit(100_000).gas_price(0))
            .enveloped_tx(Some(Bytes::from_static(&[0x02])))
            .build_fill();
        assert_eq!(scheduled.transact_one(classical).unwrap_err(), secp256k1_disabled_error());
        assert_eq!(run_ecrecover(&mut scheduled, &input).0, Bytes::new());
    }

    /// Once tripped, an EIP-7702 authorization list is rejected even in an unsigned simulation
    /// (nonce check disabled), whose transaction signature is not checked.
    #[test]
    fn a_tripped_simulation_rejects_eip7702_authorizations() {
        let authorization = RecoveredAuthorization::new_unchecked(
            Authorization { chain_id: U256::ZERO, address: Address::repeat_byte(0x77), nonce: 0 },
            RecoveredAuthority::Valid(Address::repeat_byte(0x78)),
        );
        let tx = BaseTransaction::builder()
            .base(
                TxEnvBuilder::new()
                    .tx_type(Some(4))
                    .gas_limit(100_000)
                    .gas_price(0)
                    .kind(revm::primitives::TxKind::Call(Address::repeat_byte(0x79)))
                    .authorization_list_recovered(vec![authorization]),
            )
            .enveloped_tx(Some(Bytes::from_static(&[0x04])))
            .build_fill();
        let mut env = env_at(BaseUpgrade::Zenith, 0);
        env.cfg_env.disable_nonce_check = true;

        let mut simulation = BaseEvmFactory::default().create_evm(parent_state(true), env);
        assert_eq!(simulation.transact_one(tx).unwrap_err(), secp256k1_disabled_error());
        let mut eth_call_env = env_at(BaseUpgrade::Zenith, 0);
        eth_call_env.cfg_env.disable_fee_charge = true;
        let mut eth_call_sim =
            BaseEvmFactory::default().create_evm(parent_state(true), eth_call_env);
        let tx_eth_call = BaseTransaction::builder()
            .base(
                TxEnvBuilder::new()
                    .tx_type(Some(4))
                    .gas_limit(100_000)
                    .gas_price(0)
                    .kind(revm::primitives::TxKind::Call(Address::repeat_byte(0x79)))
                    .authorization_list_recovered(vec![RecoveredAuthorization::new_unchecked(
                        Authorization {
                            chain_id: U256::ZERO,
                            address: Address::repeat_byte(0x77),
                            nonce: 0,
                        },
                        RecoveredAuthority::Valid(Address::repeat_byte(0x78)),
                    )]),
            )
            .enveloped_tx(Some(Bytes::from_static(&[0x04])))
            .build_fill();
        assert_eq!(eth_call_sim.transact_one(tx_eth_call).unwrap_err(), secp256k1_disabled_error());
    }
}
