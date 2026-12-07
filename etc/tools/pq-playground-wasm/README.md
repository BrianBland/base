# base-pq-playground-wasm

The Wasm (web assembly) module behind the post-quantum (PQ) playground (`etc/tools/pq-playground`). It
generates throwaway devnet keys for secp256k1, Falcon-512 and leanSPHINCS, signs with them, and builds the
transactions and precompile inputs the playground sends. It encodes everything with the node's own crates
(`base-common-pq`, `base-common-consensus`, `base-common-base-tx`), so the page follows the same rules as the
node: see [`docs/pq/SPEC.md`](../../../docs/pq/SPEC.md).

## Rust API

| Item | What it does |
|---|---|
| [`PlaygroundKey::from_seed`] | Key from 32 bytes for a [`PlaygroundScheme`]. PQ keys use `PqSigner::from_seed`; a secp256k1 key uses the bytes as its secret scalar. |
| [`PlaygroundKey::from_mnemonic`] | secp256k1 key from a BIP-39 English mnemonic (no passphrase) at `m/44'/60'/0'/0/{index}`. |
| [`PlaygroundKey::sign`] / [`PlaygroundKey::verify`] | Signature over a 32-byte hash: `r \|\| s \|\| v` (65 bytes, `v` in `{27, 28}`) for secp256k1, the scheme's signature otherwise. |
| [`BaseTxRequest::sign`] | Signed Base transaction (type `0x79`). A PQ key is a **named** sender (`sender_auth = authenticator \|\| public_key \|\| signature`); a secp256k1 key is a **bare** sender (`sender_auth = r \|\| s \|\| v`). Self-paid, nonce key 0. |
| [`Eip1559Request::sign`] | Signed EIP-1559 transaction from a secp256k1 key; a missing `to` creates a contract. |
| [`PqMultisig`] | Init code, digest and `execute` calldata of the Solidity 2-of-2 account `PqMultisigAccount`. |
| [`Playground`] | Holds generated keys and answers [`PlaygroundRequest`]s; the Wasm exports call it. |

`BaseTxRequest::sign` sets `gas_limit = max(sender_intrinsic + execution_gas, sender_floor)`, where the
intrinsic gas is `IntrinsicGas::compute` of the signed transaction. A plain transfer to an existing account without
code needs `execution_gas = 0`. Funding a previously empty recipient requires [`BaseTxRequest::NEW_ACCOUNT_GAS`].

## Wasm interface

The module has no generated JS glue. It exports linear memory and three functions; requests and
responses are UTF-8 JSON:

| Export | Signature | Meaning |
|---|---|---|
| `playground_alloc` | `(len: usize) -> *mut u8` | Allocates `len` bytes for a request. |
| `playground_call` | `(ptr: *mut u8, len: usize) -> u64` | Handles the request, frees it, and returns the response as `(ptr << 32) + len`. |
| `playground_free` | `(ptr: *mut u8, len: usize)` | Frees a response. |

`etc/tools/pq-playground/static/playground-wasm.js` wraps these for the page and for `node`.

A response is `{"ok": <result>}` or `{"error": "<message>"}`. Requests carry `"op"`. Bytes, hashes, addresses
and `U256` values are `0x` hex strings; other integers are JSON numbers. `key` is the handle returned by a
key request; keys live only in the module's memory and are lost when the page reloads.

| `op` | Fields | Result |
|---|---|---|
| `key_from_seed` | `scheme` (`secp256k1`, `falcon512`, `leansphincs`), `seed` (32 bytes) | `key`, `scheme`, `address`, `public_key`, `public_key_len`, `signature_len` |
| `key_from_mnemonic` | `mnemonic`, `index` | same, scheme `secp256k1` |
| `sign` | `key`, `hash` | `signature`, `signature_len` |
| `verify` | `key`, `hash`, `signature` | `valid` |
| `base_tx` | `key`, `tx`: `chain_id`, `nonce`, `max_fee_per_gas`, `max_priority_fee_per_gas`, `calls` (`[{to, value, data}]`), optional `execution_gas` | `raw`, `hash`, `sender`, `raw_len`, `sender_auth_len`, `payer_auth_len`, `payer_auth_gas`, `gas_limit`, `intrinsic_gas`, `sender_auth_gas`, `payload_gas`, `sender_floor` |
| `eip1559_tx` | `key` (secp256k1), `tx`: `chain_id`, `nonce`, `max_fee_per_gas`, `max_priority_fee_per_gas`, `gas_limit`, `to` (or `null`), `value`, `data` | `raw`, `hash`, `raw_len`, `created` (contract address or `null`) |
| `recovery_tx` | `tx`: `chain_id`, `account`, `nonce`, `max_fee_per_gas`, `max_priority_fee_per_gas`, `owner`, optional `salt`, `hash_id` (default 1), `proof` | `config_hash` (of `[salt, 0, 1, [[owner, 1]]]`), `new_config`, `body` (the self-paid transaction with no calls the proof authorizes; its gas limit covers a proof of the maximum length), its `sender_signature_hash`, and `new_owner`, the commitment the proof must make; with `proof` also `raw`, `raw_len`, `hash` of that same body (spec section 8.2) |
| `precompile_input` | `key` (PQ), `hash` | `precompile`, `input`, `input_len` (`hash \|\| public_key \|\| signature`, spec section 5) |
| `multisig_init_code` | `k1_owner`, `pq_key` | `init_code` (bytecode and constructor arguments) |
| `config_derive` | `salt`, `threshold`, weighted `owners` (`[[address, weight], ...]`) | `address`, `config` (RLP), `hash`, `new_account_gas` |
| `config_tx` | `account`, `config`, signer `keys`, `tx` (as for `base_tx`) | same as `base_tx` |
| `config_update` | `account`, current `config`, next `threshold` and `owners` | `call`, next `config` and `hash` |
| `multisig_execute` | `chain_id`, `account`, `nonce`, `call` (`{to, value, data}`), `k1_key`, `pq_key`, `signers` (`both`, `k1`, `pq`) | `digest`, `k1_signature`, `pq_signature`, `calldata` |

`multisig_execute` with `signers` other than `both` replaces the missing signature with zero bytes of the
right length, so the contract rejects the call; the playground uses it to show that one owner is not enough.

Errors (unknown key, a secp256k1 key where a PQ key is required or the reverse, an invalid mnemonic, a seed
that is not a valid secp256k1 scalar, malformed JSON) are returned as `{"error": ...}`; no request panics.

[`ConfigurableAccount`] derives the version-zero address from weighted owners and a salt. It retains
that address across rotations, builds `getConfigHash` and `updateConfig` calls, and signs the
node's owner digest using the caller-selected signers in ascending address order. A configurable
account can be the named sender or named payer via [`BaseTxRequest::sign_with`]; a single-key
named payer is also supported. The sender gas limit excludes payer-authentication gas, which is
billed separately. The playground's 2-of-2 tab derives, funds, initializes and rotates an account,
and submits the deliberately insufficient single-owner proof to demonstrate rejection.

## Build

```sh
etc/tools/pq-playground/build.sh
```

builds `wasm32-unknown-unknown` in release mode and copies the module next to the page. `cargo test -p
base-pq-playground-wasm` runs the native tests.
