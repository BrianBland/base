//! Block Handler

use std::{
    collections::{BTreeMap, HashSet},
    num::NonZeroUsize,
    time::SystemTime,
};

use alloy_primitives::{Address, B256};
use base_common_genesis::{BaseFeature, RollupConfig};
use base_common_rpc_types_engine::{NetworkPayloadEnvelope, PayloadEnvelopeError};
use libp2p::gossipsub::{IdentTopic, Message, MessageAcceptance, TopicHash};
use lru::LruCache;
use tokio::sync::watch::Receiver;
use tracing::instrument;

use crate::{HandlerEncodeError, Metrics};

/// This trait defines the functionality required to process incoming messages
/// and determine their acceptance within the network.
///
/// Implementors of this trait can specify how messages are handled and which
/// topics they are interested in.
pub trait Handler: Send {
    /// Manages validation and further processing of messages
    /// This is a stateful method, because the handler needs to keep track of seen hashes.
    fn handle(&mut self, msg: Message) -> (MessageAcceptance, Option<NetworkPayloadEnvelope>);

    /// Specifies which topics the handler is interested in
    fn topics(&self) -> Vec<TopicHash>;
}

/// Responsible for managing blocks received via p2p gossip
#[derive(Debug, Clone)]
pub struct BlockHandler {
    /// The rollup config used to validate the block.
    pub rollup_config: RollupConfig,
    /// A [`Receiver`] to monitor changes to the unsafe block signer.
    pub signer_recv: Receiver<Address>,
    /// The libp2p topic for pre Canyon/Shangai blocks.
    pub blocks_v1_topic: IdentTopic,
    /// The libp2p topic for Canyon/Delta blocks.
    pub blocks_v2_topic: IdentTopic,
    /// The libp2p topic for Ecotone V3 blocks.
    pub blocks_v3_topic: IdentTopic,
    /// The libp2p topic for V4 blocks.
    pub blocks_v4_topic: IdentTopic,
    /// The libp2p topic for V5 blocks: V4 payloads with a tagged, possibly post-quantum, signature.
    pub blocks_v5_topic: IdentTopic,
    /// A map of seen block height to block hash set.
    /// This map is pruned when it contains more than [`Self::SEEN_HASH_CACHE_SIZE`] entries.
    pub seen_hashes: BTreeMap<u64, HashSet<B256>>,
    /// Verified epoch certificates, keyed by the unsafe block signer they were verified for and
    /// their [fingerprint](base_common_pq::EpochCertificate::fingerprint), so each epoch costs one
    /// root signature verification.
    pub epoch_certificates: LruCache<(Address, B256), ()>,
    /// Root signature verifications run, to observe [`Self::epoch_certificates`] hits in tests.
    #[cfg(test)]
    pub certificate_verifications: usize,
}

impl Handler for BlockHandler {
    /// Checks validity of a [`NetworkPayloadEnvelope`] received over P2P gossip.
    /// If valid, sends the [`NetworkPayloadEnvelope`] to the block update channel.
    #[instrument(
        skip_all,
        fields(
            topic = %msg.topic,
            block_hash = tracing::field::Empty,
            block_number = tracing::field::Empty
        )
    )]
    fn handle(&mut self, msg: Message) -> (MessageAcceptance, Option<NetworkPayloadEnvelope>) {
        let decode: fn(&[u8]) -> Result<NetworkPayloadEnvelope, PayloadEnvelopeError> =
            if msg.topic == self.blocks_v1_topic.hash() {
                NetworkPayloadEnvelope::decode_v1
            } else if msg.topic == self.blocks_v2_topic.hash() {
                NetworkPayloadEnvelope::decode_v2
            } else if msg.topic == self.blocks_v3_topic.hash() {
                NetworkPayloadEnvelope::decode_v3
            } else if msg.topic == self.blocks_v4_topic.hash() {
                NetworkPayloadEnvelope::decode_v4
            } else if msg.topic == self.blocks_v5_topic.hash() {
                NetworkPayloadEnvelope::decode_v5
            } else {
                warn!(target: "gossip", topic = ?msg.topic, "Received block with unknown topic");
                return (MessageAcceptance::Reject, None);
            };

        // Do not decompress or SSZ-decode queued messages from a retired topic.
        if !self.topics().contains(&msg.topic) {
            if let Some(version) = self.topic_version(&msg.topic) {
                Metrics::block_topic_blocked_total(version, "inbound").increment(1);
            }
            trace!(target: "gossip", topic = %msg.topic, "Ignoring retired block topic");
            return (MessageAcceptance::Ignore, None);
        }

        match decode(&msg.data) {
            Ok(envelope) => {
                tracing::Span::current()
                    .record("block_hash", tracing::field::display(envelope.payload.block_hash()));
                tracing::Span::current().record("block_number", envelope.payload.block_number());
                // Decided by the block's own timestamp, so every node agrees regardless of its
                // clock or subscriptions.
                let pq_block_signing_active = self.rollup_config.is_feature_active_cascading(
                    BaseFeature::PqBlockSigning,
                    envelope.payload.timestamp(),
                );
                if pq_block_signing_active != (msg.topic == self.blocks_v5_topic.hash()) {
                    warn!(target: "gossip", hash = ?envelope.payload_hash, pq_block_signing_active, "Received block on the wrong topic for its timestamp");
                    return (MessageAcceptance::Reject, None);
                }
                match self.block_valid(&envelope) {
                    Ok(()) => (MessageAcceptance::Accept, Some(envelope)),
                    Err(err) => {
                        warn!(target: "gossip", ?err, hash = ?envelope.payload_hash, "Received invalid block");
                        (err.into(), None)
                    }
                }
            }
            Err(err) => {
                warn!(target: "gossip", ?err, "Failed to decode block");
                (MessageAcceptance::Reject, None)
            }
        }
    }

    /// Topics not yet retired according to the local clock and configured forks.
    fn topics(&self) -> Vec<TopicHash> {
        let timestamp =
            SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
        self.topics_at(timestamp)
    }
}

impl BlockHandler {
    /// Maximum age of a gossip block, in seconds.
    ///
    /// Also defines the topic retirement grace period: after a replacement fork
    /// has been active this long, every block from the old version is too old.
    pub const MAX_BLOCK_AGE: u64 = 60;

    /// Number of verified epoch certificates remembered.
    pub const EPOCH_CERTIFICATE_CACHE_SIZE: NonZeroUsize = NonZeroUsize::new(8).unwrap();

    /// Returns a bounded version label for a known block topic.
    /// Unknown peer-supplied topics must not become metric labels.
    pub fn topic_version(&self, topic: &TopicHash) -> Option<&'static str> {
        [
            ("v1", &self.blocks_v1_topic),
            ("v2", &self.blocks_v2_topic),
            ("v3", &self.blocks_v3_topic),
            ("v4", &self.blocks_v4_topic),
            ("v5", &self.blocks_v5_topic),
        ]
        .into_iter()
        .find_map(|(version, known)| (known.hash() == *topic).then_some(version))
    }

    /// Whether a peer subscribed to `peer_topics` gossips blocks: it is subscribed to any block
    /// topic version, including v5 alone once v4 has retired.
    pub fn gossips_blocks<'a>(&self, peer_topics: impl IntoIterator<Item = &'a TopicHash>) -> bool {
        peer_topics.into_iter().any(|topic| self.topic_version(topic).is_some())
    }

    /// Returns the non-retired gossip topics at a local Unix timestamp.
    ///
    /// Future topics remain subscribed ahead of activation so the mesh is ready
    /// for a fork. An old topic retires once it can no longer carry a block in
    /// the accepted timestamp window. This uses the local clock, never a peer's
    /// claimed block timestamp, and respects custom fork configurations. The v5 topic exists only
    /// on chains that schedule PQ block signing.
    pub fn topics_at(&self, timestamp: u64) -> Vec<TopicHash> {
        let oldest_topic = self.topic(timestamp.saturating_sub(Self::MAX_BLOCK_AGE)).hash();
        let pq_block_signing_scheduled = self
            .rollup_config
            .configured_feature_activation_timestamp(BaseFeature::PqBlockSigning)
            .is_some();
        [
            self.blocks_v1_topic.hash(),
            self.blocks_v2_topic.hash(),
            self.blocks_v3_topic.hash(),
            self.blocks_v4_topic.hash(),
        ]
        .into_iter()
        .chain(pq_block_signing_scheduled.then(|| self.blocks_v5_topic.hash()))
        .skip_while(|topic| *topic != oldest_topic)
        .collect()
    }

    /// Creates a new [`BlockHandler`].
    ///
    /// Requires the chain ID and a receiver channel for the unsafe block signer.
    pub fn new(rollup_config: RollupConfig, signer_recv: Receiver<Address>) -> Self {
        let chain_id = rollup_config.l2_chain_id.id();
        Self {
            rollup_config,
            signer_recv,
            blocks_v1_topic: IdentTopic::new(format!("/optimism/{chain_id}/0/blocks")),
            blocks_v2_topic: IdentTopic::new(format!("/optimism/{chain_id}/1/blocks")),
            blocks_v3_topic: IdentTopic::new(format!("/optimism/{chain_id}/2/blocks")),
            blocks_v4_topic: IdentTopic::new(format!("/optimism/{chain_id}/3/blocks")),
            blocks_v5_topic: IdentTopic::new(format!("/optimism/{chain_id}/4/blocks")),
            seen_hashes: BTreeMap::new(),
            epoch_certificates: LruCache::new(Self::EPOCH_CERTIFICATE_CACHE_SIZE),
            #[cfg(test)]
            certificate_verifications: 0,
        }
    }

    /// Returns the topic using the specified timestamp and optional [`RollupConfig`].
    ///
    /// Reference: <https://github.com/ethereum-optimism/optimism/blob/0bc5fe8d16155dc68bcdf1fa5733abc58689a618/op-node/p2p/gossip.go#L604C1-L612C3>
    pub fn topic(&self, timestamp: u64) -> IdentTopic {
        if self.rollup_config.is_feature_active_cascading(BaseFeature::PqBlockSigning, timestamp) {
            self.blocks_v5_topic.clone()
        } else if self
            .rollup_config
            .is_feature_active_cascading(BaseFeature::GossipPayloadV4, timestamp)
        {
            self.blocks_v4_topic.clone()
        } else if self
            .rollup_config
            .is_feature_active_cascading(BaseFeature::GossipPayloadV3, timestamp)
        {
            self.blocks_v3_topic.clone()
        } else if self
            .rollup_config
            .is_feature_active_cascading(BaseFeature::GossipPayloadV2, timestamp)
        {
            self.blocks_v2_topic.clone()
        } else {
            self.blocks_v1_topic.clone()
        }
    }

    /// Encodes a [`NetworkPayloadEnvelope`] into a byte array
    /// based on the specified topic.
    ///
    /// Retired and unknown topics are rejected. Historical payloads can still
    /// be encoded directly through the [`NetworkPayloadEnvelope`] codecs.
    /// The local-clock cutoff applies even before the driver's next subscription
    /// sweep. The driver separately checks subscription state so a clock rollback
    /// cannot re-enable publishing on an already-unsubscribed topic.
    pub fn encode(
        &self,
        topic: IdentTopic,
        envelope: NetworkPayloadEnvelope,
    ) -> Result<Vec<u8>, HandlerEncodeError> {
        if !self.topics().contains(&topic.hash()) {
            if let Some(version) = self.topic_version(&topic.hash()) {
                Metrics::block_topic_blocked_total(version, "outbound").increment(1);
            }
            return Err(HandlerEncodeError::UnknownTopic(topic.hash()));
        }
        let encoded = match topic.hash() {
            hash if hash == self.blocks_v1_topic.hash() => envelope.encode_v1()?,
            hash if hash == self.blocks_v2_topic.hash() => envelope.encode_v2()?,
            hash if hash == self.blocks_v3_topic.hash() => envelope.encode_v3()?,
            hash if hash == self.blocks_v4_topic.hash() => envelope.encode_v4()?,
            hash if hash == self.blocks_v5_topic.hash() => envelope.encode_v5()?,
            hash => return Err(HandlerEncodeError::UnknownTopic(hash)),
        };
        Ok(encoded)
    }
}

#[cfg(test)]
mod tests {
    use alloy_chains::Chain;
    use alloy_consensus::proofs::calculate_transaction_root;
    use alloy_eips::eip7685::EMPTY_REQUESTS_HASH;
    use alloy_primitives::{B256, Signature};
    use alloy_rpc_types_engine::{ExecutionPayloadV2, ExecutionPayloadV3};
    use base_common_consensus::{BaseTxEnvelope, TxDeposit};
    use base_common_genesis::{BaseUpgradeConfig, ChainGenesis, UpgradeConfig};
    use base_common_pq::{CertifiedEpoch, EpochCertificate, PqScheme, PqSigner};
    use base_common_rpc_types_engine::{
        BaseExecutionPayload, BaseExecutionPayloadEnvelope, BaseExecutionPayloadV4, BlockSignature,
        PayloadHash,
    };
    use base_protocol::BaseTimeUpdateTx;
    #[cfg(feature = "metrics")]
    use metrics_exporter_prometheus::PrometheusBuilder;
    use rstest::rstest;

    use super::*;
    use crate::{BlockInvalidError, block_handler, envelope, v2_valid_block, v4_valid_block};

    /// Base mainnet with v4 payloads from genesis and Zenith (PQ block signing) at `zenith`.
    fn zenith_config(zenith: u64) -> RollupConfig {
        RollupConfig {
            l2_chain_id: Chain::base_mainnet(),
            upgrades: UpgradeConfig {
                isthmus_time: Some(0),
                base: BaseUpgradeConfig { zenith: Some(zenith), ..Default::default() },
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn pq_signature(signer: &PqSigner, message: &B256) -> BlockSignature {
        BlockSignature::Pq {
            scheme: signer.scheme(),
            public_key: signer.public_key().to_vec().into(),
            signature: signer.sign(message).into(),
        }
    }

    /// A current v4 payload signed by `sign` over its real payload hash.
    fn signed_v4_envelope(sign: impl FnOnce(&B256) -> BlockSignature) -> NetworkPayloadEnvelope {
        let mut envelope = envelope(4, true);
        envelope.payload_hash = BaseExecutionPayloadEnvelope::from(envelope.clone()).payload_hash();
        envelope.signature =
            sign(&envelope.payload_hash.signature_message(Chain::base_mainnet().id()));
        envelope
    }

    fn v5_message(handler: &BlockHandler, envelope: NetworkPayloadEnvelope) -> Message {
        Message {
            source: None,
            sequence_number: None,
            topic: handler.blocks_v5_topic.hash(),
            data: envelope.encode_v5().unwrap(),
        }
    }

    #[test]
    fn v5_topic_replaces_v4_when_pq_block_signing_activates() {
        let (_, signer) = tokio::sync::watch::channel(Address::ZERO);
        let handler = BlockHandler::new(zenith_config(100), signer);
        let (v4, v5) = (handler.blocks_v4_topic.hash(), handler.blocks_v5_topic.hash());

        assert_eq!(handler.topic(99).hash(), v4);
        assert_eq!(handler.topic(100).hash(), v5);
        // Subscribed ahead of activation; v4 retires once its blocks are too old.
        assert_eq!(handler.topics_at(0), [v4.clone(), v5.clone()]);
        assert_eq!(handler.topics_at(159), [v4, v5.clone()]);
        assert_eq!(handler.topics_at(160), [v5]);
    }

    #[test]
    fn peers_subscribed_to_any_block_topic_gossip_blocks() {
        let (_, signer) = tokio::sync::watch::channel(Address::ZERO);
        let handler = BlockHandler::new(zenith_config(100), signer);
        let unrelated = TopicHash::from_raw("/optimism/8453/0/unrelated");

        assert!(handler.gossips_blocks([&handler.blocks_v5_topic.hash()]));
        assert!(handler.gossips_blocks([&unrelated, &handler.blocks_v1_topic.hash()]));
        assert!(!handler.gossips_blocks([&unrelated]));
        assert!(!handler.gossips_blocks([]));
    }

    #[test]
    fn v5_topic_is_unused_without_pq_block_signing() {
        let (_, signer) = tokio::sync::watch::channel(Address::ZERO);
        let mut handler = BlockHandler::new(
            RollupConfig {
                upgrades: UpgradeConfig { isthmus_time: Some(0), ..Default::default() },
                ..Default::default()
            },
            signer,
        );
        let v5 = handler.blocks_v5_topic.clone();

        assert_eq!(handler.topic(u64::MAX).hash(), handler.blocks_v4_topic.hash());
        assert_eq!(handler.topics_at(0), [handler.blocks_v4_topic.hash()]);
        assert_eq!(handler.topics_at(u64::MAX), [handler.blocks_v4_topic.hash()]);
        let message =
            Message { source: None, sequence_number: None, topic: v5.hash(), data: vec![0xff] };
        assert!(matches!(handler.handle(message), (MessageAcceptance::Ignore, None)));
        assert!(matches!(
            handler.encode(v5.clone(), signed_v4_envelope(|_| Signature::test_signature().into())),
            Err(HandlerEncodeError::UnknownTopic(topic)) if topic == v5.hash()
        ));
    }

    #[test]
    fn blocks_are_valid_on_v5_exactly_when_pq_block_signing_is_active_at_their_timestamp() {
        let pq_signer = PqSigner::from_seed(PqScheme::Falcon512, [1; 32]);
        let v4_block = signed_v4_envelope(|_| Signature::test_signature().into());
        let v4_signer = v4_block
            .signature
            .as_secp256k1()
            .unwrap()
            .recover_address_from_prehash(
                &v4_block.payload_hash.signature_message(Chain::base_mainnet().id()),
            )
            .unwrap();
        let v5_block = signed_v4_envelope(|message| pq_signature(&pq_signer, message));

        for (block, signer, on_v5) in
            [(&v4_block, v4_signer, false), (&v5_block, pq_signer.address(), true)]
        {
            let timestamp = block.payload.timestamp();
            // Activation one second after, exactly at, and one second before the block timestamp.
            for (activation, pq_block_signing_active) in
                [(timestamp + 1, false), (timestamp, true), (timestamp - 1, true)]
            {
                let (_, signer_recv) = tokio::sync::watch::channel(signer);
                let mut handler = BlockHandler::new(zenith_config(activation), signer_recv);
                let message = if on_v5 {
                    v5_message(&handler, block.clone())
                } else {
                    Message {
                        source: None,
                        sequence_number: None,
                        topic: handler.blocks_v4_topic.hash(),
                        data: block.encode_v4().unwrap(),
                    }
                };

                let (acceptance, forwarded) = handler.handle(message);
                let valid = on_v5 == pq_block_signing_active;
                assert!(
                    matches!(
                        (valid, acceptance),
                        (true, MessageAcceptance::Accept) | (false, MessageAcceptance::Reject)
                    ),
                    "v5 topic: {on_v5}, PQ block signing active: {pq_block_signing_active}"
                );
                assert_eq!(forwarded.is_some(), valid);
            }
        }
    }

    #[rstest]
    #[case::falcon512(PqScheme::Falcon512)]
    #[case::leansphincs(PqScheme::LeanSphincs)]
    fn pq_signed_v5_blocks_are_checked_against_the_unsafe_block_signer(#[case] scheme: PqScheme) {
        let signer = PqSigner::from_seed(scheme, [1; 32]);
        let other = PqSigner::from_seed(scheme, [2; 32]);
        let (_, signer_recv) = tokio::sync::watch::channel(signer.address());
        let mut handler = BlockHandler::new(zenith_config(0), signer_recv);

        fn corrupt(envelope: &NetworkPayloadEnvelope) -> NetworkPayloadEnvelope {
            let mut envelope = envelope.clone();
            let BlockSignature::Pq { signature, .. } = &mut envelope.signature else {
                unreachable!("a PQ-signed envelope")
            };
            let mut bytes = signature.to_vec();
            bytes[100] ^= 1;
            *signature = bytes.into();
            envelope
        }

        // A valid signature from a different key: the key's address is not the signer. With a
        // corrupted signature the result is the same, because the address is checked before any
        // PQ verification runs.
        let from_other = signed_v4_envelope(|message| pq_signature(&other, message));
        for envelope in [from_other.clone(), corrupt(&from_other)] {
            assert!(matches!(
                handler.block_valid(&envelope),
                Err(BlockInvalidError::Signer { expected, received })
                    if expected == signer.address() && received == other.address()
            ));
        }

        // The signer's key with a corrupted signature.
        let valid = signed_v4_envelope(|message| pq_signature(&signer, message));
        assert!(matches!(handler.block_valid(&corrupt(&valid)), Err(BlockInvalidError::Signature)));

        // A secp256k1 signature cannot recover to a PQ address.
        let secp256k1 = signed_v4_envelope(|_| Signature::test_signature().into());
        assert!(matches!(
            handler.block_valid(&secp256k1),
            Err(BlockInvalidError::Signer { expected, .. }) if expected == signer.address()
        ));

        // The signer's key with a valid signature, through decoding on the v5 topic.
        let message = v5_message(&handler, valid.clone());
        let (acceptance, forwarded) = handler.handle(message);
        assert!(matches!(acceptance, MessageAcceptance::Accept));
        assert_eq!(forwarded, Some(valid));
    }

    fn now() -> u64 {
        SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs()
    }

    /// A Falcon-512-certified block epoch valid for the next hour.
    fn current_epoch(root: &PqSigner) -> CertifiedEpoch {
        epoch_valid_for(root, now() - 60, now() + 3_600)
    }

    fn epoch_valid_for(root: &PqSigner, valid_from: u64, valid_until: u64) -> CertifiedEpoch {
        CertifiedEpoch::generate(
            root,
            EpochCertificate::BLOCK_DOMAIN,
            Chain::base_mainnet().id(),
            valid_from,
            valid_until,
        )
        .unwrap()
    }

    fn epoch_signed_envelope(epoch: &CertifiedEpoch) -> NetworkPayloadEnvelope {
        signed_v4_envelope(|message| BlockSignature::Epoch(Box::new(epoch.sign(message).unwrap())))
    }

    fn with_epoch_signature(
        envelope: &NetworkPayloadEnvelope,
        tamper: impl FnOnce(&mut base_common_pq::EpochSignature),
    ) -> NetworkPayloadEnvelope {
        let mut envelope = envelope.clone();
        let BlockSignature::Epoch(epoch) = &mut envelope.signature else {
            unreachable!("an epoch-signed envelope")
        };
        tamper(epoch);
        envelope
    }

    #[test]
    fn epoch_signed_v5_blocks_verify_once_per_certificate_and_across_rotation() {
        let root = PqSigner::from_seed(PqScheme::Falcon512, [1; 32]);
        let (_, signer_recv) = tokio::sync::watch::channel(root.address());
        let mut handler = BlockHandler::new(zenith_config(0), signer_recv);

        let epoch = current_epoch(&root);
        let cache_key = (root.address(), epoch.certificate().fingerprint());
        for _ in 0..3 {
            let block = epoch_signed_envelope(&epoch);
            let (acceptance, forwarded) = handler.handle(v5_message(&handler, block.clone()));
            assert!(matches!(acceptance, MessageAcceptance::Accept));
            assert_eq!(forwarded, Some(block));
            assert_eq!(handler.epoch_certificates.len(), 1);
            assert!(handler.epoch_certificates.contains(&cache_key));
            // Verified on the first block only; later blocks of the epoch hit the cache.
            assert_eq!(handler.certificate_verifications, 1);
        }

        // A cached certificate does not vouch for a forged leaf signature.
        let forged = with_epoch_signature(&epoch_signed_envelope(&epoch), |signature| {
            signature.wots[0][0] ^= 1;
        });
        assert!(matches!(handler.block_valid(&forged), Err(BlockInvalidError::Signature)));

        let rotated = current_epoch(&root);
        let block = epoch_signed_envelope(&rotated);
        let (acceptance, forwarded) = handler.handle(v5_message(&handler, block.clone()));
        assert!(matches!(acceptance, MessageAcceptance::Accept));
        assert_eq!(forwarded, Some(block));
        assert_eq!(handler.epoch_certificates.len(), 2);
        assert_eq!(handler.certificate_verifications, 2);
    }

    /// A cached certificate vouches only for its signer and validity window: a warmed handler
    /// still rejects blocks outside the window and, once the unsafe block signer changes, every
    /// block of the cached epoch.
    #[test]
    fn a_cached_epoch_certificate_still_checks_the_window_and_the_current_signer() {
        let root = PqSigner::from_seed(PqScheme::Falcon512, [1; 32]);
        let other = PqSigner::from_seed(PqScheme::Falcon512, [2; 32]);
        let (signer_send, signer_recv) = tokio::sync::watch::channel(root.address());
        let mut handler = BlockHandler::new(zenith_config(0), signer_recv);

        let template = signed_v4_envelope(|_| Signature::test_signature().into());
        let timestamp = template.payload.timestamp();
        let epoch = epoch_valid_for(&root, timestamp - 60, timestamp);
        let cache_key = (root.address(), epoch.certificate().fingerprint());
        let message = template.payload_hash.signature_message(Chain::base_mainnet().id());
        let warm = NetworkPayloadEnvelope {
            signature: BlockSignature::Epoch(Box::new(epoch.sign(&message).unwrap())),
            ..template
        };
        assert!(handler.block_valid(&warm).is_ok());
        assert!(handler.epoch_certificates.contains(&cache_key));

        let mut late = warm.clone();
        late.payload.as_v1_mut().timestamp = timestamp + 1;
        assert!(matches!(
            handler.block_valid(&late),
            Err(BlockInvalidError::EpochBounds { timestamp: received }) if received == timestamp + 1
        ));
        assert!(handler.epoch_certificates.contains(&cache_key));

        signer_send.send(other.address()).unwrap();
        assert!(matches!(
            handler.block_valid(&warm),
            Err(BlockInvalidError::Signer { expected, received })
                if expected == other.address() && received == root.address()
        ));
        assert_eq!(handler.certificate_verifications, 1);
    }

    #[test]
    fn epoch_signed_v5_blocks_are_rejected_cheapest_first() {
        let root = PqSigner::from_seed(PqScheme::Falcon512, [1; 32]);
        let other = PqSigner::from_seed(PqScheme::Falcon512, [2; 32]);
        let epoch = current_epoch(&root);
        let valid = epoch_signed_envelope(&epoch);
        let timestamp = valid.payload.timestamp();
        let corrupt_root_signature = |signature: &mut base_common_pq::EpochSignature| {
            let mut bytes = signature.certificate.signature.to_vec();
            bytes[100] ^= 1;
            signature.certificate.signature = bytes.into();
        };

        // Bounds are checked before the certificate, so these fail on bounds even though each
        // change also invalidates the root signature.
        let (_, signer_recv) = tokio::sync::watch::channel(root.address());
        let mut handler = BlockHandler::new(zenith_config(0), signer_recv);
        let out_of_bounds: [fn(&mut base_common_pq::EpochSignature, u64); 4] = [
            |signature, timestamp| signature.certificate.valid_until = timestamp - 1,
            |signature, timestamp| signature.certificate.valid_from = timestamp + 1,
            |signature, timestamp| {
                signature.certificate.valid_from = timestamp - 3_600;
                signature.certificate.valid_until =
                    timestamp - 3_600 + EpochCertificate::MAX_VALIDITY_SECS + 1;
            },
            |signature, _| signature.leaf_index = 1_024,
        ];
        for tamper in out_of_bounds {
            let block = with_epoch_signature(&valid, |signature| tamper(signature, timestamp));
            assert!(matches!(
                handler.block_valid(&block),
                Err(BlockInvalidError::EpochBounds { timestamp: received }) if received == timestamp
            ));
        }

        // The root key's address is checked before its signature is verified.
        let (_, other_recv) = tokio::sync::watch::channel(other.address());
        let mut other_handler = BlockHandler::new(zenith_config(0), other_recv);
        for block in [valid.clone(), with_epoch_signature(&valid, corrupt_root_signature)] {
            assert!(matches!(
                other_handler.block_valid(&block),
                Err(BlockInvalidError::Signer { expected, received })
                    if expected == other.address() && received == root.address()
            ));
        }
        assert!(other_handler.epoch_certificates.is_empty());

        // The signer's root key with a broken certificate signature is not cached.
        let broken = with_epoch_signature(&valid, corrupt_root_signature);
        assert!(matches!(handler.block_valid(&broken), Err(BlockInvalidError::Signature)));
        assert!(handler.epoch_certificates.is_empty());
    }

    #[test]
    fn topics_retire_after_each_forks_gossip_age_window() {
        let (_, signer) = tokio::sync::watch::channel(Address::ZERO);
        let handler = BlockHandler::new(
            RollupConfig {
                upgrades: UpgradeConfig {
                    canyon_time: Some(100),
                    ecotone_time: Some(200),
                    isthmus_time: Some(300),
                    ..Default::default()
                },
                ..Default::default()
            },
            signer,
        );
        let all = [
            handler.blocks_v1_topic.hash(),
            handler.blocks_v2_topic.hash(),
            handler.blocks_v3_topic.hash(),
            handler.blocks_v4_topic.hash(),
        ];

        // At fork + 59, a block from the preceding second is still within the
        // 60-second age window. At fork + 60, every pre-fork block is too old.
        for (timestamp, first_topic) in [
            (0, 0),
            (99, 0),
            (100, 0),
            (159, 0),
            (160, 1),
            (259, 1),
            (260, 2),
            (359, 2),
            (360, 3),
            (u64::MAX, 3),
        ] {
            assert_eq!(handler.topics_at(timestamp), all[first_topic..], "timestamp {timestamp}");
        }
    }

    #[test]
    fn topics_respect_unscheduled_simultaneous_and_genesis_forks() {
        let (_, signer) = tokio::sync::watch::channel(Address::ZERO);
        let mut handler = BlockHandler::new(RollupConfig::default(), signer);
        let all = handler.topics_at(0);
        assert_eq!(all.len(), 4);
        assert_eq!(handler.topics_at(u64::MAX), all);

        // Later forks imply their predecessors, even if the earlier timestamps
        // are omitted by a custom chain configuration.
        handler.rollup_config.upgrades.isthmus_time = Some(100);
        assert_eq!(handler.topics_at(159), all);
        assert_eq!(handler.topics_at(160), [handler.blocks_v4_topic.hash()]);

        handler.rollup_config.upgrades.isthmus_time = Some(0);
        assert_eq!(handler.topics_at(0), [handler.blocks_v4_topic.hash()]);
    }

    #[test]
    fn retired_topics_are_ignored_before_decode() {
        #[cfg(feature = "metrics")]
        let recorder = PrometheusBuilder::new().build_recorder();
        #[cfg(feature = "metrics")]
        let _metrics_guard = metrics::set_default_local_recorder(&recorder);

        let (_, signer) = tokio::sync::watch::channel(Address::ZERO);
        let mut handler = BlockHandler::new(
            RollupConfig {
                upgrades: UpgradeConfig { isthmus_time: Some(0), ..Default::default() },
                ..Default::default()
            },
            signer,
        );

        for topic in [
            handler.blocks_v1_topic.hash(),
            handler.blocks_v2_topic.hash(),
            handler.blocks_v3_topic.hash(),
        ] {
            let message = Message {
                source: None,
                sequence_number: None,
                topic,
                // Invalid Snappy would be rejected, not ignored, if decoded.
                data: vec![0xff],
            };
            assert!(matches!(handler.handle(message), (MessageAcceptance::Ignore, None)));
        }
        for topic in [handler.blocks_v4_topic.hash(), IdentTopic::new("unknown").hash()] {
            let message = Message { source: None, sequence_number: None, topic, data: vec![0xff] };
            assert!(matches!(handler.handle(message), (MessageAcceptance::Reject, None)));
        }
        #[cfg(feature = "metrics")]
        {
            let output = recorder.handle().render();
            for version in ["v1", "v2", "v3"] {
                assert!(output.contains(&format!(
                    "base_node_block_topic_blocked_total{{version=\"{version}\",direction=\"inbound\"}} 1"
                )), "{output}");
            }
            assert!(!output.contains("unknown"), "unknown topics must not create metric labels");
        }
    }

    #[test]
    fn retired_topics_cannot_be_encoded_for_gossip() {
        #[cfg(feature = "metrics")]
        let recorder = PrometheusBuilder::new().build_recorder();
        #[cfg(feature = "metrics")]
        let _metrics_guard = metrics::set_default_local_recorder(&recorder);

        let (_, signer) = tokio::sync::watch::channel(Address::ZERO);
        let handler = BlockHandler::new(
            RollupConfig {
                upgrades: UpgradeConfig { isthmus_time: Some(0), ..Default::default() },
                ..Default::default()
            },
            signer,
        );
        let v2 = ExecutionPayloadV2::from_block_slow(&v2_valid_block());
        let envelope = NetworkPayloadEnvelope {
            payload: BaseExecutionPayload::V2(v2),
            signature: Signature::test_signature().into(),
            payload_hash: PayloadHash(B256::ZERO),
            parent_beacon_block_root: None,
        };
        assert!(matches!(
            handler.encode(handler.blocks_v2_topic.clone(), envelope),
            Err(HandlerEncodeError::UnknownTopic(topic)) if topic == handler.blocks_v2_topic.hash()
        ));
        #[cfg(feature = "metrics")]
        assert!(recorder.handle().render().contains(
            "base_node_block_topic_blocked_total{version=\"v2\",direction=\"outbound\"} 1"
        ));
    }

    #[test]
    fn denim_schedules_are_checked_before_gossip_acceptance() {
        let template = v4_valid_block();
        let activation = template.header.timestamp;
        let config = RollupConfig {
            l2_chain_id: Chain::base_mainnet(),
            block_time: 2,
            genesis: ChainGenesis { l2_time: activation - 2, ..Default::default() },
            upgrades: UpgradeConfig {
                isthmus_time: Some(0),
                base: BaseUpgradeConfig { denim: Some(activation), ..Default::default() },
                ..Default::default()
            },
            ..Default::default()
        };

        for (number, timestamp, millis, valid) in [
            (0, activation - 2, None, true),
            (1, activation, Some(0), true),
            (2, activation, Some(200), true),
            (3, activation, Some(400), true),
            (4, activation, Some(600), true),
            (5, activation, Some(800), true),
            (6, activation + 1, Some(0), true),
            (2, activation + 1, Some(200), false),
            (2, activation - 1, Some(200), false),
            (2, activation, Some(400), false),
            (1, activation, None, false),
            (2, activation, None, false),
        ] {
            let mut block = template.clone();
            block.header.number = number;
            block.header.timestamp = timestamp;
            block.header.requests_hash = Some(EMPTY_REQUESTS_HASH);
            block.body.transactions = vec![BaseTxEnvelope::from(TxDeposit::default())];
            if let Some(millis) = millis {
                block
                    .body
                    .transactions
                    .push(BaseTimeUpdateTx::new(millis).unwrap().into_deposit_tx(number).into());
            }
            block.header.transactions_root = calculate_transaction_root(&block.body.transactions);

            let envelope = NetworkPayloadEnvelope {
                payload: BaseExecutionPayload::V4(
                    BaseExecutionPayloadV4::from_v3_with_withdrawals_root(
                        ExecutionPayloadV3::from_block_slow(&block),
                        block.header.withdrawals_root.unwrap(),
                    ),
                ),
                signature: Signature::test_signature().into(),
                payload_hash: PayloadHash(B256::ZERO),
                parent_beacon_block_root: block.header.parent_beacon_block_root,
            };
            let encoded = envelope.encode_v4().unwrap();
            let decoded = NetworkPayloadEnvelope::decode_v4(&encoded).unwrap();
            let msg = decoded.payload_hash.signature_message(config.l2_chain_id.id());
            let signer = decoded
                .signature
                .as_secp256k1()
                .unwrap()
                .recover_address_from_prehash(&msg)
                .unwrap();
            let (_, signer_recv) = tokio::sync::watch::channel(signer);
            let mut handler = BlockHandler::new(config.clone(), signer_recv);
            let message = Message {
                source: None,
                sequence_number: None,
                topic: handler.blocks_v4_topic.clone().into(),
                data: encoded,
            };

            let (acceptance, forwarded) = handler.handle(message.clone());
            assert!(
                matches!(
                    (valid, acceptance),
                    (true, MessageAcceptance::Accept) | (false, MessageAcceptance::Reject)
                ),
                "block {number}, timestamp {timestamp}, millis {millis:?}"
            );
            assert_eq!(forwarded.is_some(), valid);

            // Only accepted blocks become seen; invalid schedules must remain rejected on replay.
            let (acceptance, forwarded) = handler.handle(message);
            assert!(matches!(
                (valid, acceptance),
                (true, MessageAcceptance::Ignore) | (false, MessageAcceptance::Reject)
            ));
            assert!(forwarded.is_none());
        }
    }

    #[rstest]
    #[case::valid_v2(2, 2, true, MessageAcceptance::Accept)]
    #[case::valid_v3(3, 3, true, MessageAcceptance::Accept)]
    #[case::valid_v4(4, 4, true, MessageAcceptance::Accept)]
    #[case::v2_on_v1_topic(2, 1, true, MessageAcceptance::Reject)]
    #[case::v3_on_v2_topic(3, 2, true, MessageAcceptance::Reject)]
    #[case::v2_on_v3_topic(2, 3, true, MessageAcceptance::Reject)]
    #[case::v4_on_v3_topic(4, 3, true, MessageAcceptance::Reject)]
    #[case::invalid_payload_hash(2, 2, false, MessageAcceptance::Reject)]
    fn test_decode(
        #[case] version: u8,
        #[case] topic_version: usize,
        #[case] use_decoded_signer: bool,
        #[case] expected: MessageAcceptance,
        #[with(version, version == 4 && topic_version == 4)] envelope: NetworkPayloadEnvelope,
        #[from(block_handler)] mut handler: BlockHandler,
    ) {
        if version == 4 && topic_version == 4 {
            handler.rollup_config.upgrades.isthmus_time = Some(0);
        }
        let topics = [
            handler.blocks_v1_topic.hash(),
            handler.blocks_v2_topic.hash(),
            handler.blocks_v3_topic.hash(),
            handler.blocks_v4_topic.hash(),
        ];
        let encoded = handler
            .encode(IdentTopic::new(topics[usize::from(version) - 1].as_str()), envelope)
            .unwrap();
        if use_decoded_signer {
            let decoded = match version {
                2 => NetworkPayloadEnvelope::decode_v2(&encoded),
                3 => NetworkPayloadEnvelope::decode_v3(&encoded),
                4 => NetworkPayloadEnvelope::decode_v4(&encoded),
                _ => unreachable!(),
            }
            .unwrap();
            let msg = decoded.payload_hash.signature_message(8453);
            let signer = decoded
                .signature
                .as_secp256k1()
                .unwrap()
                .recover_address_from_prehash(&msg)
                .unwrap();
            let (_, unsafe_signer) = tokio::sync::watch::channel(signer);
            handler.signer_recv = unsafe_signer;
        }
        let message = Message {
            source: None,
            sequence_number: None,
            topic: topics[topic_version - 1].clone(),
            data: encoded,
        };
        let (acceptance, envelope) = handler.handle(message);
        assert_eq!(std::mem::discriminant(&acceptance), std::mem::discriminant(&expected));
        assert_eq!(envelope.is_some(), matches!(expected, MessageAcceptance::Accept));
    }
}
