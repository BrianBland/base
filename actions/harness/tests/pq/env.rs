//! Shared action-test setup and signed transfer fixtures.

use alloy_consensus::{SignableTransaction, TxEip1559, TxReceipt};
use alloy_primitives::{Address, B256, Bytes, TxKind, U256};
use alloy_signer::SignerSync;
use alloy_signer_local::PrivateKeySigner;
use alloy_sol_types::SolCall;
use base_action_harness::{
    ActionTestHarness, BatcherConfig, L1MinerConfig, L2Sequencer, SharedL1Chain,
    TestRollupConfigBuilder, TestRollupNode, VerifierPipeline,
};
use base_common_consensus::{
    BaseBlock, BaseReceipt, BaseTxEnvelope, Call, TxBase, TxBaseConstants, TxBaseSigned,
};
use base_common_genesis::RollupConfig;
use base_common_pq::{PqKeyRegistry, PqSigner};
use base_common_precompiles::IPqKeyRegistry;
use base_execution_base_tx::TxBaseGasSchedule;

pub(crate) const FUNDING: U256 = U256::from_limbs([1_000_000_000_000_000_000, 0, 0, 0]);
pub(crate) const TRANSFER: U256 = U256::from_limbs([1_000_000, 0, 0, 0]);
const MAX_FEE: u128 = 1_000_000_000;
const PRIORITY_FEE: u128 = 1_000;

pub(crate) struct PqTestEnv {
    pub(crate) sequencer: L2Sequencer,
    pub(crate) node: TestRollupNode<VerifierPipeline>,
    pub(crate) harness: ActionTestHarness,
    pub(crate) chain: SharedL1Chain,
    pub(crate) batcher: BatcherConfig,
}

impl PqTestEnv {
    pub(crate) fn new(zenith: Option<u64>, funded: impl IntoIterator<Item = Address>) -> Self {
        let batcher = BatcherConfig::default();
        Self::from_config(Self::config(zenith, &batcher), funded, batcher)
    }

    pub(crate) fn from_config(
        config: RollupConfig,
        funded: impl IntoIterator<Item = Address>,
        batcher: BatcherConfig,
    ) -> Self {
        let harness = ActionTestHarness::with_funded_accounts(
            L1MinerConfig::default(),
            config,
            funded.into_iter().map(|address| (address, FUNDING)),
        );
        let chain = SharedL1Chain::from_blocks(harness.l1.chain().to_vec());
        let mut sequencer = harness.create_l2_sequencer(chain.clone());
        let (node, chain) = harness.create_test_rollup_node_from_sequencer(&mut sequencer, chain);
        Self { sequencer, node, harness, chain, batcher }
    }

    pub(crate) fn config(zenith: Option<u64>, batcher: &BatcherConfig) -> RollupConfig {
        let config = TestRollupConfigBuilder::base_mainnet(batcher)
            .all_forks_active()
            .with_cobalt_at(0)
            .with_everest_at(0);
        match zenith {
            Some(ts) => config.with_zenith_at(ts),
            None => config,
        }
        .build()
    }

    pub(crate) const fn chain_id(&self) -> u64 {
        self.harness.rollup_config.l2_chain_id.id()
    }

    pub(crate) fn balance(&self, address: Address) -> U256 {
        self.sequencer.engine_client().balance(address)
    }

    pub(crate) fn user_receipts(&self, block: &BaseBlock) -> Vec<(BaseReceipt, u64)> {
        let mut previous = 0;
        let receipts = self.sequencer.receipts_at(block.header.number).unwrap();
        assert_eq!(receipts.len(), block.body.transactions.len());
        receipts
            .into_iter()
            .zip(&block.body.transactions)
            .filter_map(|(receipt, tx)| {
                let cumulative = receipt.cumulative_gas_used();
                let gas = cumulative - previous;
                previous = cumulative;
                (!matches!(tx, BaseTxEnvelope::Deposit(_))).then_some((receipt, gas))
            })
            .collect()
    }

    pub(crate) async fn post(&mut self, block: BaseBlock) {
        self.harness.submit_l2_blocks(&self.chain, self.batcher.clone(), [block]).await;
    }

    pub(crate) async fn derive(&mut self, block: BaseBlock) {
        let expected_hash = block.header.hash_slow();
        let number = block.header.number;
        if number == 1 {
            self.node.initialize().await;
        }
        self.post(block).await;
        assert_eq!(self.node.run_until_idle().await, 1);
        assert_eq!(self.node.l2_safe_number(), number);
        // The verifier's independent engine also compares its state root to the sequencer's.
        assert_eq!(self.node.l2_safe().block_info.hash, expected_hash);
    }

    pub(crate) async fn assert_not_included(&mut self, tx: BaseTxEnvelope) {
        let head = self.sequencer.head();
        if let Ok(block) = self.sequencer.try_build_next_block_with_transactions(vec![tx]).await {
            assert!(self.user_receipts(&block).is_empty());
            self.derive(block).await;
        } else {
            assert_eq!(self.sequencer.head(), head);
            let empty = self.sequencer.build_empty_block().await;
            self.derive(empty).await;
        }
    }
}

pub(crate) struct Transfer {
    chain_id: u64,
    recipient: Address,
}

impl Transfer {
    pub(crate) const fn new(chain_id: u64, recipient: Address) -> Self {
        Self { chain_id, recipient }
    }

    pub(crate) fn base(&self, sender: Option<Address>, payer: Option<Address>) -> TxBase {
        TxBase {
            chain_id: self.chain_id,
            sender,
            payer,
            max_fee_per_gas: MAX_FEE,
            max_priority_fee_per_gas: PRIORITY_FEE,
            gas_limit: 200_000,
            calls: vec![vec![Call { to: self.recipient, value: TRANSFER, data: Bytes::new() }]],
            ..Default::default()
        }
    }

    pub(crate) fn pq_auth(signer: &PqSigner, hash: &B256) -> Bytes {
        [signer.scheme().authenticator().as_slice(), signer.public_key(), &signer.sign(hash)]
            .concat()
            .into()
    }

    pub(crate) fn pq_sender(&self, signer: &PqSigner) -> BaseTxEnvelope {
        Self::pq_signed(self.base(Some(signer.address()), None), signer)
    }

    /// [`Self::pq_sender`] declaring the transfer ceiling plus the authentication gas of the
    /// signer's full-form auth blob, for schemes whose authentication alone may exceed the ceiling.
    pub(crate) fn pq_sender_covering_auth(&self, signer: &PqSigner) -> BaseTxEnvelope {
        let scheme = signer.scheme();
        let auth_len = size_of::<Address>() + scheme.public_key_len() + scheme.signature_len();
        let mut tx = self.base(Some(signer.address()), None);
        tx.gas_limit += TxBaseGasSchedule::auth_exec(scheme)
            + TxBaseGasSchedule::COLD_SLOAD
            + TxBaseGasSchedule::AUTH_BYTE_COST * auth_len as u64;
        Self::pq_signed(tx, signer)
    }

    fn pq_signed(tx: TxBase, signer: &PqSigner) -> BaseTxEnvelope {
        let auth = Self::pq_auth(signer, &tx.sender_signature_hash());
        TxBaseSigned::new(tx, auth, Bytes::new()).into()
    }

    /// `authenticator || signature` over the key-omitted digest of `hash`: the key-omitted form.
    pub(crate) fn key_omitted_auth(signer: &PqSigner, hash: &B256) -> Bytes {
        let digest = base_common_consensus::TxBaseRegisteredKeyAuth::signing_hash(*hash);
        [signer.scheme().authenticator().as_slice(), &signer.sign(&digest)].concat().into()
    }

    pub(crate) fn key_omitted_sender(&self, signer: &PqSigner) -> BaseTxEnvelope {
        let tx = self.base(Some(signer.address()), None);
        let auth = Self::key_omitted_auth(signer, &tx.sender_signature_hash());
        TxBaseSigned::new(tx, auth, Bytes::new()).into()
    }

    /// An EIP-1559 call from `funder` at `nonce` registering `signer`'s key.
    pub(crate) fn register_key(
        &self,
        funder: &PrivateKeySigner,
        nonce: u64,
        signer: &PqSigner,
    ) -> BaseTxEnvelope {
        let input = IPqKeyRegistry::registerCall {
            authenticator: signer.scheme().authenticator(),
            publicKey: Bytes::copy_from_slice(signer.public_key()),
        }
        .abi_encode();
        self.eip1559(
            funder,
            nonce,
            TxKind::Call(PqKeyRegistry::ADDRESS),
            U256::ZERO,
            input.into(),
            300_000,
        )
    }

    pub(crate) fn k1_sender(&self, signer: &PrivateKeySigner, named: bool) -> BaseTxEnvelope {
        let tx = self.base(named.then(|| signer.address()), None);
        let sig = signer.sign_hash_sync(&tx.sender_signature_hash()).unwrap().as_bytes();
        let auth = if named {
            [TxBaseConstants::K1_AUTHENTICATOR.as_slice(), &sig].concat()
        } else {
            sig.to_vec()
        };
        TxBaseSigned::new(tx, auth.into(), Bytes::new()).into()
    }

    pub(crate) fn sponsored(&self, sender: &PrivateKeySigner, payer: &PqSigner) -> BaseTxEnvelope {
        let tx = self.base(None, Some(payer.address()));
        let sender_auth = sender.sign_hash_sync(&tx.sender_signature_hash()).unwrap().as_bytes();
        let payer_auth = Self::pq_auth(payer, &tx.payer_signature_hash(sender.address()));
        TxBaseSigned::new(tx, sender_auth.to_vec().into(), payer_auth).into()
    }

    /// [`Self::sponsored`] with a key-omitted payer blob.
    pub(crate) fn key_omitted_sponsored(
        &self,
        sender: &PrivateKeySigner,
        payer: &PqSigner,
    ) -> BaseTxEnvelope {
        let tx = self.base(None, Some(payer.address()));
        let sender_auth = sender.sign_hash_sync(&tx.sender_signature_hash()).unwrap().as_bytes();
        let payer_auth = Self::key_omitted_auth(payer, &tx.payer_signature_hash(sender.address()));
        TxBaseSigned::new(tx, sender_auth.to_vec().into(), payer_auth).into()
    }

    pub(crate) fn eip1559_transfer(&self, signer: &PrivateKeySigner) -> BaseTxEnvelope {
        self.eip1559(signer, 0, TxKind::Call(self.recipient), TRANSFER, Bytes::new(), 21_000)
    }

    pub(crate) fn eip1559(
        &self,
        signer: &PrivateKeySigner,
        nonce: u64,
        to: TxKind,
        value: U256,
        input: Bytes,
        gas_limit: u64,
    ) -> BaseTxEnvelope {
        let tx = TxEip1559 {
            chain_id: self.chain_id,
            nonce,
            gas_limit,
            max_fee_per_gas: MAX_FEE,
            max_priority_fee_per_gas: PRIORITY_FEE,
            to,
            value,
            input,
            ..Default::default()
        };
        let sig = signer.sign_hash_sync(&tx.signature_hash()).unwrap();
        BaseTxEnvelope::Eip1559(tx.into_signed(sig))
    }
}
