# base-pq

`base-pq` exercises Base post-quantum transaction authentication and configurable accounts from a
terminal. It signs locally and is intended for throwaway devnet keys only.

```sh
cargo build --locked -p base-pq --release
base-pq keygen --scheme falcon512
base-pq address --scheme falcon512 --seed "$BASE_PQ_SEED"
base-pq fund --rpc-url http://localhost:8545 --to "$ADDRESS" --value 100000000000000000
base-pq send --rpc-url http://localhost:8545 --scheme falcon512 --to "$RECIPIENT" --value 1
base-pq call-precompile --rpc-url http://localhost:8545 --scheme falcon512
base-pq e2e --rpc-url http://localhost:8545 --follower-rpc-url http://localhost:8546 --out report.md
```

Use `BASE_PQ_SEED`, `BASE_PQ_PAYER_KEY`, and `BASE_PQ_FUNDER_KEY` (or their matching flags
`--seed`, `--payer-key`, and `--funder-key`). Seeds are 32-byte hex, never printed. Unseeded
`keygen` draws an ephemeral random key and returns only its public identity; pass your own seed if
it needs to be reproducible. `send` accepts `--data`, `--execution-gas` (above Base intrinsic gas),
and `--payer-key` with `--payer-scheme`. By default it adds execution gas for a value transfer to an
empty recipient; pass `--execution-gas` to set the full execution allowance for other calls. Values are in wei. Each standalone command produces one
JSON object. RPC commands allow only chain 84538453 by default, or an explicitly named chain with
`--allow-chain-id <id>`.

`e2e` emits one JSON line per check and a chain summary; `--out` writes the same results as a
Markdown table and chain summary. It waits for activation, funds fresh accounts, submits baseline,
single-key, sponsored, Solidity and native 2-of-2 transactions, and checks invalid signatures,
verify-precompile outputs, and config rotation. Included transactions record gas used, inclusion
height, hash and encoded sizes; rejected transactions record their local hash and RPC error.
If requested, the follower must converge within three blocks, agree at a common height and expose
all included transactions at the same block hashes. This checks propagation, not the configured
sequencer signing scheme itself. Chain timings and sizes are RPC observations, not local benchmarks.
The runner continues after step failures and exits nonzero if any required check fails. The funding
account needs at least 0.7 ETH plus fees for the seven funding transactions.
