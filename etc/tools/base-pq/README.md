# base-pq

`base-pq` exercises Base post-quantum transaction authentication and configurable (M-of-N) accounts from a
terminal. It signs locally and is intended for throwaway devnet keys only.

`--scheme` takes every scheme the node accepts, listed from the node's `PqScheme` by
`base-pq-playground-wasm`: `secp256k1`, `falcon512`, `leansphincs`, `slh-dsa-sha2-128s` and `p521` (P-521 is
classical, not post-quantum; `--help` says so). SHRINCS is not supported by the node.

```sh
cargo build --locked -p base-pq --release
base-pq keygen --scheme falcon512
base-pq address --scheme falcon512 --seed "$BASE_PQ_SEED"
base-pq fund --rpc-url http://localhost:8545 --to "$ADDRESS" --value 100000000000000000
base-pq send --rpc-url http://localhost:8545 --scheme falcon512 --to "$RECIPIENT" --value 1
base-pq register-key --rpc-url http://localhost:8545 --seed "$BASE_PQ_SEED"
base-pq send --rpc-url http://localhost:8545 --scheme falcon512 --omit-key --to "$RECIPIENT" --value 1
base-pq call-precompile --rpc-url http://localhost:8545 --scheme falcon512
base-pq account --owner "falcon512:$SEED_A" --owner "slh-dsa-sha2-128s:$SEED_B" --owner "p521:$SEED_C" --threshold 2
base-pq account-send --rpc-url http://localhost:8545 --owner "falcon512:$SEED_A" --owner "slh-dsa-sha2-128s:$SEED_B" \
  --owner "p521:$SEED_C" --threshold 2 --signers 0,2 --to "$RECIPIENT" --value 1
base-pq e2e --rpc-url http://localhost:8545 --follower-rpc-url http://localhost:8546 --out report.md
base-pq tripwire --rpc-url http://localhost:8545 --admin-seed "$PQ_ACTIVATION_ADMIN_SEED"
```

Use `BASE_PQ_SEED`, `BASE_PQ_PAYER_KEY`, and `BASE_PQ_FUNDER_KEY` (or their matching flags
`--seed`, `--payer-key`, and `--funder-key`). Seeds are 32-byte hex, never printed. Unseeded
`keygen` draws an ephemeral random key and returns only its public identity; pass your own seed if
it needs to be reproducible. `send` accepts `--data`, `--execution-gas` (above Base intrinsic gas),
and `--payer-key` with `--payer-scheme`. By default it adds execution gas for a value transfer to an
empty recipient; pass `--execution-gas` to set the full execution allowance for other calls. Values are in wei. Each standalone command produces one
JSON object. RPC commands allow only chain 84538453 by default, or an explicitly named chain with
`--allow-chain-id <id>`.

`register-key` puts a Falcon-512 key into the key registry (spec section 3, "Registered public keys"). It
sends the `register` call from the key's own account, so fund that address first, waits for inclusion and
checks that `registeredKey` returns the key. Registering a key twice succeeds and changes nothing. Afterwards
`send --omit-key` signs with the signature alone (a 686-byte auth blob, 897 bytes smaller than the full form);
before the registration is included the node rejects such a transaction. `--omit-key` with another scheme is
an error.

An M-of-N account (spec section 4) is described by its owners and threshold. Each `--owner` is
`<scheme>:<32-byte hex seed>[:<weight>]`, weight 1 by default; repeat the flag or separate owners with
commas (`BASE_PQ_OWNERS` takes the comma-separated form). `--threshold` is the weight the signers must reach
and `--salt` the genesis salt (zero by default). `account` prints the address, configuration hash and owners
without contacting a chain; fund that address with `fund`. `account-send` sends from it, signed by the owners
whose zero-based `--owner` positions `--signers` lists. The signer set must be minimal (removing any signer
leaves the weight below the threshold); a non-minimal set is refused locally because the node would reject it.
A set below the threshold is sent, and the node rejects it. Only an account still at its genesis
configuration can send this way. Owner errors never echo a seed.

`e2e` emits one JSON line per check and a chain summary; `--out` writes the same results as a
Markdown table and chain summary. It waits for activation, funds fresh accounts, submits baseline,
single-key, sponsored, Solidity and native 2-of-2 transactions, and checks invalid signatures,
verify-precompile outputs, and config rotation. For every scheme other than secp256k1 (one key each,
from `PqScheme::ALL`) it funds the key, sends a transfer, pays as named payer for a secp256k1 sender,
has a corrupted signature rejected, and calls the verify precompile with a valid and a corrupted input.
The Solidity and native 2-of-2 steps run for Falcon-512 and leanSPHINCS, the schemes the contract accepts.
The M-of-N steps use a 2-of-3 account owned by Falcon-512, SLH-DSA-SHA2-128s and P-521 keys (each pair
accepted, the P-521 owner alone rejected with `ThresholdNotMet`, all three refused locally and rejected by
the node as a superfluous signature) and a weighted account (secp256k1 weight 2, Falcon-512 and P-521
weight 1, threshold 2: the heavy owner alone accepted, heavy plus Falcon-512 refused locally and
rejected by the node as non-minimal). The registry steps use the Falcon-512 key: a signature-only transfer is
rejected by the pool before registration (`no public key is registered`, the `KeyNotRegistered` message);
the registration succeeds and `registeredKey` returns the key; a signature-only transfer succeeds and is
exactly 897 bytes smaller than the same transfer in full form; the full form still succeeds; registering
again succeeds and `registeredKey` returns the same entry; and the key pays as a signature-only named payer
for a secp256k1 sender. Included transactions record gas used, inclusion
height, hash and encoded sizes; rejected transactions record their local hash and RPC error.
If requested, the follower must converge within three blocks, agree at a common height and expose
all included transactions at the same block hashes. This checks propagation, not the configured
sequencer signing scheme itself. Chain timings and sizes are RPC observations, not local benchmarks.
The runner continues after step failures and exits nonzero if any required check fails. The funding
account needs at least 1.1 ETH plus fees for the eleven funding transactions.

`tripwire` trips the optional, irreversible `secp256k1` and `ecrecover` tripwire (spec section 8.3) and checks
its effects live, emitting one JSON line per step. It needs `PqSecp256k1Tripwire` active, the activation admin
key (`--admin-seed`, `BASE_PQ_ADMIN_SEED`; `--admin-scheme` defaults to `leansphincs`, the devnet's
`PQ_ACTIVATION_ADMIN_SEED` after `L2_PQ_SYSTEM_ADDRESSES=1`, and refuses `secp256k1`, which could not act after
the tripwire) and a funded secp256k1 key (`--funder-key`, `BASE_PQ_FUNDER_KEY`). If
`ActivationFeature::Secp256k1Tripwire` is not yet set in the activation registry
(`0x8453000000000000000000000000000000000001`), it checks that the registry's `admin()` is the admin key's
address and that `ecrecover` (`0x01`) still recovers, then tops the admin up to 0.1 ETH, sends
`activate(Secp256k1Tripwire)` as a Base transaction from the admin and waits for the next block, the first the
latch applies to. Any failure up to that point, including an RPC error reading the latch, stops the run before
anything is funded or sent. Then it checks that `ecrecover` returns empty output, that
`deactivate(Secp256k1Tripwire)` from the admin reverts with `IrreversibleFeature(bytes32)`, that the pool refuses a secp256k1 EIP-1559 transfer
with `secp256k1 authentication is disabled`, and that a fresh Falcon-512 key's Base transaction, paid by the
admin, is included. Activation cannot be undone on that chain; a second run skips straight to the checks.
