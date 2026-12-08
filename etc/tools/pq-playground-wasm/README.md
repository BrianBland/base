# base-pq-playground-wasm

The Wasm (web assembly) module behind the post-quantum (PQ) playground (`etc/tools/pq-playground`). It
generates throwaway devnet keys for secp256k1 and every other scheme the node accepts (Falcon-512,
leanSPHINCS, SLH-DSA-SHA2-128s and the classical, not post-quantum, P-521), signs with them, and builds the
transactions and precompile inputs the playground and the `base-pq` CLI send. It encodes everything with the node's own crates
(`base-common-pq`, `base-common-consensus`, `base-common-base-tx`), so the page follows the same rules as the
node: see [`docs/pq/SPEC.md`](../../../docs/pq/SPEC.md).

## Rust API

| Item | What it does |
|---|---|
| [`PlaygroundScheme`] | secp256k1 or a `PqScheme`. `PlaygroundScheme::ALL` enumerates `PqScheme::ALL`, so a scheme added to the node needs only a `name` and a `label` here to appear in the page, the CLI and its runner. |
| [`PlaygroundKey::from_seed`] | Key from 32 bytes for a [`PlaygroundScheme`]. PQ keys use `PqSigner::from_seed`; a secp256k1 key uses the bytes as its secret scalar. |
| [`PlaygroundKey::from_mnemonic`] | secp256k1 key from a BIP-39 English mnemonic (no passphrase) at `m/44'/60'/0'/0/{index}`. |
| [`PlaygroundKey::sign`] / [`PlaygroundKey::verify`] | Signature over a 32-byte hash: `r \|\| s \|\| v` (65 bytes, `v` in `{27, 28}`) for secp256k1, the scheme's signature otherwise. |
| [`BaseTxRequest::sign`] | Signed Base transaction (type `0x79`). A PQ key is a **named** sender (`sender_auth = authenticator \|\| public_key \|\| signature`); a secp256k1 key is a **bare** sender (`sender_auth = r \|\| s \|\| v`). Self-paid, nonce key 0. |
| [`Eip1559Request::sign`] | Signed EIP-1559 transaction from a secp256k1 key; a missing `to` creates a contract. |
| [`ConfigurableAccount`] | A native M-of-N configurable account (spec section 4): weighted owners of any schemes, a threshold, and its owner proofs. |
| [`BaseTxSigner`] | Who authorizes a role: a single key, a registered Falcon-512 key that signs alone (`BaseTxSigner::RegisteredKey`), or a configurable account and the owner keys that sign. |
| [`PlaygroundKeyRegistry`] | The Falcon-512 public key registry (spec section 3, "Registered public keys"): the `register` call for a key, the `registeredKey` lookup and its decoding, and the execution gas a registration needs (`REGISTER_EXECUTION_GAS`, the node's price of a new entry). |
| [`PqMultisig`] | Init code, digest and `execute` calldata of the Solidity 2-of-2 account `PqMultisigAccount`, whose PQ owner is Falcon-512 or leanSPHINCS (`PqMultisig::PQ_OWNER_SCHEMES`, the schemes its constructor accepts). |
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
| `schemes` | none | one entry per scheme in `PlaygroundScheme::ALL` order: `scheme`, `label`, `public_key_len`, `signature_len`, `precompile` (verify precompile address, `null` for secp256k1), `solidity_pq_owner` (whether `multisig_init_code` accepts it as `pq_key`) |
| `new_account_gas` | none | the `execution_gas` a value transfer needs when its recipient does not exist yet (the node's `NEW_ACCOUNT_COST`); without it the transfer runs out of gas and reverts |
| `key_from_seed` | `scheme` (`secp256k1`, `falcon512`, `leansphincs`, `slh-dsa-sha2-128s`, `p521`), `seed` (32 bytes) | `key`, `scheme`, `address`, `public_key`, `public_key_len`, `signature_len` |
| `key_from_mnemonic` | `mnemonic`, `index` | same, scheme `secp256k1` |
| `sign` | `key`, `hash` | `signature`, `signature_len` |
| `verify` | `key`, `hash`, `signature` | `valid` |
| `base_tx` | `key`, `tx`: `chain_id`, `nonce`, `max_fee_per_gas`, `max_priority_fee_per_gas`, `calls` (`[{to, value, data}]`), optional `execution_gas`; optional `omit_key` (Falcon-512 only, below) | `raw`, `hash`, `sender`, `raw_len`, `sender_auth_len`, `payer_auth_len`, `payer_auth_gas`, `gas_limit`, `intrinsic_gas`, `sender_auth_gas`, `payload_gas`, `sender_floor` |
| `key_registration` | `key` (Falcon-512) | `register` (`{to, value, data}`, the `register` call to send from any funded account), `register_execution_gas`, `lookup` (`{to, data}`, `registeredKey(address of key)` for `eth_call`) |
| `eip1559_tx` | `key` (secp256k1), `tx`: `chain_id`, `nonce`, `max_fee_per_gas`, `max_priority_fee_per_gas`, `gas_limit`, `to` (or `null`), `value`, `data` | `raw`, `hash`, `raw_len`, `created` (contract address or `null`) |
| `recovery_tx` | `tx`: `chain_id`, `account`, `nonce`, `max_fee_per_gas`, `max_priority_fee_per_gas`, `owner`, optional `salt`, `hash_id` (default 1), `proof` | `config_hash` (of `[salt, 0, 1, [[owner, 1]]]`), `new_config`, `body` (the self-paid transaction with no calls the proof authorizes; its gas limit covers a proof of the maximum length), its `sender_signature_hash`, and `new_owner`, the commitment the proof must make; with `proof` also `raw`, `raw_len`, `hash` of that same body (spec section 8.2) |
| `precompile_input` | `key` (PQ), `hash` | `precompile`, `input`, `input_len` (`hash \|\| public_key \|\| signature`, spec section 5) |
| `multisig_init_code` | `k1_owner`, `pq_key` | `init_code` (bytecode and constructor arguments) |
| `config_derive` | `salt`, `threshold`, weighted `owners` (`[[address, weight], ...]`) | `address`, `config` (RLP), `hash`, `new_account_gas` |
| `config_tx` | `account`, `config`, signer `keys`, `tx` (as for `base_tx`) | same as `base_tx`; refused when the signer set is not minimal (below) |
| `config_update` | `account`, current `config`, next `threshold` and `owners` | `call`, next `config` and `hash` |
| `multisig_execute` | `chain_id`, `account`, `nonce`, `call` (`{to, value, data}`), `k1_key`, `pq_key`, `signers` (`both`, `k1`, `pq`) | `digest`, `k1_signature`, `pq_signature`, `calldata` |

`multisig_execute` with `signers` other than `both` replaces the missing signature with zero bytes of the
right length, so the contract rejects the call; the playground uses it to show that one owner is not enough.

Errors (unknown key, a secp256k1 key where a PQ key is required or the reverse, an invalid mnemonic, a seed
that is not a valid secp256k1 scalar, malformed JSON) are returned as `{"error": ...}`; no request panics.

### Registered Falcon-512 keys

A Falcon-512 account whose public key is in the registry (spec section 3, "Registered public keys") can
omit the key from its auth blob: `authenticator || signature`, 686 bytes in place of 1,583. To use it:

1. Send `key_registration`'s `register` call in a Base transaction (`base_tx` with `calls: [register]` and
   `execution_gas: register_execution_gas`) from any funded account, for example the key's own. Registering a
   key that is already registered succeeds and changes nothing.
2. Wait for it to be included: the node admits a signature-only transaction only once the entry is in the
   state it validates against (`KeyNotRegistered` otherwise). `lookup` returns the key once it is.
3. Sign with `base_tx` and `omit_key: true` (in Rust, `BaseTxSigner::RegisteredKey`, also as a named payer).

A signature-only blob signs `keccak256("base:registered-key-auth:v1" || signature_hash)`
(`TxBaseRegisteredKeyAuth::signing_hash`), not the signature hash, so neither form can be turned into the
other. The transaction is 897 bytes smaller and its authentication gas is `KEY_LOAD_COST` (2,700) more
than it would be for 686 bytes, 11,652 gas less than the full form; `intrinsic_gas` shows the node's figure.
`omit_key` with a key of another scheme is an error.

### Configurable accounts

[`ConfigurableAccount`] derives the version-zero address from weighted owners (each a secp256k1 or PQ
address, any mix of schemes) and a salt. It keeps that address across rotations, builds `getConfigHash`
and `updateConfig` calls, and signs the node's owner digest with the caller-selected signers in ascending
owner-address order. A configurable account can be the named sender or named payer via
[`BaseTxRequest::sign_with`]; a single-key named payer is also supported. The sender gas limit excludes
payer-authentication gas, which is billed separately. The auth-blob size and intrinsic gas of a send
depend on which owners sign, since each signature's scheme sets its length and verification gas.

The chosen signers are checked before anything is signed:

| Signers (weights 2, 1, 1, threshold 2) | Result |
|---|---|
| the weight-2 owner | signed; the node accepts it |
| both weight-1 owners | signed; the node accepts it |
| the weight-2 owner and a weight-1 owner | refused, `PlaygroundError::NonMinimalSigners(1)`: the threshold is met without the weight-1 signer, so the node would reject it as `SuperfluousSignature` |
| one weight-1 owner | signed, so the node's `ThresholdNotMet` rejection can be shown |
| a key that is not an owner, a repeated key, or more than 8 signers | refused, `PlaygroundError::InvalidConfigSigners` |

A set is minimal when the signers' total weight minus the lightest signer's weight is below the threshold
(spec section 4, step 5). `BaseTxSigner::ConfigurableNonMinimal` skips that check to build the negative
vector the `base-pq e2e` runner sends; the Wasm interface never does.

## Build

```sh
etc/tools/pq-playground/build.sh
```

builds `wasm32-unknown-unknown` in release mode and copies the module next to the page. `cargo test -p
base-pq-playground-wasm` runs the native tests.
