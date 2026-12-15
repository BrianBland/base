//! Named transaction authentication and fork gating through execution and derivation.

use alloy_consensus::TxReceipt;
use alloy_primitives::{Bytes, U256};
use base_action_harness::VerifierError;
use base_common_consensus::TxBaseSigned;
use base_common_evm::MeteredGas;
use base_common_pq::{PqScheme, PqSigner};
use base_test_utils::Account;
use rstest::rstest;

use crate::env::{FUNDING, PqTestEnv, TRANSFER, Transfer};

#[rstest]
#[case(PqScheme::Falcon512, 3_000, 1_583)]
#[case(PqScheme::LeanSphincs, 17_000, 7_792)]
#[tokio::test(flavor = "current_thread")]
async fn named_sender_executes_and_derives(
    #[case] scheme: PqScheme,
    #[case] auth_execution: u64,
    #[case] auth_len: u64,
) {
    let signer = PqSigner::from_seed(scheme, [42; 32]);
    let sender = signer.address();
    let recipient = Account::Bob.address();
    let mut env = PqTestEnv::new(Some(0), [sender]);
    let before = env.balance(recipient);
    let transfer = Transfer::new(env.chain_id(), recipient);
    let mut tx = transfer.base(Some(sender), None);
    // Everest bills the limit. Use the exact sender floor so the transfer also checks
    // that intrinsic gas (with the PQ term) suffices for this no-code execution.
    let unsigned = TxBaseSigned::new(tx.clone(), Bytes::new(), Bytes::new());
    let floor = empty_eoa_transfer_gas(&unsigned, auth_execution, auth_len);
    if scheme == PqScheme::Falcon512 {
        tx.gas_limit = floor - 1;
        let auth = Transfer::pq_auth(&signer, &tx.sender_signature_hash());
        env.assert_not_included(TxBaseSigned::new(tx.clone(), auth, Bytes::new()).into()).await;
    }
    tx.gas_limit = floor;
    let auth = Transfer::pq_auth(&signer, &tx.sender_signature_hash());
    let tx = TxBaseSigned::new(tx, auth, Bytes::new()).into();
    MeteredGas::clear();
    let block = env.sequencer.build_next_block_with_transactions(vec![tx]).await;
    let (receipt, gas) = env.user_receipts(&block).pop().unwrap();
    assert!(receipt.status());
    let signed = block.body.transactions.last().unwrap().as_base_tx().unwrap();
    assert_eq!(signed.sender_auth().len() as u64, auth_len);
    assert_eq!(gas, empty_eoa_transfer_gas(signed, auth_execution, auth_len));
    assert_eq!(MeteredGas::take().unwrap().gas_used, gas);
    assert_eq!(env.balance(recipient), before + TRANSFER);
    assert!(env.balance(sender) < FUNDING - TRANSFER);
    env.derive(block).await;
}

// One empty-data transfer to an existing EOA: no bytecode or account creation.
const fn empty_eoa_transfer_gas(signed: &TxBaseSigned, auth_execution: u64, auth_len: u64) -> u64 {
    let zero = signed.metered_payload_zero_bytes() as u64;
    let nonzero = signed.metered_payload_len() as u64 - zero;
    12_000 + 2_600 + 6_000 + auth_execution + 2_100 + 16 * auth_len + 10 * (zero + 4 * nonzero)
}

#[tokio::test]
async fn named_falcon_payer_is_charged_instead_of_sender() {
    let payer = PqSigner::from_seed(PqScheme::Falcon512, [42; 32]);
    let sender = Account::Alice.signer();
    let recipient = Account::Bob.address();
    let mut env = PqTestEnv::new(Some(0), [payer.address()]);
    let before_sender = env.balance(sender.address());
    let before_recipient = env.balance(recipient);
    let tx = Transfer::new(env.chain_id(), recipient).sponsored(&sender, &payer);
    let block = env.sequencer.build_next_block_with_transactions(vec![tx]).await;
    let (receipt, gas) = env.user_receipts(&block).pop().unwrap();
    assert!(receipt.status());
    assert_eq!(env.balance(sender.address()), before_sender - TRANSFER);
    assert_eq!(env.balance(recipient), before_recipient + TRANSFER);
    let fees = block.body.transactions.last().unwrap().as_base_tx().unwrap().tx();
    let price =
        U256::from(fees.max_fee_per_gas.min(
            u128::from(block.header.base_fee_per_gas.unwrap()) + fees.max_priority_fee_per_gas,
        ));
    assert!(price > U256::ZERO);
    assert_eq!(gas, fees.gas_limit + 3_000 + 2_100 + 16 * 1_583);
    assert_eq!(env.balance(payer.address()), FUNDING - price * U256::from(gas));
    env.derive(block).await;
}

#[tokio::test]
async fn sequencer_rejects_pq_before_zenith() {
    let signer = PqSigner::from_seed(PqScheme::Falcon512, [42; 32]);
    let mut env = PqTestEnv::new(None, [signer.address()]);
    let tx = Transfer::new(env.chain_id(), Account::Bob.address()).pq_sender(&signer);
    env.assert_not_included(tx).await;
}

#[tokio::test]
async fn verifier_does_not_adopt_batch_with_pre_zenith_pq_transaction() {
    let signer = PqSigner::from_seed(PqScheme::Falcon512, [42; 32]);
    let mut env = PqTestEnv::new(None, [signer.address()]);
    let valid = env.sequencer.build_next_block_with_single_transaction().await;
    env.derive(valid).await;
    let safe = env.node.l2_safe();

    let mut block = env.sequencer.build_empty_block().await;
    let tx = Transfer::new(env.chain_id(), Account::Bob.address()).pq_sender(&signer);
    block.body.transactions.push(tx);
    // This synthetic batch is not the sequencer's empty block: compare safe heads
    // rather than consulting the state-root cross-check against that empty block.
    env.node.register_block_hash(block.header.number, block.header.hash_slow());
    env.post(block).await;
    match env.node.act_l2_pipeline_until(|_| false, 100).await {
        Ok((steps, false)) => assert!(steps < 100, "derivation must reach EOF"),
        Err(VerifierError::Execution(err)) => assert!(
            err.to_string().contains("unsupported authenticator"),
            "expected the execution activation gate to reject the batch: {err}"
        ),
        other => panic!("unexpected derivation outcome: {other:?}"),
    }
    assert_eq!(env.node.l2_safe(), safe);
    assert_eq!(env.node.derived_user_tx_counts(), &[(1, 1)]);
}

#[tokio::test]
async fn sequencer_rejects_corrupted_pq_signature() {
    let signer = PqSigner::from_seed(PqScheme::Falcon512, [42; 32]);
    let mut env = PqTestEnv::new(Some(0), [signer.address()]);
    let tx = Transfer::new(env.chain_id(), Account::Bob.address()).pq_sender(&signer);
    let signed = tx.as_base_tx().unwrap();
    let mut auth = signed.sender_auth().to_vec();
    auth[20 + signer.public_key().len()] ^= 1;
    let corrupted = TxBaseSigned::new(signed.tx().clone(), auth.into(), Bytes::new());
    env.assert_not_included(corrupted.into()).await;
    let block = env.sequencer.build_next_block_with_transactions(vec![tx]).await;
    assert!(env.user_receipts(&block)[0].0.status());
    env.derive(block).await;
}

/// A key-omitted Falcon-512 sender is not included before its key is registered. Once a
/// registration is included, a key-omitted sender transfer charged its sender floor (an
/// authentication term of `3,000 + 2,100 + 16 * 686 + 2,700 = 18,776`) and a key-omitted payer
/// transfer charged `gas_limit + 18,776` execute and derive.
#[tokio::test(flavor = "current_thread")]
async fn key_omitted_falcon_transfers_execute_and_derive_after_registration() {
    let signer = PqSigner::from_seed(PqScheme::Falcon512, [43; 32]);
    let sender = signer.address();
    let registrar = Account::Deployer.signer();
    let sponsored = Account::Alice.signer();
    let recipient = Account::Bob.address();
    let mut env = PqTestEnv::new(Some(0), [sender, registrar.address()]);
    let transfer = Transfer::new(env.chain_id(), recipient);

    let mut tx = transfer.base(Some(sender), None);
    let unsigned = TxBaseSigned::new(tx.clone(), Bytes::new(), Bytes::new());
    tx.gas_limit = empty_eoa_transfer_gas(&unsigned, 3_000 + 2_700, 686);
    let auth = Transfer::key_omitted_auth(&signer, &tx.sender_signature_hash());
    let key_omitted: base_common_consensus::BaseTxEnvelope =
        TxBaseSigned::new(tx, auth, Bytes::new()).into();
    env.assert_not_included(key_omitted.clone()).await;

    let registration = env
        .sequencer
        .build_next_block_with_transactions(vec![transfer.register_key(&registrar, 0, &signer)])
        .await;
    assert!(env.user_receipts(&registration)[0].0.status());
    env.derive(registration).await;

    let before = env.balance(recipient);
    let payer_before = env.balance(sender);
    let sponsored_tx = transfer.key_omitted_sponsored(&sponsored, &signer);
    let block =
        env.sequencer.build_next_block_with_transactions(vec![key_omitted, sponsored_tx]).await;
    let receipts = env.user_receipts(&block);
    assert_eq!(receipts.len(), 2);
    let txs = &block.body.transactions[block.body.transactions.len() - 2..];
    let as_sender = txs[0].as_base_tx().unwrap();
    assert_eq!(as_sender.sender_auth().len(), 686);
    assert!(receipts[0].0.status());
    assert_eq!(receipts[0].1, empty_eoa_transfer_gas(as_sender, 3_000 + 2_700, 686));
    let as_payer = txs[1].as_base_tx().unwrap();
    assert_eq!(as_payer.payer_auth().len(), 686);
    assert!(receipts[1].0.status());
    assert_eq!(receipts[1].1, as_payer.tx().gas_limit + 18_776);
    assert_eq!(env.balance(recipient), before + TRANSFER + TRANSFER);
    assert!(env.balance(sender) < payer_before - TRANSFER);
    env.derive(block).await;
}
