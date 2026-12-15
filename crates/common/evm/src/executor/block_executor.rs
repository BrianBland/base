//! Contains the block executor for base.

use alloc::{boxed::Box, vec::Vec};

use alloy_consensus::{Eip658Value, Header, Transaction, TransactionEnvelope, TxReceipt};
use alloy_eips::{Encodable2718, Typed2718};
use alloy_evm::{
    Database, Evm, FromRecoveredTx, FromTxWithEncoded, RecoveredTx,
    block::{
        BlockExecutionError, BlockExecutionResult, BlockExecutor, BlockValidationError,
        ExecutableTx, GasOutput, StateDB, SystemCaller,
        state_changes::post_block_balance_increments,
    },
    eth::{EthTxResult, receipt_builder::ReceiptBuilderCtx},
};
use base_common_chains::{BaseFeature, Upgrades};
use base_common_consensus::{DepositReceipt, Predeploys};
use base_common_flz::{flz_compress_len, tx_estimated_size_fjord_from_fastlz_size};
#[cfg(feature = "std")]
use base_execution_base_tx::IntrinsicGas;
use revm::{
    Database as _, DatabaseCommit,
    context::{Block, result::ResultAndState},
    database::DatabaseCommitExt,
};

use crate::{
    BASE_TRANSACTION_TYPE, BaseBlockExecutionCtx, BaseBlockExecutionError, BaseReceiptBuilder,
    BaseTime, BaseTxEnv, BaseTxResult, DEPOSIT_TRANSACTION_TYPE, L1BlockInfo,
    TxBaseCommittedPhases, canyon,
};

/// Block executor for Base.
#[derive(Debug)]
pub struct BaseBlockExecutor<Evm, R: BaseReceiptBuilder, Spec> {
    /// Spec.
    pub spec: Spec,
    /// Receipt builder.
    pub receipt_builder: R,
    /// Context for block execution.
    pub ctx: BaseBlockExecutionCtx,
    /// The EVM used by executor.
    pub evm: Evm,
    /// Receipts of executed transactions.
    pub receipts: Vec<R::Receipt>,
    /// Total gas used by executed transactions.
    pub gas_used: u64,
    /// DA footprint.
    ///
    /// This is only set for blocks post-Jovian activation.
    /// See [DA footprint block limit spec](https://github.com/ethereum-optimism/specs/blob/main/specs/protocol/jovian/exec-engine.md#da-footprint-block-limit)
    pub da_footprint_used: u64,
    /// Whether deposit transactions reserve gas against the block limit.
    pub deposit_gas_accounting: bool,
    /// Whether deposit receipts include the sender nonce.
    pub deposit_nonce_enabled: bool,
    /// Utility to call system smart contracts.
    pub system_caller: SystemCaller<Spec>,
}

impl<E, R, Spec> BaseBlockExecutor<E, R, Spec>
where
    E: Evm,
    R: BaseReceiptBuilder,
    Spec: Upgrades + Clone,
{
    /// Creates a new [`BaseBlockExecutor`].
    pub fn new(evm: E, ctx: BaseBlockExecutionCtx, spec: Spec, receipt_builder: R) -> Self {
        let [deposit_gas_accounting, deposit_nonce_enabled] = BaseFeature::activation_states(
            [BaseFeature::DepositGasAccounting, BaseFeature::DepositNonce],
            |feature| {
                spec.is_feature_active_at_timestamp(
                    feature,
                    evm.block().timestamp().saturating_to(),
                )
            },
        );
        Self {
            deposit_gas_accounting,
            deposit_nonce_enabled,
            evm,
            system_caller: SystemCaller::new(spec.clone()),
            spec,
            receipt_builder,
            receipts: Vec::new(),
            gas_used: 0,
            da_footprint_used: 0,
            ctx,
        }
    }
}

impl<E, R, Spec> BaseBlockExecutor<E, R, Spec>
where
    E: Evm<
            DB: Database + DatabaseCommit + StateDB,
            Tx: FromRecoveredTx<R::Transaction> + FromTxWithEncoded<R::Transaction> + BaseTxEnv,
        >,
    R: BaseReceiptBuilder<Transaction: Transaction + Encodable2718, Receipt: TxReceipt>,
    Spec: Upgrades,
{
    /// Block gas the transaction may consume, reserved against the block gas
    /// limit before execution.
    ///
    /// For every transaction this is the declared `gas_limit`. A Base
    /// transaction additionally meters `payer_auth` *on top of* `gas_limit` (the
    /// payer reimburses its own authentication beyond the sender-signed limit),
    /// so that portion must be reserved in the block gas budget too. Reserving
    /// `gas_limit` alone could admit a transaction whose true consumption
    /// (`gas_limit + payer_auth`) pushes cumulative block gas over the limit.
    ///
    /// The payer authentication gas ([`IntrinsicGas::payer_auth_cost_of`])
    /// depends only on the payer field, so block building, validation and
    /// settlement all use the same value.
    #[cfg(feature = "std")]
    fn reserved_block_gas(tx_env: &E::Tx, gas_limit: u64) -> u64 {
        tx_env.base_tx_signed().map_or(gas_limit, |signed| {
            gas_limit.saturating_add(IntrinsicGas::payer_auth_cost_of(signed))
        })
    }

    /// `no_std` builds reject Base transaction execution outright (see `Evm::transact_raw`),
    /// so no payer authentication gas is metered on top of `gas_limit` and the
    /// reserved block gas is just the declared `gas_limit`.
    #[cfg(not(feature = "std"))]
    const fn reserved_block_gas(_tx_env: &E::Tx, gas_limit: u64) -> u64 {
        gas_limit
    }

    fn jovian_da_footprint_estimation(
        &mut self,
        tx_env: &mut E::Tx,
        tx: impl RecoveredTx<R::Transaction>,
    ) -> Result<u64, BlockExecutionError> {
        // Use the enveloped tx if it exists, caching its FastLZ size so the L1 cost charged during
        // execution reuses it; otherwise use the encoded 2718 bytes.
        let fastlz_size = tx_env
            .cache_encoded_bytes_fastlz_size()
            .unwrap_or_else(|| flz_compress_len(tx.tx().encoded_2718().as_ref()));
        let encoded =
            tx_estimated_size_fjord_from_fastlz_size(fastlz_size).saturating_div(1_000_000);

        // Load the L1 block contract into the cache. If the L1 block contract is not pre-loaded the
        // database will panic when trying to fetch the DA footprint gas scalar.
        self.evm.db_mut().basic(Predeploys::L1_BLOCK_INFO).map_err(BlockExecutionError::other)?;

        let da_footprint_gas_scalar = L1BlockInfo::fetch_da_footprint_gas_scalar(self.evm.db_mut())
            .map_err(BlockExecutionError::other)?
            .into();

        Ok(encoded.saturating_mul(da_footprint_gas_scalar))
    }
}

impl<E, R, Spec> BlockExecutor for BaseBlockExecutor<E, R, Spec>
where
    E: Evm<
            DB: Database + DatabaseCommit + StateDB,
            Tx: FromRecoveredTx<R::Transaction> + FromTxWithEncoded<R::Transaction> + BaseTxEnv,
        >,
    R: BaseReceiptBuilder<
            Transaction: Transaction + Encodable2718 + TransactionEnvelope<TxType: Send + 'static>,
            Receipt: TxReceipt,
        >,
    Spec: Upgrades,
{
    type Transaction = R::Transaction;
    type Receipt = R::Receipt;
    type Evm = E;
    type Result = BaseTxResult<E::HaltReason, <R::Transaction as TransactionEnvelope>::TxType>;

    fn apply_pre_execution_changes(&mut self) -> Result<(), BlockExecutionError> {
        self.system_caller.apply_blockhashes_contract_call(self.ctx.parent_hash, &mut self.evm)?;
        self.system_caller
            .apply_beacon_root_contract_call(self.ctx.parent_beacon_block_root, &mut self.evm)?;

        // Ensure that the create2deployer is force-deployed at the canyon transition. Base
        // blocks will always have at least a single transaction in them (the L1 info transaction),
        // so we can safely assume that this will always be triggered upon the transition and that
        // the above check for empty blocks will never be hit on Base chains.
        canyon::ensure_create2_deployer(
            &self.spec,
            self.evm.block().timestamp().saturating_to(),
            self.evm.db_mut(),
        )
        .map_err(BlockExecutionError::other)?;

        // Install BaseTime before transactions so the activation block's metadata deposit can
        // call it.
        BaseTime::ensure_predeploy(
            &self.spec,
            self.evm.block().timestamp().saturating_to(),
            self.evm.db_mut(),
        )
        .map_err(BlockExecutionError::other)?;

        // At the Everest (Base transactions) transition, plant a code stub on the code-less
        // enshrined system accounts (the 2D nonce manager) so the persistent state
        // the enshrined path writes to them is not reaped by EIP-161 end-of-block
        // state clearing.
        crate::everest::ensure_base_tx_system_accounts(
            &self.spec,
            self.evm.block().timestamp().saturating_to(),
            self.evm.db_mut(),
        )
        .map_err(BlockExecutionError::other)?;

        Ok(())
    }

    fn execute_transaction_without_commit(
        &mut self,
        tx: impl ExecutableTx<Self>,
    ) -> Result<Self::Result, BlockExecutionError> {
        let (mut tx_env, tx) = tx.into_parts();
        let is_deposit = tx.tx().ty() == DEPOSIT_TRANSACTION_TYPE;

        // The sum of the gas the transaction may consume, Tg, and the gas utilized in this block
        // prior, must be no greater than the block's gasLimit. For Base transactions the reserved
        // amount is `gas_limit + payer_auth`, since payer authentication is metered on top of the
        // declared gas_limit (see `reserved_block_gas`); for every other transaction it is
        // `gas_limit`.
        let reserved_gas = Self::reserved_block_gas(&tx_env, tx.tx().gas_limit());
        let block_available_gas = self.evm.block().gas_limit().saturating_sub(self.gas_used);
        if reserved_gas > block_available_gas && (self.deposit_gas_accounting || !is_deposit) {
            return Err(BlockValidationError::TransactionGasLimitMoreThanAvailableBlockGas {
                transaction_gas_limit: reserved_gas,
                block_available_gas,
            }
            .into());
        }

        let da_footprint_used = if self.spec.is_feature_active_at_timestamp(
            BaseFeature::DaFootprint,
            self.evm.block().timestamp().saturating_to(),
        ) && !is_deposit
        {
            let da_footprint_available =
                self.evm.block().gas_limit().saturating_sub(self.da_footprint_used);

            let tx_da_footprint = self.jovian_da_footprint_estimation(&mut tx_env, &tx)?;

            if tx_da_footprint > da_footprint_available {
                return Err(BlockExecutionError::Validation(BlockValidationError::Other(
                    Box::new(BaseBlockExecutionError::TransactionDaFootprintAboveGasLimit {
                        transaction_da_footprint: tx_da_footprint,
                        available_block_da_footprint: da_footprint_available,
                    }),
                )));
            }

            tx_da_footprint
        } else {
            0
        };

        // Execute transaction and return the result
        let result = self.evm.transact(tx_env).map_err(|err| {
            let hash = tx.tx().trie_hash();
            BlockExecutionError::evm(err, hash)
        })?;
        let base_tx_committed_phases =
            if tx.tx().ty() == BASE_TRANSACTION_TYPE { TxBaseCommittedPhases::take() } else { 0 };

        // Fetch the depositor account from the database for the deposit nonce.
        // This *only* needs to be done post-Regolith for deposit transactions.
        let depositor = (self.deposit_nonce_enabled && is_deposit)
            .then(|| self.evm.db_mut().basic(*tx.signer()).map(|acc| acc.unwrap_or_default()))
            .transpose()
            .map_err(BlockExecutionError::other)?;

        Ok(BaseTxResult {
            inner: EthTxResult {
                result,
                blob_gas_used: da_footprint_used,
                tx_type: tx.tx().tx_type(),
            },
            is_deposit,
            sender: *tx.signer(),
            depositor,
            base_tx_committed_phases,
        })
    }

    fn commit_transaction(&mut self, output: Self::Result) -> GasOutput {
        let BaseTxResult {
            inner: EthTxResult { result: ResultAndState { result, state }, blob_gas_used, tx_type },
            is_deposit,
            sender: _,
            depositor,
            base_tx_committed_phases,
        } = output;

        let tx_gas_used = result.tx_gas_used();
        let state_gas_used = result.gas().block_state_gas_used();

        self.gas_used += tx_gas_used;

        if self.spec.is_feature_active_at_timestamp(
            BaseFeature::DaFootprint,
            self.evm.block().timestamp().saturating_to(),
        ) && !is_deposit
        {
            self.da_footprint_used = self.da_footprint_used.saturating_add(blob_gas_used);
        }

        self.receipts.push(
            match self.receipt_builder.build_receipt(
                ReceiptBuilderCtx {
                    tx_type,
                    result,
                    cumulative_gas_used: self.gas_used,
                    evm: &self.evm,
                    state: &state,
                },
                base_tx_committed_phases,
            ) {
                Ok(receipt) => receipt,
                Err(ctx) => {
                    let receipt = alloy_consensus::Receipt {
                        status: Eip658Value::Eip658(ctx.result.is_success()),
                        cumulative_gas_used: ctx.cumulative_gas_used,
                        logs: ctx.result.into_logs(),
                    };

                    self.receipt_builder.build_deposit_receipt(DepositReceipt {
                        inner: receipt,
                        deposit_nonce: depositor.map(|account| account.nonce),
                        deposit_receipt_version: (is_deposit
                            && self.spec.is_feature_active_at_timestamp(
                                BaseFeature::DepositReceiptVersion,
                                self.evm.block().timestamp().saturating_to(),
                            ))
                        .then_some(1),
                    })
                }
            },
        );

        self.evm.db_mut().commit(state);

        GasOutput::with_state_gas(tx_gas_used, state_gas_used)
    }

    fn finish(
        mut self,
    ) -> Result<(Self::Evm, BlockExecutionResult<R::Receipt>), BlockExecutionError> {
        let balance_increments =
            post_block_balance_increments::<Header>(&self.spec, self.evm.block(), &[], None);

        self.evm
            .db_mut()
            .increment_balances(balance_increments)
            .map_err(|_| BlockValidationError::IncrementBalanceFailed)?;

        let legacy_gas_used =
            self.receipts.last().map(|r| r.cumulative_gas_used()).unwrap_or_default();

        Ok((
            self.evm,
            BlockExecutionResult {
                receipts: self.receipts,
                requests: Default::default(),
                gas_used: legacy_gas_used,
                blob_gas_used: self.da_footprint_used,
            },
        ))
    }

    fn evm_mut(&mut self) -> &mut Self::Evm {
        &mut self.evm
    }

    fn evm(&self) -> &Self::Evm {
        &self.evm
    }

    fn receipts(&self) -> &[Self::Receipt] {
        &self.receipts
    }
}

#[cfg(test)]
mod tests {
    use alloc::{string::ToString, vec};

    use alloy_consensus::{Sealed, SignableTransaction, TxLegacy, transaction::Recovered};
    use alloy_eips::eip2718::WithEncoded;
    use alloy_evm::{
        EvmEnv, EvmFactory, ToTxEnv, block::BlockExecutorFactory, precompiles::PrecompilesMap,
    };
    use alloy_hardforks::ForkCondition;
    use alloy_primitives::{
        Address, B256, Bytes, Signature, TxKind, U256, address, bytes, keccak256, uint,
    };
    use alloy_sol_types::SolCall;
    use base_common_chains::{BaseUpgradeExt, ChainUpgrades};
    use base_common_consensus::{
        BaseTxEnvelope, Call, Predeploys, TxBase, TxBaseAccountConfig, TxBaseAccountOwner,
        TxBaseConfigAuth, TxBaseConstants, TxBaseSigned, TxDeposit,
    };
    use base_common_genesis::BaseUpgrade;
    use base_common_pq::{PqKeyRegistry, PqScheme, PqSigner};
    use base_common_precompiles::{
        ConfigurableAccountsStorage, IConfigurableAccounts, IPqKeyRegistry,
    };
    use base_execution_base_tx::TxBaseGasSchedule;
    use k256::ecdsa::SigningKey;
    use revm::{
        Context, Database,
        bytecode::Bytecode,
        context::BlockEnv,
        database::{CacheDB, EmptyDB, InMemoryDB},
        inspector::NoOpInspector,
        primitives::HashMap,
        state::AccountInfo,
    };

    use super::*;
    use crate::{
        AlloyReceiptBuilder, BaseBlockExecutorFactory, BaseEvm, BaseEvmFactory, BaseSpecId,
        Builder, DefaultBase, L1BlockInfo,
    };

    #[test]
    fn test_with_encoded() {
        let executor_factory = BaseBlockExecutorFactory::new(
            AlloyReceiptBuilder::default(),
            ChainUpgrades::mainnet(),
            BaseEvmFactory::default(),
        );
        let mut db =
            revm::database::State::builder().with_database(CacheDB::<EmptyDB>::default()).build();
        let evm = executor_factory.evm_factory().create_evm(&mut db, EvmEnv::default());
        let mut executor = executor_factory.create_executor(evm, BaseBlockExecutionCtx::default());
        let tx = Recovered::new_unchecked(
            BaseTxEnvelope::Legacy(TxLegacy::default().into_signed(Signature::new(
                Default::default(),
                Default::default(),
                Default::default(),
            ))),
            Address::ZERO,
        );
        let tx_with_encoded = WithEncoded::new(tx.encoded_2718().into(), tx.clone());

        // make sure we can use both `WithEncoded` and transaction itself as inputs.
        let _ = executor.execute_transaction(&tx);
        let _ = executor.execute_transaction(&tx_with_encoded);
    }

    fn prepare_jovian_db(da_footprint_gas_scalar: u16) -> revm::database::State<InMemoryDB> {
        const L1_BASE_FEE: U256 = uint!(1_U256);
        const L1_BLOB_BASE_FEE: U256 = uint!(2_U256);
        const L1_BASE_FEE_SCALAR: u64 = 3;
        const L1_BLOB_BASE_FEE_SCALAR: u64 = 4;
        const L1_FEE_SCALARS: U256 = U256::from_limbs([
            0,
            (L1_BASE_FEE_SCALAR << (64 - L1BlockInfo::BASE_FEE_SCALAR_OFFSET * 2))
                | L1_BLOB_BASE_FEE_SCALAR,
            0,
            0,
        ]);
        const OPERATOR_FEE_SCALAR: u8 = 5;
        const OPERATOR_FEE_CONST: u8 = 6;
        let da_footprint_gas_scalar_bytes = da_footprint_gas_scalar.to_be_bytes();
        let mut operator_fee_and_da_footprint = [0u8; 32];
        operator_fee_and_da_footprint[31] = OPERATOR_FEE_CONST;
        operator_fee_and_da_footprint[23] = OPERATOR_FEE_SCALAR;
        operator_fee_and_da_footprint[19] = da_footprint_gas_scalar_bytes[1];
        operator_fee_and_da_footprint[18] = da_footprint_gas_scalar_bytes[0];
        let operator_fee_and_da_footprint_u256 = U256::from_be_bytes(operator_fee_and_da_footprint);

        let mut db = revm::database::State::builder().with_database(InMemoryDB::default()).build();

        db.insert_account_with_storage(
            Predeploys::L1_BLOCK_INFO,
            Default::default(),
            HashMap::from_iter([
                (L1BlockInfo::L1_BASE_FEE_SLOT, L1_BASE_FEE),
                (L1BlockInfo::ECOTONE_L1_FEE_SCALARS_SLOT, L1_FEE_SCALARS),
                (L1BlockInfo::ECOTONE_L1_BLOB_BASE_FEE_SLOT, L1_BLOB_BASE_FEE),
                (L1BlockInfo::OPERATOR_FEE_SCALARS_SLOT, operator_fee_and_da_footprint_u256),
            ]),
        );

        db.insert_account(
            Address::ZERO,
            AccountInfo { balance: U256::from(400_000_000), ..Default::default() },
        );

        db
    }

    fn build_executor<'a>(
        db: &'a mut revm::database::State<InMemoryDB>,
        receipt_builder: &'a AlloyReceiptBuilder,
        base_chain_upgrades: &'a ChainUpgrades,
        gas_limit: u64,
        jovian_timestamp: u64,
    ) -> BaseBlockExecutor<
        BaseEvm<&'a mut revm::database::State<InMemoryDB>, NoOpInspector, PrecompilesMap>,
        &'a AlloyReceiptBuilder,
        &'a ChainUpgrades,
    > {
        let ctx = Context::base()
            .with_db(db)
            .with_chain(L1BlockInfo {
                operator_fee_scalar: Some(U256::from(2)),
                operator_fee_constant: Some(U256::from(50)),
                ..Default::default()
            })
            .with_block(BlockEnv {
                timestamp: U256::from(jovian_timestamp),
                gas_limit,
                ..Default::default()
            })
            .modify_cfg_chained(|cfg| cfg.spec = BaseSpecId::new(BaseUpgrade::Jovian));

        let evm = ctx.build_with_inspector(NoOpInspector {});

        BaseBlockExecutor::new(
            evm,
            BaseBlockExecutionCtx::default(),
            base_chain_upgrades,
            receipt_builder,
        )
    }

    #[test]
    fn test_jovian_da_footprint_estimation() {
        const DA_FOOTPRINT_GAS_SCALAR: u16 = 7;
        const GAS_LIMIT: u64 = 100_000;
        const JOVIAN_TIMESTAMP: u64 = 1746806402;

        let mut db = prepare_jovian_db(DA_FOOTPRINT_GAS_SCALAR);
        let base_chain_upgrades = ChainUpgrades::new(
            BaseUpgrade::mainnet()
                .into_iter()
                .chain(vec![(BaseUpgrade::Jovian, ForkCondition::Timestamp(JOVIAN_TIMESTAMP))]),
        );

        let receipt_builder = AlloyReceiptBuilder::default();
        let mut executor = build_executor(
            &mut db,
            &receipt_builder,
            &base_chain_upgrades,
            GAS_LIMIT,
            JOVIAN_TIMESTAMP,
        );

        let tx_inner = TxLegacy { gas_limit: GAS_LIMIT, ..Default::default() };

        let tx = Recovered::new_unchecked(
            BaseTxEnvelope::Legacy(tx_inner.into_signed(Signature::new(
                Default::default(),
                Default::default(),
                Default::default(),
            ))),
            Address::ZERO,
        );
        let mut tx_env = tx.to_tx_env();

        assert!(executor.da_footprint_used == 0);

        let expected_da_footprint =
            executor.jovian_da_footprint_estimation(&mut tx_env, &tx).unwrap();

        // The FastLZ size is cached on the transaction env for the L1 cost charged at execution.
        assert_eq!(
            tx_env.enveloped_tx_fastlz_size,
            Some(base_common_flz::flz_compress_len(&tx.encoded_2718()))
        );

        // make sure we can use both `WithEncoded` and transaction itself as inputs.
        let res = executor.execute_transaction(&tx);
        assert!(res.is_ok());

        assert!(executor.da_footprint_used == expected_da_footprint);
    }

    #[test]
    fn test_jovian_da_footprint_estimation_out_of_gas() {
        const DA_FOOTPRINT_GAS_SCALAR: u16 = 7;
        const JOVIAN_TIMESTAMP: u64 = 1746806402;
        const GAS_LIMIT: u64 = 100;

        let mut db = prepare_jovian_db(DA_FOOTPRINT_GAS_SCALAR);
        let base_chain_upgrades = ChainUpgrades::new(
            BaseUpgrade::mainnet()
                .into_iter()
                .chain(vec![(BaseUpgrade::Jovian, ForkCondition::Timestamp(JOVIAN_TIMESTAMP))]),
        );

        let receipt_builder = AlloyReceiptBuilder::default();
        let mut executor = build_executor(
            &mut db,
            &receipt_builder,
            &base_chain_upgrades,
            GAS_LIMIT,
            JOVIAN_TIMESTAMP,
        );

        let tx_inner = TxLegacy { gas_limit: GAS_LIMIT, ..Default::default() };

        let tx = Recovered::new_unchecked(
            BaseTxEnvelope::Legacy(tx_inner.into_signed(Signature::new(
                Default::default(),
                Default::default(),
                Default::default(),
            ))),
            Address::ZERO,
        );
        let mut tx_env = tx.to_tx_env();

        assert!(executor.da_footprint_used == 0);

        let expected_da_footprint =
            executor.jovian_da_footprint_estimation(&mut tx_env, &tx).unwrap();

        // make sure we can use both `WithEncoded` and transaction itself as inputs.
        let res = executor.execute_transaction(&tx);
        assert!(res.is_err());
        let err = res.unwrap_err();
        match err {
            BlockExecutionError::Validation(BlockValidationError::Other(err)) => {
                assert_eq!(
                    err.to_string(),
                    BaseBlockExecutionError::TransactionDaFootprintAboveGasLimit {
                        transaction_da_footprint: expected_da_footprint,
                        available_block_da_footprint: GAS_LIMIT,
                    }
                    .to_string(),
                );
            }
            _ => panic!("expected TransactionDaFootprintAboveGasLimit error"),
        }
    }

    #[test]
    fn test_jovian_da_footprint_estimation_maxed_out_da_footprint() {
        const DA_FOOTPRINT_GAS_SCALAR: u16 = 2000;
        const JOVIAN_TIMESTAMP: u64 = 1746806402;
        const GAS_LIMIT: u64 = 200_000;

        let mut db = prepare_jovian_db(DA_FOOTPRINT_GAS_SCALAR);
        let base_chain_upgrades = ChainUpgrades::new(
            BaseUpgrade::mainnet()
                .into_iter()
                .chain(vec![(BaseUpgrade::Jovian, ForkCondition::Timestamp(JOVIAN_TIMESTAMP))]),
        );

        let receipt_builder = AlloyReceiptBuilder::default();
        let mut executor = build_executor(
            &mut db,
            &receipt_builder,
            &base_chain_upgrades,
            GAS_LIMIT,
            JOVIAN_TIMESTAMP,
        );

        let tx_inner = TxLegacy { gas_limit: GAS_LIMIT, ..Default::default() };

        let tx = Recovered::new_unchecked(
            BaseTxEnvelope::Legacy(tx_inner.into_signed(Signature::new(
                Default::default(),
                Default::default(),
                Default::default(),
            ))),
            Address::ZERO,
        );
        let mut tx_env = tx.to_tx_env();

        assert!(executor.da_footprint_used == 0);

        let expected_da_footprint =
            executor.jovian_da_footprint_estimation(&mut tx_env, &tx).unwrap();

        // make sure we can use both `WithEncoded` and transaction itself as inputs.
        let gas_used_tx = executor.execute_transaction(&tx).expect("failed to execute transaction");

        // The gas used when executing the transaction should be the legacy value...
        assert!(gas_used_tx.tx_gas_used() < expected_da_footprint);

        // The gas used when finishing the executor should be the DA footprint since this is higher
        // than the legacy gas used and jovian is active...
        let (_, result) = executor.finish().expect("failed to finish executor");
        assert_eq!(result.blob_gas_used, expected_da_footprint);
        assert_eq!(result.gas_used, gas_used_tx.tx_gas_used());
        assert!(result.blob_gas_used > result.gas_used);
    }

    /// Builds a signed Base transaction with the given `gas_limit`. When
    /// `with_payer` is set, a distinct payer is named with a resolvable k1 payer
    /// auth blob (`K1_AUTHENTICATOR || sig`), so `payer_auth` is non-zero.
    fn signed_base_tx(gas_limit: u64, with_payer: bool) -> TxBaseSigned {
        let payer_auth = if with_payer {
            let mut blob = vec![];
            blob.extend_from_slice(TxBaseConstants::K1_AUTHENTICATOR.as_slice());
            blob.extend_from_slice(&[0u8; 65]);
            Bytes::from(blob)
        } else {
            Bytes::new()
        };
        let tx = TxBase {
            gas_limit,
            payer: with_payer.then(|| Address::with_last_byte(0x11)),
            ..Default::default()
        };
        TxBaseSigned::new(tx, Bytes::new(), payer_auth)
    }

    /// The block gas reservation for a Base transaction must include
    /// `payer_auth` on top of the declared `gas_limit`: a transaction that fits
    /// on `gas_limit` alone is still rejected when `gas_limit + payer_auth`
    /// exceeds the available block gas.
    #[test]
    fn base_tx_block_gas_reservation_includes_payer_auth() {
        const GAS_LIMIT: u64 = 100_000;
        const JOVIAN_TIMESTAMP: u64 = 1746806402;

        let signed = signed_base_tx(GAS_LIMIT, true);
        let payer_auth = IntrinsicGas::payer_auth_cost_of(&signed);
        assert!(payer_auth > 0, "payer auth must be metered on top of gas_limit");

        // Block admits `gas_limit` alone but not `gas_limit + payer_auth`.
        let block_gas_limit = GAS_LIMIT + payer_auth - 1;

        let mut db = prepare_jovian_db(0);
        let base_chain_upgrades = ChainUpgrades::new(
            BaseUpgrade::mainnet()
                .into_iter()
                .chain(vec![(BaseUpgrade::Jovian, ForkCondition::Timestamp(JOVIAN_TIMESTAMP))]),
        );
        let receipt_builder = AlloyReceiptBuilder::default();
        let mut executor = build_executor(
            &mut db,
            &receipt_builder,
            &base_chain_upgrades,
            block_gas_limit,
            JOVIAN_TIMESTAMP,
        );

        let tx =
            Recovered::new_unchecked(BaseTxEnvelope::Base(signed), Address::with_last_byte(0x22));
        let err = executor.execute_transaction(&tx).expect_err("reservation must reject");
        match err {
            BlockExecutionError::Validation(
                BlockValidationError::TransactionGasLimitMoreThanAvailableBlockGas {
                    transaction_gas_limit,
                    block_available_gas,
                },
            ) => {
                assert_eq!(transaction_gas_limit, GAS_LIMIT + payer_auth);
                assert_eq!(block_available_gas, block_gas_limit);
            }
            other => panic!("expected TransactionGasLimitMoreThanAvailableBlockGas, got {other:?}"),
        }
    }

    /// A self-paying Base transaction meters no `payer_auth`, so its
    /// reservation is exactly `gas_limit`: it must not be rejected by the block
    /// gas pre-check when the block admits its declared `gas_limit`.
    #[test]
    fn self_pay_base_tx_block_gas_reservation_is_gas_limit() {
        const GAS_LIMIT: u64 = 100_000;
        const JOVIAN_TIMESTAMP: u64 = 1746806402;

        let signed = signed_base_tx(GAS_LIMIT, false);
        assert_eq!(
            IntrinsicGas::payer_auth_cost_of(&signed),
            0,
            "self-pay meters no payer authentication",
        );

        let mut db = prepare_jovian_db(0);
        let base_chain_upgrades = ChainUpgrades::new(
            BaseUpgrade::mainnet()
                .into_iter()
                .chain(vec![(BaseUpgrade::Jovian, ForkCondition::Timestamp(JOVIAN_TIMESTAMP))]),
        );
        let receipt_builder = AlloyReceiptBuilder::default();
        let mut executor = build_executor(
            &mut db,
            &receipt_builder,
            &base_chain_upgrades,
            GAS_LIMIT,
            JOVIAN_TIMESTAMP,
        );

        let tx =
            Recovered::new_unchecked(BaseTxEnvelope::Base(signed), Address::with_last_byte(0x22));
        // Execution itself may fail for this synthetic transaction, but the block
        // gas pre-check must not: reserving exactly `gas_limit` fits the block.
        if let Err(BlockExecutionError::Validation(
            BlockValidationError::TransactionGasLimitMoreThanAvailableBlockGas { .. },
        )) = executor.execute_transaction(&tx)
        {
            panic!("self-pay transaction must not be rejected by the block gas pre-check");
        }
    }

    /// The committed phase count of a Base transaction travels with its execution result, so
    /// a receipt built on a different thread from the one that executed the transaction (as in a
    /// split execute-on-worker, commit-on-coordinator pipeline) still sees it.
    #[test]
    fn base_tx_committed_phases_survive_execution_on_another_thread() {
        const CHAIN_ID: u64 = 8453;
        const TIMESTAMP: u64 = 1_000;
        const BLOCK_GAS_LIMIT: u64 = 30_000_000;
        const BASE_FEE: u64 = 1_000_000_000;
        let ok_target = address!("0x00000000000000000000000000000000000000c1");
        let reverter = address!("0x00000000000000000000000000000000000000c2");

        let key = SigningKey::from_slice(&[0x33; 32]).expect("valid key");
        let point = key.verifying_key().to_encoded_point(false);
        let sender = Address::from_slice(&keccak256(&point.as_bytes()[1..])[12..]);

        let tx = TxBase {
            chain_id: CHAIN_ID,
            max_priority_fee_per_gas: 1_000_000_000,
            max_fee_per_gas: 5_000_000_000,
            gas_limit: 1_000_000,
            calls: vec![
                vec![Call { to: ok_target, value: U256::ZERO, data: Bytes::new() }],
                vec![Call { to: reverter, value: U256::ZERO, data: Bytes::new() }],
            ],
            ..Default::default()
        };
        let (signature, recid) =
            key.sign_prehash_recoverable(tx.sender_signature_hash().as_slice()).expect("sign");
        let mut sender_auth = signature.to_bytes().to_vec();
        sender_auth.push(recid.to_byte() + 27);
        let signed = TxBaseSigned::new(tx, Bytes::from(sender_auth), Bytes::new());

        // The executor is not `Send`, so the worker owns its own state and executor, as a
        // parallel-execution worker would, and hands only the result back.
        let tx = Recovered::new_unchecked(BaseTxEnvelope::Base(signed), sender);
        let result = std::thread::spawn(move || {
            let mut db =
                revm::database::State::builder().with_database(InMemoryDB::default()).build();
            db.insert_account(
                sender,
                AccountInfo {
                    balance: U256::from(10u64).pow(U256::from(18u64)),
                    ..Default::default()
                },
            );
            // PUSH1 0, PUSH1 0, REVERT
            let revert_code = bytes!("60006000fd");
            db.insert_account(
                reverter,
                AccountInfo {
                    code_hash: keccak256(&revert_code),
                    code: Some(Bytecode::new_raw(revert_code)),
                    ..Default::default()
                },
            );

            let evm = Context::base()
                .with_db(&mut db)
                .with_block(BlockEnv {
                    number: U256::from(1u64),
                    timestamp: U256::from(TIMESTAMP),
                    gas_limit: BLOCK_GAS_LIMIT,
                    basefee: BASE_FEE,
                    ..Default::default()
                })
                .modify_cfg_chained(|cfg| {
                    cfg.spec = BaseSpecId::new(BaseUpgrade::Everest);
                    cfg.chain_id = CHAIN_ID;
                })
                .build_with_inspector(NoOpInspector {});
            let receipt_builder = AlloyReceiptBuilder::default();
            let chain_upgrades = ChainUpgrades::mainnet();
            let mut executor = BaseBlockExecutor::new(
                evm,
                BaseBlockExecutionCtx::default(),
                &chain_upgrades,
                &receipt_builder,
            );
            executor.execute_transaction_without_commit(&tx)
        })
        .join()
        .expect("execution thread panicked")
        .expect("Base transaction is included");

        assert_eq!(result.base_tx_committed_phases, 1);
    }

    /// A block with a transfer authenticated by each alternative scheme
    /// (Falcon-512, leanSPHINCS, SLH-DSA, ML-DSA, FAEST and P-521) executes them all
    /// once `PqTransactionAuth` is active: each moves its
    /// value and is charged its declared `gas_limit`, set to the sender floor
    /// whose authentication term is the spec's
    /// `AUTH_EXEC[scheme] + 2,100 + 16 * len(sender_auth)`.
    #[test]
    fn block_with_pq_authenticated_transfers_executes() {
        const CHAIN_ID: u64 = 8453;
        const BASE_FEE: u64 = 1_000_000_000;
        const MAX_FEE: u128 = 5_000_000_000;
        const PRIORITY_FEE: u128 = 1_000_000_000;
        let recipient = address!("0x00000000000000000000000000000000000000e7");
        let value = U256::from(1_000_000u64);
        let funding = U256::from(10u64).pow(U256::from(18u64));

        let transfers = [
            (PqScheme::Falcon512, 3_000),
            (PqScheme::LeanSphincs, 17_000),
            (PqScheme::SlhDsaSha2128s, 175_000),
            (PqScheme::P521, 40_000),
            (PqScheme::MlDsa44, 3_000),
            (PqScheme::MlDsa65, 4_000),
            (PqScheme::MlDsa87, 7_000),
            (PqScheme::SlhDsaSha2128f, 81_000),
            (PqScheme::SlhDsaShake128s, 106_000),
            (PqScheme::SlhDsaShake128f, 317_000),
            (PqScheme::Faest128s, 2_273_000),
            (PqScheme::Faest128f, 599_000),
        ]
        .map(|(scheme, auth_exec)| {
            let signer = PqSigner::from_seed(scheme, [0x4b; 32]);
            let sender = signer.address();
            let mut tx = TxBase {
                chain_id: CHAIN_ID,
                sender: Some(sender),
                max_priority_fee_per_gas: PRIORITY_FEE,
                max_fee_per_gas: MAX_FEE,
                calls: vec![vec![Call { to: recipient, value, data: Bytes::new() }]],
                ..Default::default()
            };
            let auth_len = 20 + scheme.public_key_len() + scheme.signature_len();
            let unsigned =
                TxBaseSigned::new(tx.clone(), Bytes::from(vec![0; auth_len]), Bytes::new());
            let mut intrinsic = IntrinsicGas::compute(&unsigned, sender);
            assert_eq!(intrinsic.sender_auth, TxBaseGasSchedule::K1_AUTH_COST);
            intrinsic.sender_auth = auth_exec + 2_100 + 16 * auth_len as u64;
            tx.gas_limit = intrinsic.sender_floor().max(intrinsic.sender_intrinsic());

            let hash = tx.sender_signature_hash();
            let auth =
                [scheme.authenticator().as_slice(), signer.public_key(), &signer.sign(&hash)]
                    .concat();
            assert_eq!(auth.len(), auth_len);
            let signed = TxBaseSigned::new(tx, Bytes::from(auth), Bytes::new());
            assert_eq!(IntrinsicGas::compute(&signed, sender), intrinsic);
            (sender, Recovered::new_unchecked(BaseTxEnvelope::Base(signed), sender))
        });

        let mut db = revm::database::State::builder().with_database(InMemoryDB::default()).build();
        for (sender, _) in &transfers {
            db.insert_account(*sender, AccountInfo { balance: funding, ..Default::default() });
        }
        // An existing recipient, so the transfers pay no account creation.
        db.insert_account(recipient, AccountInfo { balance: U256::ONE, ..Default::default() });
        let evm = Context::base()
            .with_db(&mut db)
            .with_block(BlockEnv {
                number: U256::from(1u64),
                timestamp: U256::from(1_000u64),
                gas_limit: 30_000_000,
                basefee: BASE_FEE,
                ..Default::default()
            })
            .modify_cfg_chained(|cfg| {
                cfg.spec = BaseSpecId::new(BaseUpgrade::Zenith);
                cfg.chain_id = CHAIN_ID;
            })
            .build_with_inspector(NoOpInspector {});
        let receipt_builder = AlloyReceiptBuilder::default();
        let chain_upgrades = ChainUpgrades::mainnet();
        let mut executor = BaseBlockExecutor::new(
            evm,
            BaseBlockExecutionCtx::default(),
            &chain_upgrades,
            &receipt_builder,
        );
        for (_, tx) in &transfers {
            let gas = executor.execute_transaction(tx).expect("PQ transfer is included");
            assert_eq!(gas.tx_gas_used(), tx.as_base_tx().unwrap().tx().gas_limit);
        }
        drop(executor);

        let price = U256::from(MAX_FEE.min(u128::from(BASE_FEE) + PRIORITY_FEE));
        for (sender, tx) in &transfers {
            let gas_limit = U256::from(tx.as_base_tx().unwrap().tx().gas_limit);
            let balance = db.basic(*sender).unwrap().unwrap().balance;
            assert_eq!(balance, funding - value - gas_limit * price);
        }
        assert_eq!(
            db.basic(recipient).unwrap().unwrap().balance,
            U256::ONE + value * U256::from(transfers.len())
        );
    }

    // ---- Configurable accounts (docs/pq/SPEC.md, section 4) ----

    const CONFIG_CHAIN_ID: u64 = 8453;
    const CONFIG_BASE_FEE: u64 = 1_000_000_000;
    const CONFIG_MAX_FEE: u128 = 5_000_000_000;
    const CONFIG_PRIORITY_FEE: u128 = 1_000_000_000;
    const CONFIG_RECIPIENT: Address = address!("0x00000000000000000000000000000000000000e8");
    /// Code that always reverts: `PUSH1 0 PUSH1 0 REVERT`.
    const REVERTER: Address = address!("0x00000000000000000000000000000000000000e9");

    /// A configurable-account owner: a secp256k1 key or a post-quantum signer.
    enum Owner {
        K1(SigningKey),
        Pq(PqSigner),
    }

    impl Owner {
        fn address(&self) -> Address {
            match self {
                Self::K1(key) => {
                    let point = key.verifying_key().to_encoded_point(false);
                    Address::from_slice(&keccak256(&point.as_bytes()[1..])[12..])
                }
                Self::Pq(signer) => signer.address(),
            }
        }

        /// The owner's proof over `digest`, or a dummy of the same size.
        fn sign(&self, digest: Option<B256>) -> Vec<u8> {
            match (self, digest) {
                (Self::K1(key), Some(digest)) => {
                    let (signature, recid) =
                        key.sign_prehash_recoverable(digest.as_slice()).unwrap();
                    [signature.to_bytes().as_slice(), &[recid.to_byte() + 27]].concat()
                }
                (Self::K1(_), None) => vec![0; 65],
                (Self::Pq(signer), digest) => [
                    signer.scheme().authenticator().as_slice(),
                    signer.public_key(),
                    &digest.map_or_else(
                        || vec![0; signer.scheme().signature_len()],
                        |digest| signer.sign(&digest),
                    ),
                ]
                .concat(),
            }
        }
    }

    /// The configuration `[salt, version, threshold, owners]`, each owner of
    /// weight 1.
    fn account_config(owners: &[&Owner], threshold: u8, version: u64) -> TxBaseAccountConfig {
        let mut owners: Vec<TxBaseAccountOwner> = owners
            .iter()
            .map(|owner| TxBaseAccountOwner { owner: owner.address(), weight: 1 })
            .collect();
        owners.sort_by_key(|owner| owner.owner);
        TxBaseAccountConfig { salt: B256::repeat_byte(0x5a), version, threshold, owners }
    }

    fn config_auth(
        config: &TxBaseAccountConfig,
        signers: &[&Owner],
        digest: Option<B256>,
    ) -> Bytes {
        let mut signers = signers.to_vec();
        signers.sort_by_key(|owner| owner.address());
        let signatures: Vec<Vec<u8>> = signers.iter().map(|owner| owner.sign(digest)).collect();
        let signatures: Vec<&[u8]> = signatures.iter().map(Vec::as_slice).collect();
        Bytes::from(TxBaseConfigAuth::encode(config, &signatures))
    }

    /// A self-paid transaction from `account` at protocol nonce `nonce`,
    /// authorized by `signers` under `config`, with a gas limit of its sender
    /// floor plus `call_gas`.
    fn config_tx(
        account: Address,
        config: &TxBaseAccountConfig,
        signers: &[&Owner],
        nonce: u64,
        calls: Vec<Call>,
        call_gas: u64,
    ) -> Recovered<BaseTxEnvelope> {
        let mut tx = TxBase {
            chain_id: CONFIG_CHAIN_ID,
            sender: Some(account),
            nonce_sequence: nonce,
            max_priority_fee_per_gas: CONFIG_PRIORITY_FEE,
            max_fee_per_gas: CONFIG_MAX_FEE,
            calls: vec![calls],
            ..Default::default()
        };
        let unsigned =
            TxBaseSigned::new(tx.clone(), config_auth(config, signers, None), Bytes::new());
        let intrinsic = IntrinsicGas::compute(&unsigned, account);
        tx.gas_limit = intrinsic.sender_floor().max(intrinsic.sender_intrinsic()) + call_gas;
        let digest = config.owner_digest(tx.sender_signature_hash(), account);
        let signed =
            TxBaseSigned::new(tx, config_auth(config, signers, Some(digest)), Bytes::new());
        assert_eq!(
            IntrinsicGas::compute(&signed, account),
            intrinsic,
            "dummy signatures price the same"
        );
        Recovered::new_unchecked(BaseTxEnvelope::Base(signed), account)
    }

    fn transfer(value: u64) -> Vec<Call> {
        vec![Call { to: CONFIG_RECIPIENT, value: U256::from(value), data: Bytes::new() }]
    }

    /// A state with `accounts` funded, the recipient existing and the reverter
    /// deployed.
    fn config_db(accounts: &[Address]) -> revm::database::State<InMemoryDB> {
        let mut db = revm::database::State::builder().with_database(InMemoryDB::default()).build();
        for account in accounts {
            db.insert_account(
                *account,
                AccountInfo {
                    balance: U256::from(10u64).pow(U256::from(18u64)),
                    ..Default::default()
                },
            );
        }
        db.insert_account(
            CONFIG_RECIPIENT,
            AccountInfo { balance: U256::ONE, ..Default::default() },
        );
        let reverter = Bytecode::new_raw(bytes!("60006000fd"));
        db.insert_account(
            REVERTER,
            AccountInfo {
                code_hash: reverter.hash_slow(),
                code: Some(reverter),
                ..Default::default()
            },
        );
        db
    }

    fn build_upgrade_executor<'a>(
        db: &'a mut revm::database::State<InMemoryDB>,
        receipt_builder: &'a AlloyReceiptBuilder,
        chain_upgrades: &'a ChainUpgrades,
        upgrade: BaseUpgrade,
    ) -> BaseBlockExecutor<
        BaseEvm<&'a mut revm::database::State<InMemoryDB>, NoOpInspector, PrecompilesMap>,
        &'a AlloyReceiptBuilder,
        &'a ChainUpgrades,
    > {
        let evm = Context::base()
            .with_db(db)
            .with_block(BlockEnv {
                number: U256::from(1u64),
                timestamp: U256::from(1_000u64),
                gas_limit: 30_000_000,
                basefee: CONFIG_BASE_FEE,
                ..Default::default()
            })
            .modify_cfg_chained(|cfg| {
                cfg.spec = BaseSpecId::new(upgrade);
                cfg.chain_id = CONFIG_CHAIN_ID;
            })
            .build_with_inspector(NoOpInspector {});
        BaseBlockExecutor::new(
            evm,
            BaseBlockExecutionCtx::default(),
            chain_upgrades,
            receipt_builder,
        )
    }

    fn stored_config_hash(db: &mut revm::database::State<InMemoryDB>, account: Address) -> B256 {
        let slot = ConfigurableAccountsStorage::config_hash_slot(account);
        B256::from(db.storage(ConfigurableAccountsStorage::ADDRESS, slot).unwrap().to_be_bytes())
    }

    /// A block with a 2-of-2 (secp256k1 + Falcon-512) transfer and a 2-of-2
    /// (secp256k1 + leanSPHINCS) transfer executes: each moves its value, is
    /// charged its `gas_limit`, whose authentication term is the spec's 38,408
    /// and 151,752 gas plus the 20,000-gas creation of the configuration hash a
    /// version-0 configuration may store, and records that hash on first use.
    #[test]
    fn block_with_configurable_account_transfers_executes() {
        let value = 1_000_000u64;
        let accounts = [(PqScheme::Falcon512, 58_408), (PqScheme::LeanSphincs, 171_752)].map(
            |(scheme, auth_cost)| {
                let k1 = Owner::K1(SigningKey::from_slice(&[0x81; 32]).unwrap());
                let pq = Owner::Pq(PqSigner::from_seed(scheme, [0x82; 32]));
                let config = account_config(&[&k1, &pq], 2, 0);
                let account = config.account();
                let tx = config_tx(account, &config, &[&k1, &pq], 0, transfer(value), 0);
                let signed = tx.as_base_tx().unwrap();
                assert_eq!(IntrinsicGas::compute(signed, account).sender_auth, auth_cost);
                (account, config.hash(), tx)
            },
        );

        let mut db = config_db(&accounts.each_ref().map(|(account, _, _)| *account));
        let funding = db.basic(accounts[0].0).unwrap().unwrap().balance;
        let receipt_builder = AlloyReceiptBuilder::default();
        let chain_upgrades = ChainUpgrades::mainnet();
        let mut executor =
            build_upgrade_executor(&mut db, &receipt_builder, &chain_upgrades, BaseUpgrade::Zenith);
        for (_, _, tx) in &accounts {
            let gas = executor.execute_transaction(tx).expect("configurable transfer is included");
            assert_eq!(gas.tx_gas_used(), tx.as_base_tx().unwrap().tx().gas_limit);
        }
        drop(executor);

        let price =
            U256::from(CONFIG_MAX_FEE.min(u128::from(CONFIG_BASE_FEE) + CONFIG_PRIORITY_FEE));
        for (account, config_hash, tx) in &accounts {
            let gas_limit = U256::from(tx.as_base_tx().unwrap().tx().gas_limit);
            let balance = db.basic(*account).unwrap().unwrap().balance;
            assert_eq!(balance, funding - U256::from(value) - gas_limit * price);
            assert_eq!(stored_config_hash(&mut db, *account), *config_hash);
        }
        assert_eq!(
            db.basic(CONFIG_RECIPIENT).unwrap().unwrap().balance,
            U256::ONE + U256::from(value * 2)
        );
    }

    /// A 2-of-3 account whose owners use three different schemes (Falcon-512,
    /// SLH-DSA-SHA2-128s and P-521) authorizes a transfer signed by its Falcon-512
    /// and P-521 owners. Its authentication term is
    /// `2,100 + CONFIG_SLOAD_COST + 16 * len(auth blob) + AUTH_EXEC[falcon512]`
    /// plus `AUTH_EXEC[p521] + CONFIG_STORE_COST`.
    #[test]
    fn two_of_three_mixed_scheme_account_authorizes_a_transfer() {
        let falcon = Owner::Pq(PqSigner::from_seed(PqScheme::Falcon512, [0x8a; 32]));
        let slh_dsa = Owner::Pq(PqSigner::from_seed(PqScheme::SlhDsaSha2128s, [0x8b; 32]));
        let p521 = Owner::Pq(PqSigner::from_seed(PqScheme::P521, [0x8c; 32]));
        let config = account_config(&[&falcon, &slh_dsa, &p521], 2, 0);
        let account = config.account();
        let tx = config_tx(account, &config, &[&falcon, &p521], 0, transfer(1), 0);
        let signed = tx.as_base_tx().unwrap();
        assert_eq!(
            IntrinsicGas::compute(signed, account).sender_auth,
            2_100 + 2_100 + 16 * signed.sender_auth().len() as u64 + 3_000 + 40_000 + 20_000
        );

        let mut db = config_db(&[account]);
        let receipt_builder = AlloyReceiptBuilder::default();
        let chain_upgrades = ChainUpgrades::mainnet();
        let mut executor =
            build_upgrade_executor(&mut db, &receipt_builder, &chain_upgrades, BaseUpgrade::Zenith);
        executor.execute_transaction(&tx).expect("2-of-3 transfer is included");
        assert!(executor.receipts()[0].status());
        drop(executor);
        assert_eq!(stored_config_hash(&mut db, account), config.hash());
        assert_eq!(db.basic(CONFIG_RECIPIENT).unwrap().unwrap().balance, U256::from(2u64));
    }

    /// The first-use write persists when the transaction's calls revert.
    #[test]
    fn configurable_account_first_use_survives_reverting_calls() {
        let k1 = Owner::K1(SigningKey::from_slice(&[0x83; 32]).unwrap());
        let pq = Owner::Pq(PqSigner::from_seed(PqScheme::Falcon512, [0x84; 32]));
        let config = account_config(&[&k1, &pq], 2, 0);
        let account = config.account();
        let call = vec![Call { to: REVERTER, value: U256::ZERO, data: Bytes::new() }];
        let tx = config_tx(account, &config, &[&k1, &pq], 0, call, 50_000);

        let mut db = config_db(&[account]);
        let receipt_builder = AlloyReceiptBuilder::default();
        let chain_upgrades = ChainUpgrades::mainnet();
        let mut executor =
            build_upgrade_executor(&mut db, &receipt_builder, &chain_upgrades, BaseUpgrade::Zenith);
        executor.execute_transaction(&tx).expect("included although its call reverts");
        assert!(!executor.receipts()[0].status(), "the call reverted");
        drop(executor);
        assert_eq!(stored_config_hash(&mut db, account), config.hash());
    }

    /// A version-0 configuration whose derived address is not the named account
    /// does not authorize it.
    #[test]
    fn configurable_account_must_be_derived_from_its_version_0_config() {
        let k1 = Owner::K1(SigningKey::from_slice(&[0x85; 32]).unwrap());
        let pq = Owner::Pq(PqSigner::from_seed(PqScheme::Falcon512, [0x86; 32]));
        let config = account_config(&[&k1, &pq], 2, 0);
        let other = Address::repeat_byte(0x77);
        let tx = config_tx(other, &config, &[&k1, &pq], 0, transfer(1), 0);

        let mut db = config_db(&[other]);
        let receipt_builder = AlloyReceiptBuilder::default();
        let chain_upgrades = ChainUpgrades::mainnet();
        let mut executor =
            build_upgrade_executor(&mut db, &receipt_builder, &chain_upgrades, BaseUpgrade::Zenith);
        let err = executor.execute_transaction(&tx).unwrap_err();
        assert!(err.to_string().contains("does not derive the named account"), "got {err}");
    }

    /// After `updateConfig` to a new owner set, the old owners' configuration is
    /// stale and the new owners authorize under version 1. Another caller's
    /// `updateConfig` reverts.
    #[test]
    fn update_config_rotates_the_owners() {
        let k1 = Owner::K1(SigningKey::from_slice(&[0x87; 32]).unwrap());
        let pq = Owner::Pq(PqSigner::from_seed(PqScheme::Falcon512, [0x88; 32]));
        let new_owner = Owner::K1(SigningKey::from_slice(&[0x89; 32]).unwrap());
        let config = account_config(&[&k1, &pq], 2, 0);
        let account = config.account();
        let update = |current: &TxBaseAccountConfig| Call {
            to: ConfigurableAccountsStorage::ADDRESS,
            value: U256::ZERO,
            data: IConfigurableAccounts::updateConfigCall {
                currentConfig: current.encoded().into(),
                threshold: 1,
                owners: vec![IConfigurableAccounts::Owner {
                    owner: new_owner.address(),
                    weight: 1,
                }],
            }
            .abi_encode()
            .into(),
        };
        let stranger = SigningKey::from_slice(&[0x8a; 32]).unwrap();
        let stranger_address = Owner::K1(stranger.clone()).address();

        let mut db = config_db(&[account, stranger_address]);
        let receipt_builder = AlloyReceiptBuilder::default();
        let chain_upgrades = ChainUpgrades::mainnet();
        let mut executor =
            build_upgrade_executor(&mut db, &receipt_builder, &chain_upgrades, BaseUpgrade::Zenith);

        let rotate = config_tx(account, &config, &[&k1, &pq], 0, vec![update(&config)], 200_000);
        executor.execute_transaction(&rotate).expect("rotation is included");
        assert!(executor.receipts()[0].status(), "updateConfig succeeded");

        let tx = TxBase {
            chain_id: CONFIG_CHAIN_ID,
            max_priority_fee_per_gas: CONFIG_PRIORITY_FEE,
            max_fee_per_gas: CONFIG_MAX_FEE,
            gas_limit: 300_000,
            calls: vec![vec![update(&TxBaseAccountConfig { version: 1, ..config.clone() })]],
            ..Default::default()
        };
        let (signature, recid) =
            stranger.sign_prehash_recoverable(tx.sender_signature_hash().as_slice()).unwrap();
        let sender_auth = [signature.to_bytes().as_slice(), &[recid.to_byte() + 27]].concat();
        let signed = TxBaseSigned::new(tx, Bytes::from(sender_auth), Bytes::new());
        let foreign = Recovered::new_unchecked(BaseTxEnvelope::Base(signed), stranger_address);
        executor.execute_transaction(&foreign).expect("included, with a reverting call");
        assert!(!executor.receipts()[1].status(), "only the account can update its configuration");

        let stale = config_tx(account, &config, &[&k1, &pq], 1, transfer(1), 0);
        let err = executor.execute_transaction(&stale).unwrap_err();
        assert!(err.to_string().contains("stored configuration hash"), "got {err}");

        let rotated = TxBaseAccountConfig {
            version: 1,
            threshold: 1,
            owners: vec![TxBaseAccountOwner { owner: new_owner.address(), weight: 1 }],
            ..config
        };
        let fresh = config_tx(account, &rotated, &[&new_owner], 1, transfer(1), 0);
        executor.execute_transaction(&fresh).expect("the new owner authorizes under version 1");
        drop(executor);
        assert_eq!(stored_config_hash(&mut db, account), rotated.hash());
    }

    /// Runs `tx` (signed or with dummy signatures) from `account` on the
    /// simulation path against `db` under `Zenith`.
    fn simulate_in(
        db: &mut revm::database::State<InMemoryDB>,
        tx: &Recovered<BaseTxEnvelope>,
        account: Address,
    ) -> Result<bool, String> {
        let mut evm = Context::base()
            .with_db(db)
            .with_block(BlockEnv {
                number: U256::from(1u64),
                timestamp: U256::from(1_000u64),
                gas_limit: 30_000_000,
                basefee: CONFIG_BASE_FEE,
                ..Default::default()
            })
            .modify_cfg_chained(|cfg| {
                cfg.spec = BaseSpecId::new(BaseUpgrade::Zenith);
                cfg.chain_id = CONFIG_CHAIN_ID;
            })
            .build_with_inspector(NoOpInspector {});
        let mut sim: crate::BaseTransaction<revm::context::TxEnv> = tx.to_tx_env();
        sim.base.caller = account;
        sim.base_tx.as_mut().unwrap().mode = crate::TxBaseExecutionMode::Simulate;
        evm.ctx_mut().tx = sim;
        crate::TxBaseExecutor::simulate(&mut evm)
            .map(|result| result.is_success())
            .map_err(|err| err.to_string())
    }

    /// Simulation checks the configuration claim against state and applies a
    /// first use: a transaction under a configuration the account no longer
    /// has is rejected, and an account's first transaction that calls
    /// `updateConfig` succeeds as it does when included.
    #[test]
    fn simulation_follows_the_stored_configuration() {
        let k1 = Owner::K1(SigningKey::from_slice(&[0x8d; 32]).unwrap());
        let pq = Owner::Pq(PqSigner::from_seed(PqScheme::Falcon512, [0x8e; 32]));
        let config = account_config(&[&k1, &pq], 2, 0);
        let account = config.account();
        let unsigned = |calls, call_gas| {
            let signed = config_tx(account, &config, &[&k1, &pq], 0, calls, call_gas);
            let mut base = signed.as_base_tx().unwrap().clone();
            base = TxBaseSigned::new(
                base.tx().clone(),
                config_auth(&config, &[&k1, &pq], None),
                Bytes::new(),
            );
            Recovered::new_unchecked(BaseTxEnvelope::Base(base), account)
        };

        let mut rotated = config_db(&[account]);
        let stub = Bytecode::new_legacy(bytes!("ef"));
        rotated.insert_account_with_storage(
            ConfigurableAccountsStorage::ADDRESS,
            AccountInfo { code_hash: stub.hash_slow(), code: Some(stub), ..Default::default() },
            HashMap::from_iter([(
                ConfigurableAccountsStorage::config_hash_slot(account),
                U256::from_be_bytes(B256::repeat_byte(0xdd).0),
            )]),
        );
        let err = simulate_in(&mut rotated, &unsigned(transfer(1), 0), account).unwrap_err();
        assert!(err.contains("stored configuration hash"), "got {err}");

        let update = Call {
            to: ConfigurableAccountsStorage::ADDRESS,
            value: U256::ZERO,
            data: IConfigurableAccounts::updateConfigCall {
                currentConfig: config.encoded().into(),
                threshold: 1,
                owners: vec![IConfigurableAccounts::Owner { owner: k1.address(), weight: 1 }],
            }
            .abi_encode()
            .into(),
        };
        let mut fresh = config_db(&[account]);
        assert_eq!(simulate_in(&mut fresh, &unsigned(vec![update], 200_000), account), Ok(true));
    }

    /// Before `PqTransactionAuth` block execution rejects the
    /// configurable-account authenticator, and its precompile is not installed.
    #[test]
    fn configurable_accounts_are_rejected_before_activation() {
        let k1 = Owner::K1(SigningKey::from_slice(&[0x8b; 32]).unwrap());
        let pq = Owner::Pq(PqSigner::from_seed(PqScheme::Falcon512, [0x8c; 32]));
        let config = account_config(&[&k1, &pq], 2, 0);
        let account = config.account();
        let tx = config_tx(account, &config, &[&k1, &pq], 0, transfer(1), 0);

        let mut db = config_db(&[account]);
        let receipt_builder = AlloyReceiptBuilder::default();
        let chain_upgrades = ChainUpgrades::mainnet();
        let mut executor = build_upgrade_executor(
            &mut db,
            &receipt_builder,
            &chain_upgrades,
            BaseUpgrade::Everest,
        );
        let err = executor.execute_transaction(&tx).unwrap_err();
        assert!(err.to_string().contains("unsupported authenticator"), "got {err}");
        assert!(executor.evm().precompiles().get(&ConfigurableAccountsStorage::ADDRESS).is_none());
    }

    // ---- Registered public keys (docs/pq/SPEC.md, section 3) ----

    /// A k1 EOA transaction at protocol nonce `nonce` making `calls`, whose
    /// gas limit leaves exactly `call_gas` to the calls.
    fn k1_tx(
        key: &SigningKey,
        nonce: u64,
        calls: Vec<Call>,
        call_gas: u64,
    ) -> Recovered<BaseTxEnvelope> {
        let sender = Owner::K1(key.clone()).address();
        let mut tx = TxBase {
            chain_id: CONFIG_CHAIN_ID,
            nonce_sequence: nonce,
            max_priority_fee_per_gas: CONFIG_PRIORITY_FEE,
            max_fee_per_gas: CONFIG_MAX_FEE,
            calls: vec![calls],
            ..Default::default()
        };
        let unsigned = TxBaseSigned::new(tx.clone(), Bytes::from(vec![0; 65]), Bytes::new());
        let intrinsic = IntrinsicGas::compute(&unsigned, sender);
        tx.gas_limit = intrinsic.sender_intrinsic() + call_gas;
        assert!(tx.gas_limit >= intrinsic.sender_floor());
        let sender_auth = Owner::K1(key.clone()).sign(Some(tx.sender_signature_hash()));
        let signed = TxBaseSigned::new(tx, Bytes::from(sender_auth), Bytes::new());
        Recovered::new_unchecked(BaseTxEnvelope::Base(signed), sender)
    }

    /// `FALCON512_AUTHENTICATOR || signature(666)` over `hash`.
    fn key_omitted_auth(signer: &PqSigner, hash: B256) -> Bytes {
        let digest = base_common_consensus::TxBaseRegisteredKeyAuth::signing_hash(hash);
        Bytes::from([signer.scheme().authenticator().as_slice(), &signer.sign(&digest)].concat())
    }

    /// A key-omitted Falcon-512 transfer: from `signer`'s account as named
    /// sender, or, with `payer_key`, from that k1 key's account sponsored by
    /// `signer`'s account as named payer. Its gas limit is its sender floor.
    fn key_omitted_transfer(
        signer: &PqSigner,
        payer_key: Option<&SigningKey>,
    ) -> Recovered<BaseTxEnvelope> {
        let k1_sender = payer_key.map(|key| Owner::K1(key.clone()).address());
        let sender = k1_sender.unwrap_or_else(|| signer.address());
        let mut tx = TxBase {
            chain_id: CONFIG_CHAIN_ID,
            sender: Some(sender),
            payer: k1_sender.map(|_| signer.address()),
            max_priority_fee_per_gas: CONFIG_PRIORITY_FEE,
            max_fee_per_gas: CONFIG_MAX_FEE,
            calls: vec![transfer(1)],
            ..Default::default()
        };
        let dummy = Bytes::from([signer.scheme().authenticator().as_slice(), &[0; 666]].concat());
        let k1_dummy =
            Bytes::from([TxBaseConstants::K1_AUTHENTICATOR.as_slice(), &[0; 65]].concat());
        let (sender_auth, payer_auth) =
            if k1_sender.is_some() { (k1_dummy, dummy) } else { (dummy, Bytes::new()) };
        let intrinsic =
            IntrinsicGas::compute(&TxBaseSigned::new(tx.clone(), sender_auth, payer_auth), sender);
        tx.gas_limit = intrinsic.sender_floor().max(intrinsic.sender_intrinsic());
        let (sender_auth, payer_auth) = payer_key.map_or_else(
            || (key_omitted_auth(signer, tx.sender_signature_hash()), Bytes::new()),
            |key| {
                let k1 = Owner::K1(key.clone()).sign(Some(tx.sender_signature_hash()));
                (
                    Bytes::from([TxBaseConstants::K1_AUTHENTICATOR.as_slice(), &k1].concat()),
                    key_omitted_auth(signer, tx.payer_signature_hash(sender)),
                )
            },
        );
        let signed = TxBaseSigned::new(tx, sender_auth, payer_auth);
        assert_eq!(IntrinsicGas::compute(&signed, sender), intrinsic, "dummies price the same");
        Recovered::new_unchecked(BaseTxEnvelope::Base(signed), sender)
    }

    /// The spec's registry flow over two blocks. In the first, a key-omitted
    /// transfer is `KeyNotRegistered`, then a `register` call left 204,799 gas
    /// runs out of gas and stores nothing, and one left 204,800 stores the
    /// entry. In the second, key-omitted
    /// transfers as named sender and as named payer are included and charged
    /// their sender floor, whose authentication term is 18,776, the payer's
    /// 18,776 on top; calling the entry address fails.
    #[test]
    fn registered_key_authorizes_key_omitted_transfers_in_a_later_block() {
        let signer = PqSigner::from_seed(PqScheme::Falcon512, [0x8f; 32]);
        let account = signer.address();
        let registrar = SigningKey::from_slice(&[0x90; 32]).unwrap();
        let sponsored = SigningKey::from_slice(&[0x91; 32]).unwrap();
        let addresses = [registrar.clone(), sponsored.clone()].map(|key| Owner::K1(key).address());
        let mut db = config_db(&[account, addresses[0], addresses[1]]);
        let receipt_builder = AlloyReceiptBuilder::default();
        let chain_upgrades = ChainUpgrades::mainnet();

        let register = Call {
            to: PqKeyRegistry::ADDRESS,
            value: U256::ZERO,
            data: IPqKeyRegistry::registerCall {
                authenticator: PqScheme::Falcon512.authenticator(),
                publicKey: Bytes::copy_from_slice(signer.public_key()),
            }
            .abi_encode()
            .into(),
        };
        let mut executor =
            build_upgrade_executor(&mut db, &receipt_builder, &chain_upgrades, BaseUpgrade::Zenith);
        let early = key_omitted_transfer(&signer, None);
        let err = executor.execute_transaction(&early).unwrap_err();
        assert!(err.to_string().contains("no public key is registered"), "got {err}");
        let underfunded = k1_tx(&registrar, 0, vec![register.clone()], 204_799);
        executor.execute_transaction(&underfunded).expect("included, out of gas");
        assert!(!executor.receipts()[0].status(), "register needs 204,800 gas");
        let err = executor.execute_transaction(&early).unwrap_err();
        assert!(
            err.to_string().contains("no public key is registered"),
            "the failed registration left no entry, got {err}"
        );
        let registration = k1_tx(&registrar, 1, vec![register], 204_800);
        executor.execute_transaction(&registration).expect("registration is included");
        assert!(executor.receipts()[1].status(), "register succeeded");
        drop(executor);
        let entry = db.basic(PqKeyRegistry::entry_address(account)).unwrap().unwrap();
        assert_eq!(entry.nonce, 1);

        let mut executor =
            build_upgrade_executor(&mut db, &receipt_builder, &chain_upgrades, BaseUpgrade::Zenith);
        let as_sender = key_omitted_transfer(&signer, None);
        let as_payer = key_omitted_transfer(&signer, Some(&sponsored));
        for (tx, payer_auth_cost) in [(&as_sender, 0), (&as_payer, 18_776)] {
            let base = tx.as_base_tx().unwrap();
            let intrinsic = IntrinsicGas::compute(base, base.tx().sender.unwrap());
            assert_eq!(intrinsic.payer_auth_cost, payer_auth_cost);
            if payer_auth_cost == 0 {
                assert_eq!(intrinsic.sender_auth, 18_776);
            }
            let gas = executor.execute_transaction(tx).expect("key-omitted transfer is included");
            assert_eq!(gas.tx_gas_used(), base.tx().gas_limit + payer_auth_cost);
        }
        assert!(executor.receipts().iter().all(|receipt| receipt.status()));
        let call_entry = k1_tx(
            &registrar,
            2,
            vec![Call {
                to: PqKeyRegistry::entry_address(account),
                value: U256::ZERO,
                data: Bytes::new(),
            }],
            50_000,
        );
        executor.execute_transaction(&call_entry).expect("included, with a failing call");
        assert!(!executor.receipts()[2].status(), "an entry's code is INVALID");
    }

    /// Simulation reads the registry as execution does: a key-omitted
    /// transaction is `KeyNotRegistered` without an entry and simulates once
    /// the entry exists.
    #[test]
    fn simulation_requires_the_registered_key() {
        let signer = PqSigner::from_seed(PqScheme::Falcon512, [0x92; 32]);
        let account = signer.address();
        let tx = key_omitted_transfer(&signer, None);

        let mut unregistered = config_db(&[account]);
        let err = simulate_in(&mut unregistered, &tx, account).unwrap_err();
        assert!(err.contains("no public key is registered"), "got {err}");

        let mut registered = config_db(&[account]);
        let entry = Bytecode::new_raw(
            PqKeyRegistry::entry_code(PqScheme::Falcon512, signer.public_key()).into(),
        );
        registered.insert_account(
            PqKeyRegistry::entry_address(account),
            AccountInfo {
                nonce: 1,
                code_hash: entry.hash_slow(),
                code: Some(entry),
                ..Default::default()
            },
        );
        assert_eq!(simulate_in(&mut registered, &tx, account), Ok(true));
    }

    // ---- Gas-limit billing (BaseFeature::GasLimitBilling) ----

    /// The gas-limit billing block fixture: a `GAS_LIMIT_BILLING_BLOCK_GAS` block filled with
    /// `GAS_LIMIT_BILLING_TX_GAS` transactions that each use only a plain transfer's 21k gas.
    const GAS_LIMIT_BILLING_TX_GAS: u64 = 100_000;
    const GAS_LIMIT_BILLING_BLOCK_GAS: u64 = 250_000;
    const GAS_LIMIT_BILLING_RECIPIENT: Address = Address::repeat_byte(0xaa);
    /// Metered gas of a plain value transfer.
    const TRANSFER_GAS: u64 = 21_000;

    /// A deposit from the pre-funded zero address with the fixture's gas limit.
    fn gas_limit_billing_deposit() -> Recovered<BaseTxEnvelope> {
        let tx = TxDeposit {
            source_hash: B256::repeat_byte(0xd0),
            from: Address::ZERO,
            to: TxKind::Call(GAS_LIMIT_BILLING_RECIPIENT),
            gas_limit: GAS_LIMIT_BILLING_TX_GAS,
            ..Default::default()
        };
        Recovered::new_unchecked(
            BaseTxEnvelope::Deposit(Sealed::new_unchecked(tx, B256::repeat_byte(0xd1))),
            Address::ZERO,
        )
    }

    /// A zero-priced legacy transfer from the pre-funded zero address with `nonce` and the
    /// fixture's gas limit.
    fn gas_limit_billing_transfer(nonce: u64) -> Recovered<BaseTxEnvelope> {
        let tx = TxLegacy {
            nonce,
            gas_limit: GAS_LIMIT_BILLING_TX_GAS,
            to: TxKind::Call(GAS_LIMIT_BILLING_RECIPIENT),
            ..Default::default()
        };
        Recovered::new_unchecked(
            BaseTxEnvelope::Legacy(tx.into_signed(Signature::new(
                Default::default(),
                Default::default(),
                Default::default(),
            ))),
            Address::ZERO,
        )
    }

    /// What the block executor recorded after filling a block under gas-limit billing or not.
    #[derive(Debug, PartialEq, Eq)]
    struct BlockGasAccounting {
        /// `GasOutput::tx_gas_used` of each accepted transaction, as handed to payload builders.
        charged: Vec<u64>,
        /// Each receipt's `cumulative_gas_used`.
        cumulative: Vec<u64>,
        /// The executor's running total, which becomes the header `gas_used`.
        header_gas_used: u64,
        /// Whether the last transfer was admitted.
        last_transfer_fits: bool,
    }

    /// Executes a deposit followed by three transfers, every one declaring
    /// `GAS_LIMIT_BILLING_TX_GAS`, into a `GAS_LIMIT_BILLING_BLOCK_GAS` block at `upgrade`.
    fn fill_block_under(upgrade: BaseUpgrade) -> BlockGasAccounting {
        const JOVIAN_TIMESTAMP: u64 = 1746806402;

        let mut db = prepare_jovian_db(0);
        let base_chain_upgrades = ChainUpgrades::new(
            BaseUpgrade::mainnet()
                .into_iter()
                .chain(vec![(BaseUpgrade::Jovian, ForkCondition::Timestamp(JOVIAN_TIMESTAMP))]),
        );
        let receipt_builder = AlloyReceiptBuilder::default();
        let mut executor = build_executor(
            &mut db,
            &receipt_builder,
            &base_chain_upgrades,
            GAS_LIMIT_BILLING_BLOCK_GAS,
            JOVIAN_TIMESTAMP,
        );
        executor.evm.ctx_mut().cfg.spec = BaseSpecId::new(upgrade);

        let mut charged = Vec::new();
        let mut last_transfer_fits = true;
        // The deposit bumps the sender's nonce (Regolith deposit nonces), so transfers start at 1.
        let txs = core::iter::once(gas_limit_billing_deposit())
            .chain((1..=3).map(gas_limit_billing_transfer));
        for (index, tx) in txs.enumerate() {
            match executor.execute_transaction(&tx) {
                Ok(gas_output) => charged.push(gas_output.tx_gas_used()),
                Err(BlockExecutionError::Validation(
                    BlockValidationError::TransactionGasLimitMoreThanAvailableBlockGas {
                        transaction_gas_limit,
                        block_available_gas,
                    },
                )) => {
                    assert_eq!(index, 3, "only the last transfer may be refused");
                    assert_eq!(transaction_gas_limit, GAS_LIMIT_BILLING_TX_GAS);
                    assert_eq!(
                        block_available_gas,
                        GAS_LIMIT_BILLING_BLOCK_GAS - executor.gas_used
                    );
                    last_transfer_fits = false;
                }
                Err(err) => panic!("unexpected execution error: {err:?}"),
            }
        }
        BlockGasAccounting {
            charged,
            cumulative: executor
                .receipts
                .iter()
                .map(|receipt| receipt.cumulative_gas_used())
                .collect(),
            header_gas_used: executor.gas_used,
            last_transfer_fits,
        }
    }

    /// Before the feature a block is charged what its transactions consume: a deposit and three
    /// 100k-limit transfers using 21k each fit a 250k block with room to spare.
    #[test]
    fn pre_gas_limit_billing_block_gas_accounts_metered_usage() {
        assert_eq!(
            fill_block_under(BaseUpgrade::Jovian),
            BlockGasAccounting {
                charged: vec![TRANSFER_GAS; 4],
                cumulative: vec![
                    TRANSFER_GAS,
                    2 * TRANSFER_GAS,
                    3 * TRANSFER_GAS,
                    4 * TRANSFER_GAS
                ],
                header_gas_used: 4 * TRANSFER_GAS,
                last_transfer_fits: true,
            }
        );
    }

    /// With the feature on, a non-deposit transaction is charged its full declared `gas_limit`
    /// against the block while the deposit keeps its metered gas: the `GasOutput` handed to the
    /// payload builder, each receipt's `cumulative_gas_used` and the executor's `gas_used` (the
    /// header's) all carry the reserved gas, so the block is full after two transfers and the
    /// third is refused before it executes. A block's fullness follows from gas limits alone.
    #[test]
    fn gas_limit_billing_block_gas_accounts_reserved_gas() {
        const AFTER_DEPOSIT: u64 = TRANSFER_GAS;
        const AFTER_FIRST_TRANSFER: u64 = AFTER_DEPOSIT + GAS_LIMIT_BILLING_TX_GAS;
        const AFTER_SECOND_TRANSFER: u64 = AFTER_FIRST_TRANSFER + GAS_LIMIT_BILLING_TX_GAS;
        // The third transfer fits by metered gas but not by its declared limit.
        const {
            assert!(AFTER_SECOND_TRANSFER + GAS_LIMIT_BILLING_TX_GAS > GAS_LIMIT_BILLING_BLOCK_GAS);
            assert!(AFTER_SECOND_TRANSFER + TRANSFER_GAS <= GAS_LIMIT_BILLING_BLOCK_GAS);
        }

        assert_eq!(
            fill_block_under(BaseUpgrade::Everest),
            BlockGasAccounting {
                charged: vec![TRANSFER_GAS, GAS_LIMIT_BILLING_TX_GAS, GAS_LIMIT_BILLING_TX_GAS],
                cumulative: vec![AFTER_DEPOSIT, AFTER_FIRST_TRANSFER, AFTER_SECOND_TRANSFER],
                header_gas_used: AFTER_SECOND_TRANSFER,
                last_transfer_fits: false,
            }
        );
    }

    /// Seed-ownership recovery against the real proof of [`RecoveryFixture`].
    mod recovery {
        use alloy_consensus::{TxEip1559, TxEip2930, TxEip7702};
        use alloy_eips::eip7702::Authorization;
        use base_common_consensus::TxBaseRecoveryAuth;
        use base_common_pq_recovery::test_utils::RecoveryFixture;

        use super::*;

        fn account_key() -> SigningKey {
            SigningKey::from_slice(RecoveryFixture::ACCOUNT_KEY.as_slice()).unwrap()
        }

        fn new_owners() -> (Owner, Owner) {
            (
                Owner::K1(
                    SigningKey::from_slice(&[RecoveryFixture::K1_OWNER_KEY_BYTE; 32]).unwrap(),
                ),
                Owner::Pq(PqSigner::from_seed(
                    PqScheme::Falcon512,
                    [RecoveryFixture::FALCON_OWNER_SEED_BYTE; 32],
                )),
            )
        }

        /// The fixture's 2-of-2 secp256k1 + Falcon-512 configuration.
        fn new_config() -> TxBaseAccountConfig {
            let (k1, falcon) = new_owners();
            TxBaseAccountConfig {
                salt: RecoveryFixture::SALT,
                ..account_config(&[&k1, &falcon], 2, 0)
            }
        }

        /// A recovery of the fixture account with body `tx` and the fixture
        /// proof, which authorizes only [`RecoveryFixture::tx`].
        fn recovery_tx_with(tx: TxBase, proof: &[u8]) -> Recovered<BaseTxEnvelope> {
            let auth = Bytes::from(TxBaseRecoveryAuth::encode(
                RecoveryFixture::HASH_ID,
                &new_config(),
                proof,
            ));
            let signed = TxBaseSigned::new(tx, auth, Bytes::new());
            Recovered::new_unchecked(BaseTxEnvelope::Base(signed), RecoveryFixture::ACCOUNT)
        }

        /// The recovery the fixture proof authorizes: it sends
        /// [`RecoveryFixture::TRANSFER_VALUE`] to [`CONFIG_RECIPIENT`].
        fn recovery_tx() -> Recovered<BaseTxEnvelope> {
            assert_eq!(
                (RecoveryFixture::RECIPIENT, RecoveryFixture::CHAIN_ID),
                (CONFIG_RECIPIENT, CONFIG_CHAIN_ID)
            );
            recovery_tx_with(RecoveryFixture::tx(), RecoveryFixture::PROOF)
        }

        /// A state with `accounts` funded in which the fixture account is
        /// recovered, as a recovery leaves it: the precompile's code stub and
        /// the stored hash.
        fn recovered_db(accounts: &[Address]) -> revm::database::State<InMemoryDB> {
            let mut db = config_db(accounts);
            let stub = Bytecode::new_legacy(bytes!("ef"));
            db.insert_account_with_storage(
                ConfigurableAccountsStorage::ADDRESS,
                AccountInfo { code_hash: stub.hash_slow(), code: Some(stub), ..Default::default() },
                HashMap::from_iter([(
                    ConfigurableAccountsStorage::config_hash_slot(RecoveryFixture::ACCOUNT),
                    U256::from_be_bytes(RecoveryFixture::CONFIG_HASH.0),
                )]),
            );
            db
        }

        fn execute(
            db: &mut revm::database::State<InMemoryDB>,
            txs: &[Recovered<BaseTxEnvelope>],
        ) -> Vec<Result<bool, String>> {
            let receipt_builder = AlloyReceiptBuilder::default();
            let chain_upgrades = ChainUpgrades::mainnet();
            let mut executor =
                build_upgrade_executor(db, &receipt_builder, &chain_upgrades, BaseUpgrade::Zenith);
            txs.iter()
                .map(|tx| match executor.execute_transaction(tx) {
                    Ok(_) => Ok(executor.receipts().last().unwrap().status()),
                    Err(err) => Err(err.to_string()),
                })
                .collect()
        }

        /// The recovery's authentication gas is `RECOVERY_VERIFY_GAS + 2,100 +
        /// 20,000 + 16 * len(auth blob)`, and its whole intrinsic gas fits the
        /// per-transaction cap.
        #[test]
        fn recovery_gas_follows_the_spec_formula() {
            let tx = recovery_tx();
            let signed = tx.as_base_tx().unwrap();
            let len = signed.sender_auth().len() as u64;
            let intrinsic = IntrinsicGas::compute(signed, RecoveryFixture::ACCOUNT);
            assert_eq!(intrinsic.sender_auth, 1_800_000 + 2_100 + 20_000 + 16 * len);
            assert!(intrinsic.sender_intrinsic() < 1 << 24, "{}", intrinsic.sender_intrinsic());
        }

        /// A block with a recovery followed by a transfer authorized by the new
        /// owners executes: the recovery stores `config_hash(new_config)`, and
        /// the 2-of-2 owners then authorize the account, whose address their
        /// configuration does not derive. A second recovery (a replay of the
        /// public proof) is invalid.
        #[test]
        fn block_with_recovery_then_new_owner_transfer_executes() {
            let account = RecoveryFixture::ACCOUNT;
            let config = new_config();
            assert_eq!(config.hash(), RecoveryFixture::CONFIG_HASH);
            let (k1, falcon) = new_owners();
            let transfer_tx = config_tx(account, &config, &[&k1, &falcon], 1, transfer(7), 0);
            let replay = recovery_tx_with(
                TxBase { nonce_sequence: 2, ..RecoveryFixture::tx() },
                RecoveryFixture::PROOF,
            );

            let mut db = config_db(&[account]);
            let results = execute(&mut db, &[recovery_tx(), transfer_tx, replay]);
            assert_eq!(results[0], Ok(true), "recovery");
            assert_eq!(results[1], Ok(true), "new owners' transfer");
            assert!(
                results[2].as_ref().unwrap_err().contains("already has a configuration"),
                "{results:?}"
            );
            assert_eq!(stored_config_hash(&mut db, account), RecoveryFixture::CONFIG_HASH);
            assert_eq!(db.basic(CONFIG_RECIPIENT).unwrap().unwrap().balance, U256::from(1 + 5 + 7));
        }

        /// The recovery's write persists when its calls revert.
        #[test]
        fn recovery_survives_reverting_calls() {
            let mut db = config_db(&[RecoveryFixture::ACCOUNT]);
            let reverter = Bytecode::new_raw(bytes!("60006000fd"));
            db.insert_account(
                CONFIG_RECIPIENT,
                AccountInfo {
                    code_hash: reverter.hash_slow(),
                    code: Some(reverter),
                    ..Default::default()
                },
            );
            assert_eq!(execute(&mut db, &[recovery_tx()]), [Ok(false)]);
            assert_eq!(
                stored_config_hash(&mut db, RecoveryFixture::ACCOUNT),
                RecoveryFixture::CONFIG_HASH
            );
        }

        /// The proof authorizes its own body only: the same proof with other
        /// calls is invalid, and nothing is stored.
        #[test]
        fn a_recovery_proof_does_not_authorize_other_calls() {
            let mut tx = RecoveryFixture::tx();
            tx.calls = vec![transfer(1_000)];
            let mut db = config_db(&[RecoveryFixture::ACCOUNT]);
            let results = execute(&mut db, &[recovery_tx_with(tx, RecoveryFixture::PROOF)]);
            assert!(
                results[0].as_ref().unwrap_err().contains("recovery proof does not verify"),
                "{results:?}"
            );
            assert_eq!(stored_config_hash(&mut db, RecoveryFixture::ACCOUNT), B256::ZERO);
        }

        /// An account with code, here an EIP-7702 delegation, cannot be
        /// recovered: a delegate that trusts the old key would keep acting for
        /// it.
        #[test]
        fn a_recovery_of_an_account_with_code_is_rejected() {
            let mut db = config_db(&[]);
            let delegation = Bytecode::new_eip7702(REVERTER);
            db.insert_account(
                RecoveryFixture::ACCOUNT,
                AccountInfo {
                    balance: U256::from(10u64).pow(U256::from(18u64)),
                    code_hash: delegation.hash_slow(),
                    code: Some(delegation),
                    ..Default::default()
                },
            );
            let results = execute(&mut db, &[recovery_tx()]);
            assert!(results[0].as_ref().unwrap_err().contains("must have no code"), "{results:?}");
            assert_eq!(stored_config_hash(&mut db, RecoveryFixture::ACCOUNT), B256::ZERO);
        }

        /// A payer that cannot afford the transaction is rejected before the
        /// proof is verified, so an unfunded recovery buys no verification.
        #[test]
        fn an_unaffordable_recovery_is_rejected_before_its_proof() {
            let mut corrupted = RecoveryFixture::PROOF.to_vec();
            corrupted[1000] ^= 1;
            let mut db = config_db(&[]);
            let results = execute(&mut db, &[recovery_tx_with(RecoveryFixture::tx(), &corrupted)]);
            let err = results[0].as_ref().unwrap_err();
            assert!(err.contains("lack of funds"), "{err}");
        }

        /// A deposit from a recovered account's address (authorized by the
        /// retired key on L1) fails: its mint is credited and nothing else
        /// runs. Before recovery the same deposit executes.
        #[test]
        fn a_deposit_from_a_recovered_account_only_mints() {
            let account = RecoveryFixture::ACCOUNT;
            let deposit = || {
                let tx = TxDeposit {
                    source_hash: B256::repeat_byte(0xd0),
                    from: account,
                    to: TxKind::Call(CONFIG_RECIPIENT),
                    mint: 1_000,
                    value: U256::from(3),
                    gas_limit: 100_000,
                    ..Default::default()
                };
                Recovered::new_unchecked(
                    BaseTxEnvelope::Deposit(Sealed::new_unchecked(tx, B256::repeat_byte(0xd1))),
                    account,
                )
            };
            let funded = U256::from(10u64).pow(U256::from(18u64));

            let mut db = config_db(&[account]);
            assert_eq!(execute(&mut db, &[deposit()]), [Ok(true)], "before recovery");
            assert_eq!(db.basic(CONFIG_RECIPIENT).unwrap().unwrap().balance, U256::from(1 + 3));

            let mut db = recovered_db(&[account]);
            assert_eq!(execute(&mut db, &[deposit()]), [Ok(false)], "after recovery");
            assert_eq!(db.basic(CONFIG_RECIPIENT).unwrap().unwrap().balance, U256::ONE);
            assert_eq!(db.basic(account).unwrap().unwrap().balance, funded + U256::from(1_000));
        }

        /// One transaction of each type whose sender (or payer, or EIP-7702
        /// authority) is authorized by the fixture account's secp256k1 key.
        fn secp256k1_signed_txs() -> Vec<(&'static str, Recovered<BaseTxEnvelope>)> {
            let key = account_key();
            let account = RecoveryFixture::ACCOUNT;
            let sign = |hash: B256| {
                let (signature, recid) = key.sign_prehash_recoverable(hash.as_slice()).unwrap();
                Signature::from_signature_and_parity(signature, recid.is_y_odd())
            };
            let raw = |hash: B256| {
                let signature = sign(hash);
                Bytes::from(signature.as_bytes().to_vec())
            };
            let to = TxKind::Call(CONFIG_RECIPIENT);
            let gas_price = CONFIG_MAX_FEE;
            let legacy = TxLegacy {
                chain_id: Some(CONFIG_CHAIN_ID),
                gas_price,
                gas_limit: 50_000,
                to,
                value: U256::from(1),
                ..Default::default()
            };
            let eip2930 = TxEip2930 {
                chain_id: CONFIG_CHAIN_ID,
                gas_price,
                gas_limit: 50_000,
                to,
                value: U256::from(1),
                ..Default::default()
            };
            let eip1559 = TxEip1559 {
                chain_id: CONFIG_CHAIN_ID,
                max_fee_per_gas: CONFIG_MAX_FEE,
                max_priority_fee_per_gas: CONFIG_PRIORITY_FEE,
                gas_limit: 50_000,
                to,
                value: U256::from(1),
                ..Default::default()
            };
            let mut txs = vec![
                (
                    "legacy",
                    Recovered::new_unchecked(
                        BaseTxEnvelope::Legacy(
                            legacy.clone().into_signed(sign(legacy.signature_hash())),
                        ),
                        account,
                    ),
                ),
                (
                    "eip-2930",
                    Recovered::new_unchecked(
                        BaseTxEnvelope::Eip2930(
                            eip2930.clone().into_signed(sign(eip2930.signature_hash())),
                        ),
                        account,
                    ),
                ),
                (
                    "eip-1559",
                    Recovered::new_unchecked(
                        BaseTxEnvelope::Eip1559(
                            eip1559.clone().into_signed(sign(eip1559.signature_hash())),
                        ),
                        account,
                    ),
                ),
            ];

            // An EIP-7702 transaction from another sender carrying an
            // authorization signed by the account.
            let relayer = SigningKey::from_slice(&[0x9a; 32]).unwrap();
            let relayer_address = Owner::K1(relayer.clone()).address();
            let authorization = Authorization {
                chain_id: U256::from(CONFIG_CHAIN_ID),
                address: REVERTER,
                nonce: 0,
            };
            let auth_signature = sign(authorization.signature_hash());
            let eip7702 = TxEip7702 {
                chain_id: CONFIG_CHAIN_ID,
                max_fee_per_gas: CONFIG_MAX_FEE,
                max_priority_fee_per_gas: CONFIG_PRIORITY_FEE,
                gas_limit: 100_000,
                to: CONFIG_RECIPIENT,
                authorization_list: vec![authorization.into_signed(auth_signature)],
                ..Default::default()
            };
            let (signature, recid) =
                relayer.sign_prehash_recoverable(eip7702.signature_hash().as_slice()).unwrap();
            let relayer_signature =
                Signature::from_signature_and_parity(signature, recid.is_y_odd());
            txs.push((
                "eip-7702 authority",
                Recovered::new_unchecked(
                    BaseTxEnvelope::Eip7702(eip7702.into_signed(relayer_signature)),
                    relayer_address,
                ),
            ));

            let base = |sender: Option<Address>, payer: Option<Address>| TxBase {
                chain_id: CONFIG_CHAIN_ID,
                sender,
                payer,
                max_priority_fee_per_gas: CONFIG_PRIORITY_FEE,
                max_fee_per_gas: CONFIG_MAX_FEE,
                gas_limit: 100_000,
                calls: vec![transfer(1)],
                ..Default::default()
            };
            let k1_auth = |hash: B256| {
                Bytes::from([TxBaseConstants::K1_AUTHENTICATOR.as_slice(), &raw(hash)].concat())
            };
            let bare = base(None, None);
            let bare_auth = raw(bare.sender_signature_hash());
            txs.push((
                "base bare sender",
                Recovered::new_unchecked(
                    BaseTxEnvelope::Base(TxBaseSigned::new(bare, bare_auth, Bytes::new())),
                    account,
                ),
            ));
            let named = base(Some(account), None);
            let named_auth = k1_auth(named.sender_signature_hash());
            txs.push((
                "base named sender",
                Recovered::new_unchecked(
                    BaseTxEnvelope::Base(TxBaseSigned::new(named, named_auth, Bytes::new())),
                    account,
                ),
            ));

            let sponsored = |payer: Address, payer_auth: &dyn Fn(B256) -> Bytes| {
                let tx = base(None, Some(payer));
                let (signature, recid) = relayer
                    .sign_prehash_recoverable(tx.sender_signature_hash().as_slice())
                    .unwrap();
                let sender_auth = Bytes::from(
                    [signature.to_bytes().as_slice(), &[recid.to_byte() + 27]].concat(),
                );
                let payer_auth = payer_auth(tx.payer_signature_hash(relayer_address));
                Recovered::new_unchecked(
                    BaseTxEnvelope::Base(TxBaseSigned::new(tx, sender_auth, payer_auth)),
                    relayer_address,
                )
            };
            txs.push(("base named payer", sponsored(account, &k1_auth)));
            txs.push(("base open payer", sponsored(TxBaseConstants::OPEN_PAYER, &raw)));
            txs
        }

        /// Before recovery each secp256k1-signed transaction is valid; once the
        /// account has a stored configuration hash, each is invalid.
        #[test]
        fn a_recovered_accounts_secp256k1_key_authorizes_nothing() {
            let relayer = Owner::K1(SigningKey::from_slice(&[0x9a; 32]).unwrap()).address();
            for (case, tx) in secp256k1_signed_txs() {
                let mut db = config_db(&[RecoveryFixture::ACCOUNT, relayer]);
                assert!(
                    execute(&mut db, core::slice::from_ref(&tx))[0].is_ok(),
                    "{case} before recovery"
                );

                let mut db = recovered_db(&[RecoveryFixture::ACCOUNT, relayer]);
                let result = execute(&mut db, core::slice::from_ref(&tx))[0].clone();
                let err = result.expect_err(case);
                assert!(err.contains("secp256k1 key is retired"), "{case}: {err}");
            }
        }
    }
}
