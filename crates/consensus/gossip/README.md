# `base-consensus-gossip`

## Overview

GossipSub-based P2P networking for Base consensus. `GossipDriver` manages a libp2p swarm
that subscribes to unsafe block topics and propagates validated payloads. `BlockHandler`
validates incoming blocks against the rollup config, `ConnectionGater` enforces IP-based rate
limits and peer bans, and Prometheus metrics are recorded via `Metrics`.

Base does not advertise or implement the legacy op-node `payload_by_number` request-response
protocol. This does not affect execution-layer synchronization or HTTP follow-mode payload fetching.

Block topics retire according to the configured fork schedule once every pre-fork block is
outside the 60-second gossip age window. Startup skips already-retired topics, and the driver
checks for retirement every five seconds while running, including when idle. Inbound decoding
and outbound encoding enforce the cutoff immediately; future topics remain joined ahead of
activation. Retired subscriptions are not automatically restored after a clock rollback.

With the `metrics` feature, topic health is exported under `base_node_block_topic_*`:

| Metric suffix | Meaning |
| --- | --- |
| `subscribed` | Actual local subscription, 0 or 1, including topics skipped at startup |
| `peers` | Connected peers advertising the topic, even if it is locally retired |
| `mesh_peers` | Peers in the local topic mesh; distinct from total connections |
| `retirements_total` | Successful runtime unsubscriptions; startup skips are not counted |
| `blocked_total` | Inbound/outbound messages blocked by the topic guards, not all wire traffic |

Labels are bounded to `version=v1|v2|v3|v4` and, for blocked messages,
`direction=inbound|outbound`. State gauges are sampled at startup and every five seconds;
retirement immediately refreshes them. Unknown topics do not create label values. Monitor
V4 mesh peers alongside connected peers during retirement: leaving an old mesh does not
directly disconnect its peers, but an old-topic-only connection may subsequently become idle.

Coverage includes a real-TCP mixed-subscription peer test in this crate, production-handler
delivery into an action-test verifier (`unsafe_gossip`), and a Docker-backed system test
(`gossip_topic_retirement`) that checks peer-topic RPCs and unsafe sync with batching stopped.


## Post-quantum transport (`/base/pq-transport/2`)

With [`GossipDriverBuilder::with_pq_transport`], connections are secured by [`PqSecurityUpgrade`]
instead of plain Noise (`docs/pq/SPEC.md`, section 7.2). It first runs libp2p Noise, which authenticates
the libp2p peer ids, then a three-message handshake inside Noise:

1. `Init`: `nonce_i(32) || mlkem768_ek(1184) || pq_node_id_i(32)`.
2. `Resp`: `nonce_r(32) || mlkem768_ct(1088) || bundle_r`, where `bundle_r` signs `SHA256(th || "responder")`.
3. `Confirm`: `bundle_i`, signing `SHA256(th || "initiator")`.

Each message is `len(2 BE) || body`, at most 11,590 bytes (a `Resp` with an SLH-DSA-rooted epoch bundle),
and a longer length fails before its body is read; the whole upgrade, Noise included, times out after
10 seconds. `th` is [`PqTranscript::hash`]: `SHA256("base:pq-transport:v2" || chain_id(8 BE) ||
len(initiator)(2 BE) || initiator || len(responder)(2 BE) || responder || nonce_i || nonce_r || ek || ct ||
pq_node_id_i || pq_node_id_r)`, with the libp2p peer ids in their multihash encoding. Bundles are
[`base_common_pq::PqPeerBundle`]s; a direct ML-DSA, Falcon-512 or SLH-DSA signature covers
`union_unique("base:pq-transport:v2", message)` and is verified with Commonware. ML-KEM-768 is
Commonware's aws-lc-backed implementation. Peers that offer only `/base/pq-transport/1` fail to negotiate the
PQ transport. After `Confirm` the connection continues as a [`PqStream`] inside Noise:
records `plaintext_len(2 BE, 0..=16384) || ciphertext || tag(16)` with the length as associated data, under
the directional keys of [`base_common_pq::PqFrameCipher`]. Any tampered, dropped, replayed or reordered
record fails the stream with `InvalidData`. Data records carry at least one byte; closing the stream sends
the empty close record once, and reads end only after the peer's close record authenticates, so input
ending anywhere else, even at a record boundary, fails with `UnexpectedEof` instead of truncating silently.
An epoch-signed (hash-based) identity answers at most [`base_common_pq::PqLeafRateLimit`] inbound
handshakes (burst 32, 8 per second) and fails the rest with [`PqTransportError::RateLimited`] before
spending a leaf.

Modes:

- Without a PQ transport the swarm uses `NoiseConfig` exactly as before.
- With `required = false` the upgrade offers `/base/pq-transport/2` then `/noise`, so classical peers fall
  back to plain Noise.
- With `required = true` it offers only `/base/pq-transport/2`, so classical peers fail the upgrade before
  Yamux, and [`GossipDriver::dial`] skips ENRs without a `"pq"` entry.
- With either, [`GossipDriver::dial`] skips ENRs whose `"pq"` entry is malformed.

The shared [`PqPeerBook`] holds the `PqNodeId` each peer must authenticate, from three sources:

1. [`PqTransportConfig::pins`], the `"pq"` entries of trusted-peer ENRs, fixed before the swarm starts and
   never replaced or evicted.
2. Pending expectations: once a [`GossipDriver::dial`] passes its checks, the `PqNodeId` of the ENR's
   `"pq"` entry, kept until the dial succeeds or fails, so discovery cannot evict it mid-handshake.
3. Settled expectations of finished dials, at most 4,096, least recently used evicted first.

A newer ENR sequence number replaces an expectation; an equal one may not change it. A peer with an
expectation must authenticate exactly that identity, and may not fall back to `/noise`, which closes a
protocol-stripping downgrade. The expectation is checked when the peer claims an identity and again when
the handshake completes, atomically with recording the identity ([`PqPeerBook::admit`]), so an expectation
registered mid-handshake still applies. Each authenticated [`PqStream`] owns a [`PqPeerLease`]; the peer is
listed by [`PqPeerBook::authenticated_peers`] on [`GossipDriver::pq_peers`] while any of its leases lives,
so a connection dropped before or after Yamux, or a second connection from the same peer, removes only its
own entry.

## Key Components

- [`GossipDriver`]: Main driver managing the libp2p swarm and event handling
- [`Behaviour`]: Custom libp2p behavior combining `GossipSub`, Ping, and Identify
- [`BlockHandler`]: Validates and processes incoming block payloads
- [`ConnectionGater`]: Sophisticated connection management and rate limiting
- [`P2pRpcRequest`]: RPC interface for network administration
- [`Metrics`]: Metrics collection for monitoring and observability

## Usage

Add the dependency to your `Cargo.toml`:

```toml
[dependencies]
base-consensus-gossip = { workspace = true }
```

## License

Licensed under the [MIT License](https://github.com/base/base/blob/main/LICENSE).
