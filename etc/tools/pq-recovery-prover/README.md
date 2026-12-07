# pq-recovery-prover

The prover for seed-ownership recovery (account recovery, [`docs/pq/SPEC.md`](../../../docs/pq/SPEC.md)
section 8.2): `seedproof` proves, in zero knowledge, that the secp256k1 key of an account derives by BIP-32
from a BIP-32 seed or BIP-39 mnemonic the caller knows, and binds the proof to a commitment to the
configurable account that takes over and to the recovery transaction (`new_owner`), the chain id and the
derivation (`hash_id`). The node verifies
the proof with [`base-common-pq-recovery`](../../../crates/common/pq-recovery).

It needs the RISC Zero toolchain, so it is its own Cargo workspace, excluded from the repository's
workspace.

| Directory | Contents |
|---|---|
| `core` | The statement: BIP-32/BIP-39 derivation and the 61-byte public values, shared by guest and host |
| `methods/guest` | The zkVM guest program (secp256k1 through RISC Zero's bigint precompile) |
| `methods` | Builds the guest and embeds its ELF and image ID |
| `host` | The `seedproof` command |

## Build

Requires `rzup` with the RISC Zero Rust toolchain 1.91.1 and C++ toolchain 2024.1.5 (`rzup install`), and the
Rust toolchain in `rust-toolchain.toml`.

```sh
cd etc/tools/pq-recovery-prover
cargo build --release            # builds the guest with the risc0 toolchain, then target/release/seedproof
./target/release/seedproof info  # {"image_id":"0x…","risc0_zkvm":"3.1.0"}
```

The image ID is the program identifier the node pins (`RecoveryVerifier::RISC0_SEED_RECOVERY_IMAGE_ID`).
This build is not reproducible: the ID depends on the machine and toolchain (the pinned one came from macOS
arm64). Before any real use, build the guest reproducibly (`cargo risczero build`, in Docker) and pin that ID;
rebuilding the guest or changing `risc0-zkvm` changes it and invalidates every earlier proof.

## Prove

`seedproof` reads one JSON request on standard input and prints one JSON response on standard output; it is
the `--recovery-prover` command of [`pq-playground`](../pq-playground/README.md). Progress goes to standard
error. The secret stays in the process.

```sh
unset RISC0_DEV_MODE
./target/release/seedproof <<'JSON'
{
  "mnemonic": "test test test test test test test test test test test junk",
  "derivation_path": "m/44'/60'/0'/0/0",
  "public_values": {
    "chain_id": 84538453,
    "account": "0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266",
    "new_owner": "0x445936ccf5f1596b0ad31d00f33f3113034b0bc3204bf0a2f75fed89c37b8ad6"
  }
}
JSON
```

| Request field | Meaning |
|---|---|
| `mnemonic` or `seed` | An ASCII BIP-39 mnemonic (optional `passphrase`), or a hex BIP-32 seed of 16 to 64 bytes |
| `hash_id` | `1` (default): prove knowledge of the seed (for a mnemonic, the BIP-39 seed it derives). `2`: prove knowledge of the mnemonic itself |
| `derivation_path` | BIP-32 path, at most 10 indices; `'` or `h` marks a hardened index |
| `public_values` | `chain_id`, the `account` being recovered, and `new_owner`, 32 bytes: `keccak256("base:account-recovery:v1" \|\| config_hash(new_config) \|\| sender_signature_hash)`, which binds the proof to the new configuration and to the exact transaction body (nonce, fees, gas limit, calls, payer). The playground's `recovery_tx` operation computes it; a different transaction needs a new proof |

The response is `{"proof": "0x01…", "image_id": "0x…", "public_values": "0x…"}`; `proof` is `system || proof
bytes` (`system = 1`, a borsh-encoded RISC Zero succinct receipt), the `proof` field of the recovery auth
blob. A witness that does not derive `account` is rejected before proving, and the command exits non-zero.

Cost on an Apple M4 Max (CPU prover, loaded machine): `hash_id = 1` takes 937,874 cycles, about 2 to 3
minutes and 4 to 5 GiB; the proof is 223,047 bytes. `hash_id = 2` takes about 64 million cycles (PBKDF2
with 2,048 rounds of SHA-512 in software), an estimated 2.5 to 3 hours.

The test fixture of `base-common-pq-recovery` was produced by this command (see that crate's README).
