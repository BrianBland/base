# Post-quantum Base prototype: specification

This document specifies the post-quantum (PQ) prototype of Base: alternative signature schemes
(the PQ schemes Falcon FN-DSA-512, leanSPHINCS, ML-DSA-44/65/87, four SLH-DSA-128 sets and FAEST-128s/f,
and classical P-521 ECDSA) for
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
| `PqVerifyPrecompiles` | Verify precompiles at `0x0201` to `0x0203` and `0x0205` to `0x020d` (section 5) |
| `PqBlockSigning` | PQ-signed unsafe block gossip (section 7) |
| `PqAccountRecovery` | Seed-ownership recovery of secp256k1 accounts and retirement of a recovered account's secp256k1 key (section 8.2) |
| `PqSecp256k1Tripwire` | Optional chain-wide `secp256k1` and `ecrecover` tripwire (section 8.3) |

Before `Zenith`, every rule in this document is inactive and existing behavior is unchanged.

## 2. Schemes, keys and addresses

| Scheme | `id` | Authenticator and precompile address | Public key | Signature | Implementation |
|---|---|---|---|---|---|
| secp256k1 | `0x00` | `0x…0001` | recovered | 65 bytes | existing |
| Falcon FN-DSA-512 | `0x01` | `0x…0201` | 897 bytes | 666 bytes | `fn-dsa` 0.4, `logn = 9`, raw message, no context. *Provisional format*: FIPS 206 is unpublished and `fn-dsa` 0.4 encodes keys and hashes messages differently from Falcon round 3; the final standard may need a new `id` |
| leanSPHINCS | `0x02` | `0x…0202` | 32 bytes | 7740 bytes | `lean_sphincs` from leanVM at `b813e679` |
| SLH-DSA-SHA2-128s | `0x03` | `0x…0203` | 32 bytes | 7856 bytes | `slh-dsa` 0.2 (FIPS 205), pure signing, empty context |
| P-521 ECDSA (classical) | `0x05` | `0x…0205` | 67 bytes, SEC1 compressed | 132 bytes, `r || s` | SHA-512, low-`s` only. Verified with `aws-lc-rs` 1.19.0 on native `std` builds and RustCrypto `p521` 0.13 on `no_std` and WebAssembly builds |
| ML-DSA-44 | `0x06` | `0x…0206` | 1312 bytes | 2420 bytes | FIPS 204, pure signing, empty context. Verified with `aws-lc-rs` 1.19.0 on native `std` builds and `fips204` 0.5 on `no_std` and WebAssembly builds; signed with `fips204` |
| ML-DSA-65 | `0x07` | `0x…0207` | 1952 bytes | 3309 bytes | same |
| ML-DSA-87 | `0x08` | `0x…0208` | 2592 bytes | 4627 bytes | same |
| SLH-DSA-SHA2-128f | `0x09` | `0x…0209` | 32 bytes | 17088 bytes | `slh-dsa` 0.2 (FIPS 205), pure signing, empty context |
| SLH-DSA-SHAKE-128s | `0x0a` | `0x…020a` | 32 bytes | 7856 bytes | same |
| SLH-DSA-SHAKE-128f | `0x0b` | `0x…020b` | 32 bytes | 17088 bytes | same |
| FAEST-128s | `0x0c` | `0x…020c` | 32 bytes | 4066 bytes | FAEST v3 (NIST additional signatures, round 3) from `commonware-cryptography-faest` at Commonware monorepo rev `4c4c75f7`, Base FAEST profile |
| FAEST-128f | `0x0d` | `0x…020d` | 32 bytes | 5170 bytes | same |

The signed message is always a 32-byte hash. ML-DSA and SLH-DSA sign it as the message of pure
(non-prehash) ML-DSA or SLH-DSA with an empty context; ML-DSA signing is the deterministic variant
(`rnd` all zeros). FAEST signs under Base's FAEST v3 profile: every FAEST signature (transactions,
verify precompiles, epoch-root certificates) is the deterministic FAEST v3 signature over
`union_unique("", message) = 0x00 || message`, Commonware's message encoding
(`varint(len(namespace)) || namespace || message`) with an empty namespace. FAEST has no standard
message encoding and no external signers, so Base adopts Commonware's. P-521 signs it as the ECDSA message, hashed with SHA-512; a signature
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
| `0x…0206` to `0x…020d` (ML-DSA, SLH-DSA, FAEST) | `public_key || signature` of the scheme's exact lengths (section 2) | same |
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
- An authenticator other than the fifteen above is rejected with `UnsupportedAuthenticator`, as today. The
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
| `AUTH_EXEC[slhdsa-sha2-128s]` | 30,000 | measured relative to `ECRECOVER` with the `slh-dsa` verifier and scaled to the worst-case hash count (same reference) |
| `AUTH_EXEC[p521]` | 40,000 | measured relative to `ECRECOVER` (same reference), with the `aws-lc-rs` verifier |
| `AUTH_EXEC[mldsa44]` | 3,000 | measured relative to `ECRECOVER` (same reference), never below it |
| `AUTH_EXEC[mldsa65]` | 5,000 | same |
| `AUTH_EXEC[mldsa87]` | 8,000 | same |
| `AUTH_EXEC[slhdsa-sha2-128f]` | 100,000 | same, scaled to the worst-case hash count |
| `AUTH_EXEC[slhdsa-shake-128s]` | 131,000 | same, scaled to the worst-case hash count |
| `AUTH_EXEC[slhdsa-shake-128f]` | 390,000 | same, scaled to the worst-case hash count |
| `AUTH_EXEC[faest128s]` | 2,273,000 | same, measured for FAEST v2 (`faest` 0.3.0, no SIMD path on the Mac, the slower machine) and kept until FAEST v3 is repriced |
| `AUTH_EXEC[faest128f]` | 599,000 | same |
| `AUTH_BYTE_COST` | 16 | EIP-2028 non-zero calldata byte; PQ auth bytes are high-entropy |
| `KEY_LOAD_COST` | 2,700 | one cold account access (2,600) plus copying the 899-byte registry entry (3 gas per word, rounded up) |
| `CONFIG_SLOAD_COST` | 2,100 | one cold storage read of the configuration hash |
| `CONFIG_STORE_COST` | 20,000 | creating the stored configuration hash (`SSTORE` of a zero slot) |
| `RECOVERY_VERIFY_GAS` | 1,800,000 | about 13 ms of recovery-proof verification priced like `ECRECOVER` (3,000 gas for about 22 µs) |

A secp256k1 auth blob stays unmetered per byte (its 85 bytes are covered by the 5,100). PQ auth bytes
are metered because they are 2.6 to 202 times larger and would otherwise be free data availability.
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
| `0x…0203` | SLH-DSA-SHA2-128s | `message(32) || public_key(32) || signature(7856)` = 7920 bytes | 30,000 |
| `0x…0205` | P-521 ECDSA | `message(32) || public_key(67) || signature(132)` = 231 bytes | 40,000 |
| `0x…0206` | ML-DSA-44 | `message(32) || public_key(1312) || signature(2420)` = 3764 bytes | 3,000 |
| `0x…0207` | ML-DSA-65 | `message(32) || public_key(1952) || signature(3309)` = 5293 bytes | 5,000 |
| `0x…0208` | ML-DSA-87 | `message(32) || public_key(2592) || signature(4627)` = 7251 bytes | 8,000 |
| `0x…0209` | SLH-DSA-SHA2-128f | `message(32) || public_key(32) || signature(17088)` = 17152 bytes | 100,000 |
| `0x…020a` | SLH-DSA-SHAKE-128s | `message(32) || public_key(32) || signature(7856)` = 7920 bytes | 131,000 |
| `0x…020b` | SLH-DSA-SHAKE-128f | `message(32) || public_key(32) || signature(17088)` = 17152 bytes | 390,000 |
| `0x…020c` | FAEST-128s | `message(32) || public_key(32) || signature(4066)` = 4130 bytes | 2,273,000 |
| `0x…020d` | FAEST-128f | `message(32) || public_key(32) || signature(5170)` = 5234 bytes | 599,000 |

- Output: 32 bytes with value 1 when the signature verifies; **empty** output otherwise, including for
  any input of the wrong length. This matches `P256VERIFY` (RIP-7212).
- Gas is flat and charged whether or not verification succeeds. Insufficient gas is out-of-gas.
- The precompiles are stateless and identical in every execution path (revm, evm2, proofs).
- Every price is `3,000 × t_verify / t_ecrecover`, rounded up to a thousand and never below 3,000, from
  the `base-common-precompiles` `pq_verify` criterion bench (release build) on both the x86 devbox and an
  Apple Silicon Mac, with `ECRECOVER` measured in the same run; the slower machine sets the price. The
  measurements are in [MEASUREMENTS.md section 2](MEASUREMENTS.md#2-gas). The same constant is
  `AUTH_EXEC` of the scheme (section 3).
- SLH-DSA prices are scaled to the worst-case hash count, plus 2%: the 128s sets do about 2,143 hashes on
  average and 3,823 at most (a factor of 1.78), the 128f sets (22 layers of height 3, 33 FORS trees of
  height 6) about 6,260 and 11,540 (a factor of 1.84). ML-DSA and FAEST verification do a fixed amount of
  work (ML-DSA's verifier has no rejection loop).

## 6. Transaction pool and block building

- A transaction carries at most two auth blobs (sender and payer). Each single-key PQ blob is at most
  17,140 bytes (34,280 for an SLH-DSA-128f sender and payer). A configurable-account blob with 8
  SLH-DSA-128f signatures (about 137 KB with 48 owners) exceeds the pool's default 128 KiB input limit
  on its own, as do two maximal SLH-DSA-128s ones (128,938 bytes); a transaction over the limit is
  rejected by the pool as today. A recovery's auth blob (section 8.2, about 223 KB) does not count towards that limit; the rest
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
| `0x03` SLH-DSA-SHA2-128s | 32 bytes | 7856 bytes |
| `0x06` ML-DSA-44 | 1312 bytes | 2420 bytes |
| `0x07` ML-DSA-65 | 1952 bytes | 3309 bytes |
| `0x08` ML-DSA-87 | 2592 bytes | 4627 bytes |
| `0x09` SLH-DSA-SHA2-128f | 32 bytes | 17088 bytes |
| `0x0a` SLH-DSA-SHAKE-128s | 32 bytes | 7856 bytes |
| `0x0b` SLH-DSA-SHAKE-128f | 32 bytes | 17088 bytes |

Falcon-512, leanSPHINCS, ML-DSA and the SLH-DSA sets sign blocks directly (`PqScheme::signs_blocks`).
FAEST and P-521 are excluded on purpose, so that a classical scheme or one the sequencer path does not
sign with cannot become a direct sequencer key by accident: their `scheme_id`s (`0x05`, `0x0c`,
`0x0d`) are unknown to the v5 decoder, the encoder refuses their signatures, and
`--p2p.sequencer.pq-scheme` accepts FAEST only with `--p2p.sequencer.pq-epoch` (section 7.1) and does
not accept P-521. The largest direct prefix, `1 + 32 + 17088` bytes for SLH-DSA-128f, is far below the
10 MiB gossip message limit. Receivers verify SLH-DSA with `slh-dsa`.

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

The sequencer selects its key with `--p2p.sequencer.pq-scheme <name>` (`falcon512`, `leansphincs`,
`ml-dsa-44`, `ml-dsa-65`, `ml-dsa-87`, `slh-dsa-sha2-128s`, `slh-dsa-sha2-128f`,
`slh-dsa-shake-128s`, `slh-dsa-shake-128f`; `faest-128s` and `faest-128f` with epoch signing only) and
`--p2p.sequencer.pq-seed <32-byte hex>` (environment `BASE_NODE_P2P_SEQUENCER_PQ_SCHEME` and
`BASE_NODE_P2P_SEQUENCER_PQ_SEED`) in place of `--p2p.sequencer.key`. The key is
`PqSigner::from_seed(scheme, seed)`; the operator sets the unsafe block signer to its address. Both
flags conflict with `--p2p.sequencer.key`, `--p2p.sequencer.key.path` and the remote signer, which
stays secp256k1-only; combining them is a startup error. The seed is never printed: `Debug` output
of the parsed arguments redacts it, and a malformed value (for example the seed with a trailing
newline) fails with an error that does not echo it. `--p2p.sequencer.key` uses the same parser.

Sequencer key options, by scheme:

| Key | Direct signing (default) | `--p2p.sequencer.pq-epoch` (section 7.1) |
|---|---|---|
| Falcon-512, ML-DSA-44/65/87 | the key signs each block (`PqSigner`) | the key certifies epoch trees |
| SLH-DSA-128 sets (`0x03`, `0x09`, `0x0a`, `0x0b`) | the key signs each block, with `mach205` in builds that enable it | the key certifies epoch trees |
| leanSPHINCS | the key signs each block | the key certifies epoch trees |
| FAEST-128s/f | refused at startup | the key certifies epoch trees |

**SLH-DSA signing implementation.** With the opt-in `mach205` cargo feature (`base-common-pq/mach205`,
passed through by `base-consensus-cli`, `base` and `base-consensus`; the devnet image enables it), a
direct SLH-DSA key signs with `mach205` (`PqSigner::from_seed_with_threads`): at startup the node
builds a persistent `FastPool` of `--p2p.pq-sign-threads` threads (environment
`BASE_NODE_P2P_PQ_SIGN_THREADS`, default 8; 0 or 1 signs on the calling thread) and a
`CachedHypertree` of the top hypertree layers (depth 2 for the 128s sets, 5 for the 128f sets, the
fastest depths in `mach205`'s benchmarks), then signs each block on the pool, skipping the cached
layers. Signing stays deterministic (`opt_rand = PK.seed`, empty context), so signatures are
byte-identical to `slh-dsa`'s, and a test checks this for every set at several thread counts.
Without the feature the key signs with `slh-dsa` on one thread and the node logs a warning at
startup with one measured signing time. `mach205` is unaudited and its signing is not hardened
against timing or fault side channels; it is opt-in and only signs: every node, including the
sequencer, verifies with `slh-dsa`, so a `mach205` bug can only produce signatures that peers
reject. Devbox timings and the devnet runs with each key are in
[MEASUREMENTS.md section 5](MEASUREMENTS.md#5-unsafe-block-signing-and-consensus-p2p). On an Apple
M-series Mac (release build, criterion `block_sign`; setup is a one-off timing):

| Set | `slh-dsa`, 1 thread | `mach205` cached, 1 thread | `mach205` cached, 8 threads | Setup (8 threads) |
|---|---|---|---|---|
| SLH-DSA-SHA2-128s | 82.5 ms | 25.8 ms | 3.49 ms | 334 ms |
| SLH-DSA-SHA2-128f | 3.94 ms | 1.40 ms | 0.20 ms | 56 ms |
| SLH-DSA-SHAKE-128s | 317 ms | 87.1 ms | 12.9 ms | 1.27 s |
| SLH-DSA-SHAKE-128f | 15.0 ms | 4.86 ms | 1.10 ms | 175 ms |

ML-DSA signs on the calling thread in 0.20 to 0.42 ms per block on the same Mac (one fixed message;
rejection sampling makes the cost vary by message).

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
rate limiting is added. On the Mac (section 5) ML-DSA verification takes 13 to 35 µs and SLH-DSA 84 µs
to 0.91 ms per message; the SLH-DSA-SHAKE-128f worst case is the largest per-message cost a peer can
force this way, and rate limiting remains unadded.

Known limitation: the network actor signs synchronously on its event loop, which costs about
0.13 ms per block for Falcon-512 and about 127 ms for leanSPHINCS (same machine and build), and for
SLH-DSA the times in the table above.

Peers report `gossip_blocks` in the p2p peers RPC when they are subscribed to any block topic
version, `v1` to `v5`; a peer subscribed to `v5` alone, after `v4` retires, gossips blocks.

### 7.1 Certified ephemeral XMSS epoch trees (`scheme_id = 0x10`)

Stateless hash-based signatures (`leanSPHINCS`, `SLH-DSA-SHA2-128s`) rebuild subtree leaves on every
signature (about 127 ms and 563 ms per block), while persistent stateful hash-based schemes (`XMSS`,
`LMS`) break if a crash or clone reuses a leaf index. To achieve sub-millisecond hash-only block signing
without persistent state, `v5` accepts a block-only certified ephemeral epoch scheme (`scheme_id = 0x10`,
never valid in transactions).

**Epoch tree (`EpochXmss`, `base-common-pq`).** An in-memory Merkle tree of height `H = 10` (`1,024`
one-time keys, about 3.4 minutes at 200 ms blocks) using standard 32-byte SHA-256 WOTS+ chains (`N = 32`,
base `W = 16`, `64` message hex digits + `3` checksum hex digits = `67` chains of `0..15` steps, zero
grinding) and RFC 8391-style per-signature randomized message compression:

- Secret seed `epoch_secret_seed` (32 bytes) and `pub_seed` (32 bytes) are drawn from the OS CSPRNG in
  memory and **never written to disk**.
- Secret chain starts: `sk(leaf, chain) = SHA256(0x00 || epoch_secret_seed || leaf(4 BE) || chain(4 BE))`.
- Chain step `s` (`0 <= s < 15`): `F(pub_seed, leaf, chain, s, x) = SHA256(0x01 || pub_seed || leaf(4 BE) || chain(4 BE) || s(4 BE) || x)`.
- Leaf public key: `leaf_pk(leaf) = SHA256(0x02 || pub_seed || leaf(4 BE) || top_0 || ... || top_66)`.
- Internal node at `level` (`0..H`), index `j`: `SHA256(0x03 || pub_seed || level(4 BE) || j(4 BE) || left || right)`.
- Per-signature randomizer (no live RNG needed at sign time):
  `r = SHA256(0x04 || epoch_secret_seed || leaf(4 BE) || message)` (32 bytes).
- Message digest compressed to 67 base-16 digits:
  `d = SHA256(0x05 || r || pub_seed || epoch_root || leaf(4 BE) || message)` (64 hex nibbles, big-endian
  per byte, followed by the 3-nibble big-endian Winternitz checksum `sum_{i=0..63}(15 - d_i)` in `0..960`).

**Root certification.** The sequencer's long-term PQ key (`root_scheme` any post-quantum scheme of section 2: `0x01` to `0x03` and `0x06` to `0x0d`, every scheme but P-521, whose 20-byte PQ address is `unsafeBlockSigner`) certifies the epoch root once off the critical path:

```text
cert_digest = keccak256(
    "base:block-epoch-cert:v1"
    || chain_id(8 BE)
    || root_scheme(1)
    || height(1)
    || valid_from(8 BE)
    || valid_until(8 BE)
    || pub_seed(32)
    || epoch_root(32)
)
```

`height` MUST equal `10`. The signer claims each leaf with a saturating atomic update (`< 1024 -> n + 1`, pinned at `1024` once exhausted so repeated calls never wrap) *before* computing the signature, after checking `valid_from <= timestamp <= valid_until`; if exhausted or uncovered while the next epoch is still building, the sequencer logs a warning and skips gossiping that unsafe payload rather than terminating the network actor or reusing a leaf. At leaf `512` (50% usage), or when within 60 seconds of `valid_until` (checked on idle refresh as well as signing), a background worker pre-builds and certifies the next epoch tree and swaps it in seamlessly. After any restart, fresh OS entropy yields a distinct `epoch_root` and certificate without disk synchronization.

```mermaid
stateDiagram-v2
    [*] --> BuildingInitial
    BuildingInitial --> Active: CSPRNG seed + root cert ready
    Active --> PrebuildingNext: leaf == 512 or near valid_until
    PrebuildingNext --> Active: atomic swap to next certified tree
    Active --> Exhausted: leaf >= 1024 before next ready (fail closed)
```

**Wire format on `v5` (`scheme_id = 0x10`).**

```text
0x10
|| root_scheme(1)
|| root_pk(len(root_scheme))
|| cert_sig(sig_len(root_scheme))
|| valid_from(8 BE)
|| valid_until(8 BE)
|| pub_seed(32)
|| epoch_root(32)
|| leaf_idx(4 BE)
|| r(32)
|| wots_sig(67 * 32 = 2144)
|| auth_path(10 * 32 = 320)
```

Followed by `parent_beacon_block_root(32) || ssz(payload)` as in `v5`. Enabled on the sequencer via
`--p2p.sequencer.pq-epoch` (`BASE_NODE_P2P_SEQUENCER_PQ_EPOCH=true`) alongside
`--p2p.sequencer.pq-scheme <name>` (any post-quantum scheme) and `--p2p.sequencer.pq-seed`.
(`faest-128s` and `faest-128f` are accepted for `--p2p.sequencer.pq-scheme` **only** when
`--p2p.sequencer.pq-epoch` is enabled.) An epoch signature is `2,581 + len(root_pk) + len(cert_sig)`
bytes: 4,144 for Falcon-512, 6,313 to 9,800 for ML-DSA, 6,679 and 7,783 for FAEST-128s/f, 10,469 for
the SLH-DSA-128s sets and 19,701 for the 128f sets.

**Receiver validation (cheapest first):**
1. Prefix decode rejects unknown `root_scheme` (must be a post-quantum scheme: `0x01` to `0x03` or `0x06` to `0x0d`), `leaf_idx >= 1024`, `valid_until < valid_from`, or `valid_until - valid_from > 7200` before hashing the payload body; SSZ header decode then rejects `block.timestamp` outside `[valid_from, valid_until]` before body hashing or cryptography.
2. `PqAddress(root_scheme, root_pk) == expected_unsafe_block_signer`.
3. Look up `(expected_signer, keccak256(cert_fields || cert_sig))` in a bounded 8-entry LRU cache; on a
   miss, verify `cert_sig` over `cert_digest` with `root_scheme` and insert on success.
4. Recompute the 67 WOTS+ chain tops from `(r, pub_seed, epoch_root, leaf_idx, signature_message)` and
   walk the 10-sibling `auth_path`; accept iff the root equals `epoch_root`.

### 7.2 Post-quantum consensus P2P (`/base/pq-transport/2` and ENR locator)

Consensus `gossipsub` runs with `MessageAuthenticity::Anonymous` and `ValidationMode::None`: peer identity
keys authenticate transport connections, never gossip frames. Without forking `libp2p-identity` or
`discv5`, consensus TCP connections layer a post-quantum identity and hybrid key-exchange upgrade
(`/base/pq-transport/2`) immediately after `Noise_XX_25519` and before `Yamux`.

**Pluggable PQ peer identity (`PqPeerIdentity`).** Configured via
`--p2p.pq-identity-scheme <name>` (any post-quantum scheme name of section 7) and `--p2p.pq-identity-seed <32-byte hex>`
(or generated ephemerally when `--p2p.pq-identity-scheme` is set without a seed), plus `--p2p.pq-required`
to reject peers that do not complete `/base/pq-transport/2`, and `--p2p.pq-identity-epoch`
(environment `BASE_NODE_P2P_PQ_IDENTITY_EPOCH`) to sign handshakes through epoch trees.

- Canonical node identifier: `PqNodeId = keccak256("base:p2p-node-id:v1" || scheme_id(1) || root_pk)` (32 bytes).
- **Direct or epoch signing, chosen like the sequencer's.** By default the root key signs handshake
  transcripts directly; this requires a scheme that signs blocks directly (`PqScheme::signs_blocks`:
  Falcon-512 ~105 µs, ML-DSA, the SLH-DSA-128 sets, leanSPHINCS), and a FAEST identity without
  `--p2p.pq-identity-epoch` is a startup error. A direct SLH-DSA identity signs with the same
  `mach205` pooled signer as the sequencer (section 7, `--p2p.pq-sign-threads`) when built with the
  feature. With `--p2p.pq-identity-epoch`, any post-quantum root certifies an in-memory `EpochXmss`
  tree (`domain = "base:p2p-epoch-cert:v1"`, `chain_id`, `root_scheme`, `height = 10`, `valid_from`,
  `valid_until`, `pub_seed`, `epoch_root`, rotated automatically in the background) whose one-time
  leaves sign handshakes, so inbound connection bursts cannot force slow signatures on the
  handshake path; inbound handshakes to an epoch identity are rate-limited to protect its leaves.
  Direct identities are not rate-limited, so each inbound handshake costs the responder one root
  signature: choose epoch signing for the slow schemes (leanSPHINCS, SLH-DSA without `mach205`).
- **Signed message.** A handshake signs a 32-byte role message (below). A direct signature under
  ML-DSA, Falcon-512 or an SLH-DSA-128 set covers
  `union_unique("base:pq-transport:v2", message) = varint(20) || "base:pq-transport:v2" || message`,
  as a pure, empty-context FIPS 204/205 or FN-DSA signature in Commonware's format, and is verified
  with Commonware's verifiers (`commonware-cryptography-ml-dsa`, `-fn-dsa`, `-slh-dsa`); ML-DSA and
  Falcon-512 sign with Commonware from the same key material as section 7 (the FIPS 204 seed `ξ`,
  and the 32-byte seed FN-DSA key generation draws), so a seed keeps its root key and `PqNodeId`.
  SLH-DSA signs those bytes with `mach205` or `slh-dsa`. A leanSPHINCS direct signature covers the
  raw message, and epoch signatures (`0x10`) are unchanged. These signatures differ from the
  `v5` block signatures and transaction signatures of the same schemes, which keep their formats.

**Encryption model (hybrid `X25519 + ML-KEM-768`, ML-KEM from Commonware's aws-lc-backed
`commonware-cryptography-ml-kem`).** Noise's symmetric `ChaCha20-Poly1305` cipher (256-bit
key, ~128-bit Grover security) remains post-quantum sound, whereas Noise's `X25519` Diffie-Hellman key
exchange does not resist harvest-now-decrypt-later quantum adversaries. Inside the established Noise
stream:

1. Initiator sends `Init { nonce_i(32), mlkem768_ek(1184), pq_node_id_i(32) }`.
2. Responder encapsulates `(mlkem768_ct(1088), shared_secret(32))`, computes the transcript hash
   `th = SHA256("base:pq-transport:v2" || chain_id(8 BE) || len_u16_be(initiator_peer_id_bytes) || initiator_peer_id_bytes || len_u16_be(responder_peer_id_bytes) || responder_peer_id_bytes || nonce_i(32) || nonce_r(32) || mlkem768_ek(1184) || mlkem768_ct(1088) || pq_node_id_i(32) || pq_node_id_r(32))`,
   signs `SHA256(th || "responder")`, and sends `Resp { nonce_r(32), mlkem768_ct(1088), identity_bundle_r }` (`identity_bundle` embeds both key and signature: `scheme_id(1) || root_pk || sig` for a direct signature, at the scheme's exact section 7 lengths, for example `0x01 || falcon_pk(897) || falcon_sig(666)` for Falcon-512 and `0x09 || pk(32) || sig(17088)` for SLH-DSA-SHA2-128f; or `0x10 || EpochSignature` under `"base:p2p-epoch-cert:v1"` for an epoch signature. The tag `0x10` is no direct scheme's id; a decoder rejects any other tag, including the ids of P-521 and FAEST, and any length other than the scheme's exact one. The longest bundle, an epoch signature under an SLH-DSA-128f root, is 19,702 bytes; the longest direct bundle, SLH-DSA-128f, is 17,121 bytes).
3. Initiator decapsulates `shared_secret`, verifies `identity_bundle_r` (matching `pq_node_id_r` and `SHA256(th || "responder")`), signs `SHA256(th || "initiator")`, and sends `Confirm { identity_bundle_i }`.
4. Both sides derive directional `ChaCha20-Poly1305` 32-byte keys and 4-byte IV prefixes via `HKDF-SHA256` from `shared_secret` salted with `th` (`info = "i2r"` / `"r2i"`), wrapping all subsequent `Yamux` traffic in length-prefixed AEAD records (2-byte BE plaintext length `1..=16384`, authenticated header + sequence number, monotonic 64-bit counter nonces refusing wraparound, plus an authenticated zero-length close record on clean shutdown). Confidentiality holds if *either* `X25519` (outer Noise) or `ML-KEM-768` (inner tunnel) remains unbroken.

The `/base/pq-transport/1` protocol (transcript domain `"base:pq-transport:v1"`, direct signatures
over the raw message) is not offered: a peer that supports only it fails to negotiate the PQ transport.
When `--p2p.pq-required` is false, a node negotiates `/base/pq-transport/2` when both peers support it and falls back to plain Noise passthrough *only* when the remote peer did not advertise a `"pq"` locator in its ENR or static/trusted pin (a peer that advertised `"pq"` cannot downgrade to plain Noise); when `--p2p.pq-required` is true, fallback is disabled and unauthenticated peers fail the upgrade.

**Discovery (`discv5` ENR locator).** When a PQ peer identity is configured, `LocalNode` writes a 33-byte
custom ENR entry `"pq" = scheme_id(1) || PqNodeId(32)` (194 bytes total for an IPv4 Base ENR and 209 bytes for IPv6, within the
300-byte ENR v4 cap). When `--p2p.pq-required` is set, discovery filters out ENRs lacking a well-formed
`"pq"` entry, and the `/base/pq-transport/2` upgrade verifies that the peer's authenticated `PqNodeId`
matches any expected `"pq"` hint associated with that `PeerId`. **Residual classical surface:** `discv5`
ENR signatures and UDP session handshakes remain `secp256k1` (`enr` v4); `"pq"` is an untrusted discovery
locator verified over TCP before `Yamux` streams open. Out of scope: the remote block signer and
execution-layer `RLPx` (`devp2p`).

## 8. Stretch: signature aggregation and seed-ownership recovery

Status: 8.1 is design only. 8.2 is implemented behind `PqAccountRecovery`. 8.3 is implemented behind
`PqSecp256k1Tripwire`.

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
- Not covered by 8.2 alone: keys that were not derived through BIP-32, and accounts whose public key was
  never revealed and that never migrate (they stay safe only until they sign). Section 8.3 adds the
  optional chain-wide switch that disables `secp256k1` and `ecrecover` for unmigrated accounts.

### 8.3 Optional `secp256k1` and `ecrecover` tripwire

Once `PqSecp256k1Tripwire` is active (under `Zenith`), the chain supports an irreversible switch
(`secp256k1_disabled`) that disables L2 `secp256k1` transaction authentication and the `ecrecover`
precompile, forcing unmigrated BIP-32 `secp256k1` EOAs through seed-ownership recovery (section 8.2).

**Triggers and block-boundary latching.** For block `N` at timestamp `t`:

```text
secp256k1_disabled(N) =
    PqSecp256k1Tripwire active at t
    && (
        rollup_config.pq_secp256k1_tripwire_time.is_some_and(|ts| t >= ts)
        || parent_state(N - 1).activation_registry.is_activated(ActivationFeature::Secp256k1Tripwire)
    )
```

- `ActivationFeature::Secp256k1Tripwire` has feature id `keccak256("base.pq.secp256k1_tripwire")` in
  `ActivationRegistry` (`0x8453000000000000000000000000000000000001`). It is a **one-way latch**:
  `activate` sets the slot and emits `FeatureActivated` as normal, whereas once `PqSecp256k1Tripwire` (`Zenith`) is active, `deactivate` on `Secp256k1Tripwire` always reverts with `IActivationRegistry::IrreversibleFeature { feature }` (prior to `Zenith`, the feature id behaves like any ordinary slot). Txpool tracks the canonical head's `secp256k1_disabled` state across commits and reorgs alike, evicting pooled `secp256k1` transactions on every `false -> true` canonical transition. From `Zenith` onward, `0x01` is registered as stateful so cross-block precompile caches never serve a pre-tripwire `ecrecover` result after activation.
- Because `secp256k1_disabled(N)` reads **parent-block (pre-block) state** once before transaction `0`,
  an admin transaction in block `N` that activates `Secp256k1Tripwire` takes effect starting at block
  `N + 1` (never for later transactions in block `N`, and not at all if it reverts). That single boolean
  is passed into `BasePrecompiles`, `TxAuthFeatures`, `BaseHandler`, simulation/estimation, and txpool
  head-state validation (`head == N`, which is parent state for `N + 1`). State-read errors propagate as
  database errors rather than defaulting to `false`.

```mermaid
stateDiagram-v2
    [*] --> Inactive: pre-Zenith or tripwire not triggered
    Inactive --> TrippedNextBlock: ActivationRegistry.activate(Secp256k1Tripwire) in block N
    Inactive --> Tripped: block.timestamp >= pq_secp256k1_tripwire_time
    TrippedNextBlock --> Tripped: block N+1 begins (parent latch == true)
    Tripped --> Tripped: deactivate reverts (IrreversibleFeature)
```

**Behavior when `secp256k1_disabled == true`:**

1. **Classical transaction types rejected (`Secp256k1Disabled`).** Legacy (`0x00`), EIP-2930 (`0x01`),
   EIP-1559 (`0x02`), EIP-4844 (`0x03`), and EIP-7702 (`0x04`) transactions are invalid (except unsigned
   read-only simulations where nonce checks are disabled). Any transaction with a non-empty EIP-7702
   `authorization_list` is invalid.
2. **Base transactions (`0x79`).** Bare `secp256k1` sender (`sender == None`), open `secp256k1` payer
   (`is_open_payer()`), and named `0x…0001` (`AUTHENTICATOR_K1`) sender or payer fail in both `check` and
   `authorize` with `TxAuthError::Secp256k1Disabled` before any elliptic-curve recovery runs.
3. **Configurable accounts (`0x8130…aa03`).** Any supplied `secp256k1` owner signature in
   `TxBaseConfigAuth` (sender or payer) is rejected outright with `TxAuthError::Secp256k1Disabled`.
   Accounts whose configuration still lists a dormant `secp256k1` owner remain usable whenever a minimal
   subset of their non-`secp256k1` owners meets `threshold`; accounts whose threshold requires a
   `secp256k1` owner (such as 2-of-2 `secp256k1` + PQ) cannot authorize transactions until rotated
   beforehand.
4. **Seed-ownership recovery (`0x8130…aa04`) remains valid.** An unmigrated `secp256k1` EOA submits a
   Base transaction authenticated by a section 8.2 seed-ownership proof, either self-paid from its
   existing L2 balance (`payer == None`) or paid by a named PQ / configurable payer. Once included, the
   account holds a PQ configuration and transacts normally.
5. **Deposits (`0x7e`).** L1 is out of scope and L2 cannot distinguish aliased L1 contracts/bridges from
   L1 EOAs, so `0x7e` deposit rules are unchanged: system attributes and unrecovered L1 deposits execute,
   while configured/recovered accounts remain mint-only (`handler.rs`). Residual L1 deposit authority for
   unmigrated addresses is an explicit non-goal of this L2-only switch.
6. **`0x01` (`ECRECOVER`) and native B20 `permit`.** Address `0x0000000000000000000000000000000000000001`
   stays installed: it charges `3,000` gas (`OutOfGas` if `gas_limit < 3,000`) and returns empty output
   (`0` bytes) without performing recovery, matching `ECRECOVER`'s standard invalid-signature return so
   callers checking `recovered == address(0)` fail closed. Native B20 `permit` charges its `3,000`-gas
   recovery fee and reverts with its existing invalid-signature error without modifying state.
7. **Transaction pool and RPC.** Pool admission and `eth_estimateGas` / `payer_sendTransaction` enforce
   the same `secp256k1_disabled` predicate against the current head state and evict newly invalid
   `secp256k1` transactions when a new head or reorg flips the latch.

## 9. Security notes

- A 20-byte address gives about 80 bits of quantum preimage resistance (Grover) for the binding
  between a PQ public key and its account. This matches every other address-based commitment in the
  EVM today and is the weakest link of the design; a production design should consider 32-byte account
  identifiers.
- Existing secp256k1 accounts remain forgeable by a quantum attacker once their public key is known
  until either the account recovers (section 8.2) or the chain activates the `secp256k1` tripwire
  (section 8.3), leaving only L1-originated deposits until L1 itself migrates.
- `fn-dsa` signing uses floating-point arithmetic; the crate documents its constant-time posture.
  leanSPHINCS relies only on Keccak.
- SLH-DSA-SHA2-128s is the conservative choice: it is standardized (NIST FIPS 205) and relies only on
  SHA-2. It pays for that with the largest signature (7,856 bytes), slow signing (about 0.6 s per
  signature in a release build) and the highest verification price of the schemes here.
- ML-DSA (FIPS 204) is the standardized lattice choice: small keys and signatures next to SLH-DSA, fast
  verification, and deterministic signing here (`rnd` all zeros). FAEST (an AES-based VOLE-in-the-head
  scheme; Base uses FAEST v3, a NIST additional-signatures round-3 candidate, not standardized) has the
  smallest keys and relies only on AES and SHAKE, but verifies far slower than the lattice schemes
  (section 5).
- P-521 ECDSA is **classical**: a quantum computer breaks it as it breaks secp256k1. It is offered as
  a larger-curve option than secp256k1 against classical attacks only, and gives no post-quantum
  protection. Its signing nonce is derived from the secret key and the message, as for Falcon-512.
- SHRINCS (the draft "Shrunken SPHINCS" Bitcoin proposal) is **not** supported. It is a draft whose
  format still changes, and its compact signing path is stateful: signing twice from the same state can
  reveal the key. No Rust implementation available when this was written reproduced the stateful
  signatures of the specification's own test vectors, so it was left out; `0x04` / `0x…0204` stay
  reserved for it.
