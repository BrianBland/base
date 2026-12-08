# base-pq-playground

A local web playground for the post-quantum (PQ) features of a Base devnet: throwaway keys of every scheme
the node accepts (secp256k1, Falcon-512, leanSPHINCS, SLH-DSA-SHA2-128s and the classical, not post-quantum,
P-521) made in the browser, faucet funding, Base transactions, the verify precompiles, the Solidity 2-of-2
account, native M-of-N configurable accounts, and the inputs of seed-ownership recovery. It is a developer tool
for a local devnet only; see [`docs/pq/SPEC.md`](../../../docs/pq/SPEC.md) for the features.

The page signs everything in the browser with the Wasm (web assembly) module
[`base-pq-playground-wasm`](../pq-playground-wasm), which encodes with the node's own crates. This crate is the
local server: it serves the page and module, holds the faucet key, and passes a fixed set of JSON-RPC methods
through to the devnet.

## Build and run

```sh
etc/tools/pq-playground/build.sh          # module and page into etc/tools/pq-playground/dist
PQ_PLAYGROUND_FAUCET_KEY=0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80 \
  cargo run -p base-pq-playground --release -- --rpc-url http://127.0.0.1:8545
```

Then open <http://127.0.0.1:8547>. Run the devnet with `just devnet up-single zenith` first; the key above is
the devnet's prefunded `ANVIL_ACCOUNT_0_KEY`. `build.sh` needs the `wasm32-unknown-unknown` target; set
`WASM_TOOLCHAIN=nightly` to build the module with another installed toolchain.

| Flag | Default | Meaning |
|---|---|---|
| `--listen` | `127.0.0.1:8547` | Address the server binds to. Keep it on loopback. |
| `--rpc-url` | `http://127.0.0.1:8545` | Devnet L2 JSON-RPC. |
| `--allow-chain-id` | none | Chain id accepted in addition to the devnet's `84538453`; repeatable. |
| `--faucet-amount-wei` | `1000000000000000000` | Wei sent per faucet request. |
| `--faucet-cooldown-secs` | `60` | Minimum time between two faucet requests for one address. |
| `--recovery-prover` | none | Command run for `/api/recovery/prove`. |
| `--recovery-timeout-secs` | `1800` | Time after which the prover is killed. |
| `--static-dir` | `etc/tools/pq-playground/dist` | Directory with the built page and module. |
| `PQ_PLAYGROUND_FAUCET_KEY` (env) | none | Hex secp256k1 key the faucet pays from. Without it the faucet is disabled. |

## Safety

- The server refuses to start unless `eth_chainId` of `--rpc-url` is `84538453` or a `--allow-chain-id`, so
  it is never pointed at a real network by accident.
- It binds to loopback by default, never logs request bodies, and keeps the faucet key out of URLs and logs.
- The page is served with `Content-Security-Policy: default-src 'self'; script-src 'self' 'wasm-unsafe-eval'`:
  it talks only to this server, so a mnemonic typed into the recovery tab goes to this local process and
  nowhere else.

## HTTP API

All bodies are JSON. Errors are `{"error": "<message>"}` with a 4xx or 5xx status.

### `GET /api/config`

```json
{
  "chain_id": 84538453,
  "pq_precompiles_active": true,
  "faucet_address": "0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266",
  "faucet_amount_wei": "0xde0b6b3a7640000",
  "recovery_prover_configured": false
}
```

`pq_precompiles_active` is whether an `eth_call` on the latest block to `0x…0201` with a valid Falcon-512
signature returns the success word; before activation the address is an empty account and returns nothing.
`faucet_address` is `null` when no faucet key is set.

### `POST /api/faucet`

Request `{"address": "0x<40 hex>"}`. Sends `--faucet-amount-wei` in an EIP-1559 transaction and returns
`{"tx_hash": "0x…"}` without waiting for inclusion.

| Status | When |
|---|---|
| 400 | `address` is not `0x` and 40 hex digits, or is the zero address |
| 429 | the address was funded less than `--faucet-cooldown-secs` ago |
| 503 | no faucet key is configured |
| 502 | the devnet RPC failed |

### `POST /api/rpc`

A single JSON-RPC 2.0 request object (no batches). It is forwarded to `--rpc-url` only when `method` is one
of `eth_chainId`, `eth_blockNumber`, `eth_getBlockByNumber`, `eth_getBalance`, `eth_getCode`,
`eth_getTransactionCount`, `eth_gasPrice`, `eth_maxPriorityFeePerGas`, `eth_call`, `eth_estimateGas`,
`eth_sendRawTransaction`, `eth_getTransactionByHash`, `eth_getTransactionReceipt`; any other method is a 403.
The node's JSON-RPC response is returned unchanged.

### `POST /api/recovery/prove`

Starts a seed-ownership recovery proof (spec section 8). The page sends the mnemonic here, to this local
server, and to no other host.

```json
{
  "mnemonic": "test test test test test test test test test test test junk",
  "index": 0,
  "chain_id": 84538453,
  "account": "0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266",
  "new_owner": "0x445936ccf5f1596b0ad31d00f33f3113034b0bc3204bf0a2f75fed89c37b8ad6"
}
```

`new_owner` is the commitment the proof binds, `keccak256("base:account-recovery:v1" || config_hash ||
sender_signature_hash)`, to the configuration of the configurable account that takes over and to the exact
recovery transaction body (the module's `recovery_tx` operation returns it, with the body). `account` must be the address the mnemonic derives at
`m/44'/60'/0'/0/{index}` (else 400). Without
`--recovery-prover` the response is 501 `{"error": "prover not configured", "code":
"prover_not_configured"}`. Otherwise the server runs the command with no arguments and writes to its standard
input

```json
{
  "mnemonic": "…",
  "derivation_path": "m/44'/60'/0'/0/0",
  "public_values": { "chain_id": 84538453, "account": "0x…", "new_owner": "0x…" }
}
```

The command must print `{"proof": "0x…"}` on standard output and exit 0; `proof` is `system || proof bytes`,
the `proof` field of the recovery auth blob. `etc/tools/pq-recovery-prover`'s `seedproof` binary is such a
command: without `hash_id` in its input it proves knowledge of the BIP-39 seed (`hash_id = 1`, about 3
minutes), not of the mnemonic itself. The response is 200
`{"proof": "0x…", "proof_len": 1234, "elapsed_ms": 5678}`; a failing, timed-out or unparsable prover is 502
`{"error": "prover failed: …", "code": "prover_failed"}`. The mnemonic is passed on standard input so it never
appears in a process list.

## Page

| Tab | What it does |
|---|---|
| Keys | One "Generate" button per scheme in the module's `schemes` list (`id="gen-<scheme>"`), so a scheme the node adds appears without page changes; P-521 is labelled classical. Keys come from `crypto.getRandomValues`; the table shows address, key and signature sizes, and key generation, signing and verification times in the browser. SHRINCS is not offered: the node does not support it. |
| Faucet | Funds any generated address through `/api/faucet` and shows its balance. |
| Send | Sends the same transfer as Base transactions from a key of any scheme but secp256k1 (named sender) and from a secp256k1 key (bare sender); shows raw size, auth-blob size, intrinsic gas, hash, receipt status and gas used side by side. For a Falcon-512 named sender it shows whether the key is registered (spec section 3, "Registered public keys", read with `registeredKey`), registers it from the key's own account, and once it is registered sends signature-only transactions unless "full form" is checked. Every send, registrations included, is appended to a table with its auth form, raw size and gas used, so the saving is visible. |
| Precompiles | Signs a message with a key of any scheme but secp256k1, calls its verify precompile with `eth_call` and `eth_estimateGas`, and lets you corrupt one byte of the input to see it fail. |
| 2-of-2 | Deploys `PqMultisigAccount` with a secp256k1 and a Falcon-512 or leanSPHINCS owner (the schemes its constructor accepts), funds it, executes a transfer with both signatures, and shows that each signature alone reverts. |
| M-of-N | Builds a native configurable account (spec section 4) from owners added one by one, each a key of any scheme with a weight, and a threshold; derives and funds it; sends a transfer signed by the checked owners; rotates the owner set with `updateConfig`. A signer set that is not minimal is refused before signing, with the reason; a set below the threshold is sent and the node's rejection shown. Each send records its signers, auth-blob size, intrinsic and authentication gas, gas limit, signing time, outcome and gas used. |
| Recovery | Derives an account from a mnemonic and picks a PQ key as the 1-of-1 owner of the configuration that takes over; "Fix transaction" reads the nonce and fees and shows the exact transaction the proof will authorize; "Prove ownership" calls `/api/recovery/prove` for it; "Submit recovery" sends that same transaction with the proof and reads `getConfigHash` (spec section 8.2). A changed nonce or fee needs a new proof. |

### Driving the M-of-N tab

Every control has a stable id, for a browser driver:

1. Generate the owner keys on the Keys tab (`#gen-<scheme>`, for example `#gen-p521`); the new key's handle
   is the `#` column of `#key-rows`.
2. Open the tab with `#tab-mofn`. For each owner, set `#mofn-owner-key` to the key handle and
   `#mofn-owner-weight` to its weight, then click `#mofn-add-owner` (`#mofn-clear-owners` starts over). The
   owner set is listed in `#mofn-draft-rows`.
3. Set `#mofn-threshold`, click `#mofn-derive` (the address appears in `#mofn-account`, the owners in
   `#mofn-current-rows`), then `#mofn-fund`.
4. Check the signers' boxes, `#mofn-sign-<key handle>`, optionally set `#mofn-to` and `#mofn-amount`, and click
   `#mofn-send`. Each send appends a row to `#mofn-send-rows`, whose Result column is `success`, `reverted`,
   `rejected by the node` or `refused by the page`; `#mofn-out` has the messages, including the node's error.
5. To rotate, edit the owner set (step 2) and `#mofn-threshold`, check signers from the current owners, and
   click `#mofn-rotate`; on success `#mofn-current-rows` shows the new owners and the address is unchanged.

A button is disabled while its action runs; wait for it to be enabled again before the next step.

### Driving the Falcon-512 key registry on the Send tab

1. Generate a Falcon-512 key (`#gen-falcon512`) and a secp256k1 key (`#gen-secp256k1`), and fund both on the
   Faucet tab: set `#faucet-key` to the key handle and dispatch a `change` event (it fills `#faucet-address`),
   click `#faucet-send` and wait for it to be enabled again ("Included" in `#faucet-out`).
2. Open the tab with `#tab-send`. Set `#send-pq` to the Falcon-512 key handle and `#send-k1` to the
   secp256k1 key handle (option values are key handles).
3. Click `#send-registry-check`. `#send-registry-status` gets `data-registered="false"` (`"true"` once
   registered, `"n/a"` for a key of another scheme).
4. Click `#send-register` and wait for it to be enabled again. The registration is a row with Action
   `register` in `#send-history-rows`, and `#send-registry-status` now has `data-registered="true"`.
5. Optionally set `#send-to` and `#send-amount`, then click `#send-go`: it appends two `transfer` rows to
   `#send-history-rows`, the Falcon-512 one with Auth form `signature only`. Check `#send-full-form` and
   click `#send-go` again for a `full (key + signature)` row; its Raw transaction column is 897 bytes
   larger.
   `#send-rows` shows the latest pair side by side; errors, including the node's, are in `#send-out`.

The history columns are Action, Sender, Auth form, Raw transaction, `sender_auth`, Intrinsic gas (auth), Gas
limit, Result (`success` or `reverted`), Gas used and Hash.

## Tests

```sh
cargo test -p base-pq-playground                         # server against a mock JSON-RPC
etc/tools/pq-playground/build.sh && node etc/tools/pq-playground/tests/wasm-smoke.mjs
```

The smoke test generates a key of every scheme the module lists, signs, verifies, builds a Base
transaction and a precompile input with it, builds 2-of-3 configurable-account transactions with
Falcon-512, SLH-DSA-SHA2-128s and P-521 owners, checks that all three owners are refused as not minimal,
builds a Falcon-512 registration and a signature-only transfer (686-byte auth blob, 897 bytes smaller than
the full form), and prints the time of each step.
