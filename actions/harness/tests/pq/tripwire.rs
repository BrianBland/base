//! The optional chain-wide `secp256k1` and `ecrecover` tripwire (`docs/pq/SPEC.md` section 8.3)
//! through block building, execution and derivation.

use alloy_consensus::TxReceipt;
use alloy_primitives::{Address, B256, Bytes, TxKind, U256, hex};
use alloy_signer::SignerSync;
use alloy_signer_local::PrivateKeySigner;
use alloy_sol_types::SolCall;
use base_action_harness::TEST_ACCOUNT_KEY;
use base_common_consensus::{
    BaseTxEnvelope, Call, TxBase, TxBaseAccountConfig, TxBaseAccountOwner, TxBaseConfigAuth,
    TxBaseConstants, TxBaseRecoveryAuth, TxBaseSigned,
};
use base_common_pq::{PqScheme, PqSigner};
use base_common_pq_recovery::test_utils::RecoveryFixture;
use base_common_precompiles::{
    ActivationFeature, ActivationRegistryStorage, ConfigurableAccountsStorage, IActivationRegistry,
    Secp256k1Tripwire,
};
use base_test_utils::Account;

use crate::env::{PqTestEnv, Transfer};

/// A contract that `STATICCALL`s `ecrecover` with its calldata and stores the size of the
/// returned data in slot 0 and the gas the call and its surrounding instructions used in slot 1.
const ECRECOVER_PROBE_INIT_CODE: &str = concat!(
    "601a600a5f39601a5ff3",
    "365f5f37",
    "5a",
    "5f5f365f6001612710fa",
    "50",
    "5a",
    "9003",
    "600155",
    "3d5f55",
    "00",
);

/// Slot-1 value of the probe: the 3,000-gas `ecrecover` charge, 100 for the warm `STATICCALL`
/// and 18 for the instructions between the two `GAS` reads.
const ECRECOVER_PROBE_GAS: u64 = 3_118;

const GAS_LIMIT: u64 = 1_000_000;
const MAX_FEE: u128 = 1_000_000_000;

/// A configurable-account owner: a `secp256k1` key or a Falcon-512 key.
enum Owner {
    K1(PrivateKeySigner),
    Falcon(PqSigner),
}

impl Owner {
    fn address(&self) -> Address {
        match self {
            Self::K1(signer) => signer.address(),
            Self::Falcon(signer) => signer.address(),
        }
    }

    fn sign(&self, digest: &B256) -> Vec<u8> {
        match self {
            Self::K1(signer) => signer.sign_hash_sync(digest).unwrap().as_bytes().to_vec(),
            Self::Falcon(signer) => Transfer::pq_auth(signer, digest).to_vec(),
        }
    }
}

/// A version-0 configuration of `owners`, each of weight 1.
fn config(salt: B256, threshold: u8, owners: &[&Owner]) -> TxBaseAccountConfig {
    let mut owners: Vec<_> = owners
        .iter()
        .map(|owner| TxBaseAccountOwner { owner: owner.address(), weight: 1 })
        .collect();
    owners.sort_by_key(|owner| owner.owner);
    TxBaseAccountConfig { salt, version: 0, threshold, owners }
}

/// The recovery fixture's new configuration: 2-of-2 `secp256k1` + Falcon-512.
fn recovered_owners() -> (Owner, Owner) {
    (
        Owner::K1(
            PrivateKeySigner::from_bytes(&B256::repeat_byte(RecoveryFixture::K1_OWNER_KEY_BYTE))
                .unwrap(),
        ),
        Owner::Falcon(PqSigner::from_seed(
            PqScheme::Falcon512,
            [RecoveryFixture::FALCON_OWNER_SEED_BYTE; 32],
        )),
    )
}

/// A Base transaction from `sender` running `calls` in one phase.
fn base_tx(chain_id: u64, sender: Address, nonce: u64, calls: Vec<Call>) -> TxBase {
    TxBase {
        chain_id,
        sender: Some(sender),
        nonce_sequence: nonce,
        max_fee_per_gas: MAX_FEE,
        max_priority_fee_per_gas: 1_000,
        gas_limit: GAS_LIMIT,
        calls: vec![calls],
        ..Default::default()
    }
}

/// `tx` from the configurable account of `config`, signed by `signers`.
fn configured(tx: TxBase, config: &TxBaseAccountConfig, signers: &[&Owner]) -> BaseTxEnvelope {
    let account = tx.sender.unwrap();
    let digest = config.owner_digest(tx.sender_signature_hash(), account);
    let mut signers = signers.to_vec();
    signers.sort_by_key(|owner| owner.address());
    let signatures: Vec<_> = signers.iter().map(|owner| owner.sign(&digest)).collect();
    let signatures: Vec<&[u8]> = signatures.iter().map(Vec::as_slice).collect();
    let auth = TxBaseConfigAuth::encode(config, &signatures);
    TxBaseSigned::new(tx, auth.into(), Bytes::new()).into()
}

/// A Base transaction from the `secp256k1` key `signer` at `nonce`: bare, or `named` with the
/// `secp256k1` authenticator.
fn k1(chain_id: u64, signer: &PrivateKeySigner, nonce: u64, named: bool) -> BaseTxEnvelope {
    let tx = TxBase {
        sender: named.then(|| signer.address()),
        ..base_tx(chain_id, signer.address(), nonce, Vec::new())
    };
    let signature = signer.sign_hash_sync(&tx.sender_signature_hash()).unwrap().as_bytes();
    let auth = if named {
        [TxBaseConstants::K1_AUTHENTICATOR.as_slice(), &signature].concat()
    } else {
        signature.to_vec()
    };
    TxBaseSigned::new(tx, auth.into(), Bytes::new()).into()
}

fn storage(env: &PqTestEnv, address: Address, slot: U256) -> U256 {
    env.sequencer.engine_client().storage_at(address, slot)
}

fn latch(env: &PqTestEnv) -> U256 {
    storage(env, ActivationRegistryStorage::ADDRESS, Secp256k1Tripwire::latch_slot())
}

/// `tx` from the named Falcon-512 account of `signer`.
fn falcon(tx: TxBase, signer: &PqSigner) -> BaseTxEnvelope {
    let auth = Transfer::pq_auth(signer, &tx.sender_signature_hash());
    TxBaseSigned::new(tx, auth, Bytes::new()).into()
}

fn registry_call(input: Vec<u8>) -> Call {
    Call { to: ActivationRegistryStorage::ADDRESS, value: U256::ZERO, data: input.into() }
}

/// `ecrecover` input for a valid signature by Alice over a fixed digest.
fn ecrecover_input() -> Bytes {
    let digest = B256::repeat_byte(0x11);
    let signature = Account::Alice.signer().sign_hash_sync(&digest).unwrap();
    let mut input = digest.to_vec();
    input.extend_from_slice(&U256::from(27 + u8::from(signature.v())).to_be_bytes::<32>());
    input.extend_from_slice(&signature.r().to_be_bytes::<32>());
    input.extend_from_slice(&signature.s().to_be_bytes::<32>());
    input.into()
}

/// A PQ administrator sets the tripwire latch in block `N`, where a `secp256k1` transaction after
/// it still executes and `ecrecover` still recovers. From block `N + 1` every `secp256k1`
/// authentication is rejected and `ecrecover` recovers nothing, the latch cannot be cleared, and
/// post-quantum senders, configurable accounts whose post-quantum owners meet the threshold, and a
/// seed-ownership recovery still execute. Every block is also derived by the verifier.
#[tokio::test(flavor = "current_thread")]
async fn secp256k1_tripwire_latches_from_the_next_block() {
    let admin = PrivateKeySigner::from_bytes(&TEST_ACCOUNT_KEY).unwrap();
    let alice = Account::Alice.signer();
    let bob = Account::Bob.signer();
    let recipient = Account::Deployer.address();
    let pq_admin = PqSigner::from_seed(PqScheme::Falcon512, [0x61; 32]);
    let pq_sender = PqSigner::from_seed(PqScheme::Falcon512, [0x62; 32]);
    let dormant = Owner::K1(Account::Charlie.signer());
    let first = Owner::Falcon(PqSigner::from_seed(PqScheme::Falcon512, [0x63; 32]));
    let second = Owner::Falcon(PqSigner::from_seed(PqScheme::Falcon512, [0x64; 32]));
    let two_of_three = config(B256::repeat_byte(1), 2, &[&dormant, &first, &second]);
    let one_of_two = config(B256::repeat_byte(2), 1, &[&dormant, &first]);
    let two_of_two = config(B256::repeat_byte(3), 2, &[&dormant, &first]);
    let (recovered_k1, recovered_falcon) = recovered_owners();
    let recovered_config = config(RecoveryFixture::SALT, 2, &[&recovered_k1, &recovered_falcon]);
    assert_eq!(recovered_config.hash(), RecoveryFixture::CONFIG_HASH);
    let probe = alice.address().create(0);
    let mut env = PqTestEnv::new(
        Some(0),
        [
            pq_admin.address(),
            pq_sender.address(),
            two_of_three.account(),
            one_of_two.account(),
            two_of_two.account(),
            RecoveryFixture::ACCOUNT,
        ],
    );
    let chain_id = env.chain_id();
    assert_eq!(chain_id, RecoveryFixture::CHAIN_ID);
    let transfer = Transfer::new(chain_id, recipient);
    let tripwire = ActivationFeature::Secp256k1Tripwire.id();

    // Before the tripwire: the PQ administrator takes over and the `ecrecover` probe is deployed.
    let set_admin = IActivationRegistry::setAdminCall { newAdmin: pq_admin.address() }.abi_encode();
    let block = env
        .sequencer
        .build_next_block_with_transactions(vec![
            transfer.eip1559(
                &admin,
                0,
                TxKind::Call(ActivationRegistryStorage::ADDRESS),
                U256::ZERO,
                set_admin.into(),
                200_000,
            ),
            transfer.eip1559(
                &alice,
                0,
                TxKind::Create,
                U256::ZERO,
                hex::decode(ECRECOVER_PROBE_INIT_CODE).unwrap().into(),
                200_000,
            ),
        ])
        .await;
    assert!(env.user_receipts(&block).iter().all(|(receipt, _)| receipt.status()));
    env.derive(block).await;

    // Block N: the latch is set; a later `secp256k1` transaction and `ecrecover` still work.
    let activate = IActivationRegistry::activateCall { feature: tripwire }.abi_encode();
    let block = env
        .sequencer
        .build_next_block_with_transactions(vec![
            falcon(
                base_tx(chain_id, pq_admin.address(), 0, vec![registry_call(activate)]),
                &pq_admin,
            ),
            transfer.eip1559(
                &alice,
                1,
                TxKind::Call(probe),
                U256::ZERO,
                ecrecover_input(),
                200_000,
            ),
            k1(chain_id, &bob, 0, true),
        ])
        .await;
    assert!(env.user_receipts(&block).iter().all(|(receipt, _)| receipt.status()));
    assert_eq!(latch(&env), U256::ONE);
    assert_eq!(storage(&env, probe, U256::ZERO), U256::from(32), "ecrecover recovers in block N");
    assert_eq!(storage(&env, probe, U256::ONE), U256::from(ECRECOVER_PROBE_GAS));
    env.derive(block).await;

    // Block N + 1 onward: every `secp256k1` authentication is rejected.
    let k1_rejected = [
        transfer.eip1559(&alice, 2, TxKind::Call(recipient), U256::ONE, Bytes::new(), 21_000),
        k1(chain_id, &bob, 1, false),
        k1(chain_id, &bob, 1, true),
        configured(
            base_tx(chain_id, two_of_two.account(), 0, Vec::new()),
            &two_of_two,
            &[&dormant, &first],
        ),
        configured(
            base_tx(chain_id, two_of_three.account(), 0, Vec::new()),
            &two_of_three,
            &[&dormant, &first],
        ),
    ];
    for tx in k1_rejected {
        env.assert_not_included(tx).await;
    }

    // Post-quantum authentication, minimal post-quantum owner subsets, a seed-ownership recovery
    // and the disabled `ecrecover` still execute; the latch cannot be cleared.
    let deactivate = IActivationRegistry::deactivateCall { feature: tripwire }.abi_encode();
    let probe_call = Call { to: probe, value: U256::ZERO, data: ecrecover_input() };
    let recovery_auth = TxBaseRecoveryAuth::encode(
        RecoveryFixture::HASH_ID,
        &recovered_config,
        RecoveryFixture::PROOF,
    );
    let block = env
        .sequencer
        .build_next_block_with_transactions(vec![
            falcon(base_tx(chain_id, pq_sender.address(), 0, vec![probe_call]), &pq_sender),
            configured(
                base_tx(chain_id, two_of_three.account(), 0, Vec::new()),
                &two_of_three,
                &[&first, &second],
            ),
            configured(
                base_tx(chain_id, one_of_two.account(), 0, Vec::new()),
                &one_of_two,
                &[&first],
            ),
            TxBaseSigned::new(RecoveryFixture::tx(), recovery_auth.into(), Bytes::new()).into(),
            falcon(
                base_tx(chain_id, pq_admin.address(), 1, vec![registry_call(deactivate)]),
                &pq_admin,
            ),
        ])
        .await;
    let statuses: Vec<_> =
        env.user_receipts(&block).iter().map(|(receipt, _)| receipt.status()).collect();
    assert_eq!(statuses, [true, true, true, true, false], "deactivate reverts IrreversibleFeature");
    assert_eq!(latch(&env), U256::ONE);
    assert_eq!(storage(&env, probe, U256::ZERO), U256::ZERO, "ecrecover recovers nothing");
    assert_eq!(storage(&env, probe, U256::ONE), U256::from(ECRECOVER_PROBE_GAS), "for 3,000 gas");
    let config_hash_slot = ConfigurableAccountsStorage::config_hash_slot(RecoveryFixture::ACCOUNT);
    assert_eq!(
        storage(&env, ConfigurableAccountsStorage::ADDRESS, config_hash_slot),
        U256::from_be_bytes(RecoveryFixture::CONFIG_HASH.0),
    );
    env.derive(block).await;

    // The recovered 2-of-2 `secp256k1` + Falcon-512 account needs its `secp256k1` owner, so it
    // cannot transact; a 1-of-2 account keeps transacting with its Falcon-512 owner alone.
    env.assert_not_included(configured(
        base_tx(chain_id, RecoveryFixture::ACCOUNT, 1, Vec::new()),
        &recovered_config,
        &[&recovered_k1, &recovered_falcon],
    ))
    .await;
    let block = env
        .sequencer
        .build_next_block_with_transactions(vec![configured(
            base_tx(chain_id, one_of_two.account(), 1, Vec::new()),
            &one_of_two,
            &[&first],
        )])
        .await;
    assert!(env.user_receipts(&block)[0].0.status());
    env.derive(block).await;
}
