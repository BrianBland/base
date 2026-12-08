# Post-quantum Base prototype: specification

This document specifies the post-quantum (PQ) prototype of Base: alternative signature schemes
(the PQ schemes Falcon FN-DSA-512, leanSPHINCS and SLH-DSA-SHA2-128s, and classical P-521 ECDSA) for
Base transactions (type `0x79`, EIP-8430), verify precompiles for each, configurable multi-owner accounts (for example 2-of-2 secp256k1 + PQ), and PQ signing of
unsafe blocks on consensus p2p. It is the source of truth for the implementation packets tracked in
[TASKS.md](TASKS.md). Gas constants marked *provisional* are replaced by the measured values in
`MEASUREMENTS.md` once they exist.

This is a prototype. Nothing here is scheduled for a production network.

## 1. Activation

Every behavior below is gated on the existing genesis-only `Zenith` upgrade, through new `BaseFeature`
variants. `Zenith` already implies `Everest` (Base transactions). Run a devnet with it using
`just devnet up-single zenith`.

| `BaseFeature` | Behavior |
|---|---|
| `PqTransactionAuth` | PQ and configurable-account authenticators in Base transactions (sections 3, 4, 6) |
| `PqVerifyPrecompiles` | Verify precompiles at `0x0201`, `0x0202`, `0x0203` and `0x0205` (section 5) |
| `PqBlockSigning` | PQ-signed unsafe block gossip (section 7) |
| `PqAccountRecovery` | Seed-ownership recovery of secp256k1 accounts and retirement of a recovered account's secp256k1 key (section 8.2) |

Before `Zenith`, every rule in this document is inactive and existing behavior is unchanged.

## 2. Schemes, keys and addresses

| Scheme | `id` | Authenticator and precompile address | Public key | Signature | Implementation |
|---|---|---|---|---|---|
| secp256k1 | `0x00` | `0x…0001` | recovered | 65 bytes | existing |
| Falcon FN-DSA-512 | `0x01` | `0x…0201` | 897 bytes | 666 bytes | `fn-dsa` 0.4, `logn = 9`, raw message, no context |
| leanSPHINCS | `0x02` | `0x…0202` | 32 bytes | 7740 bytes | `lean_sphincs` from leanVM at `b813e679` |
| SLH-DSA-SHA2-128s | `0x03` | `0x…0203` | 32 bytes | 7856 bytes | `fips205` 0.5 (FIPS 205), pure signing, empty context |
| P-521 ECDSA (classical) | `0x05` | `0x…0205` | 67 bytes, SEC1 compressed | 132 bytes, `r || s` | SHA-512, low-`s` only. Verified with `aws-lc-rs` 1.17.3 on native `std` builds and RustCrypto `p521` 0.13 on `no_std` and WebAssembly builds |

The signed message is always a 32-byte hash. SLH-DSA signs it as the message of pure (non-prehash)
SLH-DSA with an empty context. P-521 signs it as the ECDSA message, hashed with SHA-512; a signature
whose `s` is above `n / 2` is invalid, so a third party cannot turn a valid signature into a second
one. P-521 is not post-quantum (section 9). Identifier and address `0x04` / `0x…0204` are reserved
for SHRINCS, which is not supported (section 9).

Every scheme in this table except secp256k1 has exact public key and signature lengths; any other
length is invalid.

A PQ key controls the account at

```text
address = keccak256(authenticator || public_key)[12..]
```

The authenticator is in the preimage so key bytes cannot be reinterpreted under another scheme. A PQ
address is an ordinary 20-byte address: it can hold balance and code, receive transfers, and be named
anywhere an address is expected (fee recipient, contract owner, the L1 `unsafeBlockSigner` slot).

Non-goals: recovering a public key from a signature (neither scheme supports it), storing public keys
onchain (authorization stays stateless for single-key accounts), and PQ signatures on legacy, EIP-1559,
or EIP-7702 transactions. A PQ account transacts only through Base transactions.

## 3. Base transaction authentication

Today a named sender or payer authenticates with `K1_AUTHENTICATOR || r || s || v` (85 bytes). This
generalizes to a set of authenticators selected by the first 20 bytes of the auth blob:

```text
sender_auth = authenticator(20) || payload
```

| Authenticator | Payload | Accepted when |
|---|---|---|
| `0x…0001` (k1) | `r || s || v` (65) | recovers to the named account (unchanged) |
| `0x…0201` (Falcon-512) | `public_key(897) || signature(666)`, or `signature(666)` alone once the key is registered ([registered public keys](#registered-public-keys)) | `address(public_key) == account` and the signature verifies over the signature hash |
| `0x…0202` (leanSPHINCS) | `public_key(32) || signature(7740)` | same |
| `0x…0203` (SLH-DSA-SHA2-128s) | `public_key(32) || signature(7856)` | same |
| `0x…0205` (P-521) | `public_key(67) || signature(132)` | same |
| `0x…aa03` (configurable account) | `rlp([config, signatures])` | section 4 |
| `0x…aa04` (recovery, named sender only) | `rlp([hash_id, new_config, proof])` | section 8.2 |

Rules:

- PQ and configurable-account authenticators are valid only on the **named** paths: `tx.sender` is set,
  or `tx.payer` is a named address. The bare paths (empty `sender`, open payer) stay 65-byte secp256k1
  only, because they rely on public-key recovery.
- The signature hash is unchanged: `sender_signature_hash()` for the sender and
  `payer_signature_hash(sender)` for the payer.
- The payload length must be exact for its scheme (for Falcon-512, one of its two forms). Any other
  length is a structural error, rejected before any signature work.
- An authenticator other than the seven above is rejected with `UnsupportedAuthenticator`, as today. The
  recovery authenticator is `UnsupportedAuthenticator` for a payer.
- Before `PqTransactionAuth` is active, only `0x…0001` is accepted. The recovery authenticator also needs
  `PqAccountRecovery` (section 8.2).
- The transaction hash still covers both auth blobs, as today.

Examples (sender named, self-paid):

| Case | `sender_auth` length | Result |
|---|---|---|
| Falcon key `K`, `sender = address(K)`, valid signature | 1583 | accepted |
| Same, `sender` is some other address | 1583 | `SignerMismatch` |
| Same, one signature bit flipped | 1583 | `SignatureRecovery` |
| Falcon authenticator with a 665-byte signature | 1582 | structural error |
| Falcon signature alone, `sender`'s key is registered | 686 | accepted |
| Falcon signature alone, `sender` has no registered key | 686 | `KeyNotRegistered` |
| leanSPHINCS key, valid signature | 7792 | accepted |
| SLH-DSA-SHA2-128s key, valid signature | 7908 | accepted |
| P-521 key, valid low-`s` signature | 219 | accepted |
| P-521 key, the high-`s` twin of a valid signature | 219 | `SignatureRecovery` |
| Falcon authenticator, empty `sender` | 1583 | structural error (bare path is k1 only) |

### Intrinsic gas

`sender_auth_cost` and `payer_auth_cost` become a function of the authenticator:

```text
auth_cost(k1)      = 3,000 + 2,100                                   (unchanged: 5,100)
auth_cost(pq)      = AUTH_EXEC[scheme] + 2,100 + AUTH_BYTE_COST * len(auth blob)
                     + (KEY_LOAD_COST if the blob omits the public key)
auth_cost(config)  = 2,100 + CONFIG_SLOAD_COST + AUTH_BYTE_COST * len(auth blob)
                     + sum over owner signatures of AUTH_EXEC[scheme of that signature]
                     + (CONFIG_STORE_COST if config.version == 0)
auth_cost(recovery) = RECOVERY_VERIFY_GAS + 2,100 + CONFIG_STORE_COST + AUTH_BYTE_COST * len(auth blob)
```

| Constant | Value | Basis |
|---|---|---|
| `AUTH_EXEC[k1]` | 3,000 | `ECRECOVER` |
| `AUTH_EXEC[falcon512]` | 3,000 | retained at `ECRECOVER` parity based on [measurements §2](MEASUREMENTS.md#2-verify-precompiles-and-suggested-gas) |
| `AUTH_EXEC[leansphincs]` | 17,000 | measured relative to `ECRECOVER` (same reference) |
| `AUTH_EXEC[slhdsa-sha2-128s]` | 175,000 | measured relative to `ECRECOVER` and scaled to the worst-case hash count (same reference) |
| `AUTH_EXEC[p521]` | 40,000 | measured relative to `ECRECOVER` (same reference), with the `aws-lc-rs` verifier |
| `AUTH_BYTE_COST` | 16 | EIP-2028 non-zero calldata byte; PQ auth bytes are high-entropy |
| `KEY_LOAD_COST` | 2,700 | one cold account access (2,600) plus copying the 899-byte registry entry (3 gas per word, rounded up) |
| `CONFIG_SLOAD_COST` | 2,100 | one cold storage read of the configuration hash |
| `CONFIG_STORE_COST` | 20,000 | creating the stored configuration hash (`SSTORE` of a zero slot) |
| `RECOVERY_VERIFY_GAS` | 1,800,000 | about 13 ms of recovery-proof verification priced like `ECRECOVER` (3,000 gas for about 22 µs) |

A secp256k1 auth blob stays unmetered per byte (its 85 bytes are covered by the 5,100). PQ auth bytes
are metered because they are 2.6 to 93 times larger and would otherwise be free data availability.
`auth_cost` is part of `sender_floor`, as `sender_auth` is today.

`auth_cost` is priced from the blob alone, so admission, block gas reservation and settlement agree. Only a
version-0 configuration can store an account's first configuration hash, so every version-0 blob pays
`CONFIG_STORE_COST`, including the later transactions of an account that never changed its configuration
(an overcharge accepted to keep pricing stateless). A recovery always stores the hash.

### Registered public keys

A Falcon-512 auth blob is 1,583 bytes, of which 897 are the public key, repeated in every transaction.
An account can have its key registered once and omit it afterwards:

```text
sender_auth = 0x…0201 || signature(666)                 (686 bytes: the key-omitted form)
```

The form is chosen by length. For the key-omitted form the node loads the registered key of the named
account, checks that it derives that account's address (section 2), and verifies the signature under it.
With no entry the transaction is rejected with `KeyNotRegistered`.

A key-omitted signature is over a different digest from a full-form one:

```text
digest = keccak256("base:registered-key-auth:v1" || signature_hash)
```

where `signature_hash` is the sender's or the payer's signature hash, as for the full form. Without this
the two forms would be interchangeable by anyone: a registered key is public, so a third party could put
it back into someone else's key-omitted blob (or strip it from a full-form one). The signature would still
verify, but the transaction would have a different hash and a different `auth_cost`, raising what the
account pays by 11,652 gas and its L1 data. With separate digests only the key holder chooses the form.

The registry is a precompile at `0x813000000000000000000000000000000000aa05`:

```solidity
interface IPqKeyRegistry {
    event KeyRegistered(address indexed account, address indexed authenticator);

    function register(address authenticator, bytes calldata publicKey) external returns (address account);
    function registeredKey(address account) external view returns (address authenticator, bytes memory publicKey);
}
```

- `register` computes `account = keccak256(authenticator || publicKey)[12..]` and stores the key for it.
  **Anyone may register any key, with no signature and no access control:** an address is the hash of its
  key, so an entry can only ever hold the right key for its account. An entry is never changed or
  removed. Registering a key that is already registered succeeds and changes nothing. If the entry
  address already holds any other code (possible only through a genesis allocation), `register` reverts.
- Only the Falcon-512 authenticator is accepted (`UnsupportedScheme` otherwise): the other schemes' keys
  are 32 to 67 bytes, so a lookup would cost more than the bytes it saves. `publicKey` must be exactly 897
  bytes (`InvalidPublicKey`). The key is not decoded: a malformed key makes only its own address unusable,
  exactly as it does in the full form.
- `registeredKey` returns the zero address and empty bytes for an account with no entry.
- Both functions are nonpayable. `register` fails in a static call. Calldata longer than a valid
  `register` call (1,028 bytes) reverts without being decoded. Every revert costs 2,600 gas.

**Storage.** The entry for `account` is the code of

```text
entry_address(account) = keccak256("base:pq-key-registry:v1" || account)[12..]
code                   = 0xFE || scheme_id(1) || public_key
```

with that address's nonce set to 1, as for a created contract. `0xFE` is the `INVALID` opcode, so calling
an entry fails. The key is stored as code and not in the precompile's storage because an 897-byte key
would take 29 storage slots, which is 29 trie reads per transaction in the pool and again in execution;
as code it is one account read and one code read.

**Gas.**

| Operation | Gas |
|---|---|
| `register`, storing a new entry | `KEY_REGISTER_BASE` (25,000, a new account) + `KEY_REGISTER_BYTE` (200, the code-deposit price) × 899 = 204,800 |
| `register`, entry already present | 2,600 |
| `registeredKey` | 2,600 + 3 per 32-byte word returned |
| A key-omitted auth blob | `KEY_LOAD_COST` (2,700) on top of `auth_cost(pq)` |

A Falcon-512 auth blob then costs 18,776 gas in place of 30,428, and a transfer is 897 bytes smaller on
L2 and on L1. Registration pays for itself in execution gas after 18 transactions; the data saving starts
with the first.

**Rules.**

- The key-omitted form is valid where a PQ authenticator is valid: a named sender and a named payer. It
  is **not** accepted for an owner's signature inside a configurable-account blob; those carry the key.
- It is active with `PqTransactionAuth`, like the registry precompile.
- Pricing stays a function of the blob alone.
- The pool admits a key-omitted transaction only if the entry exists in the state it validates against. A
  wallet therefore waits for the registration to be included before it omits the key; a key-omitted
  transaction submitted alongside its own registration is rejected. Because entries never change, a
  pooled transaction needs no tracking, except across a reorg that removes the registration, where
  inclusion rejects it and the pool drops it like any transaction that became invalid.
- The payer RPC (`payer_sendTransaction`) rejects a key-omitted sender blob.
- A proof program needs the code at the entry address in its witness (outside this prototype).

## 4. Configurable accounts

A configurable account is controlled by a weighted set of owner keys, following Tempo's configurable
accounts (TIP-1107) adapted to Base transactions. Only a 32-byte configuration hash is stored onchain;
each transaction carries the configuration preimage and the owner signatures.

```text
config     = rlp([salt(bytes32), version(uint64), threshold(uint8), owners])
owners     = [[owner_address, weight(uint8)], ...]
config_hash(config) = keccak256("base:configurable-account:config" || config)
account    = config_hash(config with version = 0)[12..]
```

- `owners`: 1 to 48 entries, strictly ascending by `owner_address`, non-zero addresses, each weight at
  least 1, weights summing to at most 255.
- `threshold`: 1 to 255, at most the sum of all weights.
- An owner address is a secp256k1 address or a PQ address (section 2). A 2-of-2 secp256k1 + Falcon
  account is `threshold = 2` with two weight-1 owners.
- The account address is fixed for the life of the account: it commits to the version-0 configuration.

State lives in the configurable-account precompile at `0x813000000000000000000000000000000000aa03`:
`config_hash_of[account]`, zero until the account's first transaction. It is the Solidity mapping
`mapping(address => bytes32)` at the ERC-7201 root of namespace `base.configurable_accounts`:
`slot(account) = keccak256(pad32(account) || root)`.

Encoding details: `config` is an RLP list, embedded as the first element of the auth list (its encoding
is the `config` hashed by `config_hash`); every integer is canonical RLP; `uint64(version)` in
`owner_digest` is 8 bytes big-endian. A blob with trailing bytes or a non-canonical encoding is
malformed.

### Authorizing a transaction

`sender_auth = 0x…aa03 || rlp([config, signatures])`, where each element of `signatures` is one owner's
proof in the single-key form of section 3:

- 65 bytes `r || s || v`: the owner is the recovered address;
- `pq_authenticator || public_key || signature`: the owner is `address(public_key)`.

Every owner signs

```text
owner_digest = keccak256("base:configurable-account:signature" || signature_hash || account || uint64(version))
```

where `signature_hash` is the transaction's sender (or payer) signature hash. Validation, in order:

1. `config` is well formed (limits above), `signatures` has 1 to 8 entries and each is exactly 65
   bytes or an exact-length PQ blob. A malformed blob is rejected before any signature work.
2. If `config_hash_of[account]` is zero: `version == 0` (`StaleAccountConfig` otherwise) and
   `account == config_hash(config)[12..]` (`ConfigAccountMismatch` otherwise). Otherwise
   `config_hash(config) == config_hash_of[account]`. A recovered account (section 8.2) has a stored
   hash, so its configuration need not derive its address.
3. `signatures` has 1 to 8 entries, each resolves to an owner in `owners`, in strictly ascending owner
   address order (so no owner signs twice).
4. Every signature verifies over `owner_digest`.
5. The signers' weights sum to at least `threshold`, and the signer set is **minimal**: removing any
   one signer leaves the sum below `threshold`. It suffices that `sum − (smallest signer weight) <
   threshold`. Otherwise a third party could strip a signature and mint a second valid transaction hash
   for the same signed body; checking only that the threshold is not met before the *last* signature is
   not enough, since with weights `[1, 2]` in ascending order and threshold 2 the weight-1 signature can
   be stripped.

Steps 1 and 3 to 5 read no state. Each signature's owner is resolved and checked for membership, order
and the threshold rules before any PQ signature is verified (a secp256k1 owner is known only by
recovery). The payer is authenticated before the sender. Rejections are distinct: malformed (`MalformedConfigAuth`), owner not in `owners`
(`NotAnOwner`), owner repeated (`DuplicateSigner`), descending order (`SignersNotAscending`),
signer set not minimal (`SuperfluousSignature`), threshold not met
(`ThresholdNotMet`), a PQ signature that does not verify (`SignatureRecovery`), and step 2
(`StaleAccountConfig`). A secp256k1 signature over the wrong digest (plain signature hash, or another
`version`) recovers to a non-owner and is `NotAnOwner`.

On the account's first included transaction the execution layer writes `config_hash_of[account]`. The
write persists even if the transaction's calls revert. It applies to a configurable payer as to a
configurable sender.

Unlike single-key authentication, step 2 reads state. Step 2 reads only what the blobs declare, so the
pool and block execution run it, with the nonce, the gas floor and the payer's affordability including
the L1 fee, **before** any signature is verified. The payer is known without verification: the sender
for self-pay, the named payer, or an open payer by one secp256k1 recovery of `payer_auth` (its claim
that its key is not retired is checked here too). The claims are checked in order, sender first, each
against the stored hash as the claims before it in the same transaction leave it, as block execution
applies them: a recovery that names its own account as secp256k1 payer is rejected, since the recovery
retires that key. The payer RPC (`payer_sendTransaction`) likewise checks the sender's claim and the
nonce before it verifies the sender. The pool
validates against the latest state; block execution re-validates and a transaction whose configuration
is stale is not includable (it is an invalid transaction, like one with a stale nonce: the builder skips
it, and a block containing it is invalid). Gas estimation (`eth_estimateGas`, `eth_call` of a Base
transaction) checks step 2 against state without signatures and applies a first use to its simulated
state, so a first transaction that calls `updateConfig` estimates as it executes.

A pooled transaction watches the stored hash of every account it claims. A write to that hash is checked
against the claim: an account's queued transactions survive its first transaction storing the hash they
expect, and are dropped when the configuration is changed away. A write that lands between a
transaction's validation and its admission makes the admission stale: it is rejected, not re-validated,
and the sender must resubmit it. The claimed slots are registered before the validation reads state and
released when the validation fails or the pool rejects the validated transaction (its limits, a stale
admission, a failed insertion); a release frees only its own registration, never one made for the same
slot after a write invalidated its own. The registry holds at most 65,536 slots: at capacity, a
transaction that needs a slot not yet registered is refused with a temporary rejection that does not
mark it bad, and can be resubmitted. A full registry is reset at the next canonical state update,
serialized with admission; the reset makes every in-flight admission stale, so those transactions too
must be resubmitted.

Configurable-account authorization is gated on `PqTransactionAuth`. Before it, the authenticator is
`UnsupportedAuthenticator` and the precompile address is an empty account.

Example (2-of-2 with one secp256k1 owner and one PQ owner, both weight 1, threshold 2, signatures in
ascending owner order, version 1): the Falcon-512 blob is 1,763 bytes and costs
`2,100 + 2,100 + 16 × 1,763 + 3,000 + 3,000 = 38,408` gas; the leanSPHINCS blob is 7,972 bytes and
costs `2,100 + 2,100 + 16 × 7,972 + 3,000 + 17,000 = 151,752` gas. At version 0 each costs
`CONFIG_STORE_COST` more: 58,408 and 171,752.

### Changing the configuration

The account calls the precompile:

```solidity
interface IConfigurableAccounts {
    struct Owner { address owner; uint8 weight; }
    event ConfigUpdated(address indexed account, bytes32 salt, uint64 version, uint8 threshold, Owner[] owners);

    function getConfigHash(address account) external view returns (bytes32);
    function deriveAccount(bytes32 salt, uint8 threshold, Owner[] calldata owners) external pure returns (address);
    function updateConfig(bytes calldata currentConfig, uint8 threshold, Owner[] calldata owners) external;
}
```

`updateConfig` requires `msg.sender` to be the account, `config_hash(currentConfig)` to equal the stored
hash, and the new owner set to be well formed (at most 48 owners). For `updateConfig` and
`deriveAccount` the owner count the calldata declares is checked before the calldata is decoded, so an
oversized array is never materialized (`InvalidConfig`). It stores the hash of
`[salt, version + 1, threshold, owners]` and emits `ConfigUpdated`. Because owners sign over `version`,
signatures made for an old configuration do not authorize under the new one. `deriveAccount` reverts
for a malformed owner set or threshold. All three functions are nonpayable.

### Solidity account

The same 2-of-2 policy is also provided as a contract, `PqMultisigAccount`, which checks a secp256k1
signature with `ecrecover` and a PQ signature with a verify precompile (section 5), then executes a
call. Any account can relay to it. It exists to compare contract-level cost against native
configurable accounts, and accepts only the Falcon-512 and leanSPHINCS precompiles as its PQ verifier.

## 5. Verify precompiles

| Address | Scheme | Input | Gas |
|---|---|---|---|
| `0x…0201` | Falcon-512 | `message(32) || public_key(897) || signature(666)` = 1595 bytes | 3,000 |
| `0x…0202` | leanSPHINCS | `message(32) || public_key(32) || signature(7740)` = 7804 bytes | 17,000 |
| `0x…0203` | SLH-DSA-SHA2-128s | `message(32) || public_key(32) || signature(7856)` = 7920 bytes | 175,000 |
| `0x…0205` | P-521 ECDSA | `message(32) || public_key(67) || signature(132)` = 231 bytes | 40,000 |

- Output: 32 bytes with value 1 when the signature verifies; **empty** output otherwise, including for
  any input of the wrong length. This matches `P256VERIFY` (RIP-7212).
- Gas is flat and charged whether or not verification succeeds. Insufficient gas is out-of-gas.
- The precompiles are stateless and identical in every execution path (revm, evm2, proofs).
- The SLH-DSA-SHA2-128s and P-521 prices are `3,000 × t_verify / t_ecrecover`, rounded up to a
  thousand, from criterion benchmarks in release builds (`base-common-pq` `pq_signatures` and
  `base-common-precompiles` `pq_verify`) on an Apple Silicon Mac under load average 17 to 29: SLH-DSA
  642 µs and 528 µs, P-521 630 µs and 628 µs, against 18.7 µs for the `ECRECOVER` precompile; the
  slower measurement sets the price. The same constant is `AUTH_EXEC` of the scheme (section 3).

## 6. Transaction pool and block building

- A transaction carries at most two auth blobs (sender and payer). Each single-key PQ blob is at most
  7,908 bytes (15,816 for an SLH-DSA-SHA2-128s sender and payer). A configurable-account blob is at most
  64,469 bytes (48 owners, 8 SLH-DSA-SHA2-128s signatures), so two maximal ones (128,938 bytes) come close
  to the pool's default 128 KiB input limit; a transaction over the limit is rejected by the pool as
  today. A recovery's auth blob (section 8.2, about 223 KB) does not count towards that limit; the rest
  of a recovery transaction does. The payer RPC (`payer_sendTransaction`) exempts it the same way from
  its 128 KiB decoded-transaction cap and, at two hex characters per byte, from its JSON request cap.
- A key-omitted Falcon-512 blob (section 3) costs the pool one account read and one code read at
  admission, and needs no invalidation tracking.
- Signature verification cost moves from about one secp256k1 recovery to one PQ verification per auth
  blob. The pool verifies at admission; block execution verifies again. Measured in `MEASUREMENTS.md`.

## 7. Unsafe block signing on consensus p2p

The sequencer's signature over each unsafe block may use a PQ scheme. The signer's identity stays a
20-byte address, so the L1 `SystemConfig.unsafeBlockSigner` slot and the rollup config need no format
change: for a PQ signer it holds the PQ address of section 2.

The signed message is unchanged: `PayloadHash::signature_message(chain_id)`.

When `PqBlockSigning` is active, blocks are gossiped on a new topic version (`v5`, topic
`/optimism/<chain_id>/4/blocks`) whose envelope carries the same payload as `v4` and replaces the
fixed 65-byte signature prefix with a tagged signature:

```text
snappy( scheme_id(1) || public_key || signature || parent_beacon_block_root(32) || ssz(payload) )
```

| `scheme_id` | `public_key` | `signature` |
|---|---|---|
| `0x00` secp256k1 | absent | 65 bytes |
| `0x01` Falcon-512 | 897 bytes | 666 bytes |
| `0x02` leanSPHINCS | 32 bytes | 7740 bytes |

Only Falcon-512 and leanSPHINCS sign blocks (`PqScheme::signs_blocks`). The other schemes of section 2
are excluded on purpose, so that a slow-signing or classical scheme cannot become a sequencer key by
accident: their `scheme_id`s (`0x03`, `0x05`) are unknown to the v5 decoder, the encoder refuses their
signatures, and `--p2p.sequencer.pq-scheme` does not accept them.

A receiver computes the signer address (recovery for secp256k1, `address(public_key)` otherwise),
requires it to equal the expected unsafe block signer, and for PQ schemes verifies the signature. An
unknown `scheme_id` or a truncated prefix is rejected, and an encoder refuses a PQ signature whose
key or signature length differs from its scheme's. Setting the unsafe block signer to a PQ address
therefore makes a secp256k1-signed block unacceptable: no secp256k1 key recovers to that address.

Checks run cheapest first, so an unauthenticated peer cannot make a node run a PQ verification for a
key that is not the expected signer:

1. While decoding, before the payload: the `scheme_id` is known and the prefix is long enough for
   that scheme's exact key and signature lengths, followed by the 32-byte root and a non-empty payload.
2. The topic matches the block's own timestamp: a block is valid on `v5` if and only if
   `PqBlockSigning` is active at its timestamp, and on `v1` to `v4` if and only if it is not. The
   decision uses only the block timestamp and the rollup config, never the local clock or the topics
   the node is subscribed to, so every honest node agrees on it. Then the block timestamp is within
   the gossip window.
3. For PQ schemes, `address(public_key)` equals the expected signer; only then is the signature
   verified. For secp256k1, the recovered address equals the expected signer.
4. The block hash and the version checks of `v4` follow, as today.

Topic selection: `v5` replaces `v4` when `PqBlockSigning` is active at the block timestamp, the same
way earlier topic versions replace each other: the node unsubscribes from `v4` once the local clock
is 60 seconds (the gossip age window) past activation. A node subscribes to `v5` only when `Zenith`
is scheduled; without it the topic set, the envelopes and the validation of `v1` to `v4` are
unchanged. The envelope encodings of `v1` to `v4` stay secp256k1-only: a sequencer with a PQ key
cannot publish before `PqBlockSigning` is active, so it decides the topic from the block timestamp
first and does not sign a block it cannot publish.

The sequencer selects its key with `--p2p.sequencer.pq-scheme <falcon512|leansphincs>` and
`--p2p.sequencer.pq-seed <32-byte hex>` (environment `BASE_NODE_P2P_SEQUENCER_PQ_SCHEME` and
`BASE_NODE_P2P_SEQUENCER_PQ_SEED`) in place of `--p2p.sequencer.key`. The key is
`PqSigner::from_seed(scheme, seed)`; the operator sets the unsafe block signer to its address. Both
flags conflict with `--p2p.sequencer.key`, `--p2p.sequencer.key.path` and the remote signer, which
stays secp256k1-only; combining them is a startup error. The seed is never printed: `Debug` output
of the parsed arguments redacts it, and a malformed value (for example the seed with a trailing
newline) fails with an error that does not echo it. `--p2p.sequencer.key` uses the same parser.

Known exposure: any peer can replay the sequencer's public key with an invalid signature on `v5` and
make a node run one PQ verification before the message is rejected; this is the same exposure as
secp256k1 recovery today. By default the rejected message is dropped and not forwarded, but the
sender's score is not lowered: topic scoring is off by default (`--p2p.topic-scoring=false`), so the
default `light` peer scoring has no per-topic parameters and no invalid-delivery penalty. Enabling
`--p2p.topic-scoring` adds per-topic parameters for the block topics subscribed at startup,
including an invalid-message-delivery penalty, so repeated invalid blocks lower the sender's score
until gossipsub prunes it from the mesh and ignores its gossip; it is not disconnected. Measured
verification cost per message (criterion, release build, AMD Ryzen AI Max+ 395): 7.5 to 7.7 µs for
Falcon-512 and 130 to 135 µs for leanSPHINCS, against 22.3 to 23.1 µs for secp256k1 recovery, so no
rate limiting is added.

Known limitation: the network actor signs synchronously on its event loop, which costs about
0.13 ms per block for Falcon-512 and about 127 ms for leanSPHINCS (same machine and build).

Peers report `gossip_blocks` in the p2p peers RPC when they are subscribed to any block topic
version, `v1` to `v5`; a peer subscribed to `v5` alone, after `v4` retires, gossips blocks.

Out of scope here: the remote signer, libp2p/discv5 node identity keys, and Noise/RLPx transport
encryption. They are classical and are listed in `REPORT.md` as follow-up work.

## 8. Stretch: signature aggregation and seed-ownership recovery

Status: 8.1 is design only. 8.2 is implemented as a prototype behind `PqAccountRecovery`. Numbers marked
"measured" in 8.1 come from `reports/leanvm-aggregation.md`; they were taken on a loaded machine and are
being re-measured.

### 8.1 Segregated signatures and aggregate proofs

A leanSPHINCS signature is 7,740 bytes. leanVM can replace any number of them with one proof of about
240 to 330 KB (measured) that verifies in 5 to 11 ms (measured), but proving takes about 3 to 5 ms per
signature on 14 cores (measured), far longer than a 200 ms block allows. The design therefore keeps
signatures in unsafe blocks and removes them only where they are expensive: in L1 batches and in stored
history.

**Why not "block B without signatures, proof in block B+n".** Followers could not validate B until the
proof arrived, so they would either build on unverified blocks or lag by n blocks, and an invalid B found
late reorgs n blocks. Nothing below ever asks a node to accept a block it cannot check.

**Consensus and network encodings.** Today the transaction hash and the transactions root cover both auth
blobs. With `PqSignatureSegregation` active, a PQ auth blob has two encodings, the way blob transactions do:

```text
consensus encoding (transaction hash, transactions root, L1 batch):  authenticator || public_key
network encoding (pool, unsafe-block gossip, local storage):         authenticator || public_key || signature
```

- The signature becomes a *witness*: required to admit a transaction to the pool and to import an unsafe
  block, not part of the transaction hash. A side effect is that re-signing (Falcon signatures are
  randomized) no longer changes the transaction hash.
- An unsafe block is gossiped with every witness. A follower verifies each one natively (about 0.1 ms
  for leanSPHINCS, measured) before adopting the block; a block with a missing or invalid witness is
  invalid.
- The sequencer never waits for a prover.

**L1 batches.** The batcher posts transactions in consensus encoding and, for each batch, one of:

1. an aggregate proof whose public claims are the ordered list of `(public_key, signature_hash)` for every
   leanSPHINCS-authenticated sender and payer in the batch; or
2. the raw witnesses, as a fallback.

Derivation recomputes the claims from the transactions and verifies the proof (or the witnesses). A batch
with neither, or with an invalid one, is an invalid batch. The fallback means liveness never depends on
the prover: if proving falls behind, data cost degrades to today's and nothing stalls.

Falcon-512 witnesses are always posted raw: leanVM has no Falcon verifier. A Falcon public key is 897
bytes of every transaction; registering keys onchain once and naming them by address would cut a Falcon
transaction to its 666-byte signature (not designed here).

**Proving.** A proving service runs beside the batcher, off the block path, on dedicated cores. It proves
leaf batches in separate processes (leanVM serializes proofs inside one process) and can merge leaves
recursively. Its throughput, not the block time, bounds how many leanSPHINCS transactions per second can
be aggregated; above it, the batcher falls back to raw witnesses for the excess.

**Storage.** A node keeps witnesses in their own segment and may prune them once the batch that covers
them is on L1 with a proof. History then costs about 32 bytes of public key per leanSPHINCS transaction
plus one proof per batch.

**What changes for verifiability.** A node syncing from L1 checks one proof per batch instead of each
signature. It therefore also relies on the soundness of the proof system and the correctness of the
aggregation program, both newer and less reviewed than the signature scheme, and a single historical
transaction can no longer be authenticated on its own, only as part of its batch's claims. Unsafe-block
verification is unchanged.

### 8.2 Recovering a secp256k1 account with a proof of seed ownership

This follows Buterin's recovery-fork proposal (ethresear.ch/t/18901): prove knowledge of a private
preimage `x` and a hash function `hashes[i]` from an approved list such that
`keccak(priv_to_pub(hashes[i](x)))[12:] = A`, with the new validation rule as a public input. The prover
is `etc/tools/pq-recovery-prover`; the verifier is the `base-common-pq-recovery` crate.

**The proof must hide `x`.** `x` controls the same accounts on every other chain, and the proposal keeps
it private even from an aggregator. leanVM proofs are not zero knowledge, so recovery uses a RISC Zero 3.1
succinct receipt (a STARK over the recursion circuit, Poseidon2 FRI), which RISC Zero randomises to hide
the witness. Its zero-knowledge property is a documented design target, not a proof; composite and
Groth16 receipts are never accepted.

**`x` must be the BIP-32 seed or the mnemonic, not a parent key.** Wallets export account-level extended
public keys (key and chain code, typically at `m/44'/60'/0'`). A quantum attacker turns an exposed
extended public key into the extended private key, which is a valid witness for any statement that
starts at or below that level. Only a statement that starts from the seed excludes it.

| `hash_id` | Witness | Derivation |
|---|---|---|
| 1 | BIP-32 seed (16 to 64 bytes) and a path of at most 10 indices | `HMAC-SHA512("Bitcoin seed", seed)`, then `CKDpriv` per index |
| 2 | BIP-39 mnemonic, optional passphrase, and a path | `PBKDF2-HMAC-SHA512` (2,048 iterations) to the seed, then as 1 |

A BIP-39 seed is a BIP-32 seed, so the holder of a mnemonic can also prove `hash_id = 1` from the seed it
derives, at about 1/68 of the proving cost.

Public values, committed as 61 bytes: `account(20) || new_owner(32) || be64(chain_id) || hash_id(1)`, where
`new_owner` commits to the configurable account (section 4) that takes over and to the transaction body that
carries the proof:

```text
new_owner = keccak256("base:account-recovery:v1" || config_hash(new_config) || sender_signature_hash)
```

`sender_signature_hash` is the recovery transaction's own sender signature hash (section 3). It covers
every body field: chain id, the named sender, the nonce key and sequence, the validity window, both fees,
the gas limit, the account changes, the calls, the metadata and the payer. It does not cover the auth
blobs: `sender_auth` carries the proof and `new_config` (bound through `config_hash`) and `hash_id`
(a public value); `payer_auth` is the payer's own signature over the payer signature hash, which covers
the same body. A changed nonce, fee, call, named payer or payer mode needs a new proof. The proof
does not bind the signed envelope or its transaction hash: in open payer mode, the body commits only
to that mode, and a different sponsor can sign it, changing the resolved payer and transaction hash.
The proof is made after the nonce and fees are fixed, so a wallet shows the user the exact body first.

**Transaction.** A Base transaction whose named sender is the account being recovered, with

```text
sender_auth = 0x813000000000000000000000000000000000aa04 || rlp([hash_id, new_config, proof])
proof       = system(1) || proof bytes
```

Rules, in the order they are checked (pool, block execution and, for the shape, state and nonce, the
payer RPC):

1. Shape: `hash_id` is 1 or 2, `new_config` is a well-formed configuration (section 4 limits; any
   version), `proof` is 1 to 262,144 bytes, canonical RLP, no trailing bytes
   (`MalformedRecoveryAuth`). The authenticator is valid for a named sender only; as a payer it is
   `UnsupportedAuthenticator`. Before `PqAccountRecovery` it is `UnsupportedAuthenticator`.
2. Nonce, gas floor and per-transaction gas cap. The payer RPC refuses a recovery whose nonce it cannot
   read with `TEMPORARILY_UNAVAILABLE`; for a nonce-free recovery it checks the nonce-free fields, the
   validity window (against the latest block's whole second) and the replay record, so that no proof
   is verified for a transaction that cannot be fresh.
3. Payer: resolved without verification (the sender for self-pay, the named payer, or an open payer by
   one secp256k1 recovery), the fee caps, and its balance covering the worst-case fee. In block execution,
   the payer must also cover the actual precharge (gas at the effective price plus L1 and operator fees)
   before verification.
4. State: the sender has **no** stored configuration hash (`AccountAlreadyConfigured` otherwise). Recovery
   is one-time: anyone can replay the public proof, and without this rule a replay would reset the account
   to the first recovery's owners after the real owner rotated them. The payer's claim (a secp256k1 payer:
   no stored hash) is checked after the recovery's, against the hash the recovery would store, so a
   recovery paid by its own account's secp256k1 key is `RetiredSecp256k1Key`.
5. Code: the sender has **no code**, including an EIP-7702 delegation indicator
   (`RecoveryAccountHasCode`). Code or a delegate that trusts the old key would keep acting for the
   account after recovery; the holder clears a delegation (with the old key) before recovering. A
   delegation entry in the recovery's own `account_changes` is bound by the proof and installed after the
   recovery. Estimation and the payer RPC also enforce the no-code check, and the pool drops a pooled
   recovery when its sender's code changes.
6. Payer authentication: a named payer's signature (any authenticator of section 3) is verified.
7. Proof: the node keeps a table of allowed `(system, program_id)` pairs. Only `system = 1` (RISC Zero
   3.1 succinct, `program_id` = the guest image ID) is registered. The proof must verify for
   `(account = sender, new_owner, chain_id = tx.chain_id, hash_id)` under the pinned program, with
   `new_owner` recomputed from the transaction being validated (`InvalidRecoveryProof` otherwise,
   including an unknown `system`). Before verification the receipt's encoding is checked: it is a borsh
   `SuccinctReceipt` with its claim pruned to a digest, `hashfn = "poseidon2"`, a control-inclusion path
   of depth 8 with an index below 256, every declared length backed by input bytes, and every seal word, the control id and every
   inclusion digest word a reduced BabyBear element; anything else is rejected without reaching RISC Zero.
   Verification reads no environment variable (`RISC0_DEV_MODE` has no effect), and a panic inside RISC
   Zero is an invalid proof. The pinned image ID comes from a local, non-reproducible guest build and
   must be regenerated by a reproducible build (`cargo risczero build`) before any real use; rebuilding
   the guest or upgrading `risc0-zkvm` changes it.

**Effect.** On inclusion the node stores `config_hash_of[sender] = config_hash(new_config)`, even if the
transaction's calls revert. The account then authenticates like any configurable account whose stored
hash is set (section 4, step 2): the version-0 "configuration derives the address" rule does not apply,
since the hash is stored. The transaction pays its own gas from the recovered account, or names a payer.

**The secp256k1 key is retired.** Once `PqAccountRecovery` is active, a secp256k1 signature by an
account that has a stored configuration hash authorizes nothing:

- Base transactions: the bare sender, a named `0x…0001` sender, an open payer and a named `0x…0001`
  payer each carry a claim that the account has no stored hash, checked with the other state claims
  (`RetiredSecp256k1Key`).
- Legacy, EIP-2930, EIP-1559 and EIP-7702 transactions: the sender, and every EIP-7702 authorization
  authority, must have no stored hash; otherwise the transaction is invalid (not just the
  authorization skipped). Unsigned simulations (`eth_call`, `eth_estimateGas` with the nonce check
  disabled) are not affected.
- Deposits: a user deposit's sender is its L1 address, authorized on L1 by the same secp256k1 key. A
  deposit whose sender has a stored hash fails like any failed deposit: its mint is credited to the
  sender and its nonce advances, and nothing else runs (no value transfer, no call). Derivation is not
  blocked. This applies to every account with a stored configuration hash, not just recovered accounts.
  The old L1 key can still submit a deposit from a recovered address and invalidate its owners’
  pending protocol-nonce transactions by advancing the nonce, but cannot act as the account.
- Validity predicates (the pool's `base_sendRawTransactionValidity` sidecar, pool policy and not block
  data) may be signed only for a sender authenticated by its own secp256k1 key: a Base transaction whose
  sender authenticates with a configurable account, a recovery or a PQ key carries no signed predicates
  (`NonSecp256k1Sender`) at raw ingress and at trusted builder insertion, in every validity-signature mode, including the default one that does not verify
  the signature, so a recovered account's retired key cannot attach them.
- A configurable account's address is a hash, so no secp256k1 key controls it; for accounts that never
  recovered, nothing changes.

These reads (one storage read per secp256k1 signer) are **not charged** in this prototype. The pool also
drops pooled Base transactions whose claims a recovery makes stale; pooled transactions of other types
from a just-recovered account are dropped only when the builder fails them.

**Open risk.** A funded self-payer can trigger proof verification at unauthenticated ingress;
verification is not rate-limited here.

**Gas.** `auth_cost(recovery) = RECOVERY_VERIFY_GAS + 2,100 + CONFIG_STORE_COST + AUTH_BYTE_COST ×
len(auth blob)`, priced from the blob alone (section 3). With a 223,047-byte proof the blob is about
223 KB and costs about 5.4 million gas, within the 16,777,216-gas per-transaction cap.

**Size.** A recovery transaction is about 223 KB (223,210 bytes encoded for the test fixture). The pool exempts the recovery auth blob from its input
limit (section 6). Other limits on the path: JSON-RPC request bodies (15 MB), transaction forwarding to
the sequencer (10 MB), execution-layer transaction gossip (transactions over 128 KiB are announced by
hash and fetched, responses up to 2 MiB) and channels (100,000,000 RLP bytes per channel, frames split
across L1 transactions) do not bind. The Jovian DA footprint (`estimated DA size × da_footprint_gas_scalar`,
default scalar 400) of the fixture recovery is 191,853 × 400 = 76.7 million and must fit the block gas limit; the batcher's
throttle lowers its per-transaction DA limit from 390,000 bytes to 3,500 under backlog, during which
recoveries are not included.

**Builds and proofs.** Verification links `risc0-zkvm` (about 140 crates). It sits behind the
`pq-recovery` cargo feature of `base-execution-base-tx`, which the node binaries enable through
`base-execution-cli`. A build without it rejects every recovery as `UnsupportedAuthenticator` and would
reject blocks a build with it accepts, so a node refuses to start on a chain that schedules
`PqAccountRecovery` (any activation other than never) when the verifier is not compiled in: resolving the
chain configuration (`--chain`) fails with a startup error. `no_std` builds and the zkVM proof clients
(fault proofs, the prover services) do not link the verifier and cannot verify blocks that contain
recovery transactions at all. **Proving such blocks is unsupported in this prototype; a chain that
activates `PqAccountRecovery` cannot be fault-proven past its first recovery.**

- Binding `new_owner` (the configuration and the whole transaction body) in the proof stops a mempool
  observer from redirecting a recovery or reusing its proof with other calls, fees, nonce or payer.
- Proof verification is unpaid when the transaction is invalid. A sender whose account is funded can be
  named in recoveries with garbage proofs, each costing one verification at pool admission; the cheap
  checks above (nonce, payer affordability, stored hash, code, payer signature) run first, but the pool
  does not otherwise rate-limit recovery verifications in this prototype.
- Not covered: keys that were not derived through BIP-32; accounts whose public key was never revealed
  and that never migrate (they stay safe only until they sign); and a chain-wide switch that disables
  secp256k1 for accounts that have not migrated, which the proposal also calls for and which is a
  governance decision outside this prototype.

## 9. Security notes

- A 20-byte address gives about 80 bits of quantum preimage resistance (Grover) for the binding
  between a PQ public key and its account. This matches every other address-based commitment in the
  EVM today and is the weakest link of the design; a production design should consider 32-byte account
  identifiers.
- Existing secp256k1 accounts remain forgeable by a quantum attacker once their public key is known.
  This prototype adds PQ accounts and lets a seed holder recover an account (section 8.2), which retires
  that account's secp256k1 key; it does not disable secp256k1 for accounts that have not recovered.
- `fn-dsa` signing uses floating-point arithmetic; the crate documents its constant-time posture.
  leanSPHINCS relies only on Keccak.
- SLH-DSA-SHA2-128s is the conservative choice: it is standardized (NIST FIPS 205) and relies only on
  SHA-2. It pays for that with the largest signature (7,856 bytes), slow signing (about 0.6 s per
  signature in a release build) and the highest verification price of the schemes here.
- P-521 ECDSA is **classical**: a quantum computer breaks it as it breaks secp256k1. It is offered as
  a larger-curve option than secp256k1 against classical attacks only, and gives no post-quantum
  protection. Its signing nonce is derived from the secret key and the message, as for Falcon-512.
- SHRINCS (the draft "Shrunken SPHINCS" Bitcoin proposal) is **not** supported. It is a draft whose
  format still changes, and its compact signing path is stateful: signing twice from the same state can
  reveal the key. No Rust implementation available when this was written reproduced the stateful
  signatures of the specification's own test vectors, so it was left out; `0x04` / `0x…0204` stay
  reserved for it.
