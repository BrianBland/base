//! Unsafe block signing over the in-memory gossip transport.

use std::sync::Arc;

use base_action_harness::TestGossipTransport;
use base_common_pq::{PqScheme, PqSigner};
use base_consensus_node::GossipTransport;
use base_consensus_sources::BlockSigner;
use base_test_utils::Account;
use rstest::rstest;

use crate::env::PqTestEnv;

#[rstest]
#[case(PqScheme::Falcon512)]
#[case(PqScheme::LeanSphincs)]
#[tokio::test]
async fn pq_unsafe_head_requires_the_expected_signer(#[case] scheme: PqScheme) {
    let pq = Arc::new(PqSigner::from_seed(scheme, [42; 32]));
    let expected = pq.address();
    let signer = BlockSigner::LocalPq(pq).start().await.unwrap();
    let mut env = PqTestEnv::new(Some(0), []);
    let (p2p, mut transport) = TestGossipTransport::channel();
    env.sequencer.set_supervised_p2p(p2p);
    transport.set_block_signer(expected);
    transport.set_chain_id(env.chain_id());
    transport.enable_pq_signing(&env.harness.rollup_config);
    let mut node =
        env.harness.create_test_rollup_node(&env.sequencer, env.chain.clone(), transport);
    node.initialize().await;

    let block = env.sequencer.build_next_block_with_single_transaction().await;
    env.sequencer.set_unsafe_block_signer(Account::Alice.signer());
    env.sequencer.broadcast_unsafe_block(&block);
    node.run_until_idle().await;
    assert_eq!(node.l2_unsafe().block_info.number, 0);

    env.sequencer.broadcast_signed_unsafe_block(&block, &signer, expected).await.unwrap();
    node.run_until_idle().await;
    assert_eq!(node.l2_unsafe().block_info.hash, block.header.hash_slow());
    assert_eq!(node.l2_safe_number(), 0);
}

#[tokio::test]
async fn secp256k1_unsafe_head_still_works_before_zenith() {
    let mut env = PqTestEnv::new(None, []);
    let transport = env.harness.create_signing_p2p(&mut env.sequencer, Account::Alice.signer());
    let mut node =
        env.harness.create_test_rollup_node(&env.sequencer, env.chain.clone(), transport);
    node.initialize().await;
    let block = env.sequencer.build_next_block_with_single_transaction().await;
    env.sequencer.broadcast_unsafe_block(&block);
    node.run_until_idle().await;
    assert_eq!(node.l2_unsafe().block_info.hash, block.header.hash_slow());
}
