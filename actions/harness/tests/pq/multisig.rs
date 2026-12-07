//! Deploy and transact with the Solidity 2-of-2 account via the production EVM.

use alloy_consensus::TxReceipt;
use alloy_primitives::{Bytes, TxKind, U256, hex, keccak256};
use alloy_signer::SignerSync;
use alloy_sol_types::{SolCall, SolValue, sol};
use base_common_evm::MeteredGas;
use base_common_pq::{PqScheme, PqSigner};
use base_test_utils::Account;
use rstest::rstest;

use crate::env::{FUNDING, PqTestEnv, TRANSFER, Transfer};

sol! {
    function execute(address to, uint256 value, bytes data, bytes k1Signature, bytes pqPublicKey, bytes pqSignature)
        external returns (bytes);
}

const INIT_CODE: &str =
    include_str!("../../../../crates/common/evm2/tests/fixtures/pq_multisig_account.hex");

#[rstest]
#[case(PqScheme::Falcon512)]
#[case(PqScheme::LeanSphincs)]
#[tokio::test(flavor = "current_thread")]
async fn multisig_requires_both_signatures(#[case] scheme: PqScheme) {
    let pq = PqSigner::from_seed(scheme, [42; 32]);
    let owner = Account::Alice.signer();
    let relayer = Account::Deployer.signer();
    let account = relayer.address().create(0);
    let recipient = Account::Bob.address();
    let mut env = PqTestEnv::new(Some(0), [account]);
    let transfer = Transfer::new(env.chain_id(), recipient);
    let before = env.balance(recipient);

    let mut init = hex::decode(INIT_CODE.trim()).unwrap();
    init.extend((owner.address(), scheme.authenticator(), pq.address()).abi_encode());
    let deploy = transfer.eip1559(&relayer, 0, TxKind::Create, U256::ZERO, init.into(), 2_000_000);
    let block = env.sequencer.build_next_block_with_transactions(vec![deploy]).await;
    assert!(env.user_receipts(&block)[0].0.status());
    assert!(env.sequencer.has_code(account));
    env.derive(block).await;

    let digest = keccak256(
        (U256::from(env.chain_id()), account, U256::ZERO, recipient, TRANSFER, keccak256([]))
            .abi_encode(),
    );
    let valid = executeCall {
        to: recipient,
        value: TRANSFER,
        data: Bytes::new(),
        k1Signature: owner.sign_hash_sync(&digest).unwrap().as_bytes().to_vec().into(),
        pqPublicKey: Bytes::copy_from_slice(pq.public_key()),
        pqSignature: pq.sign(&digest).into(),
    };
    let mut omitted = valid.clone();
    omitted.pqSignature = Bytes::new();
    let mut corrupted = valid.clone();
    let mut signature = corrupted.pqSignature.to_vec();
    signature[0] ^= 1;
    corrupted.pqSignature = signature.into();
    let results =
        [("missing", omitted, false), ("corrupted", corrupted, false), ("valid", valid, true)];
    for (index, (name, call, success)) in results.into_iter().enumerate() {
        let tx = transfer.eip1559(
            &relayer,
            index as u64 + 1,
            TxKind::Call(account),
            U256::ZERO,
            call.abi_encode().into(),
            1_000_000,
        );
        MeteredGas::clear();
        let block = env.sequencer.build_next_block_with_transactions(vec![tx]).await;
        let metered = MeteredGas::take().expect("single user transaction publishes metered gas");
        let (receipt, gas) = env.user_receipts(&block).pop().unwrap();
        assert_eq!(receipt.status(), success, "{scheme:?}, {name}");
        assert!(metered.gas_used < gas, "execution should not exhaust the gas limit");
        println!(
            "{scheme:?} multisig ({name}): {} metered gas, {gas} billed gas",
            metered.gas_used
        );
        assert_eq!(env.balance(recipient), if success { before + TRANSFER } else { before });
        assert_eq!(env.balance(account), if success { FUNDING - TRANSFER } else { FUNDING });
        env.derive(block).await;
    }
}
