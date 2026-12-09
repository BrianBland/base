# `base-consensus-disc`

Discovery service for Base.

This crate provides decentralized peer discovery capabilities using the Discv5 distributed
hash table (DHT) protocol, as defined in the Ethereum networking specifications.

## Overview

The discovery service enables Base nodes to find and connect to other network
participants without relying on centralized infrastructure. It maintains a local
view of the network through ENRs (Ethereum Node Records) and facilitates peer
connections for the gossip layer.

## Key Components

- [`Discv5Driver`]: Main service driver that manages the discovery process
- [`Discv5Builder`]: Builder pattern for configuring discovery service parameters
- [`Discv5Handler`]: Handle for interacting with the discovery service
- [`LocalNode`]: Represents the local node's discovery information

## Discovery Process

1. **Bootstrap**: Connect to known bootstrap nodes to join the network
2. **Table Population**: Discover peers through DHT queries and populate the routing table
3. **Peer Maintenance**: Periodically refresh peer information and prune stale entries
4. **ENR Updates**: Keep local ENR information current and propagate changes

## ENR Management

ENRs (Ethereum Node Records) contain essential information about network peers:
- Node identity and cryptographic proof
- Network address and port information
- Protocol capabilities and version
- Chain-specific information (chain ID, etc.)
- Optionally, the node's post-quantum consensus p2p identity: [`LocalNode::with_pq_locator`] adds the
  33-byte `"pq"` entry (`docs/pq/SPEC.md`, section 7.2). A full Base ENR with it encodes to 194 bytes for
  `IPv4` and 209 bytes for `IPv6`, within the 300-byte ENR limit. Such an ENR's sequence number starts at
  the current Unix time in seconds, so after a restart, possibly with a new ephemeral PQ identity, it
  supersedes the previous run's ENR.

## Persistent Storage

The service maintains a persistent bootstore that caches discovered peers across
restarts, reducing bootstrap time and improving network resilience.

## Configuration

Key configuration parameters include:
- Discovery interval for random peer queries
- Bootstrap node list
- Storage location for persistent peer cache
- Network interface and port bindings

## Usage

Add the dependency to your `Cargo.toml`:

```toml
[dependencies]
base-consensus-disc = { workspace = true }
```

Construct and run the discovery service via `Discv5Builder`. Call `start` inside a Tokio
runtime because it spawns a task:

```rust,ignore
use base_consensus_disc::Discv5Builder;

let driver = Discv5Builder::new(local_node, chain_id, discovery_config).build()?;

let (handler, enr_rx) = driver.start();
```

## License

Licensed under the [MIT License](https://github.com/base/base/blob/main/LICENSE).
