# `base-common-rpc-types-engine`

Base chain RPC types for the `engine` namespace.

## Overview

Defines execution engine payload types for the consensus-to-execution Engine API. Includes
`BasePayloadAttributes` for block building requests, versioned payload envelopes
(`BaseExecutionPayloadEnvelope`, `NetworkPayloadEnvelope`), the sequencer's `BlockSignature` (secp256k1
or post-quantum, see `docs/pq/SPEC.md` section 7), `BaseExecutionPayloadV4`, and
versioned sidecars (`BaseExecutionPayloadSidecar`). These types are exchanged between the
consensus client and the execution node via the Engine API.

## Usage

Add the dependency to your `Cargo.toml`:

```toml
[dependencies]
base-common-rpc-types-engine = { workspace = true }
```

```rust,ignore
use base_common_rpc_types_engine::{BaseExecutionPayloadEnvelope, BasePayloadAttributes};

let attrs: BasePayloadAttributes = todo!();
let envelope: BaseExecutionPayloadEnvelope = todo!();
```

## License

Licensed under the [MIT License](https://github.com/base/base/blob/main/LICENSE).
