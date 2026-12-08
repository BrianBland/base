use std::{
    any::Any,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use alloy_consensus::{BlockHeader, Transaction, constants::KECCAK_EMPTY};
use alloy_eips::eip2718::Encodable2718;
use alloy_primitives::{Address, B256, LogData, U256, map::AddressSet};
use base_common_chains::{BaseFeature, Upgrades};
use base_common_consensus::{
    AccountChange, BaseTimeUpdateTx, TxBaseConstants, TxBaseRecoveryAuth, TxBaseSigned,
    TxBaseStructuralError, TxBaseStructure, TxBaseTimestampError,
};
use base_common_evm::{BaseSpecId, L1BlockInfo};
use base_common_genesis::DaFootprintGasScalarUpdate;
use base_common_precompiles::{
    ConfigurableAccountsStorage, NonceManagerStorage, Secp256k1Tripwire,
};
use base_execution_base_tx::{
    AccountConfigClaim, DelegationError, FeeCheck, IntrinsicGas, NonceError, NonceMode,
    NonceValidator, RegisteredKeys, ResolvedPayer, ResolvedSender, TransactionAuthorizer,
    TxAuthError, TxAuthFeatures,
};
use base_precompile_storage::{
    BasePrecompileError, PrecompileStorageProvider, StorageCtx, validate_loaded_code_presence,
};
use parking_lot::RwLock;
use reth_chainspec::{ChainSpecProvider, EthChainSpec};
use reth_evm::ConfigureEvm;
use reth_primitives_traits::{
    Block, BlockBody, BlockTy, GotExpected, SealedBlock, constants::MAX_TX_GAS_LIMIT_OSAKA,
    transaction::error::InvalidTransactionError,
};
use reth_storage_api::{
    AccountInfoReader, AccountReader, BlockReaderIdExt, StateProvider, StateProviderFactory,
};
use reth_transaction_pool::{
    EthPoolTransaction, EthTransactionValidator, TransactionOrigin, TransactionValidationOutcome,
    TransactionValidator,
    error::{InvalidPoolTransactionError, PoolTransactionError},
    validate::ValidTransaction,
};
use revm::{
    context::journaled_state::JournalCheckpoint,
    state::{AccountInfo, Bytecode},
};

use crate::{
    BasePooledTx, InvalidationKey, LimitClass, UnixMillis, ValidatorMetrics, WatchManifest,
    WatchSet,
};

/// Base-specific transaction pool validation errors.
#[derive(Debug, thiserror::Error)]
pub enum BaseTxPoolError {
    /// The transaction's DA footprint exceeds the block gas limit.
    #[error(
        "transaction DA footprint ({transaction_da_footprint}) exceeds block gas limit ({block_gas_limit})"
    )]
    DaFootprintExceedsBlockGasLimit {
        /// The computed DA footprint of the transaction (`estimated_da_size` * `da_footprint_gas_scalar`).
        transaction_da_footprint: u64,
        /// The current block gas limit.
        block_gas_limit: u64,
    },
    /// The transaction failed Base-transaction-specific stateful validation.
    #[error("Base transaction validation failed: {reason}")]
    TxBaseValidation {
        /// Static validation label for the failure.
        reason: &'static str,
    },
    /// The transaction carries validity predicates but is an EIP-7702
    /// transaction or comes from an EIP-7702 delegated sender.
    #[error("validity predicates are not allowed on EIP-7702 transactions or delegated senders")]
    DelegatedValidityTransaction,
    /// The configuration-hash registry is full and the transaction claims a slot it does not
    /// track. Temporary: the registry is reset at the next canonical state update.
    #[error("configuration-hash tracking is at capacity; retry after the next block")]
    ConfigTrackingFull,
}

/// Resolved Base transaction sender, payer and state data required to build the pool outcome.
#[derive(Debug, Clone)]
struct TxBaseValidationState {
    sender: Address,
    payer: Address,
    classification_generation: u64,
    payer_balance: U256,
    /// The sender's balance, which reth's per-sender accounting checks the
    /// sender's `cost()` against. The payer's balance is enforced by admission
    /// and the guard's payer balance watch.
    sender_balance: U256,
    sender_nonce: u64,
    /// The sender's code hash when the sender is EIP-7702 delegated, the only
    /// sender code reth's delegation slot limit is meant for; `None` otherwise.
    sender_bytecode_hash: Option<B256>,
    watch_set: WatchSet,
    payer_allowlisted: bool,
    payer_max_cost: U256,
    /// Predicates used for build-time revalidation.
    manifest: WatchManifest,
}

// The pool must never admit a nonce-free transaction whose `valid_before` the
// consensus inclusion check would reject.
const _: () = assert!(
    TxBaseConstants::NONCE_FREE_MAX_EXPIRY_WINDOW <= NonceManagerStorage::NONCE_FREE_EXPIRY_WINDOW,
    "mempool nonce-free expiry window exceeds the consensus inclusion window",
);

/// Read-only precompile storage adapter backed by a reth state provider.
struct StateProviderPrecompileStorage<'a> {
    state: &'a dyn StateProvider,
    chain_id: u64,
    timestamp: u64,
}

impl<'a> StateProviderPrecompileStorage<'a> {
    fn new(state: &'a dyn StateProvider, chain_id: u64, timestamp: u64) -> Self {
        Self { state, chain_id, timestamp }
    }

    fn provider_error(error: impl core::fmt::Display) -> BasePrecompileError {
        BasePrecompileError::Fatal(error.to_string())
    }
}

impl PrecompileStorageProvider for StateProviderPrecompileStorage<'_> {
    fn chain_id(&self) -> u64 {
        self.chain_id
    }

    fn timestamp(&self) -> U256 {
        U256::from(self.timestamp)
    }

    fn beneficiary(&self) -> Address {
        Address::ZERO
    }

    fn block_number(&self) -> u64 {
        0
    }

    fn origin(&self) -> Address {
        Address::ZERO
    }

    fn set_code(&mut self, _address: Address, _code: Bytecode) -> Result<(), BasePrecompileError> {
        Err(BasePrecompileError::StaticCallViolation)
    }

    fn with_account_info(
        &mut self,
        address: Address,
        f: &mut dyn FnMut(&AccountInfo),
    ) -> Result<(), BasePrecompileError> {
        let account =
            self.state.basic_account(&address).map_err(Self::provider_error)?.unwrap_or_default();
        let account_info = AccountInfo::from(account);
        f(&account_info);
        Ok(())
    }

    fn with_account_code(
        &mut self,
        address: Address,
        f: &mut dyn FnMut(&Bytecode),
    ) -> Result<(), BasePrecompileError> {
        let expected_hash = self
            .state
            .basic_account(&address)
            .map_err(Self::provider_error)?
            .and_then(|account| account.bytecode_hash)
            .unwrap_or(B256::ZERO);
        let code = if expected_hash == B256::ZERO || expected_hash == KECCAK_EMPTY {
            Bytecode::default()
        } else {
            self.state
                .bytecode_by_hash(&expected_hash)
                .map_err(Self::provider_error)?
                .ok_or_else(|| {
                    BasePrecompileError::Fatal(
                        "account code unavailable for non-empty code hash".into(),
                    )
                })?
                .0
        };
        validate_loaded_code_presence(expected_hash, &code)?;
        f(&code);
        Ok(())
    }

    fn sload(&mut self, address: Address, key: U256) -> Result<U256, BasePrecompileError> {
        self.state
            .storage(address, B256::from(key.to_be_bytes()))
            .map_err(Self::provider_error)
            .map(|value| value.unwrap_or_default())
    }

    fn tload(&mut self, _address: Address, _key: U256) -> Result<U256, BasePrecompileError> {
        Ok(U256::ZERO)
    }

    fn tload_unmetered(
        &mut self,
        _address: Address,
        _key: U256,
    ) -> Result<U256, BasePrecompileError> {
        // No transient state during validation; the read is trivially unmetered.
        Ok(U256::ZERO)
    }

    fn sstore(
        &mut self,
        _address: Address,
        _key: U256,
        _value: U256,
    ) -> Result<(), BasePrecompileError> {
        Err(BasePrecompileError::StaticCallViolation)
    }

    fn tstore(
        &mut self,
        _address: Address,
        _key: U256,
        _value: U256,
    ) -> Result<(), BasePrecompileError> {
        Err(BasePrecompileError::StaticCallViolation)
    }

    fn emit_event(
        &mut self,
        _address: Address,
        _event: LogData,
    ) -> Result<(), BasePrecompileError> {
        Err(BasePrecompileError::StaticCallViolation)
    }

    fn deduct_gas(&mut self, _gas: u64) -> Result<(), BasePrecompileError> {
        Ok(())
    }

    fn deduct_state_gas(&mut self, _gas: u64) -> Result<(), BasePrecompileError> {
        Ok(())
    }

    fn refund_gas(&mut self, _gas: i64) {}

    fn gas_limit(&self) -> u64 {
        u64::MAX
    }

    fn gas_used(&self) -> u64 {
        0
    }

    fn state_gas_used(&self) -> u64 {
        0
    }

    fn gas_refunded(&self) -> i64 {
        0
    }

    fn reservoir(&self) -> u64 {
        0
    }

    fn is_static(&self) -> bool {
        true
    }

    fn call_value(&self) -> U256 {
        U256::ZERO
    }

    fn caller(&self) -> Address {
        Address::ZERO
    }

    // Per the trait contract, returns the *previous* caller. This provider does
    // not track a mutable caller (`caller()` is always `Address::ZERO`), so the
    // previous value is always `Address::ZERO` — not the `caller` argument.
    fn replace_caller(&mut self, _caller: Address) -> Address {
        Address::ZERO
    }

    fn checkpoint(&mut self) -> JournalCheckpoint {
        JournalCheckpoint::default()
    }

    fn commit_latest_checkpoint(&mut self) {}

    fn checkpoint_revert(&mut self, _checkpoint: JournalCheckpoint) {}

    fn metered_keccak256(&mut self, data: &[u8]) -> Result<B256, BasePrecompileError> {
        Ok(alloy_primitives::keccak256(data))
    }
}

impl PoolTransactionError for BaseTxPoolError {
    fn is_bad_transaction(&self) -> bool {
        !matches!(self, Self::ConfigTrackingFull)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Tracks additional infos for the current block.
#[derive(Debug, Default)]
pub struct BaseL1BlockInfo {
    /// The current L1 block info.
    l1_block_info: RwLock<L1BlockInfo>,
    /// Current block timestamp.
    timestamp: AtomicU64,
    /// Current block timestamp in milliseconds.
    timestamp_ms: AtomicU64,
}

impl BaseL1BlockInfo {
    /// Returns the most recent timestamp
    pub fn timestamp(&self) -> u64 {
        self.timestamp.load(Ordering::Relaxed)
    }
}

/// Validator for Base transactions.
#[derive(Debug, Clone)]
pub struct BaseTransactionValidator<Client, Tx, Evm> {
    /// The type that performs the actual validation.
    inner: Arc<EthTransactionValidator<Client, Tx, Evm>>,
    /// Additional block info required for validation.
    block_info: Arc<BaseL1BlockInfo>,
    /// If true, ensure that the transaction's sender has enough balance to cover the L1 gas fee
    /// derived from the tracked L1 block info that is extracted from the first transaction in the
    /// L2 block.
    require_l1_data_gas_fee: bool,
    /// Operator-allowlisted payers: count-limited at their own cap and
    /// balance-bounded through a payer book.
    allowlisted_payers: Arc<AddressSet>,
    /// Operator per-transaction gas cap (`--txpool.max-tx-gas-limit`). The inner
    /// validator holds the same value but does not expose it, and Base transaction
    /// admission does not run the inner validator.
    max_tx_gas_limit: Option<u64>,
    /// Allowlisted payers validated since their last balance change. Bounded by
    /// the operator allowlist, so it needs no eviction.
    allowlisted_validations: Arc<RwLock<AddressSet>>,
    /// Configuration-hash slots claimed by validations since they last
    /// changed, so a write to one advances [`Self::limit_class_generation`].
    /// Each slot's entry holds the generation it was created at and the number
    /// of validations that registered it. A validation registers its slots
    /// before it reads state, at the generation it is classified at, and
    /// releases them when it fails or the pool rejects its transaction; a
    /// release leaves alone an entry created after that generation, which
    /// replaced the registered one after an invalidation. Holds at most
    /// [`Self::MAX_CONFIG_VALIDATIONS`] slots, and is cleared (advancing the
    /// generation) by the next [`Self::invalidate_limit_classes`] once full.
    config_validations: Arc<RwLock<alloy_primitives::map::B256Map<(u64, usize)>>>,
    /// Advanced whenever a canonical state change may invalidate a limit
    /// classification captured by an in-flight validation.
    limit_class_generation: Arc<AtomicU64>,
}

impl<Client, Tx, Evm> BaseTransactionValidator<Client, Tx, Evm> {
    /// The authenticators active at `timestamp`, as far as the schedule decides them: the
    /// `secp256k1` tripwire also depends on state, so `secp256k1_disabled` is left unset.
    /// Admission sets it from [`Self::secp256k1_disabled`].
    pub fn auth_features(&self, timestamp: u64) -> TxAuthFeatures
    where
        Client: ChainSpecProvider<ChainSpec: Upgrades>,
    {
        let active = |feature| self.chain_spec().is_feature_active_at_timestamp(feature, timestamp);
        TxAuthFeatures {
            pq_auth: active(BaseFeature::PqTransactionAuth),
            account_recovery: active(BaseFeature::PqAccountRecovery),
            secp256k1_disabled: false,
        }
    }

    /// Every claim the sender's and payer's authorization of `signed` makes on
    /// stored configuration hashes, under the authenticators active at the
    /// current block: the declared claims and an open payer's secp256k1 key.
    /// The pool re-checks these when a claimed hash is written.
    pub fn account_claims(&self, signed: &TxBaseSigned, sender: Address) -> Vec<AccountConfigClaim>
    where
        Client: ChainSpecProvider<ChainSpec: Upgrades>,
    {
        let features = self.auth_features(self.block_timestamp());
        let payer = signed.resolved_payer(sender).ok();
        Self::claims_of(signed, sender, payer, features)
    }

    /// The declared claims of `signed` and, when `payer` is an open payer's
    /// recovered signer, its secp256k1 key, in the order execution applies
    /// them.
    fn claims_of(
        signed: &TxBaseSigned,
        sender: Address,
        payer: Option<Address>,
        features: TxAuthFeatures,
    ) -> Vec<AccountConfigClaim> {
        let open_payer = payer
            .filter(|_| signed.tx().is_open_payer() && features.account_recovery)
            .map(AccountConfigClaim::secp256k1_key);
        TransactionAuthorizer::declared_claims(signed, sender, features).chain(open_payer).collect()
    }

    /// Returns the configured chain spec
    pub fn chain_spec(&self) -> Arc<Client::ChainSpec>
    where
        Client: ChainSpecProvider,
    {
        self.inner.chain_spec()
    }

    /// Returns the configured client
    pub fn client(&self) -> &Client {
        self.inner.client()
    }

    /// Returns the current block timestamp.
    pub fn block_timestamp(&self) -> u64 {
        self.block_info.timestamp.load(Ordering::Relaxed)
    }

    /// Returns the current block timestamp in milliseconds, the clock Base transaction
    /// validity windows and the nonce-free replay ring are evaluated against.
    pub fn block_timestamp_ms(&self) -> u64 {
        self.block_info.timestamp_ms.load(Ordering::Relaxed)
    }

    /// Whether to ensure that the transaction's sender has enough balance to also cover the L1 gas
    /// fee.
    pub fn require_l1_data_gas_fee(self, require_l1_data_gas_fee: bool) -> Self {
        Self { require_l1_data_gas_fee, ..self }
    }

    /// Returns whether this validator also requires the transaction's sender to have enough balance
    /// to cover the L1 gas fee.
    pub const fn requires_l1_data_gas_fee(&self) -> bool {
        self.require_l1_data_gas_fee
    }

    /// Sets the operator-allowlisted payers. An allowlisted payer is limited to
    /// [`crate::GuardLimits::allowlisted_payment_limit`] inflight payments and
    /// also balance-bounded through a payer book: its balance can still move,
    /// so the count caps the exposure while the book tracks it against
    /// canonical balance updates.
    #[must_use]
    pub fn with_allowlisted_payers(self, payers: impl IntoIterator<Item = Address>) -> Self {
        Self { allowlisted_payers: Arc::new(payers.into_iter().collect()), ..self }
    }

    /// Sets the operator per-transaction gas cap applied to Base transaction admission.
    /// Must match the value given to the inner validator, which applies it to
    /// every other transaction type.
    #[must_use]
    pub const fn with_max_tx_gas_limit(mut self, max_tx_gas_limit: Option<u64>) -> Self {
        self.max_tx_gas_limit = max_tx_gas_limit;
        self
    }

    /// Returns the classification generation used to close
    /// validation/invalidation races.
    pub fn limit_class_generation(&self) -> u64 {
        self.limit_class_generation.load(Ordering::Acquire)
    }

    /// Advances the classification generation when canonical state changes
    /// affect a classification an in-flight validation may have captured.
    ///
    /// A balance change seeds a booked (allowlisted) payer's `PayerBook` on
    /// first admission. `on_balance_changed` only corrects payers that already
    /// have a book; a booked payer with no book yet would otherwise seed it
    /// from the (now stale) validation snapshot. Advancing the generation makes
    /// an admission whose validation predates this diff re-validate against the
    /// fresh balance.
    ///
    /// Restricted to allowlisted payers validated since their last balance
    /// change: ordinary balance churn, the vast majority, is unrelated to any
    /// book and must not advance the generation and bounce unrelated
    /// admissions, which fail as stale.
    ///
    /// Also resets configuration-hash tracking that reached
    /// [`Self::MAX_CONFIG_VALIDATIONS`]. The pool calls this under its
    /// admission lock, so every generation change is serialized with
    /// admission.
    pub fn invalidate_limit_classes(&self, diffs: &[crate::AccountStateDiff]) {
        let mut validations = self.allowlisted_validations.write();
        let mut config_validations = self.config_validations.write();
        let mut changed = config_validations.len() >= Self::MAX_CONFIG_VALIDATIONS;
        if changed {
            config_validations.clear();
        }
        for diff in diffs {
            if diff.balance.is_some() && validations.remove(&diff.address) {
                changed = true;
            }
            // A claimed configuration hash written after a validation read it:
            // the admission must be re-validated against the new value.
            if diff.address == ConfigurableAccountsStorage::ADDRESS {
                for (slot, _) in &diff.changed_slots {
                    changed |= config_validations.remove(slot).is_some();
                }
            }
        }
        if changed {
            self.limit_class_generation.fetch_add(1, Ordering::Release);
        }
    }

    /// Most configuration-hash slots tracked for in-flight and admitted
    /// validations. At capacity, a validation that claims an untracked slot is
    /// refused until the tracking is reset.
    pub const MAX_CONFIG_VALIDATIONS: usize = 65_536;

    /// The distinct configuration-hash slots of `claims`.
    fn claim_slots(claims: &[AccountConfigClaim]) -> Vec<B256> {
        let mut slots: Vec<_> = claims
            .iter()
            .map(|claim| B256::from(ConfigurableAccountsStorage::config_hash_slot(claim.account)))
            .collect();
        slots.sort_unstable();
        slots.dedup();
        slots
    }

    /// Registers the distinct `slots` of a validation's claims before it reads
    /// state, so a write that lands after the read advances the generation and
    /// makes the admission stale. Returns the generation the validation is
    /// classified at, read under the registry lock: every entry it registered
    /// was created at or before that generation, and an entry that replaces
    /// one of them after an invalidation is created after it.
    ///
    /// # Errors
    /// Refuses, registering nothing, when the registry cannot take a slot it
    /// does not track ([`BaseTxPoolError::ConfigTrackingFull`]).
    fn register_config_validations(
        &self,
        slots: &[B256],
    ) -> Result<u64, InvalidPoolTransactionError> {
        let mut validations = self.config_validations.write();
        let generation = self.limit_class_generation();
        let untracked = slots.iter().filter(|slot| !validations.contains_key(*slot)).count();
        if validations.len() + untracked > Self::MAX_CONFIG_VALIDATIONS {
            return Err(InvalidPoolTransactionError::other(BaseTxPoolError::ConfigTrackingFull));
        }
        for slot in slots {
            validations.entry(*slot).or_insert((generation, 0)).1 += 1;
        }
        Ok(generation)
    }

    /// Releases the registration of distinct `slots` made at `generation` by a
    /// validation that failed or whose transaction the pool rejected. An entry
    /// created after `generation` replaced the registered one and is left
    /// alone.
    pub fn release_config_validations(
        &self,
        slots: impl IntoIterator<Item = B256>,
        generation: u64,
    ) {
        let mut validations = self.config_validations.write();
        for slot in slots {
            if let Some(entry) = validations.get_mut(&slot)
                && entry.0 <= generation
            {
                entry.1 -= 1;
                if entry.1 == 0 {
                    validations.remove(&slot);
                }
            }
        }
    }

    /// The number of configuration-hash slots currently tracked.
    pub fn tracked_config_validations(&self) -> usize {
        self.config_validations.read().len()
    }

    /// Resets classification tracking after a state-diff feed gap.
    pub fn clear_limit_classes(&self) {
        self.allowlisted_validations.write().clear();
        let mut config_validations = self.config_validations.write();
        config_validations.clear();
        self.limit_class_generation.fetch_add(1, Ordering::Release);
    }
}

impl<Client, Tx: BasePooledTx, Evm> BaseTransactionValidator<Client, Tx, Evm> {
    /// The configuration-hash registration a validated `transaction` holds:
    /// the configuration slots it watches and the generation it was
    /// classified at, for [`Self::release_config_validations`] should the pool
    /// reject it. `None` for a transaction with no classification.
    pub fn config_registration(transaction: &Tx) -> Option<(Vec<B256>, u64)> {
        let class = transaction.limit_class()?;
        let slots = transaction
            .watch_set()?
            .iter()
            .filter_map(|key| match key {
                InvalidationKey::Slot { address, slot }
                    if *address == ConfigurableAccountsStorage::ADDRESS =>
                {
                    Some(*slot)
                }
                _ => None,
            })
            .collect();
        Some((slots, class.classification_generation))
    }
}

impl<Client, Tx, Evm> BaseTransactionValidator<Client, Tx, Evm>
where
    Client: ChainSpecProvider<ChainSpec: Upgrades> + StateProviderFactory + BlockReaderIdExt + Sync,
    Tx: EthPoolTransaction + BasePooledTx,
    Evm: ConfigureEvm,
{
    /// Whether the chain-wide `secp256k1` tripwire is tripped for the block after the head, at
    /// the head's `timestamp`: the head's state is that block's parent state
    /// (`docs/pq/SPEC.md` section 8.3).
    ///
    /// # Errors
    /// Returns an invalid-transaction error when the latch cannot be read; a failed read never
    /// counts as "not tripped".
    pub fn secp256k1_disabled(&self, timestamp: u64) -> Result<bool, InvalidPoolTransactionError> {
        let chain_spec = self.chain_spec();
        Secp256k1Tripwire::is_disabled(
            chain_spec.is_feature_active_at_timestamp(BaseFeature::PqSecp256k1Tripwire, timestamp),
            chain_spec.is_secp256k1_tripwire_scheduled_at_timestamp(timestamp),
            |address, slot| {
                let state = self.client().latest().map_err(Self::provider_unavailable)?;
                let latch = state.storage(address, B256::from(slot)).map_err(|error| {
                    Self::state_read_error(error, "secp256k1 tripwire read failed")
                })?;
                Ok(latch.unwrap_or_default())
            },
        )
    }

    /// [`Self::auth_features`] at the head, including whether the `secp256k1` tripwire is
    /// tripped for the next block.
    fn head_auth_features(
        &self,
        timestamp: u64,
    ) -> Result<TxAuthFeatures, InvalidPoolTransactionError> {
        Ok(TxAuthFeatures {
            secp256k1_disabled: self.secp256k1_disabled(timestamp)?,
            ..self.auth_features(timestamp)
        })
    }

    /// Create a new [`BaseTransactionValidator`].
    pub fn new(inner: EthTransactionValidator<Client, Tx, Evm>) -> Self {
        let this = Self::with_block_info(inner, BaseL1BlockInfo::default());
        if let Ok(Some(block)) =
            this.inner.client().block_by_number_or_tag(alloy_eips::BlockNumberOrTag::Latest)
        {
            // genesis block has no txs, so we can't extract L1 info, we set the block info to empty
            // so that we will accept txs into the pool before the first block
            if block.header().number() == 0 {
                let timestamp = block.header().timestamp();
                this.block_info.timestamp.store(timestamp, Ordering::Relaxed);
                this.block_info
                    .timestamp_ms
                    .store(timestamp.saturating_mul(1_000), Ordering::Relaxed);
            } else {
                this.update_l1_block_info(block.header(), block.body().transactions());
            }
        }

        this
    }

    /// Create a new [`BaseTransactionValidator`] with the given [`BaseL1BlockInfo`].
    pub fn with_block_info(
        inner: EthTransactionValidator<Client, Tx, Evm>,
        block_info: BaseL1BlockInfo,
    ) -> Self {
        Self {
            inner: Arc::new(inner),
            block_info: Arc::new(block_info),
            require_l1_data_gas_fee: true,
            allowlisted_payers: Arc::default(),
            max_tx_gas_limit: None,
            allowlisted_validations: Arc::default(),
            config_validations: Arc::default(),
            limit_class_generation: Arc::default(),
        }
    }

    /// Update the block clock and L1 block info from the given header and its
    /// transactions.
    ///
    /// The L1 block info is read from the first (system) transaction. From
    /// Denim, the millisecond timestamp is decoded from the `BaseTime` update at
    /// `tx[1]`; before Denim, or without one, it is the whole second.
    ///
    /// Note: the system transactions are optional, in case this is used in a dev setup
    pub fn update_l1_block_info<H, T>(&self, header: &H, transactions: &[T])
    where
        H: BlockHeader,
        T: Transaction,
    {
        let timestamp = header.timestamp();
        let timestamp_ms = self
            .chain_spec()
            .is_feature_active_at_timestamp(BaseFeature::SubsecondBlocks, timestamp)
            .then(|| BaseTimeUpdateTx::decode_timestamp_ms(transactions, timestamp))
            .flatten()
            .unwrap_or_else(|| timestamp.saturating_mul(1_000));
        self.block_info.timestamp.store(timestamp, Ordering::Relaxed);
        self.block_info.timestamp_ms.store(timestamp_ms, Ordering::Relaxed);

        if let Some(Ok(l1_block_info)) =
            transactions.first().map(base_execution_evm::extract_l1_info_from_tx)
        {
            *self.block_info.l1_block_info.write() = l1_block_info;
        }
    }

    /// Validates a single transaction.
    ///
    /// See also [`TransactionValidator::validate_transaction`]
    ///
    /// This behaves the same as [`BaseTransactionValidator::validate_one_with_state`], but creates
    /// a new state provider internally.
    pub async fn validate_one(
        &self,
        origin: TransactionOrigin,
        transaction: Tx,
    ) -> TransactionValidationOutcome<Tx> {
        self.validate_one_with_state(origin, transaction, &mut None).await
    }

    /// Validates a single transaction with a provided state provider.
    ///
    /// This allows reusing the same state provider across multiple transaction validations.
    ///
    /// See also [`TransactionValidator::validate_transaction`]
    ///
    /// This behaves the same as [`EthTransactionValidator::validate_one_with_state`], but in
    /// addition applies Base-specific validity checks:
    /// - ensures tx is not eip4844
    /// - for Base transactions: rejects submissions before the Everest upgrade is
    ///   active, runs structural checks, applies the operator pool policies the inner validator
    ///   applies to every other type, then runs Base-transaction-specific stateful validation for
    ///   sender and payer authorization, nonce/replay state, intrinsic gas, delegation safety,
    ///   and payer funding instead of using the inner Eth validator
    /// - ensures that the account has enough balance to cover the L1 gas cost
    pub async fn validate_one_with_state(
        &self,
        origin: TransactionOrigin,
        transaction: Tx,
        state: &mut Option<Box<dyn AccountInfoReader + Send>>,
    ) -> TransactionValidationOutcome<Tx> {
        let kind = if transaction.as_base_tx().is_some() { "base_tx" } else { "standard" };
        let start = Instant::now();
        let outcome = self.validate_one_with_state_inner(origin, transaction, state);
        ValidatorMetrics::validate_seconds(kind).record(start.elapsed().as_secs_f64());
        outcome
    }

    fn validate_one_with_state_inner(
        &self,
        origin: TransactionOrigin,
        transaction: Tx,
        state: &mut Option<Box<dyn AccountInfoReader + Send>>,
    ) -> TransactionValidationOutcome<Tx> {
        if transaction.is_eip4844() {
            return TransactionValidationOutcome::Invalid(
                transaction,
                InvalidTransactionError::TxTypeNotSupported.into(),
            );
        }

        if let Some(signed) = transaction.as_base_tx() {
            let delegates = signed
                .tx()
                .account_changes
                .iter()
                .any(|change| matches!(change, AccountChange::Delegation(_)));
            let validation = {
                self.validate_base_tx_structural(signed)
                    .and_then(|()| {
                        self.validate_base_tx_pool_policy(origin, transaction.sender(), signed)
                    })
                    .and_then(|()| self.validate_base_tx_full(signed))
            };
            let state = match validation {
                Ok(state) => state,
                Err(err) => return TransactionValidationOutcome::Invalid(transaction, err),
            };
            let propagate =
                matches!(origin, TransactionOrigin::External | TransactionOrigin::Local);
            transaction.set_watch_set(state.watch_set.clone());
            transaction.set_watch_manifest(state.manifest.clone());
            transaction.set_limit_class(LimitClass {
                sender: state.sender,
                payer: state.payer,
                classification_generation: state.classification_generation,
                payer_allowlisted: state.payer_allowlisted,
                payer_balance: state.payer_balance,
                max_cost: state.payer_max_cost,
            });
            let outcome = TransactionValidationOutcome::Valid {
                balance: state.sender_balance,
                state_nonce: state.sender_nonce,
                transaction: ValidTransaction::new(transaction, None),
                propagate,
                bytecode_hash: state.sender_bytecode_hash,
                // Reth reserves authorities under its EIP-7702 delegation slot
                // limit. A delegation entry delegates the sender, like a 7702
                // authorization, and always uses the protocol nonce, so it lands
                // in reth's pool. A payer installs no delegation; the
                // payer-keyed guard bounds what it sponsors.
                authorities: delegates.then(|| vec![state.sender]),
            };
            return self.apply_base_checks(Self::reject_delegated_validity(outcome), false);
        }
        if let Err(err) = self
            .reject_disabled_secp256k1()
            .and_then(|()| self.reject_retired_secp256k1_keys(&transaction))
        {
            return TransactionValidationOutcome::Invalid(transaction, err);
        }
        let outcome = self.inner.validate_one_with_state(origin, transaction, state);
        self.apply_base_checks(Self::reject_delegated_validity(outcome), true)
    }

    /// Rejects every classical (`secp256k1`-signed) transaction once the
    /// chain-wide `secp256k1` tripwire is tripped for the next block. Block
    /// execution enforces the same rule.
    fn reject_disabled_secp256k1(&self) -> Result<(), InvalidPoolTransactionError> {
        if self.secp256k1_disabled(self.block_timestamp())? {
            return Err(Self::map_tx_auth_error(TxAuthError::Secp256k1Disabled));
        }
        Ok(())
    }

    /// Once `PqAccountRecovery` is active, rejects a secp256k1-signed
    /// transaction whose sender, or one of whose EIP-7702 authorities, has a
    /// stored configuration hash: a recovered account's secp256k1 key
    /// authorizes nothing. Block execution enforces the same rule.
    fn reject_retired_secp256k1_keys(
        &self,
        transaction: &Tx,
    ) -> Result<(), InvalidPoolTransactionError> {
        if !self.auth_features(self.block_timestamp()).account_recovery {
            return Ok(());
        }
        let state = self.client().latest().map_err(|error| Self::provider_unavailable(error))?;
        let authorities = transaction
            .authorization_list()
            .unwrap_or_default()
            .iter()
            .filter_map(|authorization| authorization.recover_authority().ok());
        for account in core::iter::once(transaction.sender()).chain(authorities) {
            let slot = B256::from(ConfigurableAccountsStorage::config_hash_slot(account));
            let stored = state
                .storage(ConfigurableAccountsStorage::ADDRESS, slot)
                .map_err(|error| Self::state_read_error(error, "configurable account read failed"))?
                .unwrap_or_default();
            if !stored.is_zero() {
                return Err(Self::map_tx_auth_error(TxAuthError::RetiredSecp256k1Key));
            }
        }
        Ok(())
    }

    /// Rejects a transaction with validity predicates that delegates an account
    /// (an EIP-7702 authorization list or a Base transaction delegation entry, both
    /// reported as `authorities`) or whose sender is EIP-7702 delegated.
    ///
    /// Validity transactions live in their own pool, which does not enforce
    /// reth's in-flight limits for delegated accounts and pending
    /// authorizations. Keeping delegation out of validity transactions entirely
    /// means those limits never need to span both pools. A sender delegated
    /// after admission loses its validity transactions on the code change (see
    /// `BaseTransactionPool::apply_state_diff`).
    fn reject_delegated_validity(
        outcome: TransactionValidationOutcome<Tx>,
    ) -> TransactionValidationOutcome<Tx> {
        match outcome {
            TransactionValidationOutcome::Valid {
                transaction, bytecode_hash, authorities, ..
            } if !transaction.transaction().validity_conditions().is_empty()
                && (authorities.is_some()
                    || bytecode_hash.is_some_and(|hash| hash != KECCAK_EMPTY)) =>
            {
                TransactionValidationOutcome::Invalid(
                    transaction.into_transaction(),
                    InvalidPoolTransactionError::other(
                        BaseTxPoolError::DelegatedValidityTransaction,
                    ),
                )
            }
            outcome => outcome,
        }
    }

    /// Runs full Base transaction admission checks that require account/precompile state:
    /// sender and payer authorization, nonce/replay state, intrinsic gas,
    /// delegation safety, and payer balance. This deliberately bypasses the inner
    /// Eth validator for Base transactions because sponsored transactions charge a payer
    /// instead of the sender.
    ///
    /// The `validate_one_with_state` snapshot is only an `AccountInfoReader`; Base transactions
    /// need storage/code reads for nonce channels and delegation checks, so this path takes its own
    /// full state snapshot.
    fn validate_base_tx_full(
        &self,
        signed: &TxBaseSigned,
    ) -> Result<TxBaseValidationState, InvalidPoolTransactionError> {
        let now = self.block_timestamp();
        let features = self.head_auth_features(now)?;
        // The auth shape, the sender and the payer (an open payer by one
        // secp256k1 recovery) need no state, so the claimed slots are
        // registered before the state snapshot is taken: a write that lands
        // after it advances the generation (see `invalidate_limit_classes`).
        TransactionAuthorizer::check(signed, features).map_err(Self::map_tx_auth_error)?;
        let resolved_sender = ResolvedSender::resolve(signed).map_err(Self::map_tx_auth_error)?;
        let sender = resolved_sender.account();
        let payer = resolved_sender.resolve_payer(signed).map_err(Self::map_tx_auth_error)?;
        let claims = Self::claims_of(signed, sender, Some(payer.account()), features);
        let slots = Self::claim_slots(&claims);
        let classification_generation = self.register_config_validations(&slots)?;
        let validation = self.validate_base_tx_against_state(
            signed,
            resolved_sender,
            payer,
            &claims,
            now,
            classification_generation,
        );
        if validation.is_err() {
            self.release_config_validations(slots, classification_generation);
        }
        validation
    }

    /// [`Self::validate_base_tx_full`] once the sender, the payer and the
    /// claims are resolved and the claimed slots registered.
    fn validate_base_tx_against_state(
        &self,
        signed: &TxBaseSigned,
        resolved_sender: ResolvedSender,
        resolved_payer: ResolvedPayer,
        claims: &[AccountConfigClaim],
        now: u64,
        classification_generation: u64,
    ) -> Result<TxBaseValidationState, InvalidPoolTransactionError> {
        let features = self.head_auth_features(now)?;
        let payer = resolved_payer.account();
        let local_chain_id = self.inner.chain_spec().chain().id();
        let now_ms = self.block_timestamp_ms();
        let state = self.client().latest().map_err(|error| Self::provider_unavailable(error))?;
        let sender = resolved_sender.account();
        // Everything that needs no signature or proof work runs first, so an
        // unaffordable, underpriced, stale or retired transaction buys no
        // verification: the gas floor, the per-transaction cap, the nonce,
        // the delegation target, the claims on stored configuration hashes
        // (in order, as execution applies them), a recovered account's code
        // and the payer's full affordability including the L1 fee.
        //
        // Intrinsic gas is a pure function of the transaction, so admission,
        // `eth_estimateGas` and execution all charge the same amount.
        let intrinsic = IntrinsicGas::compute(signed, sender);
        // EIP-7623 calldata floor: a `gas_limit` below the floor branch is
        // invalid. Sender-intrinsic gas is checked too, matching execution,
        // since the floor excludes the state-dependent costs.
        if signed.tx().gas_limit < intrinsic.sender_floor()
            || intrinsic.execution_gas_available(signed.tx().gas_limit).is_none()
        {
            return Err(InvalidTransactionError::GasTooLow.into());
        }
        // EIP-7825 (from Azul): `gas_limit` plus the payer authentication
        // metered on top of it is bounded by the per-transaction gas cap,
        // matching execution.
        if self
            .chain_spec()
            .is_feature_active_at_timestamp(BaseFeature::TransactionGasLimitCap, now)
            && FeeCheck::max_chargeable_gas(signed.tx().gas_limit, intrinsic.payer_auth_cost)
                > MAX_TX_GAS_LIMIT_OSAKA
        {
            return Err(InvalidTransactionError::GasLimitTooHigh.into());
        }

        let sender_account = state
            .basic_account(&sender)
            .map_err(|error| Self::state_read_error(error, "sender account read failed"))?
            .unwrap_or_default();
        let protocol_nonce = sender_account.nonce;
        let mut storage = StateProviderPrecompileStorage::new(&*state, local_chain_id, now);
        // `NonceValidator::validate` compares the nonce-free replay ring's stored
        // `valid_before` (Unix milliseconds) against `now_ms`; the storage
        // adapter keeps `now` in seconds for `block.timestamp`.
        StorageCtx::enter(&mut storage, |ctx| {
            let nonce_storage = NonceManagerStorage::new(ctx);
            NonceValidator::validate(
                signed.tx(),
                sender,
                protocol_nonce,
                &nonce_storage,
                NonceMode::Pool,
                now_ms,
            )
            .map(|_| ())
            .map_err(Self::map_nonce_error)
        })?;
        // As in execution, a delegation entry may replace only empty code or a
        // delegation indicator.
        let delegation =
            TransactionAuthorizer::delegation(signed, sender).map_err(Self::map_tx_auth_error)?;
        if let Some(delegation) = &delegation {
            let mut storage = StateProviderPrecompileStorage::new(&*state, local_chain_id, now);
            StorageCtx::enter(&mut storage, |sctx| delegation.check(sctx))
                .map_err(Self::map_delegation_error)?;
        }
        self.check_account_claims(&*state, local_chain_id, now, claims)?;
        for claim in claims.iter().filter(|claim| claim.requires_no_code()) {
            let code_hash = state
                .basic_account(&claim.account)
                .map_err(|error| Self::state_read_error(error, "claimed account read failed"))?
                .and_then(|account| account.bytecode_hash)
                .unwrap_or_default();
            claim.check_code(code_hash).map_err(Self::map_tx_auth_error)?;
        }

        let encoded = self.base_tx_encoded(signed);
        let payer_max_cost = self.payer_max_cost(signed, &intrinsic, &encoded, now);
        let payer_account = Self::payer_account_covering(&*state, payer, payer_max_cost)?;

        // A key-omitted blob needs its registered key in this state: one
        // account and code read per such blob. Entries never change, so the
        // admitted transaction watches nothing for it.
        let registered_keys = RegisteredKeys::load(signed, |entry| {
            state
                .account_code(&entry)
                .map(|code| code.map(|code| code.original_bytes()).unwrap_or_default())
        })
        .map_err(|error| Self::state_read_error(error, "key registry entry read failed"))?;
        registered_keys.require_all().map_err(Self::map_tx_auth_error)?;

        // Authorization reads no further state, as in block execution: the
        // sender and payer are recovered from their secp256k1 signatures,
        // verified against their post-quantum keys (registered or carried),
        // authorized by a configurable account's owners or by a recovery proof,
        // the latter three only once their feature is active.
        let auth_start = Instant::now();
        let auth_result = TransactionAuthorizer::authorize_with_payer(
            signed,
            resolved_payer,
            features,
            &registered_keys,
        );
        ValidatorMetrics::auth_seconds().record(auth_start.elapsed().as_secs_f64());
        auth_result.map_err(Self::map_tx_auth_error)?;
        // Record the validation as soon as the payer is known, so a balance
        // change that lands before admission invalidates it (see
        // `invalidate_limit_classes`).
        let payer_allowlisted = self.allowlisted_payers.contains(&payer);
        if payer_allowlisted {
            self.allowlisted_validations.write().insert(payer);
        }

        let sender_nonce = self.base_tx_sender_nonce(
            &*state,
            local_chain_id,
            now,
            signed,
            sender,
            protocol_nonce,
        )?;

        // Every expiry predicate as the last block millisecond at which it holds,
        // so the guard and the builder precheck share one inclusive deadline.
        let effective_expiry =
            signed.tx().last_valid_ms().map_or(UnixMillis::MAX, UnixMillis::from_millis);
        let mut watch_set = WatchSet::new().watch(InvalidationKey::Balance(payer));
        // A delegation is admitted against the sender's current code.
        if delegation.is_some() {
            watch_set.push(InvalidationKey::CodeHash(sender));
        }
        if effective_expiry != UnixMillis::MAX {
            watch_set.push(InvalidationKey::Expiry(effective_expiry));
        }
        // A write to a claimed configuration hash is re-checked against the
        // claim (see `BaseTransactionPool::apply_state_diff`).
        for claim in claims {
            watch_set.push(InvalidationKey::Slot {
                address: ConfigurableAccountsStorage::ADDRESS,
                slot: B256::from(ConfigurableAccountsStorage::config_hash_slot(claim.account)),
            });
            // A recovered account must still have no code at inclusion.
            if claim.requires_no_code() {
                watch_set.push(InvalidationKey::CodeHash(claim.account));
            }
        }
        let nonce_key = signed.tx().nonce_key;
        if nonce_key.is_zero() {
            watch_set.push(InvalidationKey::ProtocolNonce(sender));
        } else if nonce_key == TxBaseConstants::NONCE_KEY_MAX {
            // Mining any transaction with this `replay_id` (this one, or a twin
            // with other fees or another signature) records it here, after which
            // this transaction can never be included. A twin mined after this
            // validation but before admission writes the slot with no watcher
            // yet, so the transaction stays pooled until its `valid_before`.
            watch_set.push(InvalidationKey::Slot {
                address: NonceManagerStorage::ADDRESS,
                slot: B256::from(NonceManagerStorage::expiring_nonce_seen_slot(
                    signed.tx().replay_id(sender),
                )),
            });
        } else if let Ok(slot) = NonceManagerStorage::nonce_slot(sender, nonce_key) {
            watch_set.push(InvalidationKey::Slot {
                address: NonceManagerStorage::ADDRESS,
                slot: B256::from(slot),
            });
        }

        let manifest = WatchManifest::new(payer, payer_max_cost, effective_expiry);

        Ok(TxBaseValidationState {
            sender,
            payer,
            classification_generation,
            payer_balance: payer_account.balance,
            sender_balance: sender_account.balance,
            sender_nonce,
            sender_bytecode_hash: Self::delegated_code_hash(&*state, &sender_account)?,
            watch_set,
            payer_allowlisted,
            payer_max_cost,
            manifest,
        })
    }

    /// Checks `claims` in order against the latest stored configuration
    /// hashes, each seeing the hashes the claims before it record, as block
    /// execution applies them ([`AccountConfigClaim::check_in_order`]).
    fn check_account_claims(
        &self,
        state: &dyn StateProvider,
        local_chain_id: u64,
        now: u64,
        claims: &[AccountConfigClaim],
    ) -> Result<(), InvalidPoolTransactionError> {
        if claims.is_empty() {
            return Ok(());
        }
        let mut storage = StateProviderPrecompileStorage::new(state, local_chain_id, now);
        let stored = StorageCtx::enter(&mut storage, |ctx| {
            let accounts = ConfigurableAccountsStorage::new(ctx);
            claims
                .iter()
                .map(|claim| {
                    accounts.config_hash(claim.account).map_err(|error| {
                        Self::precompile_storage_error(error, "configurable account read failed")
                    })
                })
                .collect::<Result<Vec<_>, _>>()
        })?;
        AccountConfigClaim::check_in_order(claims.iter().zip(stored))
            .map_err(Self::map_tx_auth_error)
    }

    /// The most the payer can be charged for `signed`: its worst-case gas fee
    /// plus, when required, the L1 data fee of `encoded`. `call.value` is not
    /// reserved: a call whose value the sender cannot cover reverts at
    /// execution, and the fees are still paid.
    fn payer_max_cost(
        &self,
        signed: &TxBaseSigned,
        intrinsic: &IntrinsicGas,
        encoded: &[u8],
        now: u64,
    ) -> U256 {
        let gas_charge = FeeCheck::max_fee_charge(
            signed.tx().gas_limit,
            intrinsic.payer_auth_cost,
            signed.tx().max_fee_per_gas,
        );
        let additional_fee = if self.requires_l1_data_gas_fee() {
            let mut info = self.block_info.l1_block_info.read().clone();
            let spec_id = BaseSpecId::from_timestamp(self.chain_spec(), now);
            info.tx_cost(
                encoded,
                U256::from(FeeCheck::max_chargeable_gas(
                    signed.tx().gas_limit,
                    intrinsic.payer_auth_cost,
                )),
                spec_id,
            )
        } else {
            U256::ZERO
        };
        gas_charge.saturating_add(additional_fee)
    }

    /// Reads `payer`'s account and checks it covers `max_cost`.
    fn payer_account_covering(
        state: &dyn StateProvider,
        payer: Address,
        max_cost: U256,
    ) -> Result<reth_primitives_traits::Account, InvalidPoolTransactionError> {
        let payer_account = state
            .basic_account(&payer)
            .map_err(|error| Self::state_read_error(error, "payer account read failed"))?
            .unwrap_or_default();
        if payer_account.balance < max_cost {
            return Err(InvalidTransactionError::InsufficientFunds(
                GotExpected { got: payer_account.balance, expected: max_cost }.into(),
            )
            .into());
        }
        Ok(payer_account)
    }

    fn base_tx_sender_nonce(
        &self,
        state: &dyn StateProvider,
        local_chain_id: u64,
        now: u64,
        signed: &TxBaseSigned,
        sender: Address,
        protocol_nonce: u64,
    ) -> Result<u64, InvalidPoolTransactionError> {
        let nonce_key = signed.tx().nonce_key;
        if nonce_key == TxBaseConstants::NONCE_KEY_MAX || nonce_key.is_zero() {
            return Ok(protocol_nonce);
        }
        let mut storage = StateProviderPrecompileStorage::new(state, local_chain_id, now);
        StorageCtx::enter(&mut storage, |ctx| {
            NonceManagerStorage::new(ctx)
                .get_nonce(sender, nonce_key)
                .map_err(|error| Self::precompile_storage_error(error, "nonce manager read failed"))
        })
    }

    /// Returns `account`'s code hash when its code is an EIP-7702 delegation
    /// indicator, matching the only sender code a standard transaction can
    /// report to reth.
    fn delegated_code_hash(
        state: &dyn StateProvider,
        account: &reth_primitives_traits::Account,
    ) -> Result<Option<B256>, InvalidPoolTransactionError> {
        let Some(code_hash) = account.bytecode_hash.filter(|hash| *hash != KECCAK_EMPTY) else {
            return Ok(None);
        };
        let delegated = state
            .bytecode_by_hash(&code_hash)
            .map_err(|error| Self::state_read_error(error, "sender code read failed"))?
            .is_some_and(|code| code.is_eip7702());
        Ok(delegated.then_some(code_hash))
    }

    fn base_tx_encoded(&self, signed: &TxBaseSigned) -> Vec<u8> {
        let mut encoded = Vec::with_capacity(signed.encode_2718_len());
        signed.encode_2718(&mut encoded);
        encoded
    }

    fn map_tx_auth_error(error: TxAuthError) -> InvalidPoolTransactionError {
        tracing::debug!(error = ?error, "Base transaction authorization failed");
        let reason = match error {
            TxAuthError::UnsupportedAuthenticator
            | TxAuthError::MalformedPqAuth
            | TxAuthError::MalformedConfigAuth
            | TxAuthError::MalformedRecoveryAuth => {
                return InvalidTransactionError::TxTypeNotSupported.into();
            }
            TxAuthError::SenderRecovery => "EOA sender recovery failed",
            TxAuthError::PayerRecovery => "open payer recovery failed",
            TxAuthError::ResolvedSenderMismatch => "sender resolved from a different transaction",
            TxAuthError::UnexpectedPayerAuth => "self-paid transaction carries a payer_auth",
            TxAuthError::SignatureRecovery => "signature recovery or verification failed",
            TxAuthError::SignerMismatch => "signature does not recover to the named account",
            TxAuthError::KeyNotRegistered => "no public key is registered for the account",
            TxAuthError::MultipleDelegations => "at most one delegation is allowed",
            TxAuthError::ConfigAccountMismatch => "configuration does not derive the named account",
            TxAuthError::NotAnOwner => "signer is not an owner of the configurable account",
            TxAuthError::DuplicateSigner => "owner signed twice",
            TxAuthError::SignersNotAscending => "signatures are not in ascending owner order",
            TxAuthError::SuperfluousSignature => {
                "superfluous signature: the threshold is met without one signer"
            }
            TxAuthError::InvalidRecoveryProof => "recovery proof does not verify",
            TxAuthError::AccountAlreadyConfigured => "account already has a configuration",
            TxAuthError::RecoveryAccountHasCode => "a recovered account must have no code",
            TxAuthError::RetiredSecp256k1Key => "the account's secp256k1 key is retired",
            TxAuthError::Secp256k1Disabled => "secp256k1 authentication is disabled",
            TxAuthError::ThresholdNotMet => "signer weights do not reach the threshold",
            TxAuthError::StaleAccountConfig => {
                "configuration does not match the stored configuration hash"
            }
        };
        Self::base_tx_error(reason)
    }

    fn map_delegation_error(error: DelegationError) -> InvalidPoolTransactionError {
        match error {
            DelegationError::Storage(error) => {
                Self::precompile_storage_error(error, "Base transaction state access failed")
            }
            DelegationError::NonDelegatableCode { .. } => {
                Self::base_tx_error("delegation sender has non-delegation code")
            }
        }
    }

    fn map_nonce_error(error: NonceError) -> InvalidPoolTransactionError {
        match error {
            NonceError::TooLow { channel, got } | NonceError::TooHigh { channel, got } => {
                InvalidTransactionError::NonceNotConsistent { tx: got, state: channel }.into()
            }
            NonceError::Replay => Self::base_tx_error("nonce-free replay detected"),
            NonceError::NonceFreeSequence { .. } => {
                Self::base_tx_error("nonce-free transaction has a non-zero nonce sequence")
            }
            NonceError::SequenceSaturated => Self::base_tx_error("nonce sequence is saturated"),
            NonceError::DelegationRequiresProtocolNonce => {
                Self::base_tx_error("delegation requires the protocol nonce")
            }
            NonceError::Storage(_) => Self::base_tx_error("nonce state read failed"),
        }
    }

    /// Maps an [`TxBaseTimestampError`] (from
    /// [`TxBaseSigned::validate_timestamp`]) to a named pool-rejection reason
    /// and logs the mismatch. This deliberately does *not* collapse into
    /// `TxTypeNotSupported`: the transaction type is supported, its validity
    /// window is simply outside this node's admission window relative to `now`
    /// (the head-block timestamp, in **milliseconds**). Emitting the reason plus
    /// `now`/window bounds here makes the otherwise-silent, node-local rejection
    /// greppable.
    fn map_timestamp_error(
        error: TxBaseTimestampError,
        signed: &TxBaseSigned,
        now: u64,
    ) -> InvalidPoolTransactionError {
        let reason = match error {
            TxBaseTimestampError::NonceFreeMalformed => {
                "nonce-free transaction must set a non-zero valid_before and a zero nonce sequence"
            }
            TxBaseTimestampError::NonceFreeExpired => {
                "nonce-free transaction validity window has elapsed"
            }
            TxBaseTimestampError::NonceFreeExpiryTooFar => {
                "nonce-free transaction validity window exceeds the admission window"
            }
            TxBaseTimestampError::NotYetValid => "transaction is not yet valid",
            TxBaseTimestampError::Expired => "transaction validity window has elapsed",
        };
        let tx = signed.tx();
        // The `window` bound only governs the nonce-free "too far in the future"
        // rejection; logging it for the other variants (e.g. a nonce-bearing
        // `Expired`) would wrongly imply the nonce-free window was involved.
        // Log the *normalized* (millisecond) bounds that `validate_timestamp`
        // actually compared against `now` (also milliseconds); the raw fields may
        // be seconds-denominated, so logging them beside a millisecond `now` reads
        // as decades of skew. The raw values are kept under distinct names for
        // debugging the seconds/milliseconds auto-detection itself.
        if matches!(error, TxBaseTimestampError::NonceFreeExpiryTooFar) {
            tracing::debug!(
                reason,
                now,
                valid_after = tx.valid_after_ms(),
                valid_before = tx.valid_before_ms(),
                valid_after_raw = tx.valid_after,
                valid_before_raw = tx.valid_before,
                nonce_key = %tx.nonce_key,
                window = TxBaseConstants::NONCE_FREE_MAX_EXPIRY_WINDOW,
                "Base transaction timestamp validation failed",
            );
        } else {
            tracing::debug!(
                reason,
                now,
                valid_after = tx.valid_after_ms(),
                valid_before = tx.valid_before_ms(),
                valid_after_raw = tx.valid_after,
                valid_before_raw = tx.valid_before,
                nonce_key = %tx.nonce_key,
                "Base transaction timestamp validation failed",
            );
        }
        Self::base_tx_error(reason)
    }

    fn base_tx_error(reason: &'static str) -> InvalidPoolTransactionError {
        InvalidPoolTransactionError::other(BaseTxPoolError::TxBaseValidation { reason })
    }

    fn provider_unavailable(error: impl core::fmt::Display) -> InvalidPoolTransactionError {
        tracing::debug!(error = %error, "Base transaction state provider unavailable");
        Self::base_tx_error("state provider unavailable")
    }

    fn state_read_error(
        error: impl core::fmt::Display,
        reason: &'static str,
    ) -> InvalidPoolTransactionError {
        tracing::debug!(error = %error, reason = reason, "Base transaction state read failed");
        Self::base_tx_error(reason)
    }

    fn precompile_storage_error(
        error: impl core::fmt::Display,
        reason: &'static str,
    ) -> InvalidPoolTransactionError {
        tracing::debug!(error = %error, reason = reason, "Base transaction precompile storage read failed");
        Self::base_tx_error(reason)
    }

    /// Runs the mempool admission checks that apply to Base transactions without account state
    /// lookups. Enforces the Everest fork gate and the structural invariants listed in EIP-8430 §
    /// Validation and § Nonce-Free Mode.
    fn validate_base_tx_structural(
        &self,
        signed: &TxBaseSigned,
    ) -> Result<(), InvalidPoolTransactionError> {
        let size = signed.encode_2718_len();
        // A recovery's auth blob (about 223 KB of proof, at most
        // `TxBaseRecoveryAuth::MAX_PROOF_LEN`) does not count towards the input
        // limit; the rest of the transaction is held to it as usual.
        let recovery_auth_len = TxBaseRecoveryAuth::parse(signed.sender_auth())
            .map_or(0, |_| signed.sender_auth().len());
        let limit = self.inner.max_tx_input_bytes().saturating_add(recovery_auth_len);
        if size > limit {
            return Err(InvalidPoolTransactionError::OversizedData { size, limit });
        }
        // Cheap shape checks run before the fork gate and signature recovery.
        TxBaseStructure::validate(signed).map_err(Self::map_structural_error)?;

        // Read the head-block clock up front so a concurrent `on_new_head_block`
        // cannot move it between the fork gate and the expiry check.
        let now = self.block_timestamp();
        let now_ms = self.block_timestamp_ms();
        // Fork gate: Base transactions are only
        // admissible to the pool once the Everest upgrade is active.
        if !self.chain_spec().is_feature_active_at_timestamp(BaseFeature::TxBase, now) {
            return Err(InvalidTransactionError::TxTypeNotSupported.into());
        }
        let local_chain_id = self.inner.chain_spec().chain().id();
        signed.validate_static(local_chain_id).map_err(InvalidPoolTransactionError::from)?;
        // The validity window is evaluated against the head block's millisecond
        // timestamp; the fork gate above uses seconds.
        signed
            .validate_timestamp(now_ms)
            .map_err(|error| Self::map_timestamp_error(error, signed, now_ms))?;
        Self::validate_eoa_sender_signature(signed)
    }

    /// Checks the implicit EOA-path signature is recoverable before admitting it
    /// to the pool. A named sender's `K1_AUTHENTICATOR || r || s || v` blob is
    /// checked during authorization.
    fn validate_eoa_sender_signature(
        signed: &TxBaseSigned,
    ) -> Result<(), InvalidPoolTransactionError> {
        if signed.explicit_sender().is_some() {
            return Ok(());
        }
        signed
            .recover_eoa_sender()
            .map_err(|_| Self::base_tx_error("EOA sender signature recovery failed"))?
            .ok_or_else(|| Self::base_tx_error("EOA sender signature recovery failed"))?;
        Ok(())
    }

    /// Maps a structural rule failure to the pool's rejection: a named reason for
    /// the call phase cap, and an unsupported transaction type for every
    /// malformed shape (the pool's long-standing response to those).
    fn map_structural_error(error: TxBaseStructuralError) -> InvalidPoolTransactionError {
        match error {
            TxBaseStructuralError::TooManyCallPhases => {
                Self::base_tx_error("call phase count exceeds maximum")
            }
            TxBaseStructuralError::MalformedSenderAuth
            | TxBaseStructuralError::MalformedPayerAuth
            | TxBaseStructuralError::MalformedAccountChange => {
                InvalidTransactionError::TxTypeNotSupported.into()
            }
        }
    }

    /// Applies the operator pool policies that reth's `validate_stateless` enforces for every
    /// other transaction type, with the same rejections: the block gas limit,
    /// `--txpool.max-tx-gas-limit`, the RPC fee cap for local submissions, and
    /// `--txpool.minimum-priority-fee`.
    ///
    /// Payer authentication is metered on top of `gas_limit`, so both gas limits bound
    /// `gas_limit + payer_auth`, the amount execution reserves against the block, and the fee
    /// cap bounds the payer's maximum gas charge.
    fn validate_base_tx_pool_policy(
        &self,
        origin: TransactionOrigin,
        sender: Address,
        signed: &TxBaseSigned,
    ) -> Result<(), InvalidPoolTransactionError> {
        let tx = signed.tx();
        let payer_auth = IntrinsicGas::payer_auth_cost_of(signed);
        let reserved_gas = FeeCheck::max_chargeable_gas(tx.gas_limit, payer_auth);

        let block_gas_limit = self.inner.block_gas_limit();
        if reserved_gas > block_gas_limit {
            return Err(InvalidPoolTransactionError::ExceedsGasLimit(
                reserved_gas,
                block_gas_limit,
            ));
        }
        if let Some(max_tx_gas_limit) = self.max_tx_gas_limit
            && reserved_gas > max_tx_gas_limit
        {
            return Err(InvalidPoolTransactionError::MaxTxGasLimitExceeded(
                reserved_gas,
                max_tx_gas_limit,
            ));
        }
        if let Some(tx_fee_cap_wei) = self.inner.tx_fee_cap().filter(|cap| *cap != 0)
            && self.inner.local_transactions_config().is_local(origin, &sender)
        {
            let max_tx_fee = FeeCheck::max_fee_charge(tx.gas_limit, payer_auth, tx.max_fee_per_gas);
            if max_tx_fee > U256::from(tx_fee_cap_wei) {
                return Err(InvalidPoolTransactionError::ExceedsFeeCap {
                    max_tx_fee_wei: max_tx_fee.saturating_to(),
                    tx_fee_cap_wei,
                });
            }
        }
        if let Some(minimum_priority_fee) = *self.inner.minimum_priority_fee()
            && tx.max_priority_fee_per_gas < minimum_priority_fee
        {
            return Err(InvalidPoolTransactionError::PriorityFeeBelowMinimum {
                minimum_priority_fee,
            });
        }
        Ok(())
    }

    /// Performs the necessary Base-specific checks on top of the regular eth outcome: the DA
    /// footprint limit and, when `check_cost` is set, that `balance` covers the transaction's
    /// cost plus its L1 data and operator fees.
    ///
    /// Base transaction admission already requires the payer to cover gas plus those fees (see
    /// `validate_base_tx_full`), so it passes `check_cost = false`: its `cost()` is the
    /// sender's obligation, including a declared coinbase tip that admission deliberately does
    /// not require.
    fn apply_base_checks(
        &self,
        outcome: TransactionValidationOutcome<Tx>,
        check_cost: bool,
    ) -> TransactionValidationOutcome<Tx> {
        if !self.requires_l1_data_gas_fee() {
            // no need to check L1 gas fee
            return outcome;
        }
        // ensure that the account has enough balance to cover the L1 gas cost
        if let TransactionValidationOutcome::Valid {
            balance,
            state_nonce,
            transaction: mut valid_tx,
            propagate,
            bytecode_hash,
            authorities,
        } = outcome
        {
            let mut l1_block_info = self.block_info.l1_block_info.read().clone();

            // Check to ensure tx doesn't exceed the DA footprint limit
            if self
                .chain_spec()
                .is_feature_active_at_timestamp(BaseFeature::DaFootprint, self.block_timestamp())
            {
                let da_footprint = valid_tx.transaction().estimated_da_size().saturating_mul(
                    l1_block_info
                        .da_footprint_gas_scalar
                        .unwrap_or(DaFootprintGasScalarUpdate::DEFAULT_DA_FOOTPRINT_GAS_SCALAR)
                        as u64,
                );
                let block_gas_limit = self.inner.block_gas_limit();
                if da_footprint > block_gas_limit {
                    return TransactionValidationOutcome::Invalid(
                        valid_tx.into_transaction(),
                        InvalidPoolTransactionError::other(
                            BaseTxPoolError::DaFootprintExceedsBlockGasLimit {
                                transaction_da_footprint: da_footprint,
                                block_gas_limit,
                            },
                        ),
                    );
                }
            }

            if !check_cost {
                return TransactionValidationOutcome::Valid {
                    balance,
                    state_nonce,
                    transaction: valid_tx,
                    propagate,
                    bytecode_hash,
                    authorities,
                };
            }

            let encoded = valid_tx.transaction().encoded_2718();

            // Must mirror the execution-side cost in `BaseHandler` (L1 data fee + operator fee
            // post-Isthmus); otherwise operator-fee-underfunded txs get admitted but never execute.
            let spec_id = BaseSpecId::from_timestamp(self.chain_spec(), self.block_timestamp());
            let cost_addition = l1_block_info.tx_cost(
                &encoded,
                U256::from(valid_tx.transaction().gas_limit()),
                spec_id,
            );
            // Reserve the L1 data and operator fees in `cost()` so the pool's cumulative
            // per-sender balance check covers them too. This check only compares one transaction
            // with the on-chain balance; later nonces must also leave room for the fees of earlier
            // ones. Fees are priced at admission and not re-priced when L1 fee parameters change.
            match &mut valid_tx {
                ValidTransaction::Valid(tx)
                | ValidTransaction::ValidWithSidecar { transaction: tx, .. } => {
                    tx.set_l1_operator_fee_reservation(cost_addition)
                }
            }
            let cost = *valid_tx.transaction().cost();

            // Checks for max cost
            if cost > balance {
                return TransactionValidationOutcome::Invalid(
                    valid_tx.into_transaction(),
                    InvalidTransactionError::InsufficientFunds(
                        GotExpected { got: balance, expected: cost }.into(),
                    )
                    .into(),
                );
            }

            return TransactionValidationOutcome::Valid {
                balance,
                state_nonce,
                transaction: valid_tx,
                propagate,
                bytecode_hash,
                authorities,
            };
        }
        outcome
    }
}

impl<Client, Tx, Evm> TransactionValidator for BaseTransactionValidator<Client, Tx, Evm>
where
    Client: ChainSpecProvider<ChainSpec: Upgrades> + StateProviderFactory + BlockReaderIdExt + Sync,
    Tx: EthPoolTransaction + BasePooledTx,
    Evm: ConfigureEvm,
{
    type Transaction = Tx;
    type Block = BlockTy<Evm::Primitives>;

    async fn validate_transaction(
        &self,
        origin: TransactionOrigin,
        transaction: Self::Transaction,
    ) -> TransactionValidationOutcome<Self::Transaction> {
        self.validate_one(origin, transaction).await
    }

    /// Validates the batch in order against one state provider, as reth's
    /// `EthTransactionValidator` does, instead of opening one per transaction.
    async fn validate_transactions(
        &self,
        transactions: impl IntoIterator<Item = (TransactionOrigin, Self::Transaction), IntoIter: Send>
        + Send,
    ) -> Vec<TransactionValidationOutcome<Self::Transaction>> {
        let mut state = None;
        let mut outcomes = Vec::new();
        for (origin, transaction) in transactions {
            outcomes.push(self.validate_one_with_state(origin, transaction, &mut state).await);
        }
        outcomes
    }

    fn on_new_head_block(&self, new_tip_block: &SealedBlock<Self::Block>) {
        self.inner.on_new_head_block(new_tip_block);
        self.update_l1_block_info(new_tip_block.header(), new_tip_block.body().transactions());
    }
}

#[cfg(test)]
mod tests {
    use alloy_consensus::{SignableTransaction, TxEip1559, transaction::SignerRecoverable};
    use alloy_eips::eip2718::Encodable2718;
    use alloy_primitives::{Address, B256, Bytes, TxKind, U256, bytes, hex::decode};
    use alloy_signer::SignerSync;
    use alloy_signer_local::PrivateKeySigner;
    use base_common_chains::ChainConfig;
    use base_common_consensus::{
        AccountChange, BasePrimitives, BaseTransactionSigned, BaseTxEnvelope, Call, Delegation,
        TxBase, TxBaseAccountConfig, TxBaseAccountOwner, TxBaseConfigAuth, TxBaseConstants,
        TxBaseSigned, TxDeposit,
    };
    use base_common_pq::{PqKeyRegistry, PqScheme, PqSigner};
    use base_common_precompiles::ActivationRegistryStorage;
    use base_execution_chainspec::{BaseChainSpec, BaseChainSpecBuilder};
    use base_execution_evm::BaseEvmConfig;
    use base_test_utils::{Account, build_test_genesis_everest};
    use reth_provider::test_utils::{ExtendedAccount, MockEthProvider};
    use reth_transaction_pool::{
        TransactionOrigin, TransactionValidationOutcome, blobstore::InMemoryBlobStore,
        validate::EthTransactionValidatorBuilder,
    };

    use super::*;
    use crate::BasePooledTransaction;

    type TestValidator = BaseTransactionValidator<
        MockEthProvider<BasePrimitives, Arc<BaseChainSpec>>,
        BasePooledTransaction,
        BaseEvmConfig,
    >;

    fn everest_chain_spec() -> Arc<BaseChainSpec> {
        let mut genesis = build_test_genesis_everest();
        genesis.config.chain_id = test_chain_id();
        Arc::new(BaseChainSpec::from_genesis(genesis))
    }

    /// Builds a [`BaseTransactionValidator`] configured against the given chain spec with
    /// no accounts seeded.
    fn build_test_validator_with_spec(chain_spec: Arc<BaseChainSpec>) -> TestValidator {
        let client = MockEthProvider::<BasePrimitives>::new()
            .with_chain_spec(Arc::clone(&chain_spec))
            .with_genesis_block();
        let evm_config = BaseEvmConfig::base(Arc::clone(&chain_spec));
        let inner = EthTransactionValidatorBuilder::new(client, evm_config)
            .no_shanghai()
            .no_cancun()
            .build(InMemoryBlobStore::default());
        BaseTransactionValidator::with_block_info(inner, BaseL1BlockInfo::default())
    }

    /// Builds a [`BaseTransactionValidator`] against an Everest-activated test chain spec with no
    /// accounts seeded. Base transaction admission is fork-gated on Everest, so the structural-gate
    /// tests run with Everest active (at genesis) to exercise the checks past the fork gate.
    fn build_test_validator() -> TestValidator {
        build_test_validator_with_spec(everest_chain_spec())
    }

    /// Builds an Everest-activated validator with a custom encoded transaction-size limit.
    fn build_test_validator_with_max_tx_input_bytes(max_tx_input_bytes: usize) -> TestValidator {
        let chain_spec = everest_chain_spec();
        let client = MockEthProvider::<BasePrimitives>::new()
            .with_chain_spec(Arc::clone(&chain_spec))
            .with_genesis_block();
        let evm_config = BaseEvmConfig::base(Arc::clone(&chain_spec));
        let inner = EthTransactionValidatorBuilder::new(client, evm_config)
            .no_shanghai()
            .no_cancun()
            .with_max_tx_input_bytes(max_tx_input_bytes)
            .build(InMemoryBlobStore::default());
        BaseTransactionValidator::with_block_info(inner, BaseL1BlockInfo::default())
    }

    /// Everest plus the genesis-only Zenith upgrade, which activates
    /// `PqTransactionAuth`.
    fn zenith_chain_spec() -> Arc<BaseChainSpec> {
        let mut genesis = build_test_genesis_everest();
        genesis.config.chain_id = test_chain_id();
        genesis.config.extra_fields.get_mut("base").expect("Everest genesis has base upgrades")["zenith"] =
            0.into();
        Arc::new(BaseChainSpec::from_genesis(genesis))
    }

    /// Builds an Everest-activated validator with one canonical account seeded.
    fn build_test_validator_with_account(
        address: Address,
        account: ExtendedAccount,
    ) -> TestValidator {
        build_test_validator_with_spec_and_account(everest_chain_spec(), address, account)
    }

    /// Builds a validator against `chain_spec` with one canonical account seeded.
    fn build_test_validator_with_spec_and_account(
        chain_spec: Arc<BaseChainSpec>,
        address: Address,
        account: ExtendedAccount,
    ) -> TestValidator {
        let client = MockEthProvider::<BasePrimitives>::new()
            .with_chain_spec(Arc::clone(&chain_spec))
            .with_genesis_block();
        client.add_account(address, account);
        let evm_config = BaseEvmConfig::base(Arc::clone(&chain_spec));
        let inner = EthTransactionValidatorBuilder::new(client, evm_config)
            .no_shanghai()
            .no_cancun()
            .build(InMemoryBlobStore::default());
        BaseTransactionValidator::with_block_info(inner, BaseL1BlockInfo::default())
    }

    /// Returns the chain id the [`build_test_validator`] is configured against.
    fn test_chain_id() -> u64 {
        ChainConfig::mainnet().chain_id
    }

    fn balance_diff(address: Address, balance: u64) -> crate::AccountStateDiff {
        crate::AccountStateDiff {
            address,
            balance: Some(U256::from(balance)),
            nonce: None,
            code_changed: false,
            changed_slots: Vec::new(),
        }
    }

    /// An allowlisted payer seeds a balance book on first admission, so a
    /// balance change after its validation advances the generation: an
    /// admission validated against the old balance re-validates instead of
    /// seeding a stale book. An allowlisted payer with no validation since its
    /// last balance change must not advance it, and neither must any other
    /// payer, so balance churn does not bounce unrelated admissions.
    #[test]
    fn allowlisted_payer_balance_diff_advances_generation_only_after_validation() {
        let allowlisted = Address::repeat_byte(7);
        let validator = build_test_validator().with_allowlisted_payers([allowlisted]);
        let before = validator.limit_class_generation();
        validator.invalidate_limit_classes(&[balance_diff(allowlisted, 1)]);
        assert_eq!(validator.limit_class_generation(), before, "idle payer");

        validator.allowlisted_validations.write().insert(allowlisted);
        validator.invalidate_limit_classes(&[balance_diff(Address::repeat_byte(8), 2)]);
        assert_eq!(validator.limit_class_generation(), before, "another payer");

        validator.invalidate_limit_classes(&[balance_diff(allowlisted, 2)]);
        let after = validator.limit_class_generation();
        assert!(after > before, "a validated payer's balance change advances the generation");

        validator.invalidate_limit_classes(&[balance_diff(allowlisted, 3)]);
        assert_eq!(
            validator.limit_class_generation(),
            after,
            "the record is consumed; churn without a new validation does not advance it"
        );
    }

    /// Validation classifies an allowlisted payer so admission can count and
    /// book it.
    #[test]
    fn validation_classifies_allowlisted_payers() {
        let signer = PrivateKeySigner::random();
        let sender = signer.address();
        let tx = TxBase { gas_limit: 100_000, ..minimal_valid_eoa_tx() };
        let signature = signer.sign_hash_sync(&tx.sender_signature_hash()).unwrap();
        let signed =
            TxBaseSigned::new(tx, Bytes::from(signature.as_bytes().to_vec()), Bytes::new());
        let funded = ExtendedAccount::new(0, U256::from(1_000_000_000_000u64));

        let ordinary = build_test_validator_with_account(sender, funded.clone())
            .validate_base_tx_full(&signed)
            .unwrap();
        assert!(!ordinary.payer_allowlisted);
        let validator =
            build_test_validator_with_account(sender, funded).with_allowlisted_payers([sender]);
        let allowlisted = validator.validate_base_tx_full(&signed).unwrap();
        assert!(allowlisted.payer_allowlisted, "the self-paying sender is its own payer");
        assert!(
            validator.allowlisted_validations.write().remove(&sender),
            "validation records the allowlisted payer for balance-diff invalidation"
        );
    }

    /// Signs `tx` as an EOA-path Base transaction and returns the resulting
    /// [`TxBaseSigned`] with a valid 65-byte secp256k1 `sender_auth`.
    fn sign_eoa_base_tx(tx: TxBase) -> TxBaseSigned {
        let signer = PrivateKeySigner::random();
        let signature = signer.sign_hash_sync(&tx.sender_signature_hash()).unwrap();
        let sig_bytes: Bytes = signature.as_bytes().to_vec().into();
        TxBaseSigned::new(tx, sig_bytes, Bytes::new())
    }

    /// Returns a minimal, structurally valid EOA-path [`TxBase`] bound to the
    /// test chain. `sender` is left as `None` so the EOA recovery path is exercised.
    fn minimal_valid_eoa_tx() -> TxBase {
        TxBase {
            chain_id: test_chain_id(),
            sender: None,
            nonce_key: U256::ZERO,
            nonce_sequence: 1,
            valid_after: 0,
            valid_before: 0,
            max_priority_fee_per_gas: 0,
            max_fee_per_gas: 1_000,
            gas_limit: 50_000,
            account_changes: Vec::new(),
            calls: Vec::new(),
            metadata: Bytes::new(),
            payer: None,
        }
    }

    /// Maps a shared structural check to the pool's rejection, as admission does.
    fn structural(
        result: Result<(), TxBaseStructuralError>,
    ) -> Result<(), InvalidPoolTransactionError> {
        result.map_err(TestValidator::map_structural_error)
    }

    /// Helper: assert structural validation returns `Invalid` with `TxTypeNotSupported`.
    #[track_caller]
    fn assert_unsupported(result: Result<(), InvalidPoolTransactionError>) {
        match result {
            Err(InvalidPoolTransactionError::Consensus(
                InvalidTransactionError::TxTypeNotSupported,
            )) => {}
            other => panic!("expected TxTypeNotSupported, got {other:?}"),
        }
    }

    /// Helper: assert structural validation returns `Invalid` with `ChainIdMismatch`.
    #[track_caller]
    fn assert_chain_id_mismatch(result: Result<(), InvalidPoolTransactionError>) {
        match result {
            Err(InvalidPoolTransactionError::Consensus(
                InvalidTransactionError::ChainIdMismatch,
            )) => {}
            other => panic!("expected ChainIdMismatch, got {other:?}"),
        }
    }

    /// Helper: assert structural validation returns `Invalid` with `TipAboveFeeCap`.
    #[track_caller]
    fn assert_tip_above_fee_cap(result: Result<(), InvalidPoolTransactionError>) {
        match result {
            Err(InvalidPoolTransactionError::Consensus(
                InvalidTransactionError::TipAboveFeeCap,
            )) => {}
            other => panic!("expected TipAboveFeeCap, got {other:?}"),
        }
    }

    /// Helper: assert a structural (`()`-returning) validation failed with a
    /// named [`BaseTxPoolError::TxBaseValidation`] reason.
    #[track_caller]
    fn assert_structural_reason(
        result: Result<(), InvalidPoolTransactionError>,
        expected: &'static str,
    ) {
        match result {
            Err(InvalidPoolTransactionError::Other(error)) => {
                match error.as_any().downcast_ref::<BaseTxPoolError>() {
                    Some(BaseTxPoolError::TxBaseValidation { reason }) => {
                        assert_eq!(*reason, expected);
                    }
                    other => panic!("expected TxBaseValidation, got {other:?}"),
                }
            }
            other => panic!("expected TxBaseValidation, got {other:?}"),
        }
    }

    #[track_caller]
    fn assert_base_tx_validation_reason(
        result: Result<TxBaseValidationState, InvalidPoolTransactionError>,
        expected: &'static str,
    ) {
        match result {
            Err(InvalidPoolTransactionError::Other(error)) => {
                match error.as_any().downcast_ref::<BaseTxPoolError>() {
                    Some(BaseTxPoolError::TxBaseValidation { reason }) => {
                        assert_eq!(*reason, expected);
                    }
                    other => panic!("expected TxBaseValidation, got {other:?}"),
                }
            }
            other => panic!("expected TxBaseValidation, got {other:?}"),
        }
    }

    #[test]
    fn accepts_base_tx_with_minimum_valid_eoa_shape() {
        let validator = build_test_validator();
        let signed = sign_eoa_base_tx(minimal_valid_eoa_tx());
        assert!(validator.validate_base_tx_structural(&signed).is_ok());
    }

    #[test]
    fn accepts_base_tx_at_encoded_size_limit() {
        let signed = sign_eoa_base_tx(minimal_valid_eoa_tx());
        let validator = build_test_validator_with_max_tx_input_bytes(signed.encode_2718_len());

        assert!(validator.validate_base_tx_structural(&signed).is_ok());
    }

    #[test]
    fn rejects_base_tx_over_encoded_size_limit() {
        let signed = sign_eoa_base_tx(minimal_valid_eoa_tx());
        let size = signed.encode_2718_len();
        let limit = size - 1;
        let validator = build_test_validator_with_max_tx_input_bytes(limit);

        assert!(matches!(
            validator.validate_base_tx_structural(&signed),
            Err(InvalidPoolTransactionError::OversizedData {
                size: rejected_size,
                limit: rejected_limit,
            }) if rejected_size == size && rejected_limit == limit
        ));
    }

    #[test]
    fn rejects_constructed_base_tx_over_call_phase_limit() {
        let validator = build_test_validator();
        let tx = TxBase {
            calls: vec![Vec::new(); TxBaseConstants::MAX_CALL_PHASES_PER_TX + 1],
            ..minimal_valid_eoa_tx()
        };
        let signed = sign_eoa_base_tx(tx);

        assert_structural_reason(
            validator.validate_base_tx_structural(&signed),
            "call phase count exceeds maximum",
        );
    }

    /// The call phase cap is a cheap shape check, so it rejects before the fork
    /// gate and before any signature recovery is attempted.
    #[test]
    fn call_phase_cap_rejects_before_fork_gate_and_signature_recovery() {
        let pre_everest = BaseChainSpecBuilder::base_mainnet().cobalt_activated().build();
        let tx = TxBase {
            calls: vec![Vec::new(); TxBaseConstants::MAX_CALL_PHASES_PER_TX + 1],
            ..minimal_valid_eoa_tx()
        };
        let unrecoverable = TxBaseSigned::new(tx, Bytes::from(vec![0xff; 65]), Bytes::new());

        for validator in
            [build_test_validator(), build_test_validator_with_spec(Arc::new(pre_everest))]
        {
            assert_structural_reason(
                validator.validate_base_tx_structural(&unrecoverable),
                "call phase count exceeds maximum",
            );
        }
    }

    #[test]
    fn rejects_base_tx_before_everest_activation() {
        // Cobalt alone does not open the Base transaction gate.
        let chain_spec = BaseChainSpecBuilder::base_mainnet().cobalt_activated().build();
        let validator = build_test_validator_with_spec(Arc::new(chain_spec));
        let signed = sign_eoa_base_tx(minimal_valid_eoa_tx());
        assert_unsupported(validator.validate_base_tx_structural(&signed));
    }

    #[test]
    fn structural_base_tx_validation_is_origin_independent() {
        let validator = build_test_validator();
        let signed = sign_eoa_base_tx(minimal_valid_eoa_tx());
        assert!(validator.validate_base_tx_structural(&signed).is_ok());
    }

    #[test]
    fn rejects_base_tx_with_wrong_chain_id() {
        let validator = build_test_validator();
        let tx = TxBase { chain_id: test_chain_id() + 1, ..minimal_valid_eoa_tx() };
        let signed = sign_eoa_base_tx(tx);
        assert_chain_id_mismatch(validator.validate_base_tx_structural(&signed));
    }

    #[test]
    fn rejects_base_tx_with_tip_above_fee_cap() {
        let validator = build_test_validator();
        let tx = TxBase {
            max_fee_per_gas: 100,
            max_priority_fee_per_gas: 200,
            ..minimal_valid_eoa_tx()
        };
        let signed = sign_eoa_base_tx(tx);
        assert_tip_above_fee_cap(validator.validate_base_tx_structural(&signed));
    }

    #[test]
    fn rejects_base_tx_with_zero_gas_limit() {
        let validator = build_test_validator();
        let tx = TxBase { gas_limit: 0, ..minimal_valid_eoa_tx() };
        let signed = sign_eoa_base_tx(tx);
        assert!(matches!(
            validator.validate_base_tx_structural(&signed),
            Err(InvalidPoolTransactionError::Consensus(InvalidTransactionError::GasTooLow))
        ));
    }

    #[test]
    fn rejects_base_tx_with_zero_fee_cap() {
        let validator = build_test_validator();
        let tx = TxBase { max_fee_per_gas: 0, ..minimal_valid_eoa_tx() };
        let signed = sign_eoa_base_tx(tx);
        assert!(matches!(
            validator.validate_base_tx_structural(&signed),
            Err(InvalidPoolTransactionError::Consensus(InvalidTransactionError::FeeCapTooLow))
        ));
    }

    #[test]
    fn rejects_base_tx_nonce_free_without_expiry() {
        let validator = build_test_validator();
        let tx = TxBase {
            nonce_key: TxBaseConstants::NONCE_KEY_MAX,
            nonce_sequence: 0,
            valid_before: 0,
            ..minimal_valid_eoa_tx()
        };
        let signed = sign_eoa_base_tx(tx);
        assert_structural_reason(
            validator.validate_base_tx_structural(&signed),
            "nonce-free transaction must set a non-zero valid_before and a zero nonce sequence",
        );
    }

    #[test]
    fn rejects_base_tx_nonce_free_with_nonzero_sequence() {
        let validator = build_test_validator();
        let tx = TxBase {
            nonce_key: TxBaseConstants::NONCE_KEY_MAX,
            nonce_sequence: 1,
            valid_before: 5,
            ..minimal_valid_eoa_tx()
        };
        let signed = sign_eoa_base_tx(tx);
        assert_structural_reason(
            validator.validate_base_tx_structural(&signed),
            "nonce-free transaction must set a non-zero valid_before and a zero nonce sequence",
        );
    }

    #[test]
    fn rejects_base_tx_nonce_free_already_expired() {
        // Advance the validator's tracked block timestamp to a realistic clock
        // (now_ms = 1_700_000_100_000) so `valid_before` (a millisecond value one
        // second in the past) is strictly elapsed. Both values are >=
        // TIMESTAMP_MS_THRESHOLD, so normalization is a no-op and this exercises
        // the raw expiry comparison.
        let validator = build_test_validator();
        let header = alloy_consensus::Header { timestamp: 1_700_000_100, ..Default::default() };
        validator.update_l1_block_info::<_, TxEip1559>(&header, &[]);
        let tx = TxBase {
            nonce_key: TxBaseConstants::NONCE_KEY_MAX,
            nonce_sequence: 0,
            valid_before: 1_700_000_099_000,
            ..minimal_valid_eoa_tx()
        };
        let signed = sign_eoa_base_tx(tx);
        assert_structural_reason(
            validator.validate_base_tx_structural(&signed),
            "nonce-free transaction validity window has elapsed",
        );
    }

    #[test]
    fn base_tx_window_uses_the_head_block_millisecond_clock() {
        // The head block is 400 ms past its whole second, so a `valid_before`
        // 100 ms past that second has already elapsed.
        let timestamp = 1_700_000_000;
        let header = alloy_consensus::Header { timestamp, ..Default::default() };
        let block_transactions: [BaseTransactionSigned; 2] = [
            TxDeposit::default().into(),
            BaseTimeUpdateTx::new(400).unwrap().into_deposit_tx(1).into_inner().into(),
        ];
        let tx = TxBase {
            nonce_key: TxBaseConstants::NONCE_KEY_MAX,
            nonce_sequence: 0,
            valid_before: timestamp * 1_000 + 100,
            ..minimal_valid_eoa_tx()
        };
        let signed = sign_eoa_base_tx(tx);

        let validator = build_test_validator();
        validator.update_l1_block_info(&header, &block_transactions);
        assert_eq!(validator.block_timestamp_ms(), timestamp * 1_000 + 400);
        assert_structural_reason(
            validator.validate_base_tx_structural(&signed),
            "nonce-free transaction validity window has elapsed",
        );

        // Before Denim there is no `BaseTime` update, so the clock stays on the
        // whole second.
        let pre_denim = BaseChainSpecBuilder::base_mainnet().cobalt_activated().build();
        let validator = build_test_validator_with_spec(Arc::new(pre_denim));
        validator.update_l1_block_info(&header, &block_transactions);
        assert_eq!(validator.block_timestamp_ms(), timestamp * 1_000);
    }

    #[test]
    fn rejects_base_tx_nonce_free_not_yet_valid() {
        // Realistic millisecond clock (both bounds >= TIMESTAMP_MS_THRESHOLD, so
        // normalization is a no-op). A future `valid_after` opens the window
        // later, so the nonce-free branch must reject with `NotYetValid` before
        // the expiry checks (which `validate_timestamp` evaluates afterward).
        let validator = build_test_validator();
        let header = alloy_consensus::Header { timestamp: 1_700_000_000, ..Default::default() };
        validator.update_l1_block_info::<_, TxEip1559>(&header, &[]);
        let now_ms = 1_700_000_000_000;
        let tx = TxBase {
            nonce_key: TxBaseConstants::NONCE_KEY_MAX,
            nonce_sequence: 0,
            valid_after: now_ms + 50_000,
            valid_before: now_ms + 60_000,
            ..minimal_valid_eoa_tx()
        };
        let signed = sign_eoa_base_tx(tx);
        assert_structural_reason(
            validator.validate_base_tx_structural(&signed),
            "transaction is not yet valid",
        );
    }

    #[test]
    fn rejects_base_tx_nonce_bearing_not_yet_valid() {
        // Sequenced (nonce-bearing) transaction on a realistic millisecond clock
        // with a future `valid_after` (>= TIMESTAMP_MS_THRESHOLD, so normalization
        // is a no-op): the else-branch of `validate_timestamp` must reject with
        // `NotYetValid`.
        let validator = build_test_validator();
        let header = alloy_consensus::Header { timestamp: 1_700_000_000, ..Default::default() };
        validator.update_l1_block_info::<_, TxEip1559>(&header, &[]);
        let now_ms = 1_700_000_000_000;
        let tx = TxBase { valid_after: now_ms + 50_000, ..minimal_valid_eoa_tx() };
        let signed = sign_eoa_base_tx(tx);
        assert_structural_reason(
            validator.validate_base_tx_structural(&signed),
            "transaction is not yet valid",
        );
    }

    #[test]
    fn rejects_base_tx_nonce_free_expiry_too_far_in_future() {
        // Seed a realistic millisecond clock and place `valid_before` exactly one
        // millisecond past the admission-window edge (`now_ms +
        // NONCE_FREE_MAX_EXPIRY_WINDOW`). Both bounds are >= TIMESTAMP_MS_THRESHOLD
        // so normalization is a no-op; this exercises the true edge+1 rejection,
        // the mirror of `accepts_base_tx_nonce_free_at_expiry_window_edge`.
        let validator = build_test_validator();
        let header = alloy_consensus::Header { timestamp: 1_700_000_000, ..Default::default() };
        validator.update_l1_block_info::<_, TxEip1559>(&header, &[]);
        let now_ms = 1_700_000_000_000;
        let tx = TxBase {
            nonce_key: TxBaseConstants::NONCE_KEY_MAX,
            nonce_sequence: 0,
            valid_before: now_ms + TxBaseConstants::NONCE_FREE_MAX_EXPIRY_WINDOW + 1,
            ..minimal_valid_eoa_tx()
        };
        let signed = sign_eoa_base_tx(tx);
        assert_structural_reason(
            validator.validate_base_tx_structural(&signed),
            "nonce-free transaction validity window exceeds the admission window",
        );
    }

    #[test]
    fn accepts_base_tx_nonce_free_at_expiry_window_edge() {
        // Seed a realistic millisecond clock and place `valid_before` exactly at
        // the admission-window edge (`now_ms + NONCE_FREE_MAX_EXPIRY_WINDOW`).
        // Both bounds are >= TIMESTAMP_MS_THRESHOLD so normalization is a no-op;
        // this checks the inclusive edge in true milliseconds.
        let validator = build_test_validator();
        let header = alloy_consensus::Header { timestamp: 1_700_000_000, ..Default::default() };
        validator.update_l1_block_info::<_, TxEip1559>(&header, &[]);
        let now_ms = 1_700_000_000_000;
        let tx = TxBase {
            nonce_key: TxBaseConstants::NONCE_KEY_MAX,
            nonce_sequence: 0,
            valid_before: now_ms + TxBaseConstants::NONCE_FREE_MAX_EXPIRY_WINDOW,
            ..minimal_valid_eoa_tx()
        };
        let signed = sign_eoa_base_tx(tx);
        assert!(validator.validate_base_tx_structural(&signed).is_ok());
    }

    #[test]
    fn rejects_base_tx_with_invalid_sender_auth_length_eoa_path() {
        // EOA path requires exactly 65 bytes; anything else is rejected.
        let tx = minimal_valid_eoa_tx();
        let signed = TxBaseSigned::new(tx, Bytes::from_static(&[0u8; 32]), Bytes::new());
        assert_unsupported(structural(TxBaseStructure::validate_sender_auth(&signed)));
    }

    #[test]
    fn rejects_base_tx_with_empty_sender_auth() {
        let tx = minimal_valid_eoa_tx();
        let signed = TxBaseSigned::new(tx, Bytes::new(), Bytes::new());
        assert_unsupported(structural(TxBaseStructure::validate_sender_auth(&signed)));
    }

    // A named sender must not select the reserved `address(0)` authenticator.
    #[test]
    fn rejects_base_tx_named_sender_with_reserved_authenticator() {
        let tx = TxBase { sender: Some(Address::repeat_byte(0xaa)), ..minimal_valid_eoa_tx() };
        let auth = Bytes::from(Address::ZERO.to_vec());
        let signed = TxBaseSigned::new(tx, auth, Bytes::new());
        assert_unsupported(structural(TxBaseStructure::validate_sender_auth(&signed)));
    }

    #[test]
    fn rejects_base_tx_named_sender_with_short_auth() {
        let tx = TxBase { sender: Some(Address::repeat_byte(0xaa)), ..minimal_valid_eoa_tx() };
        let signed = TxBaseSigned::new(tx, Bytes::from_static(&[0u8; 5]), Bytes::new());
        assert_unsupported(structural(TxBaseStructure::validate_sender_auth(&signed)));
    }

    #[test]
    fn rejects_base_tx_payer_present_without_auth() {
        let tx = TxBase { payer: Some(Address::repeat_byte(0x11)), ..minimal_valid_eoa_tx() };
        let signed = TxBaseSigned::new(tx, Bytes::from_static(&[0u8; 65]), Bytes::new());
        assert_unsupported(structural(TxBaseStructure::validate_payer_auth(&signed)));
    }

    #[test]
    fn rejects_base_tx_payer_absent_with_auth() {
        let tx = minimal_valid_eoa_tx();
        let signed =
            TxBaseSigned::new(tx, Bytes::from_static(&[0u8; 65]), Bytes::from_static(&[0u8; 20]));
        assert_unsupported(structural(TxBaseStructure::validate_payer_auth(&signed)));
    }

    #[test]
    fn rejects_base_tx_payer_authenticator_reserved() {
        let tx = TxBase { payer: Some(Address::repeat_byte(0x11)), ..minimal_valid_eoa_tx() };
        let signed = TxBaseSigned::new(
            tx,
            Bytes::from_static(&[0u8; 65]),
            Bytes::from(Address::ZERO.to_vec()),
        );
        assert_unsupported(structural(TxBaseStructure::validate_payer_auth(&signed)));
    }

    /// A named sender or named payer selecting an authenticator other than the
    /// native secp256k1 one is an unsupported transaction type.
    #[test]
    fn non_k1_authenticator_is_unsupported() {
        let mut other_auth = Address::repeat_byte(0x05).to_vec();
        other_auth.extend_from_slice(&[0u8; 64]);
        let sender = TxBase { sender: Some(Address::repeat_byte(0xaa)), ..minimal_valid_eoa_tx() };
        let sender = TxBaseSigned::new(sender, Bytes::from(other_auth.clone()), Bytes::new());
        let payer = TxBase { payer: Some(Address::repeat_byte(0xbb)), ..minimal_valid_eoa_tx() };
        let payer =
            TxBaseSigned::new(payer, Bytes::from_static(&[0u8; 65]), Bytes::from(other_auth));

        for signed in [sender, payer] {
            assert_unsupported(build_test_validator().validate_base_tx_structural(&signed));
        }
    }

    #[test]
    fn accepts_base_tx_with_one_delegation() {
        let tx = TxBase {
            account_changes: vec![AccountChange::Delegation(Delegation {
                target: Address::repeat_byte(0x11),
            })],
            ..minimal_valid_eoa_tx()
        };
        assert!(
            structural(TxBaseStructure::validate_account_changes(&sign_eoa_base_tx(tx))).is_ok()
        );
    }

    #[test]
    fn rejects_base_tx_multiple_delegations() {
        let tx = TxBase {
            account_changes: vec![
                AccountChange::Delegation(Delegation { target: Address::repeat_byte(0x11) }),
                AccountChange::Delegation(Delegation { target: Address::repeat_byte(0x22) }),
            ],
            ..minimal_valid_eoa_tx()
        };
        assert_unsupported(structural(TxBaseStructure::validate_account_changes(
            &sign_eoa_base_tx(tx),
        )));
    }

    /// L1 attribute deposit calldata that activates Isthmus and seeds a non-zero
    /// `operator_fee_scalar`/`operator_fee_constant`. Mirrors the fixture used by
    /// `parse_l1_info_isthmus` in `crates/execution/evm/src/l1.rs`.
    const ISTHMUS_L1_INFO_DATA_HEX: &str = concat!(
        "098999be00000558000c5fc500000000000000030000000067a9f765",
        "0000000000000029000000000000000000000000000000000000000000000000",
        "00000000006a6d090000000000000000000000000000000000000000000000000000000000000001",
        "72fcc8e8886636bdbe96ba0e4baab67ea7e7811633f52b52e8cf7a5123213b6f",
        "000000000000000000000000d3f2c5afb2d76f5579f326b0cd7da5f5a4126c35",
        "00004e2000000000000001f4",
    );

    /// Regression test for `HackerOne` #74725.
    ///
    /// Asserts that the txpool affordability check accounts for the post-Isthmus operator fee, so a
    /// sender funded only for `tx.cost + l1_data_fee` (but not the additional operator fee) is
    /// rejected at admission instead of being accepted and later failing during execution with
    /// `LackOfFundForMaxFee`.
    #[tokio::test]
    async fn rejects_tx_underfunded_for_operator_fee_post_isthmus() {
        let chain_config = ChainConfig::mainnet();
        let chain_spec = Arc::new(BaseChainSpec::mainnet());

        let signer = Account::Alice.signer();
        let sender = signer.address();
        let tx = TxEip1559 {
            chain_id: chain_config.chain_id,
            nonce: 0,
            gas_limit: 50_000,
            max_fee_per_gas: 1_000,
            max_priority_fee_per_gas: 0,
            to: TxKind::Call(Address::random()),
            value: U256::ZERO,
            access_list: Default::default(),
            input: bytes!("FACADE"),
        };
        let gas_limit = tx.gas_limit;
        let signature = signer.sign_hash_sync(&tx.signature_hash()).unwrap();
        let envelope = BaseTxEnvelope::Eip1559(tx.into_signed(signature));
        let recovered_tx = envelope.clone().try_into_recovered().unwrap();
        let encoded = recovered_tx.encoded_2718();

        let isthmus_data = decode(ISTHMUS_L1_INFO_DATA_HEX).expect("valid hex fixture");
        let mut l1_block_info = base_execution_evm::parse_l1_info(&isthmus_data).unwrap();
        let l1_only_cost = base_execution_evm::RethL1BlockInfo::l1_tx_data_fee(
            &mut l1_block_info,
            Arc::clone(&chain_spec),
            chain_config.isthmus_timestamp,
            &encoded,
            false,
        )
        .unwrap();
        let full_additional_cost = l1_block_info.tx_cost(
            &encoded,
            U256::from(gas_limit),
            BaseSpecId::from_timestamp(Arc::clone(&chain_spec), chain_config.isthmus_timestamp),
        );
        let base_tx_cost = U256::from(envelope.value()).saturating_add(U256::from(
            envelope.max_fee_per_gas().saturating_mul(envelope.gas_limit() as u128),
        ));
        let balance = base_tx_cost.saturating_add(l1_only_cost);

        assert!(
            full_additional_cost > l1_only_cost,
            "fixture must produce a non-zero operator fee post-Isthmus"
        );
        assert!(
            base_tx_cost.saturating_add(full_additional_cost) > balance,
            "balance must be insufficient once the operator fee is included"
        );

        let client = MockEthProvider::<BasePrimitives>::new()
            .with_chain_spec(Arc::clone(&chain_spec))
            .with_genesis_block();
        client.add_account(sender, ExtendedAccount::new(0, balance));
        let evm_config = BaseEvmConfig::base(Arc::clone(&chain_spec));
        let inner = EthTransactionValidatorBuilder::new(client, evm_config)
            .no_shanghai()
            .no_cancun()
            .build(InMemoryBlobStore::default());
        let validator =
            BaseTransactionValidator::with_block_info(inner, BaseL1BlockInfo::default());

        let header = alloy_consensus::Header {
            timestamp: chain_config.isthmus_timestamp,
            ..Default::default()
        };
        let l1_info_tx: BaseTransactionSigned = TxDeposit {
            source_hash: Default::default(),
            from: Address::ZERO,
            to: TxKind::Create,
            mint: 0,
            value: U256::ZERO,
            gas_limit: 0,
            is_system_transaction: false,
            input: isthmus_data.into(),
        }
        .into();
        validator.update_l1_block_info(&header, &[l1_info_tx]);

        let pooled_tx: BasePooledTransaction =
            BasePooledTransaction::new(recovered_tx, envelope.encode_2718_len());
        let outcome = validator.validate_one(TransactionOrigin::External, pooled_tx).await;

        match outcome {
            TransactionValidationOutcome::Invalid(_, err) => {
                assert!(
                    matches!(
                        err,
                        InvalidPoolTransactionError::Consensus(
                            InvalidTransactionError::InsufficientFunds(_)
                        )
                    ),
                    "expected InsufficientFunds, got: {err:?}"
                );
            }
            other => panic!(
                "expected operator-fee-underfunded tx to be rejected at admission, got {other:?}"
            ),
        }
    }

    #[test]
    fn base_tx_payer_max_cost_includes_l1_and_operator_fees() {
        let chain_config = ChainConfig::mainnet();
        let chain_spec = everest_chain_spec();
        let signer = PrivateKeySigner::random();
        let sender = signer.address();
        let tx = minimal_valid_eoa_tx();
        let signature = signer.sign_hash_sync(&tx.sender_signature_hash()).unwrap();
        let signed =
            TxBaseSigned::new(tx, Bytes::from(signature.as_bytes().to_vec()), Bytes::new());

        let client = MockEthProvider::<BasePrimitives>::new()
            .with_chain_spec(Arc::clone(&chain_spec))
            .with_genesis_block();
        client
            .add_account(sender, ExtendedAccount::new(0, U256::from(1_000_000_000_000_000_000u64)));
        let evm_config = BaseEvmConfig::base(Arc::clone(&chain_spec));
        let inner = EthTransactionValidatorBuilder::new(client, evm_config)
            .no_shanghai()
            .no_cancun()
            .build(InMemoryBlobStore::default());
        let validator: TestValidator =
            BaseTransactionValidator::with_block_info(inner, BaseL1BlockInfo::default());

        let isthmus_data = decode(ISTHMUS_L1_INFO_DATA_HEX).expect("valid hex fixture");
        let header = alloy_consensus::Header {
            timestamp: chain_config.isthmus_timestamp,
            ..Default::default()
        };
        let l1_info_tx: BaseTransactionSigned = TxDeposit {
            source_hash: Default::default(),
            from: Address::ZERO,
            to: TxKind::Create,
            mint: 0,
            value: U256::ZERO,
            gas_limit: 0,
            is_system_transaction: false,
            input: isthmus_data.clone().into(),
        }
        .into();
        validator.update_l1_block_info(&header, &[l1_info_tx]);

        let state =
            validator.validate_base_tx_full(&signed).expect("valid funded Base transaction tx");
        let encoded = validator.base_tx_encoded(&signed);
        // Self-pay: no payer authentication gas.
        let max_gas = FeeCheck::max_chargeable_gas(signed.tx().gas_limit, 0);
        let gas_charge =
            FeeCheck::max_fee_charge(signed.tx().gas_limit, 0, signed.tx().max_fee_per_gas);
        let spec_id = BaseSpecId::from_timestamp(&chain_spec, chain_config.isthmus_timestamp);
        let mut l1_block_info = base_execution_evm::parse_l1_info(&isthmus_data).unwrap();
        let additional_fees = l1_block_info.tx_cost(&encoded, U256::from(max_gas), spec_id);

        assert!(!additional_fees.is_zero(), "fixture must charge L1/operator fees");
        assert_eq!(state.payer_max_cost, gas_charge.saturating_add(additional_fees));
        assert_eq!(state.manifest.payer_max_cost(), state.payer_max_cost);
    }

    /// Admission reserves only the transaction's fees: call value is not
    /// reserved, so a call worth more than the sender's balance is admitted as
    /// long as the payer can cover the fees.
    #[test]
    fn base_tx_admission_ignores_call_value() {
        const BALANCE: u64 = 1_000_000_000_000;
        let signer = PrivateKeySigner::random();
        let sender = signer.address();
        let recipient = Address::repeat_byte(0xee);
        let signed_with_value = |value: U256| {
            let tx = TxBase {
                gas_limit: 100_000,
                calls: vec![vec![Call { to: recipient, value, data: Bytes::new() }]],
                ..minimal_valid_eoa_tx()
            };
            let signature = signer.sign_hash_sync(&tx.sender_signature_hash()).unwrap();
            TxBaseSigned::new(tx, Bytes::from(signature.as_bytes().to_vec()), Bytes::new())
        };
        let validator =
            build_test_validator_with_account(sender, ExtendedAccount::new(0, U256::from(BALANCE)));

        let without_value = validator
            .validate_base_tx_full(&signed_with_value(U256::ZERO))
            .expect("fees are affordable");
        let with_value = validator
            .validate_base_tx_full(&signed_with_value(U256::from(BALANCE) * U256::from(10)))
            .expect("call value beyond the balance does not block admission");
        assert_eq!(with_value.payer_max_cost, without_value.payer_max_cost);
        assert_eq!(with_value.manifest.payer_max_cost(), with_value.payer_max_cost);
    }

    /// EIP-7825 bounds `gas_limit` plus payer authentication at admission, as
    /// at execution.
    #[test]
    fn base_tx_gas_above_the_per_transaction_cap_is_rejected() {
        let signer = PrivateKeySigner::random();
        let sender = signer.address();
        let signed_with_gas = |gas_limit: u64| {
            let tx = TxBase { gas_limit, ..minimal_valid_eoa_tx() };
            let signature = signer.sign_hash_sync(&tx.sender_signature_hash()).unwrap();
            TxBaseSigned::new(tx, Bytes::from(signature.as_bytes().to_vec()), Bytes::new())
        };
        let validator = build_test_validator_with_account(
            sender,
            ExtendedAccount::new(0, U256::from(u64::MAX) * U256::from(u64::MAX)),
        );

        validator
            .validate_base_tx_full(&signed_with_gas(MAX_TX_GAS_LIMIT_OSAKA))
            .expect("gas at the cap is admitted");
        let err = validator
            .validate_base_tx_full(&signed_with_gas(MAX_TX_GAS_LIMIT_OSAKA + 1))
            .expect_err("gas above the cap is rejected");
        assert!(
            matches!(
                err,
                InvalidPoolTransactionError::Consensus(InvalidTransactionError::GasLimitTooHigh)
            ),
            "expected GasLimitTooHigh, got {err:?}"
        );
    }

    #[test]
    fn expiry_deadline_is_the_last_valid_block_millisecond() {
        let chain_spec = everest_chain_spec();
        let signer = PrivateKeySigner::random();
        // Realistic seconds clock; `now * 1000` stays >= TIMESTAMP_MS_THRESHOLD so
        // the millisecond `valid_before` bounds below are not re-scaled by
        // normalization.
        let now = 1_700_000_000;
        let client = MockEthProvider::<BasePrimitives>::new()
            .with_chain_spec(Arc::clone(&chain_spec))
            .with_genesis_block();
        client.add_account(
            signer.address(),
            ExtendedAccount::new(0, U256::from(1_000_000_000_000_000_000u64)),
        );
        let evm_config = BaseEvmConfig::base(Arc::clone(&chain_spec));
        let inner = EthTransactionValidatorBuilder::new(client, evm_config)
            .no_shanghai()
            .no_cancun()
            .build(InMemoryBlobStore::default());
        let validator: TestValidator =
            BaseTransactionValidator::with_block_info(inner, BaseL1BlockInfo::default());
        let header = alloy_consensus::Header { timestamp: now, ..Default::default() };
        validator.update_l1_block_info::<_, TxEip1559>(&header, &[]);

        // A sub-second nonce-bearing bound is inclusive. A nonce-free bound at the
        // admission-window edge is exclusive, so the deadline is one millisecond
        // earlier.
        let nonce_free_valid_before = now * 1000 + TxBaseConstants::NONCE_FREE_MAX_EXPIRY_WINDOW;
        for (nonce_key, valid_before, deadline) in [
            (U256::ZERO, now * 1000 + 1_300, now * 1000 + 1_300),
            (TxBaseConstants::NONCE_KEY_MAX, nonce_free_valid_before, nonce_free_valid_before - 1),
        ] {
            let tx =
                TxBase { nonce_key, nonce_sequence: 0, valid_before, ..minimal_valid_eoa_tx() };
            let signature = signer.sign_hash_sync(&tx.sender_signature_hash()).unwrap();
            let signed =
                TxBaseSigned::new(tx, Bytes::from(signature.as_bytes().to_vec()), Bytes::new());

            let state = validator.validate_base_tx_full(&signed).expect("valid tx");
            let deadline = UnixMillis::from_millis(deadline);
            assert_eq!(state.manifest.effective_expiry(), deadline);
            assert!(state.watch_set.contains(&InvalidationKey::Expiry(deadline)));
        }
    }

    /// A self-paid transaction from the named account of `signer`, with
    /// `gas_limit` and a valid post-quantum `sender_auth`.
    fn pq_named_sender_tx(signer: &PqSigner, gas_limit: u64) -> TxBaseSigned {
        let tx = TxBase {
            sender: Some(signer.address()),
            nonce_sequence: 0,
            gas_limit,
            ..minimal_valid_eoa_tx()
        };
        let hash = tx.sender_signature_hash();
        let auth =
            [signer.scheme().authenticator().as_slice(), signer.public_key(), &signer.sign(&hash)]
                .concat();
        TxBaseSigned::new(tx, Bytes::from(auth), Bytes::new())
    }

    /// A funded account with no code and nonce zero.
    fn funded_account() -> ExtendedAccount {
        ExtendedAccount::new(0, U256::from(1_000_000_000_000_000_000u64))
    }

    /// A post-quantum named sender passes the fork-blind shape check either
    /// way, but is admitted only once `PqTransactionAuth` is active; a named
    /// k1 sender is admitted before it.
    #[test]
    fn pq_named_sender_is_admitted_only_from_pq_transaction_auth() {
        for scheme in PqScheme::ALL {
            let signer = PqSigner::from_seed(scheme, [0x3c; 32]);
            let signed = pq_named_sender_tx(&signer, 1_000_000);
            let everest = build_test_validator_with_account(signer.address(), funded_account());
            let zenith = build_test_validator_with_spec_and_account(
                zenith_chain_spec(),
                signer.address(),
                funded_account(),
            );

            everest.validate_base_tx_structural(&signed).expect("shape is fork-blind");
            assert_unsupported(everest.validate_base_tx_full(&signed).map(|_| ()));
            let state = zenith.validate_base_tx_full(&signed).expect("admitted from Zenith");
            assert_eq!((state.sender, state.payer), (signer.address(), signer.address()));
        }

        let k1 = PrivateKeySigner::random();
        let tx = TxBase { sender: Some(k1.address()), nonce_sequence: 0, ..minimal_valid_eoa_tx() };
        let auth = k1_auth_blob(&k1, tx.sender_signature_hash());
        let signed = TxBaseSigned::new(tx, auth, Bytes::new());
        let everest = build_test_validator_with_account(k1.address(), funded_account());
        assert_eq!(
            everest.validate_base_tx_full(&signed).expect("k1 admitted").sender,
            k1.address()
        );
    }

    /// Sets the `secp256k1` tripwire latch in the head state of `validator`.
    fn set_secp256k1_tripwire_latch(validator: &TestValidator) {
        validator.client().add_account(
            ActivationRegistryStorage::ADDRESS,
            ExtendedAccount::new(0, U256::ZERO)
                .extend_storage([(B256::from(Secp256k1Tripwire::latch_slot()), U256::ONE)]),
        );
    }

    /// Once the head state holds the `secp256k1` tripwire latch, the pool
    /// rejects `secp256k1` Base transactions and classical transactions and
    /// still admits post-quantum ones; before, it admits both.
    #[tokio::test]
    async fn the_secp256k1_tripwire_latch_rejects_secp256k1_admission() {
        let k1 = PrivateKeySigner::random();
        let tx = TxBase { sender: Some(k1.address()), nonce_sequence: 0, ..minimal_valid_eoa_tx() };
        let auth = k1_auth_blob(&k1, tx.sender_signature_hash());
        let base_k1 = TxBaseSigned::new(tx, auth, Bytes::new());
        let eip1559 = TxEip1559 {
            chain_id: test_chain_id(),
            nonce: 0,
            gas_limit: 21_000,
            max_fee_per_gas: 1_000_000_000,
            to: TxKind::Call(Address::repeat_byte(0xee)),
            ..Default::default()
        };
        let signature = k1.sign_hash_sync(&eip1559.signature_hash()).unwrap();
        let pooled = || {
            <BasePooledTransaction as reth_transaction_pool::PoolTransaction>::from_pooled(
                reth_primitives_traits::Recovered::new_unchecked(
                    base_common_consensus::BasePooledTransaction::Eip1559(
                        eip1559.clone().into_signed(signature),
                    ),
                    k1.address(),
                ),
            )
        };
        let pq = PqSigner::from_seed(PqScheme::Falcon512, [0x3f; 32]);
        let base_pq = pq_named_sender_tx(&pq, 1_000_000);
        let validator = build_test_validator_with_spec_and_account(
            zenith_chain_spec(),
            k1.address(),
            funded_account(),
        );
        validator.client().add_account(pq.address(), funded_account());

        validator.validate_base_tx_full(&base_k1).expect("admitted before the latch");
        assert!(validator.validate_one(TransactionOrigin::External, pooled()).await.is_valid());

        set_secp256k1_tripwire_latch(&validator);
        let err = validator.validate_base_tx_full(&base_k1).expect_err("tripped");
        assert!(err.to_string().contains("secp256k1 authentication is disabled"), "got {err:?}");
        match validator.validate_one(TransactionOrigin::External, pooled()).await {
            TransactionValidationOutcome::Invalid(_, err) => assert!(
                err.to_string().contains("secp256k1 authentication is disabled"),
                "got {err:?}"
            ),
            other => panic!("EIP-1559 must be invalid once tripped, got {other:?}"),
        }
        validator.validate_base_tx_full(&base_pq).expect("post-quantum still admitted");
    }

    /// Before Zenith the latch is ignored, and from Zenith a scheduled
    /// tripwire time trips it without a latch.
    #[test]
    fn the_secp256k1_tripwire_needs_zenith_and_is_tripped_by_its_schedule() {
        let everest = build_test_validator();
        set_secp256k1_tripwire_latch(&everest);
        assert!(!everest.secp256k1_disabled(0).unwrap());

        let mut genesis = build_test_genesis_everest();
        genesis.config.chain_id = test_chain_id();
        genesis.config.extra_fields.get_mut("base").expect("Everest genesis has base upgrades")["zenith"] =
            0.into();
        genesis.config.extra_fields.insert(
            BaseChainSpec::SECP256K1_TRIPWIRE_TIME_FIELD.to_string(),
            serde_json::json!(10),
        );
        let scheduled =
            build_test_validator_with_spec(Arc::new(BaseChainSpec::from_genesis(genesis)));
        assert!(!scheduled.secp256k1_disabled(9).unwrap());
        assert!(scheduled.secp256k1_disabled(10).unwrap());
    }

    /// The post-quantum authentication cost is part of the sender floor, so a
    /// `gas_limit` that covers a k1 transaction's floor but not this one's is
    /// rejected.
    #[test]
    fn pq_gas_limit_below_the_sender_floor_is_rejected() {
        let signer = PqSigner::from_seed(PqScheme::Falcon512, [0x3d; 32]);
        let validator = build_test_validator_with_spec_and_account(
            zenith_chain_spec(),
            signer.address(),
            funded_account(),
        );
        let pq = pq_named_sender_tx(&signer, 0);
        let floor = IntrinsicGas::compute(&pq, signer.address()).sender_floor();
        let mut k1_auth = TxBaseConstants::K1_AUTHENTICATOR.to_vec();
        k1_auth.extend_from_slice(&[0xab; 65]);
        let k1 = TxBaseSigned::new(pq.tx().clone(), Bytes::from(k1_auth), Bytes::new());
        assert!(IntrinsicGas::compute(&k1, signer.address()).sender_floor() < floor - 1);

        let err = validator
            .validate_base_tx_full(&pq_named_sender_tx(&signer, floor - 1))
            .expect_err("below the floor");
        assert!(
            matches!(
                err,
                InvalidPoolTransactionError::Consensus(InvalidTransactionError::GasTooLow)
            ),
            "expected GasTooLow, got {err:?}"
        );
        validator.validate_base_tx_full(&pq_named_sender_tx(&signer, floor)).expect("at the floor");
    }

    /// A key-omitted Falcon-512 sender is rejected while its key is not
    /// registered in the state the pool validates against, and admitted once
    /// the entry is there; admission adds nothing to watch for it.
    #[test]
    fn key_omitted_sender_is_admitted_once_its_key_is_registered() {
        let signer = PqSigner::from_seed(PqScheme::Falcon512, [0x3e; 32]);
        let account = signer.address();
        let tx = TxBase { sender: Some(account), nonce_sequence: 0, ..minimal_valid_eoa_tx() };
        let digest = base_common_consensus::TxBaseRegisteredKeyAuth::signing_hash(
            tx.sender_signature_hash(),
        );
        let auth = [PqScheme::Falcon512.authenticator().as_slice(), &signer.sign(&digest)].concat();
        let signed = TxBaseSigned::new(tx, Bytes::from(auth), Bytes::new());
        assert_eq!(signed.sender_auth().len(), 686);
        let validator = build_test_validator_with_spec_and_account(
            zenith_chain_spec(),
            account,
            funded_account(),
        );

        let err = validator.validate_base_tx_full(&signed).expect_err("no registered key");
        assert!(err.to_string().contains("no public key is registered"), "got {err}");

        validator.client().add_account(
            PqKeyRegistry::entry_address(account),
            ExtendedAccount::new(1, U256::ZERO).with_bytecode(Bytes::from(
                PqKeyRegistry::entry_code(PqScheme::Falcon512, signer.public_key()),
            )),
        );
        let state = validator.validate_base_tx_full(&signed).expect("admitted once registered");
        assert_eq!(state.sender, account);
        assert!(
            !state
                .watch_set
                .contains(&InvalidationKey::CodeHash(PqKeyRegistry::entry_address(account)))
        );
    }

    /// A post-quantum sender whose signature would not verify is rejected on
    /// the cheap checks first: a `gas_limit` below its sender floor, or a payer
    /// that cannot afford the fee, buys no leanSPHINCS verification.
    #[test]
    fn cheap_checks_run_before_pq_verification() {
        let scheme = PqScheme::LeanSphincs;
        let account = scheme.address(&[0x11; 32]);
        let mut auth = scheme.authenticator().to_vec();
        auth.resize(20 + scheme.public_key_len() + scheme.signature_len(), 0x11);
        let signed_with = |gas_limit| {
            let tx = TxBase {
                sender: Some(account),
                nonce_sequence: 0,
                gas_limit,
                ..minimal_valid_eoa_tx()
            };
            TxBaseSigned::new(tx, Bytes::from(auth.clone()), Bytes::new())
        };
        let funded = build_test_validator_with_spec_and_account(
            zenith_chain_spec(),
            account,
            funded_account(),
        );
        let err = funded.validate_base_tx_full(&signed_with(1)).expect_err("below the floor");
        assert!(
            matches!(
                err,
                InvalidPoolTransactionError::Consensus(InvalidTransactionError::GasTooLow)
            ),
            "expected GasTooLow, got {err:?}"
        );

        let broke = build_test_validator_with_spec_and_account(
            zenith_chain_spec(),
            account,
            ExtendedAccount::new(0, U256::ZERO),
        );
        let err = broke.validate_base_tx_full(&signed_with(1_000_000)).expect_err("unaffordable");
        assert!(
            matches!(
                err,
                InvalidPoolTransactionError::Consensus(InvalidTransactionError::InsufficientFunds(
                    _
                ))
            ),
            "expected InsufficientFunds, got {err:?}"
        );
        let err = funded.validate_base_tx_full(&signed_with(1_000_000)).expect_err("bad signature");
        assert!(err.to_string().contains("verification failed"), "got {err:?}");
    }

    /// The owners of a 2-of-2 configurable account (secp256k1 + Falcon-512) and
    /// its version-0 configuration.
    fn two_of_two_account() -> (PrivateKeySigner, PqSigner, TxBaseAccountConfig) {
        let k1 = PrivateKeySigner::from_bytes(&B256::repeat_byte(0x41)).unwrap();
        let pq = PqSigner::from_seed(PqScheme::Falcon512, [0x42; 32]);
        let mut owners = vec![
            TxBaseAccountOwner { owner: k1.address(), weight: 1 },
            TxBaseAccountOwner { owner: pq.address(), weight: 1 },
        ];
        owners.sort_by_key(|owner| owner.owner);
        (
            k1,
            pq,
            TxBaseAccountConfig { salt: B256::repeat_byte(0x43), version: 0, threshold: 2, owners },
        )
    }

    /// A self-paid transaction from the account of `config`, signed by both
    /// owners under `config`.
    fn configurable_tx(
        k1: &PrivateKeySigner,
        pq: &PqSigner,
        config: &TxBaseAccountConfig,
    ) -> TxBaseSigned {
        let account = two_of_two_account().2.account();
        let tx = TxBase {
            sender: Some(account),
            nonce_sequence: 0,
            gas_limit: 1_000_000,
            ..minimal_valid_eoa_tx()
        };
        let digest = config.owner_digest(tx.sender_signature_hash(), account);
        let k1_signature = k1.sign_hash_sync(&digest).unwrap();
        let k1_signature = [
            k1_signature.r().to_be_bytes::<32>().as_slice(),
            &k1_signature.s().to_be_bytes::<32>(),
            &[27 + u8::from(k1_signature.v())],
        ]
        .concat();
        let pq_signature =
            [pq.scheme().authenticator().as_slice(), pq.public_key(), &pq.sign(&digest)].concat();
        let signatures: Vec<&[u8]> = if k1.address() < pq.address() {
            vec![&k1_signature, &pq_signature]
        } else {
            vec![&pq_signature, &k1_signature]
        };
        TxBaseSigned::new(
            tx,
            Bytes::from(TxBaseConfigAuth::encode(config, &signatures)),
            Bytes::new(),
        )
    }

    /// Stores `config_hash` for `account` in the configurable-account
    /// precompile of `validator`'s latest state.
    fn store_config_hash(validator: &TestValidator, account: Address, config_hash: B256) {
        let slot = B256::from(ConfigurableAccountsStorage::config_hash_slot(account));
        validator.client().add_account(
            ConfigurableAccountsStorage::ADDRESS,
            ExtendedAccount::new(0, U256::ZERO)
                .extend_storage([(slot, U256::from_be_bytes(config_hash.0))]),
        );
    }

    /// A configurable account is admitted when it is new (version-0
    /// configuration) or its stored hash matches, and rejected when the stored
    /// hash differs or before `PqTransactionAuth`. Admission watches the stored
    /// hash.
    #[test]
    fn configurable_account_admission_follows_the_stored_config_hash() {
        let (k1, pq, config) = two_of_two_account();
        let account = config.account();
        let signed = configurable_tx(&k1, &pq, &config);
        let validator = || {
            build_test_validator_with_spec_and_account(
                zenith_chain_spec(),
                account,
                funded_account(),
            )
        };

        let new_account = validator();
        let state = new_account.validate_base_tx_full(&signed).expect("new account is admitted");
        assert_eq!(state.sender, account);
        let slot = B256::from(ConfigurableAccountsStorage::config_hash_slot(account));
        assert!(
            state.watch_set.contains(&InvalidationKey::Slot {
                address: ConfigurableAccountsStorage::ADDRESS,
                slot
            }),
            "admission watches the configuration hash"
        );

        let matching = validator();
        store_config_hash(&matching, account, config.hash());
        matching.validate_base_tx_full(&signed).expect("matching stored hash is admitted");

        let changed = validator();
        store_config_hash(&changed, account, B256::repeat_byte(0xee));
        let err = changed.validate_base_tx_full(&signed).expect_err("stale configuration");
        assert!(err.to_string().contains("stored configuration hash"), "got {err:?}");

        let everest = build_test_validator_with_account(account, funded_account());
        assert_unsupported(everest.validate_base_tx_full(&signed).map(|_| ()));
    }

    /// The configuration claims are checked before any signature: a stale
    /// configuration, a stale nonce and a payer who cannot cover the L1 data
    /// fee are each reported for a transaction whose post-quantum owner
    /// signature does not verify.
    #[test]
    fn state_checks_run_before_owner_signature_verification() {
        let (k1, pq, config) = two_of_two_account();
        let account = config.account();
        let signed = configurable_tx(&k1, &pq, &config);
        let mut auth = signed.sender_auth().to_vec();
        *auth.last_mut().unwrap() ^= 1;
        let corrupted = TxBaseSigned::new(signed.tx().clone(), Bytes::from(auth), Bytes::new());
        let validator = |account_state| {
            build_test_validator_with_spec_and_account(zenith_chain_spec(), account, account_state)
        };

        let fresh = validator(funded_account());
        let err = fresh.validate_base_tx_full(&corrupted).expect_err("bad signature");
        assert!(err.to_string().contains("verification failed"), "got {err:?}");

        let rotated = validator(funded_account());
        store_config_hash(&rotated, account, B256::repeat_byte(0xee));
        let err = rotated.validate_base_tx_full(&corrupted).expect_err("stale configuration");
        assert!(err.to_string().contains("stored configuration hash"), "got {err:?}");

        let advanced = validator(ExtendedAccount::new(1, U256::from(10u64).pow(U256::from(18u64))));
        let err = advanced.validate_base_tx_full(&corrupted).expect_err("stale nonce");
        assert!(!err.to_string().contains("verification failed"), "got {err:?}");

        let l1_fee = validator(funded_account());
        *l1_fee.block_info.l1_block_info.write() = L1BlockInfo {
            l1_base_fee: U256::from(10u64).pow(U256::from(18u64)),
            l1_base_fee_scalar: U256::from(1_000_000u64),
            l1_blob_base_fee: Some(U256::ZERO),
            l1_blob_base_fee_scalar: Some(U256::ZERO),
            ..Default::default()
        };
        let err = l1_fee.validate_base_tx_full(&corrupted).expect_err("L1 fee unaffordable");
        assert!(
            matches!(
                err,
                InvalidPoolTransactionError::Consensus(InvalidTransactionError::InsufficientFunds(
                    _
                ))
            ),
            "expected InsufficientFunds, got {err:?}"
        );
    }

    /// A validation that read a configuration hash is made stale by a write to
    /// it before admission; a write to another account's hash is not.
    #[test]
    fn a_configuration_write_after_validation_makes_admission_stale() {
        let (k1, pq, config) = two_of_two_account();
        let account = config.account();
        let validator = build_test_validator_with_spec_and_account(
            zenith_chain_spec(),
            account,
            funded_account(),
        );
        let state =
            validator.validate_base_tx_full(&configurable_tx(&k1, &pq, &config)).expect("admitted");
        let write = |account| crate::AccountStateDiff {
            changed_slots: vec![(
                B256::from(ConfigurableAccountsStorage::config_hash_slot(account)),
                U256::from(1),
            )],
            ..crate::AccountStateDiff::new(ConfigurableAccountsStorage::ADDRESS)
        };
        validator.invalidate_limit_classes(&[write(Address::repeat_byte(0x99))]);
        assert_eq!(validator.limit_class_generation(), state.classification_generation);
        validator.invalidate_limit_classes(&[write(account)]);
        assert_ne!(validator.limit_class_generation(), state.classification_generation);
    }

    /// A rejected validation releases the configuration-hash slots it
    /// registered, so requests naming distinct accounts do not accumulate
    /// them; an admitted one keeps its slot tracked until it changes.
    #[test]
    fn rejected_validations_release_their_claimed_slots() {
        let funded = PrivateKeySigner::from_bytes(&B256::repeat_byte(0x61)).unwrap();
        let validator = build_test_validator_with_spec_and_account(
            zenith_chain_spec(),
            funded.address(),
            funded_account(),
        );
        let signed_by = |signer: &PrivateKeySigner| {
            let tx = TxBase { nonce_sequence: 0, ..minimal_valid_eoa_tx() };
            let sig = signer.sign_hash_sync(&tx.sender_signature_hash()).unwrap();
            let mut auth = sig.as_bytes().to_vec();
            auth[64] = 27 + u8::from(sig.v());
            TxBaseSigned::new(tx, Bytes::from(auth), Bytes::new())
        };
        for byte in 0x62..0x66 {
            let unfunded = PrivateKeySigner::from_bytes(&B256::repeat_byte(byte)).unwrap();
            validator.validate_base_tx_full(&signed_by(&unfunded)).expect_err("unfunded");
        }
        assert_eq!(validator.tracked_config_validations(), 0);
        validator.validate_base_tx_full(&signed_by(&funded)).expect("funded");
        assert_eq!(validator.tracked_config_validations(), 1);
    }

    /// A validation whose slot was invalidated, failing after another
    /// validation registered the same slot again, releases only its own
    /// registration: a later write to the slot still advances the generation.
    #[test]
    fn a_stale_registration_does_not_release_a_newer_one() {
        let account = Address::repeat_byte(0x61);
        let validator = build_test_validator_with_spec_and_account(
            zenith_chain_spec(),
            account,
            funded_account(),
        );
        let slot = B256::from(ConfigurableAccountsStorage::config_hash_slot(account));
        let write = crate::AccountStateDiff {
            changed_slots: vec![(slot, U256::from(1))],
            ..crate::AccountStateDiff::new(ConfigurableAccountsStorage::ADDRESS)
        };
        let first = validator.register_config_validations(&[slot]).unwrap();
        validator.invalidate_limit_classes(core::slice::from_ref(&write));
        validator.register_config_validations(&[slot]).unwrap();
        validator.release_config_validations([slot], first);
        assert_eq!(validator.tracked_config_validations(), 1);
        let generation = validator.limit_class_generation();
        validator.invalidate_limit_classes(&[write]);
        assert_ne!(validator.limit_class_generation(), generation);
    }

    /// At [`BaseTransactionValidator::MAX_CONFIG_VALIDATIONS`] tracked slots,
    /// a transaction that claims an untracked slot is refused with a
    /// temporary rejection, without advancing the generation; one whose slots
    /// are all tracked is not. The next canonical-state invalidation, which
    /// the pool runs under its admission lock, resets the tracking and
    /// advances the generation, after which the refused transaction is
    /// admitted.
    #[test]
    fn a_full_config_registry_refuses_new_slots_until_the_next_invalidation() {
        let funded = PrivateKeySigner::from_bytes(&B256::repeat_byte(0x61)).unwrap();
        let validator = build_test_validator_with_spec_and_account(
            zenith_chain_spec(),
            funded.address(),
            funded_account(),
        );
        let tx = TxBase { nonce_sequence: 0, ..minimal_valid_eoa_tx() };
        let sig = funded.sign_hash_sync(&tx.sender_signature_hash()).unwrap();
        let mut auth = sig.as_bytes().to_vec();
        auth[64] = 27 + u8::from(sig.v());
        let signed = TxBaseSigned::new(tx, Bytes::from(auth), Bytes::new());
        let mut slots: Vec<_> = (1..TestValidator::MAX_CONFIG_VALIDATIONS as u64)
            .map(|index| {
                B256::from(ConfigurableAccountsStorage::config_hash_slot(
                    Address::left_padding_from(&index.to_be_bytes()),
                ))
            })
            .collect();
        slots.sort_unstable();
        validator.register_config_validations(&slots).unwrap();
        let generation = validator.limit_class_generation();
        let full = B256::from(ConfigurableAccountsStorage::config_hash_slot(Address::ZERO));
        validator.register_config_validations(&[full]).unwrap();

        let err = validator.validate_base_tx_full(&signed).expect_err("registry full");
        assert!(
            matches!(&err, InvalidPoolTransactionError::Other(error) if !error.is_bad_transaction()),
            "a full registry is temporary: {err:?}"
        );
        assert!(err.to_string().contains("at capacity"), "got {err:?}");
        validator.register_config_validations(&[full]).expect("a tracked slot is not refused");
        assert_eq!(validator.limit_class_generation(), generation);

        validator.invalidate_limit_classes(&[]);
        assert_ne!(validator.limit_class_generation(), generation);
        assert_eq!(validator.tracked_config_validations(), 0);
        validator.validate_base_tx_full(&signed).expect("admitted after the reset");
    }

    /// Seed-ownership recovery against the real proof of `RecoveryFixture`.
    mod recovery {
        use base_common_consensus::TxBaseRecoveryAuth;
        use base_common_pq_recovery::test_utils::RecoveryFixture;

        use super::*;

        fn account_key() -> PrivateKeySigner {
            PrivateKeySigner::from_bytes(&RecoveryFixture::ACCOUNT_KEY).unwrap()
        }

        fn new_owners() -> (PrivateKeySigner, PqSigner) {
            (
                PrivateKeySigner::from_bytes(&B256::repeat_byte(
                    RecoveryFixture::K1_OWNER_KEY_BYTE,
                ))
                .unwrap(),
                PqSigner::from_seed(
                    PqScheme::Falcon512,
                    [RecoveryFixture::FALCON_OWNER_SEED_BYTE; 32],
                ),
            )
        }

        fn new_config() -> TxBaseAccountConfig {
            let (k1, pq) = new_owners();
            let mut owners = vec![
                TxBaseAccountOwner { owner: k1.address(), weight: 1 },
                TxBaseAccountOwner { owner: pq.address(), weight: 1 },
            ];
            owners.sort_by_key(|owner| owner.owner);
            TxBaseAccountConfig { salt: RecoveryFixture::SALT, version: 0, threshold: 2, owners }
        }

        /// A recovery with body `tx` and `proof`; the fixture proof
        /// authorizes only [`RecoveryFixture::tx`].
        fn recovery_tx_with(tx: TxBase, proof: &[u8]) -> TxBaseSigned {
            let auth = TxBaseRecoveryAuth::encode(RecoveryFixture::HASH_ID, &new_config(), proof);
            TxBaseSigned::new(tx, Bytes::from(auth), Bytes::new())
        }

        fn recovery_tx(proof: &[u8]) -> TxBaseSigned {
            recovery_tx_with(RecoveryFixture::tx(), proof)
        }

        fn validator() -> TestValidator {
            build_test_validator_with_spec_and_account(
                zenith_chain_spec(),
                RecoveryFixture::ACCOUNT,
                funded_account(),
            )
        }

        fn recovered_validator() -> TestValidator {
            let validator = validator();
            store_config_hash(&validator, RecoveryFixture::ACCOUNT, RecoveryFixture::CONFIG_HASH);
            validator
        }

        /// A recovery is admitted while the account has no stored hash, and
        /// rejected once it has one (a replay of the public proof) before the
        /// proof is verified.
        #[test]
        fn a_recovery_is_admitted_once() {
            assert_eq!(test_chain_id(), RecoveryFixture::CHAIN_ID);
            let state = validator()
                .validate_base_tx_full(&recovery_tx(RecoveryFixture::PROOF))
                .expect("recovery admitted");
            assert_eq!(state.sender, RecoveryFixture::ACCOUNT);
            let slot =
                B256::from(ConfigurableAccountsStorage::config_hash_slot(RecoveryFixture::ACCOUNT));
            assert!(state.watch_set.contains(&InvalidationKey::Slot {
                address: ConfigurableAccountsStorage::ADDRESS,
                slot
            }));
            // A pooled recovery is dropped if its sender gains code.
            assert!(state.watch_set.contains(&InvalidationKey::CodeHash(RecoveryFixture::ACCOUNT)));

            let mut corrupted = RecoveryFixture::PROOF.to_vec();
            corrupted[1000] ^= 1;
            let err =
                validator().validate_base_tx_full(&recovery_tx(&corrupted)).expect_err("bad proof");
            assert!(err.to_string().contains("recovery proof does not verify"), "got {err:?}");
            let err = recovered_validator()
                .validate_base_tx_full(&recovery_tx(&corrupted))
                .expect_err("replay");
            assert!(err.to_string().contains("already has a configuration"), "got {err:?}");
        }

        /// Claims are checked in order, as execution applies them: a
        /// recovery that names its own account as secp256k1 payer is rejected
        /// before the proof is verified, since the recovery retires the key
        /// the payer signs with.
        #[test]
        fn a_recovery_paid_by_its_own_secp256k1_key_is_rejected() {
            let tx = TxBase { payer: Some(RecoveryFixture::ACCOUNT), ..RecoveryFixture::tx() };
            let payer_auth =
                k1_auth_blob(&account_key(), tx.payer_signature_hash(RecoveryFixture::ACCOUNT));
            let recovery = recovery_tx_with(tx, RecoveryFixture::PROOF);
            let signed = TxBaseSigned::new(
                recovery.tx().clone(),
                recovery.sender_auth().clone(),
                payer_auth,
            );
            let err = validator().validate_base_tx_full(&signed).expect_err("overlapping claims");
            assert!(err.to_string().contains("secp256k1 key is retired"), "got {err:?}");
        }

        /// An open payer is recovered and its affordability checked before
        /// the proof is verified: an unfunded open payer is rejected for its
        /// balance, not the proof.
        #[test]
        fn an_unfunded_open_payer_is_rejected_before_the_proof() {
            let tx = TxBase { payer: Some(TxBaseConstants::OPEN_PAYER), ..RecoveryFixture::tx() };
            let unfunded = PrivateKeySigner::from_bytes(&B256::repeat_byte(0x5b)).unwrap();
            let signature = unfunded
                .sign_hash_sync(&tx.payer_signature_hash(RecoveryFixture::ACCOUNT))
                .unwrap();
            let mut payer_auth = signature.as_bytes().to_vec();
            payer_auth[64] = 27 + u8::from(signature.v());
            let recovery = recovery_tx_with(tx, RecoveryFixture::PROOF);
            let signed = TxBaseSigned::new(
                recovery.tx().clone(),
                recovery.sender_auth().clone(),
                Bytes::from(payer_auth),
            );
            let err = validator().validate_base_tx_full(&signed).expect_err("unfunded payer");
            assert!(
                matches!(
                    err,
                    InvalidPoolTransactionError::Consensus(
                        InvalidTransactionError::InsufficientFunds(_)
                    )
                ),
                "got {err:?}"
            );
        }

        /// An account with code, here an EIP-7702 delegation, is not
        /// recovered.
        #[test]
        fn a_recovery_of_an_account_with_code_is_rejected() {
            let validator = build_test_validator_with_spec_and_account(
                zenith_chain_spec(),
                RecoveryFixture::ACCOUNT,
                funded_account().with_bytecode(delegation_indicator(Address::repeat_byte(0x44))),
            );
            let err = validator
                .validate_base_tx_full(&recovery_tx(RecoveryFixture::PROOF))
                .expect_err("delegated account");
            assert!(err.to_string().contains("must have no code"), "got {err:?}");
        }

        /// A recovery is admitted over the default 128-KiB input limit, since
        /// its auth blob does not count towards it; the rest of the
        /// transaction still does.
        #[test]
        fn a_recovery_is_exempt_from_the_input_limit_by_its_auth_blob_only() {
            let recovery = recovery_tx(RecoveryFixture::PROOF);
            let limit = 128 * 1024;
            assert!(recovery.encode_2718_len() > limit);
            let validator = build_test_validator_with_max_tx_input_bytes(limit);
            validator.validate_base_tx_structural(&recovery).expect("recovery within the limit");

            let mut padded = recovery.tx().clone();
            padded.metadata = Bytes::from(vec![0xab; limit]);
            let padded = TxBaseSigned::new(padded, recovery.sender_auth().clone(), Bytes::new());
            let err = validator.validate_base_tx_structural(&padded).expect_err("oversized body");
            assert!(
                matches!(err, InvalidPoolTransactionError::OversizedData { .. }),
                "got {err:?}"
            );
        }

        /// After recovery the pool rejects a secp256k1-signed Base transaction
        /// and an EIP-1559 transaction from the account, which it admits
        /// before; the new 2-of-2 owners' transaction is admitted.
        #[tokio::test]
        async fn a_recovered_accounts_secp256k1_key_is_retired_in_the_pool() {
            let key = account_key();
            let account = RecoveryFixture::ACCOUNT;
            let base =
                TxBase { sender: Some(account), nonce_sequence: 0, ..minimal_valid_eoa_tx() };
            let base_auth = k1_auth_blob(&key, base.sender_signature_hash());
            let base_k1 = TxBaseSigned::new(base, base_auth, Bytes::new());
            let eip1559 = TxEip1559 {
                chain_id: test_chain_id(),
                nonce: 0,
                gas_limit: 21_000,
                max_fee_per_gas: 1_000_000_000,
                max_priority_fee_per_gas: 0,
                to: TxKind::Call(Address::repeat_byte(0xee)),
                ..Default::default()
            };
            let signature = key.sign_hash_sync(&eip1559.signature_hash()).unwrap();
            let pooled = || {
                <BasePooledTransaction as reth_transaction_pool::PoolTransaction>::from_pooled(
                    reth_primitives_traits::Recovered::new_unchecked(
                        base_common_consensus::BasePooledTransaction::Eip1559(
                            eip1559.clone().into_signed(signature),
                        ),
                        account,
                    ),
                )
            };

            validator().validate_base_tx_full(&base_k1).expect("admitted before recovery");
            assert!(
                validator().validate_one(TransactionOrigin::External, pooled()).await.is_valid(),
                "EIP-1559 admitted before recovery"
            );
            let err = recovered_validator().validate_base_tx_full(&base_k1).expect_err("retired");
            assert!(err.to_string().contains("secp256k1 key is retired"), "got {err:?}");
            match recovered_validator().validate_one(TransactionOrigin::External, pooled()).await {
                TransactionValidationOutcome::Invalid(_, err) => {
                    assert!(err.to_string().contains("secp256k1 key is retired"), "got {err:?}");
                }
                other => panic!("EIP-1559 from a recovered account must be invalid, got {other:?}"),
            }

            let (k1, pq) = new_owners();
            let config = new_config();
            let tx = TxBase {
                sender: Some(account),
                nonce_sequence: 0,
                gas_limit: 1_000_000,
                ..minimal_valid_eoa_tx()
            };
            let digest = config.owner_digest(tx.sender_signature_hash(), account);
            let k1_signature = k1.sign_hash_sync(&digest).unwrap().as_bytes().to_vec();
            let pq_signature =
                [pq.scheme().authenticator().as_slice(), pq.public_key(), &pq.sign(&digest)]
                    .concat();
            let signatures: Vec<&[u8]> = if k1.address() < pq.address() {
                vec![&k1_signature, &pq_signature]
            } else {
                vec![&pq_signature, &k1_signature]
            };
            let auth = TxBaseConfigAuth::encode(&config, &signatures);
            let owners_tx = TxBaseSigned::new(tx, Bytes::from(auth), Bytes::new());
            recovered_validator().validate_base_tx_full(&owners_tx).expect("new owners admitted");
        }
    }

    /// Builds a K1 authenticator-prefixed auth blob (`K1(20) || r || s || v`,
    /// `v` in `{27, 28}`, low-s) over `hash` for the named-account wire form.
    fn k1_auth_blob(signer: &PrivateKeySigner, hash: B256) -> Bytes {
        let sig = signer.sign_hash_sync(&hash).unwrap();
        let mut out = Vec::with_capacity(20 + 65);
        out.extend_from_slice(TxBaseConstants::K1_AUTHENTICATOR.as_slice());
        out.extend_from_slice(&sig.r().to_be_bytes::<32>());
        out.extend_from_slice(&sig.s().to_be_bytes::<32>());
        out.push(27 + u8::from(sig.v()));
        Bytes::from(out)
    }

    fn delegation_indicator(target: Address) -> Bytes {
        let mut code = Vec::with_capacity(TxBaseConstants::DELEGATION_INDICATOR_SIZE);
        code.extend_from_slice(&TxBaseConstants::DELEGATION_INDICATOR_PREFIX);
        code.extend_from_slice(target.as_slice());
        Bytes::from(code)
    }

    fn delegation_validation_fixture(
        signer: &PrivateKeySigner,
        existing_code: Option<Bytes>,
    ) -> (TestValidator, TxBaseSigned, Address) {
        let sender = signer.address();
        let tx = TxBase {
            chain_id: test_chain_id(),
            sender: None,
            nonce_key: U256::ZERO,
            nonce_sequence: 0,
            valid_after: 0,
            valid_before: 0,
            max_priority_fee_per_gas: 0,
            max_fee_per_gas: 100,
            gas_limit: 1_000_000,
            account_changes: vec![AccountChange::Delegation(Delegation {
                target: Address::repeat_byte(0x22),
            })],
            calls: Vec::new(),
            metadata: Bytes::new(),
            payer: None,
        };
        let sender_auth = k1_auth_blob(signer, tx.sender_signature_hash()).slice(20..);
        let signed = TxBaseSigned::new(tx, sender_auth, Bytes::new());

        let mut account = ExtendedAccount::new(0, U256::from(1_000_000_000_000_000_000u64));
        if let Some(code) = existing_code {
            account = account.with_bytecode(code);
        }
        let validator = build_test_validator_with_account(sender, account);
        (validator, signed, sender)
    }

    #[test]
    fn rejects_delegation_over_ordinary_code() {
        let signer = PrivateKeySigner::random();
        let (validator, signed, sender) =
            delegation_validation_fixture(&signer, Some(Bytes::from_static(&[0x60, 0x00])));
        assert_eq!(sender, signer.address());

        assert_base_tx_validation_reason(
            validator.validate_base_tx_full(&signed),
            "delegation sender has non-delegation code",
        );
    }

    #[test]
    fn admits_delegation_over_empty_code() {
        let signer = PrivateKeySigner::random();
        let (validator, signed, sender) = delegation_validation_fixture(&signer, None);
        assert_eq!(sender, signer.address());

        let state = validator
            .validate_base_tx_full(&signed)
            .expect("empty sender code must accept delegation");
        assert_eq!(state.sender, sender);
        assert_eq!(state.payer, sender);
        assert_eq!(state.sender_bytecode_hash, None);
        assert!(state.watch_set.iter().any(|key| *key == InvalidationKey::CodeHash(sender)));
    }

    /// Admission applies the same rule as inclusion: a delegation must use the
    /// protocol nonce, so it is rejected on a 2D nonce lane (here at the lane's
    /// current sequence) and nonce-free (here within its validity window).
    #[test]
    fn rejects_delegation_off_protocol_nonce() {
        let now_ms = 1_700_000_000_000;
        for (nonce_key, valid_before) in
            [(U256::from(7), 0), (TxBaseConstants::NONCE_KEY_MAX, now_ms + 10_000)]
        {
            let signer = PrivateKeySigner::random();
            let (validator, signed, _) = delegation_validation_fixture(&signer, None);
            let header =
                alloy_consensus::Header { timestamp: now_ms / 1_000, ..Default::default() };
            validator.update_l1_block_info::<_, TxEip1559>(&header, &[]);
            let tx = TxBase { nonce_key, valid_before, ..signed.tx().clone() };
            let sender_auth = k1_auth_blob(&signer, tx.sender_signature_hash()).slice(20..);
            let signed = TxBaseSigned::new(tx, sender_auth, Bytes::new());

            assert_base_tx_validation_reason(
                validator.validate_base_tx_full(&signed),
                "delegation requires the protocol nonce",
            );
        }
    }

    #[test]
    fn admits_delegation_update_over_existing_indicator() {
        let signer = PrivateKeySigner::random();
        let existing_code = delegation_indicator(Address::repeat_byte(0x11));
        let expected_hash = alloy_primitives::keccak256(&existing_code);
        let (validator, signed, sender) =
            delegation_validation_fixture(&signer, Some(existing_code));
        assert_eq!(sender, signer.address());

        let state = validator
            .validate_base_tx_full(&signed)
            .expect("existing delegation indicator must accept a target update");
        assert_eq!(state.sender, sender);
        assert_eq!(state.payer, sender);
        assert_eq!(state.sender_bytecode_hash, Some(expected_hash));
        assert!(state.watch_set.iter().any(|key| *key == InvalidationKey::CodeHash(sender)));
    }

    /// Reth applies its EIP-7702 delegation slot limit to any sender reported
    /// with code, so a sender whose code is not a delegation indicator must
    /// report none, as a standard transaction's sender would.
    #[test]
    fn sender_with_non_delegation_code_reports_no_code_hash() {
        let signer = PrivateKeySigner::random();
        let sender = signer.address();
        let tx = TxBase {
            chain_id: test_chain_id(),
            nonce_key: U256::ZERO,
            max_fee_per_gas: 100,
            gas_limit: 1_000_000,
            ..Default::default()
        };
        let sender_auth = k1_auth_blob(&signer, tx.sender_signature_hash()).slice(20..);
        let signed = TxBaseSigned::new(tx, sender_auth, Bytes::new());
        let account = ExtendedAccount::new(0, U256::from(1_000_000_000_000_000_000u64))
            .with_bytecode(Bytes::from_static(&[0x60, 0x00]));
        let validator = build_test_validator_with_account(sender, account);

        let state = validator
            .validate_base_tx_full(&signed)
            .expect("a sender with code may send a Base transaction");
        assert_eq!(state.sender_bytecode_hash, None);
    }
}
