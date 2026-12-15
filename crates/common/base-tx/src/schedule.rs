//! Gas schedule for Base transaction intrinsic-gas accounting.

use base_common_consensus::TxBaseConstants;
use base_common_pq::{PqKeyRegistry, PqScheme};

/// Per-component gas costs for Base transaction intrinsic gas.
///
/// This schedule is a **recommendation at the current point in time**, not a
/// fixed protocol constant. EIP-8430 lets each chain decide how it prices
/// intrinsic gas and authenticator execution, so a chain MAY adopt a different
/// schedule; these are the values Base uses today.
///
/// The storage primitives are the EIP-2929 access costs and the data-byte costs
/// are EIP-2028; together they reproduce the Base transaction `nonce_key_cost` table
/// (cold SLOAD + SSTORE set = 22,100; cold SLOAD + warm SSTORE reset = 5,000).
/// The k1 authenticator execution cost is the `ECRECOVER` precompile cost.
/// The revm-backed `gas_primitives_match_evm_reference` test in
/// `base-execution-base-tx` is a drift tripwire that pins the EVM
/// primitives to revm's canonical constants, so an upstream repricing is
/// surfaced and re-decided deliberately rather than tracked silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct TxBaseGasSchedule;

impl TxBaseGasSchedule {
    // ── EIP-2929 storage access ──────────────────────────────────────────────
    /// Cold `SLOAD` (first access to a slot in the transaction).
    pub const COLD_SLOAD: u64 = 2_100;
    /// Warm `SLOAD` (repeat access to an already-touched slot).
    pub const WARM_SLOAD: u64 = 100;
    /// `SSTORE` of a zero slot to a non-zero value.
    pub const SSTORE_SET: u64 = 20_000;
    /// `SSTORE` of an already non-zero slot to another non-zero value.
    pub const SSTORE_RESET: u64 = 2_900;
    /// Cold account access, charged intrinsically for the first call's target
    /// as EIP-2780 charges `tx.to`. Tracks the EVM's cold account access cost.
    pub const COLD_ACCOUNT_ACCESS: u64 = 2_600;

    // ── EIP-2028 data availability ───────────────────────────────────────────
    /// Cost of a zero byte of serialized transaction data.
    pub const TX_DATA_ZERO_BYTE: u64 = 4;
    /// Cost of a non-zero byte of serialized transaction data.
    pub const TX_DATA_NONZERO_BYTE: u64 = 16;

    // ── EIP-7623 calldata floor ──────────────────────────────────────────────
    /// `TOTAL_COST_FLOOR_PER_TOKEN`: the per-token gas an EIP-7623 transaction
    /// pays for data availability under the floor branch. A Base transaction has
    /// no single `data` field, so the floor is evaluated over the metered payload
    /// (one token per zero byte, four per non-zero byte). A data-heavy
    /// transaction whose execution is cheap pays `payload_tokens * this` instead
    /// of the standard `payload_tokens * TX_DATA_ZERO_BYTE`, so it cannot post data
    /// availability more cheaply than a standard EIP-7623 transaction on the same
    /// chain. Pinned to revm's `TOTAL_COST_FLOOR_PER_TOKEN` by the
    /// `gas_primitives_match_evm_reference` drift tripwire.
    pub const TX_TOTAL_COST_FLOOR_PER_TOKEN: u64 = 10;

    // ── Base transaction table values ────────────────────────────────────────
    /// Base intrinsic cost for any AA transaction (`AA_BASE_COST`), equal to
    /// EIP-2780's `TX_BASE_COST`: one account access, one nonce write and one
    /// balance write, whichever accounts they land in. A sponsored transaction
    /// also touches the sender's account and pays for that second access in
    /// `sender_access_cost`.
    pub const AA_BASE_COST: u64 = 12_000;
    /// `nonce_key_cost` for nonce-free (`NONCE_KEY_MAX`) transactions: 13,000 gas
    /// for the enshrined ring-buffer replay state, composed of 2 cold SLOADs, 1
    /// warm SLOAD, and 3 warm SSTORE resets. The ring pointer's SLOAD/SSTORE are
    /// amortized across the block, so Base transactions price this as a fixed composite
    /// rather than metering the individual accesses (the raw per-op cost, e.g. an
    /// `SSTORE_SET` per insert, is far higher but amortized by the ring reclaiming
    /// a slot on each write).
    pub const NONCE_FREE_COST: u64 =
        2 * Self::COLD_SLOAD + Self::WARM_SLOAD + 3 * Self::SSTORE_RESET;
    /// `nonce_key_cost` for the protocol nonce (`nonce_key == 0`). It is the
    /// account nonce, bumped without touching the nonce manager, so the bump is
    /// covered by `AA_BASE_COST` as it is by a legacy transaction's base cost.
    pub const PROTOCOL_NONCE_COST: u64 = 0;
    /// `nonce_key_cost` for the first use of a sequence nonce key (cold SLOAD +
    /// SSTORE set).
    pub const NONCE_KEY_FIRST_USE_COST: u64 = Self::COLD_SLOAD + Self::SSTORE_SET;
    /// `nonce_key_cost` for a previously-used sequence nonce key (cold SLOAD +
    /// SSTORE reset).
    pub const NONCE_KEY_EXISTING_COST: u64 = Self::COLD_SLOAD + Self::SSTORE_RESET;
    /// Code-deposit cost per byte of account code, charged on the delegation
    /// indicator.
    pub const CODE_DEPOSIT_PER_BYTE: u64 = 200;
    /// Compile-time guard that `DELEGATION_INDICATOR_SIZE` fits in `u64`, so the
    /// `as u64` cast in [`Self::DELEGATION_DEPOSIT_COST`] can never truncate
    /// (it is `23` today). Keeps the cast consistent with the
    /// `u64::try_from(..).unwrap_or(u64::MAX)` discipline used for runtime casts.
    const _DELEGATION_INDICATOR_FITS_U64: () =
        assert!(TxBaseConstants::DELEGATION_INDICATOR_SIZE <= u64::MAX as usize);
    /// Delegation-indicator deposit: `200 × 23` for the `0xef0100 || address`
    /// indicator, charged per delegation entry.
    pub const DELEGATION_DEPOSIT_COST: u64 =
        Self::CODE_DEPOSIT_PER_BYTE * TxBaseConstants::DELEGATION_INDICATOR_SIZE as u64;
    /// `TX_VALUE_COST`: per call with `value > 0` and `to != sender`, covering
    /// the recipient balance write and the transfer log. Charged statically
    /// because `to` and `value` are signed fields.
    pub const TX_VALUE_COST: u64 = 6_000;
    /// Account-creation charge for a value-bearing call to an account that does
    /// not exist, charged at dispatch because existence is only known then.
    pub const NEW_ACCOUNT_COST: u64 = 25_000;
    // ── Authentication (chain policy) ─────────────────────────────────────────
    /// secp256k1 (`K1_AUTHENTICATOR` sentinel / EOA path) execution gas — the
    /// `ECRECOVER` precompile cost.
    pub const AUTH_EXEC_K1: u64 = 3_000;
    /// `sender_auth_cost`, and `payer_auth_cost` for a sponsored transaction:
    /// one secp256k1 recovery plus one cold SLOAD.
    pub const K1_AUTH_COST: u64 = Self::AUTH_EXEC_K1 + Self::COLD_SLOAD;
    /// FN-DSA-512 (Falcon-512) verification gas, matching the verify precompile.
    pub const AUTH_EXEC_FALCON512: u64 = PqScheme::FALCON512_VERIFY_GAS;
    /// leanSPHINCS verification gas, matching the verify precompile.
    pub const AUTH_EXEC_LEAN_SPHINCS: u64 = PqScheme::LEANSPHINCS_VERIFY_GAS;
    /// SLH-DSA-SHA2-128s verification gas: the price of its verify precompile, which carries the
    /// measurement.
    pub const AUTH_EXEC_SLH_DSA_SHA2_128S: u64 = PqScheme::SLH_DSA_SHA2_128S_VERIFY_GAS;
    /// P-521 ECDSA verification gas: the price of its verify precompile, which carries the
    /// measurement.
    pub const AUTH_EXEC_P521: u64 = PqScheme::P521_VERIFY_GAS;
    /// ML-DSA-44 verification gas, matching the verify precompile.
    pub const AUTH_EXEC_ML_DSA_44: u64 = PqScheme::ML_DSA_44_VERIFY_GAS;
    /// ML-DSA-65 verification gas, matching the verify precompile.
    pub const AUTH_EXEC_ML_DSA_65: u64 = PqScheme::ML_DSA_65_VERIFY_GAS;
    /// ML-DSA-87 verification gas, matching the verify precompile.
    pub const AUTH_EXEC_ML_DSA_87: u64 = PqScheme::ML_DSA_87_VERIFY_GAS;
    /// SLH-DSA-SHA2-128f verification gas, matching the verify precompile.
    pub const AUTH_EXEC_SLH_DSA_SHA2_128F: u64 = PqScheme::SLH_DSA_SHA2_128F_VERIFY_GAS;
    /// SLH-DSA-SHAKE-128s verification gas, matching the verify precompile.
    pub const AUTH_EXEC_SLH_DSA_SHAKE_128S: u64 = PqScheme::SLH_DSA_SHAKE_128S_VERIFY_GAS;
    /// SLH-DSA-SHAKE-128f verification gas, matching the verify precompile.
    pub const AUTH_EXEC_SLH_DSA_SHAKE_128F: u64 = PqScheme::SLH_DSA_SHAKE_128F_VERIFY_GAS;
    /// FAEST-128s verification gas, matching the verify precompile.
    pub const AUTH_EXEC_FAEST_128S: u64 = PqScheme::FAEST_128S_VERIFY_GAS;
    /// FAEST-128f verification gas, matching the verify precompile.
    pub const AUTH_EXEC_FAEST_128F: u64 = PqScheme::FAEST_128F_VERIFY_GAS;
    /// Gas per byte of a post-quantum auth blob, authenticator included: the
    /// EIP-2028 non-zero calldata byte, as the key and signature bytes are high
    /// entropy. A secp256k1 blob is not metered per byte.
    pub const AUTH_BYTE_COST: u64 = 16;
    /// Loading the registered public key of a key-omitted auth blob: one cold
    /// account access and the copy of its 899-byte registry entry.
    pub const KEY_LOAD_COST: u64 = PqKeyRegistry::KEY_LOAD_COST;
    /// One cold read of a configurable account's stored configuration hash,
    /// charged once per configurable-account auth blob.
    pub const CONFIG_SLOAD_COST: u64 = Self::COLD_SLOAD;
    /// Creation of a configurable account's stored configuration hash (an
    /// `SSTORE` of a zero slot), charged for every auth blob that may store
    /// it: a version-0 configuration and a recovery.
    pub const CONFIG_STORE_COST: u64 = Self::SSTORE_SET;
    /// Verification gas of a seed-ownership recovery proof. Provisional: about
    /// 13 ms of RISC Zero succinct verification priced like `ECRECOVER`
    /// (3,000 gas for about 22 µs).
    pub const RECOVERY_VERIFY_GAS: u64 = 1_800_000;

    /// Verification gas of `scheme`, `AUTH_EXEC[scheme]`.
    pub const fn auth_exec(scheme: PqScheme) -> u64 {
        match scheme {
            PqScheme::Falcon512 => Self::AUTH_EXEC_FALCON512,
            PqScheme::LeanSphincs => Self::AUTH_EXEC_LEAN_SPHINCS,
            PqScheme::SlhDsaSha2128s => Self::AUTH_EXEC_SLH_DSA_SHA2_128S,
            PqScheme::P521 => Self::AUTH_EXEC_P521,
            PqScheme::MlDsa44 => Self::AUTH_EXEC_ML_DSA_44,
            PqScheme::MlDsa65 => Self::AUTH_EXEC_ML_DSA_65,
            PqScheme::MlDsa87 => Self::AUTH_EXEC_ML_DSA_87,
            PqScheme::SlhDsaSha2128f => Self::AUTH_EXEC_SLH_DSA_SHA2_128F,
            PqScheme::SlhDsaShake128s => Self::AUTH_EXEC_SLH_DSA_SHAKE_128S,
            PqScheme::SlhDsaShake128f => Self::AUTH_EXEC_SLH_DSA_SHAKE_128F,
            PqScheme::Faest128s => Self::AUTH_EXEC_FAEST_128S,
            PqScheme::Faest128f => Self::AUTH_EXEC_FAEST_128F,
        }
    }
}
