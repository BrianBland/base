//! Exercises the Solidity 2-of-2 account on the Base revm reference engine.

use alloy_consensus::crypto::secp256k1::{recover_signer, sign_message};
use alloy_primitives::{Address, B256, Bytes, TxKind, U256, hex, keccak256};
use alloy_sol_types::{SolCall, SolValue, sol};
use base_common_evm::{BaseSpecId, BaseTransaction, Builder, DefaultBase, L1BlockInfo, MeteredGas};
use base_common_genesis::{BaseUpgrade, RollupConfig};
use base_common_pq::{PqScheme, PqSigner};
use revm::{
    ExecuteCommitEvm,
    bytecode::Bytecode,
    context::{CfgEnv, Context, TxEnv},
    database::InMemoryDB,
    state::AccountInfo,
};

sol! {
    function execute(address to, uint256 value, bytes data, bytes k1Signature, bytes pqPublicKey, bytes pqSignature)
        external returns (bytes);
    function nonce() external view returns (uint256);
}

// From the test-utils contracts directory:
// forge build src/PqMultisigAccount.sol --use 0.8.36 --evm-version osaka --no-metadata --out out/pq-fixture
// jq -r '.bytecode.object' out/pq-fixture/PqMultisigAccount.sol/PqMultisigAccount.json
const INIT_CODE: &str = include_str!("fixtures/pq_multisig_account.hex");
const RELAYER: Address = Address::repeat_byte(0x11);
const TARGET: Address = Address::repeat_byte(0x22);
const CHAIN_ID: u64 = 1;

fn tx(nonce: u64, kind: TxKind, data: Bytes) -> BaseTransaction<TxEnv> {
    let base = TxEnv::builder()
        .caller(RELAYER)
        .chain_id(Some(CHAIN_ID))
        .nonce(nonce)
        .kind(kind)
        .data(data)
        .gas_limit(2_000_000);
    let mut tx = BaseTransaction::builder().base(base).build_fill();
    tx.enveloped_tx = Some(Bytes::from_static(&[0x02]));
    tx
}

#[test]
fn pq_multisig_executes_with_both_owners_only_at_zenith() {
    let mut config = RollupConfig::default();
    config.upgrades.base.everest = Some(0);
    config.upgrades.base.zenith = Some(42);
    let init_code = hex::decode(INIT_CODE.trim()).unwrap();

    // `PqMultisigAccount` accepts only the Falcon-512 and leanSPHINCS verifiers.
    for scheme in [PqScheme::Falcon512, PqScheme::LeanSphincs] {
        let pq = PqSigner::from_seed(scheme, [42; 32]);
        let account = RELAYER.create(0);
        let payload = Bytes::from_static(b"hello");
        let digest = keccak256(
            (U256::from(CHAIN_ID), account, U256::ZERO, TARGET, U256::ZERO, keccak256(&payload))
                .abi_encode(),
        );
        let k1_signature = sign_message(B256::repeat_byte(7), digest).unwrap();
        let k1_owner = recover_signer(&k1_signature, digest).unwrap();
        let valid = executeCall {
            to: TARGET,
            value: U256::ZERO,
            data: payload.clone(),
            k1Signature: Bytes::copy_from_slice(&k1_signature.as_bytes()),
            pqPublicKey: Bytes::copy_from_slice(pq.public_key()),
            pqSignature: pq.sign(&digest).into(),
        };
        for timestamp in [41, 42] {
            let spec = BaseSpecId::from_timestamp(config.clone(), timestamp);
            let mut db = InMemoryDB::default();
            // Echo calldata so the account's return value proves the target was called.
            db.insert_account_info(
                TARGET,
                AccountInfo {
                    code: Some(Bytecode::new_raw(hex!("365f5f37365ff3").into())),
                    ..Default::default()
                },
            );
            let mut evm = Context::base()
                .with_db(db)
                .with_chain(L1BlockInfo {
                    l2_block: Some(U256::ZERO),
                    operator_fee_scalar: Some(U256::ZERO),
                    operator_fee_constant: Some(U256::ZERO),
                    ..Default::default()
                })
                .with_cfg(CfgEnv::new_with_spec(spec).with_chain_id(CHAIN_ID))
                .build_base();
            let args = (k1_owner, scheme.authenticator(), pq.address()).abi_encode();
            let deploy = tx(0, TxKind::Create, [init_code.as_slice(), &args].concat().into());
            let deployed = evm.transact_commit(deploy).unwrap();
            assert_eq!(deployed.created_address(), Some(account));

            let mut bad_k1 = valid.clone();
            bad_k1.k1Signature = Bytes::from(vec![0; 65]);
            let mut bad_pq = valid.clone();
            let mut signature = bad_pq.pqSignature.to_vec();
            signature[0] ^= 1;
            bad_pq.pqSignature = signature.into();
            for (tx_nonce, invalid) in [(1, bad_k1), (2, bad_pq)] {
                let result = evm
                    .transact_commit(tx(
                        tx_nonce,
                        TxKind::Call(account),
                        invalid.abi_encode().into(),
                    ))
                    .unwrap();
                assert!(!result.is_success());
            }

            let calldata: Bytes = valid.abi_encode().into();
            let active = spec.upgrade() == BaseUpgrade::Zenith;
            let result =
                evm.transact_commit(tx(3, TxKind::Call(account), calldata.clone())).unwrap();
            assert_eq!(result.is_success(), active, "{scheme:?}: {result:?}");
            if active {
                let metered = MeteredGas::take().unwrap().gas_used;
                println!(
                    "{scheme:?} execute: {metered} metered gas, {} billed gas",
                    result.tx_gas_used()
                );
                assert_eq!(
                    executeCall::abi_decode_returns(result.output().unwrap()).unwrap(),
                    payload
                );
                let replay = evm.transact_commit(tx(4, TxKind::Call(account), calldata)).unwrap();
                assert!(!replay.is_success());
            }
            let nonce_result = evm
                .transact_commit(tx(
                    if active { 5 } else { 4 },
                    TxKind::Call(account),
                    nonceCall {}.abi_encode().into(),
                ))
                .unwrap();
            assert_eq!(
                nonceCall::abi_decode_returns(nonce_result.output().unwrap()).unwrap(),
                U256::from(u8::from(active))
            );
        }
    }
}
