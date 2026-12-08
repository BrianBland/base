//! Precompile entry point for the public key registry.

use alloc::string::ToString;

use alloy_evm::{
    EvmInternals, EvmInternalsError,
    precompiles::{DynPrecompile, PrecompileInput, PrecompilesMap},
};
use alloy_primitives::{Address, Bytes, Log};
use alloy_sol_types::{SolCall, SolError, SolEvent, SolInterface};
use base_common_base_tx::TxBaseGasSchedule;
use base_common_pq::{PqKeyRegistry, PqScheme};
use base_precompile_storage::validate_loaded_code_presence;
use revm::{
    bytecode::Bytecode,
    precompile::{
        PrecompileError, PrecompileHalt, PrecompileId, PrecompileOutput, PrecompileResult,
    },
};

use crate::IPqKeyRegistry::{self, IPqKeyRegistryCalls as C};

/// The public key registry precompile at [`PqKeyRegistry::ADDRESS`]
/// (`docs/pq/SPEC.md`, section 3, "Registered public keys").
///
/// An entry is the code of [`PqKeyRegistry::entry_address`], written once with
/// that address's nonce set to 1 and never changed. The precompile drives the
/// journal directly with flat prices, rather than through the metered storage
/// provider, whose code writes charge contract creation on top.
///
/// Only installed once `PqTransactionAuth` is active (see
/// `BasePrecompiles::install_with_observer`); before that its address is an
/// empty account.
#[derive(Debug, Default, Clone, Copy)]
pub struct PqKeyRegistryPrecompile;

impl PqKeyRegistryPrecompile {
    /// Gas of every call that reads no more than one entry: one cold account
    /// access. A reverted call costs this too.
    pub const ACCESS_COST: u64 = TxBaseGasSchedule::COLD_ACCOUNT_ACCESS;

    /// Gas of a `register` that stores a new entry: a new account plus the
    /// code-deposit price of its bytes, 204,800.
    pub const REGISTER_COST: u64 = PqKeyRegistry::KEY_REGISTER_BASE
        + PqKeyRegistry::KEY_REGISTER_BYTE * PqKeyRegistry::ENTRY_LEN as u64;

    /// Gas per 32-byte word of `registeredKey` output.
    pub const RETURN_WORD_COST: u64 = 3;

    /// Longest calldata of a valid call: `register` with an 897-byte key (selector, two head
    /// words, the length word and the key padded to 928 bytes). Longer calldata reverts before
    /// it is decoded, so a flat-priced rejection never copies a large argument.
    pub const MAX_CALLDATA_LEN: usize = 4 + 3 * 32 + 928;

    /// Installs the precompile.
    pub fn install(precompiles: &mut PrecompilesMap) {
        let precompile =
            DynPrecompile::new_stateful(PrecompileId::custom("PQKEYREGISTRY"), Self::run);
        precompiles.extend_precompiles(core::iter::once((PqKeyRegistry::ADDRESS, precompile)));
    }

    /// Runs one call. Both functions are nonpayable; `register` fails in a
    /// static call.
    pub fn run(mut input: PrecompileInput<'_>) -> PrecompileResult {
        if input.gas < Self::ACCESS_COST {
            return Ok(PrecompileOutput::halt(PrecompileHalt::OutOfGas, input.reservoir));
        }
        if !input.value.is_zero() {
            return Ok(Self::revert(&input, IPqKeyRegistry::NonPayable {}.abi_encode()));
        }
        if input.data.len() > Self::MAX_CALLDATA_LEN {
            return Ok(Self::revert(&input, Bytes::new()));
        }
        let Ok(call) = C::abi_decode_validate(input.data) else {
            return Ok(Self::revert(&input, Bytes::new()));
        };
        match call {
            C::register(call) => Self::register(&mut input, call.authenticator, &call.publicKey),
            C::registeredKey(call) => Self::registered_key(&mut input, call.account),
        }
    }

    fn register(
        input: &mut PrecompileInput<'_>,
        authenticator: Address,
        public_key: &[u8],
    ) -> PrecompileResult {
        if input.is_static {
            return Ok(Self::revert(input, IPqKeyRegistry::StaticCall {}.abi_encode()));
        }
        let scheme = PqKeyRegistry::SCHEME;
        if PqScheme::from_authenticator(authenticator) != Some(scheme) {
            return Ok(Self::revert(input, IPqKeyRegistry::UnsupportedScheme {}.abi_encode()));
        }
        if public_key.len() != scheme.public_key_len() {
            return Ok(Self::revert(input, IPqKeyRegistry::InvalidPublicKey {}.abi_encode()));
        }
        let account = scheme.address(public_key);
        let entry = PqKeyRegistry::entry_address(account);
        let output = Bytes::from(IPqKeyRegistry::registerCall::abi_encode_returns(&account));
        let entry_code = PqKeyRegistry::entry_code(scheme, public_key);
        let existing = Self::code_at(&mut input.internals, entry)?;
        if existing == entry_code {
            return Ok(PrecompileOutput::new(Self::ACCESS_COST, output, input.reservoir));
        }
        if !existing.is_empty() {
            // Other code at the entry address (a genesis allocation; a hash collision otherwise):
            // nothing is stored, so the call must not report success.
            return Ok(Self::revert(input, Bytes::new()));
        }
        if input.gas < Self::REGISTER_COST {
            return Ok(PrecompileOutput::halt(PrecompileHalt::OutOfGas, input.reservoir));
        }
        let internals = &mut input.internals;
        let code = Bytecode::new_raw(entry_code.into());
        internals.set_code(entry, code).map_err(Self::fatal)?;
        if internals.load_account(entry).map_err(Self::fatal)?.data.info.nonce == 0 {
            internals.bump_nonce(entry).map_err(Self::fatal)?;
        }
        internals.log(Log {
            address: PqKeyRegistry::ADDRESS,
            data: IPqKeyRegistry::KeyRegistered { account, authenticator }.encode_log_data(),
        });
        Ok(PrecompileOutput::new(Self::REGISTER_COST, output, input.reservoir))
    }

    fn registered_key(input: &mut PrecompileInput<'_>, account: Address) -> PrecompileResult {
        let code = Self::code_at(&mut input.internals, PqKeyRegistry::entry_address(account))?;
        let (authenticator, public_key) = PqKeyRegistry::decode_entry(&code)
            .map_or((Address::ZERO, Bytes::new()), |(scheme, key)| {
                (scheme.authenticator(), Bytes::copy_from_slice(key))
            });
        let output = Bytes::from(IPqKeyRegistry::registeredKeyCall::abi_encode_returns(
            &IPqKeyRegistry::registeredKeyReturn { authenticator, publicKey: public_key },
        ));
        let words = u64::try_from(output.len().div_ceil(32)).unwrap_or(u64::MAX);
        let gas = Self::ACCESS_COST.saturating_add(Self::RETURN_WORD_COST.saturating_mul(words));
        if input.gas < gas {
            return Ok(PrecompileOutput::halt(PrecompileHalt::OutOfGas, input.reservoir));
        }
        Ok(PrecompileOutput::new(gas, output, input.reservoir))
    }

    /// The code at `address`, empty when it has none. Code the database could not supply for an
    /// account whose hash says it has some is a database failure, not an absent entry.
    fn code_at(
        internals: &mut EvmInternals<'_>,
        address: Address,
    ) -> Result<Bytes, PrecompileError> {
        let account = internals.load_account_code(address).map_err(Self::fatal)?;
        let code = account.data.code().cloned().unwrap_or_default();
        validate_loaded_code_presence(*account.data.code_hash(), &code)
            .map_err(|error| PrecompileError::Fatal(error.to_string()))?;
        Ok(code.original_bytes())
    }

    fn revert(input: &PrecompileInput<'_>, error: impl Into<Bytes>) -> PrecompileOutput {
        PrecompileOutput::revert(Self::ACCESS_COST, error.into(), input.reservoir)
    }

    fn fatal(error: EvmInternalsError) -> PrecompileError {
        PrecompileError::Fatal(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use alloy_evm::eth::EthEvmContext;
    use alloy_primitives::{B256, U256};
    use base_common_pq::PqSigner;
    use revm::{database::EmptyDB, primitives::hardfork::SpecId};

    use super::*;

    const GAS: u64 = 1_000_000;

    struct Call {
        data: Vec<u8>,
        gas: u64,
        value: U256,
        is_static: bool,
    }

    impl Call {
        fn new(data: &[u8]) -> Self {
            Self { data: data.to_vec(), gas: GAS, value: U256::ZERO, is_static: false }
        }

        fn run(self, ctx: &mut EthEvmContext<EmptyDB>) -> PrecompileOutput {
            let input = PrecompileInput {
                data: &self.data,
                gas: self.gas,
                reservoir: 0,
                caller: Address::repeat_byte(0x11),
                value: self.value,
                target_address: PqKeyRegistry::ADDRESS,
                is_static: self.is_static,
                bytecode_address: PqKeyRegistry::ADDRESS,
                internals: EvmInternals::from_context(ctx),
            };
            PqKeyRegistryPrecompile::run(input).expect("not fatal")
        }
    }

    fn context() -> EthEvmContext<EmptyDB> {
        EthEvmContext::new(EmptyDB::default(), SpecId::OSAKA)
    }

    fn falcon() -> PqSigner {
        PqSigner::from_seed(PqScheme::Falcon512, [0x21; 32])
    }

    fn register(authenticator: Address, public_key: &[u8]) -> Vec<u8> {
        IPqKeyRegistry::registerCall {
            authenticator,
            publicKey: Bytes::copy_from_slice(public_key),
        }
        .abi_encode()
    }

    fn registered_key(account: Address) -> Vec<u8> {
        IPqKeyRegistry::registeredKeyCall { account }.abi_encode()
    }

    /// `(code, nonce)` of `address`.
    fn account(ctx: &mut EthEvmContext<EmptyDB>, address: Address) -> (Bytes, u64) {
        let mut internals = EvmInternals::from_context(ctx);
        let code = PqKeyRegistryPrecompile::code_at(&mut internals, address).unwrap();
        (code, internals.load_account(address).unwrap().data.info.nonce)
    }

    fn assert_reverted(output: &PrecompileOutput, error: &[u8]) {
        assert!(output.is_revert(), "{output:?}");
        assert_eq!(output.gas_used, 2_600);
        assert_eq!(output.bytes.as_ref(), error);
    }

    /// The spec's `register`: a new entry costs 204,800 gas, is stored as the
    /// code `0xFE || 0x01 || key` of the entry address with nonce 1, emits
    /// `KeyRegistered` and returns the account. Registering it again costs
    /// 2,600 and changes nothing.
    #[test]
    fn register_stores_the_entry_once() {
        let signer = falcon();
        let mut ctx = context();
        let calldata = register(PqScheme::Falcon512.authenticator(), signer.public_key());

        let output = Call::new(&calldata).run(&mut ctx);
        assert!(output.is_success(), "{output:?}");
        assert_eq!(output.gas_used, 204_800);
        assert_eq!(
            IPqKeyRegistry::registerCall::abi_decode_returns(&output.bytes).unwrap(),
            signer.address()
        );
        let entry = PqKeyRegistry::entry_address(signer.address());
        let (code, nonce) = account(&mut ctx, entry);
        assert_eq!(code.len(), 899);
        assert_eq!(&code[..2], &[0xFE, 0x01]);
        assert_eq!(&code[2..], signer.public_key());
        assert_eq!(nonce, 1);
        let logs = &ctx.journaled_state.logs;
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].address, PqKeyRegistry::ADDRESS);
        assert_eq!(
            logs[0].topics(),
            [
                IPqKeyRegistry::KeyRegistered::SIGNATURE_HASH,
                signer.address().into_word(),
                PqScheme::Falcon512.authenticator().into_word(),
            ]
        );

        let again = Call::new(&calldata).run(&mut ctx);
        assert!(again.is_success());
        assert_eq!(again.gas_used, 2_600);
        assert_eq!(again.bytes, output.bytes);
        assert_eq!(account(&mut ctx, entry), (code, 1));
        assert_eq!(ctx.journaled_state.logs.len(), 1, "no second event");
    }

    /// Only a Falcon-512 key of exactly 897 bytes registers, outside a static
    /// call and with no value; every refusal reverts for 2,600 gas and stores
    /// nothing.
    #[test]
    fn register_refuses_other_schemes_lengths_static_calls_and_value() {
        let signer = falcon();
        let falcon = PqScheme::Falcon512.authenticator();
        let key = signer.public_key();
        let valid = register(falcon, key);
        let unsupported = IPqKeyRegistry::UnsupportedScheme {}.abi_encode();
        let invalid_key = IPqKeyRegistry::InvalidPublicKey {}.abi_encode();
        let cases = [
            (
                Call::new(&register(PqScheme::LeanSphincs.authenticator(), &key[..32])),
                unsupported.clone(),
            ),
            (Call::new(&register(Address::with_last_byte(1), key)), unsupported),
            (Call::new(&register(falcon, &key[..896])), invalid_key.clone()),
            (Call::new(&register(falcon, &[key, &[0]].concat())), invalid_key),
            (
                Call { is_static: true, ..Call::new(&valid) },
                IPqKeyRegistry::StaticCall {}.abi_encode(),
            ),
            (
                Call { value: U256::from(1), ..Call::new(&valid) },
                IPqKeyRegistry::NonPayable {}.abi_encode(),
            ),
        ];
        for (call, error) in cases {
            let mut ctx = context();
            assert_reverted(&call.run(&mut ctx), &error);
            let entry = PqKeyRegistry::entry_address(signer.address());
            assert!(account(&mut ctx, entry).0.is_empty());
            assert!(ctx.journaled_state.logs.is_empty());
        }
    }

    /// A new entry needs its full price: with less gas the call runs out of
    /// gas and stores nothing.
    #[test]
    fn register_below_its_price_runs_out_of_gas() {
        let signer = falcon();
        let mut ctx = context();
        let calldata = register(PqScheme::Falcon512.authenticator(), signer.public_key());
        let output = Call { gas: 204_799, ..Call::new(&calldata) }.run(&mut ctx);
        assert_eq!(output.status.halt_reason(), Some(&PrecompileHalt::OutOfGas));
        assert!(account(&mut ctx, PqKeyRegistry::entry_address(signer.address())).0.is_empty());
    }

    /// `registeredKey` returns the authenticator and key of a registered
    /// account and the zero address and empty bytes otherwise, for 2,600 gas
    /// plus 3 per 32-byte word returned, in a static call too.
    #[test]
    fn registered_key_reads_the_entry() {
        let signer = falcon();
        let mut ctx = context();
        let lookup = registered_key(signer.address());

        let missing = Call { is_static: true, ..Call::new(&lookup) }.run(&mut ctx);
        assert!(missing.is_success());
        let decoded =
            IPqKeyRegistry::registeredKeyCall::abi_decode_returns(&missing.bytes).unwrap();
        assert_eq!((decoded.authenticator, decoded.publicKey), (Address::ZERO, Bytes::new()));
        assert_eq!(missing.bytes.len(), 96);
        assert_eq!(missing.gas_used, 2_600 + 3 * 3);

        Call::new(&register(PqScheme::Falcon512.authenticator(), signer.public_key()))
            .run(&mut ctx);
        let found = Call { is_static: true, ..Call::new(&lookup) }.run(&mut ctx);
        assert!(found.is_success());
        let decoded = IPqKeyRegistry::registeredKeyCall::abi_decode_returns(&found.bytes).unwrap();
        assert_eq!(decoded.authenticator, PqScheme::Falcon512.authenticator());
        assert_eq!(decoded.publicKey.as_ref(), signer.public_key());
        assert_eq!(found.bytes.len(), 1_024);
        assert_eq!(found.gas_used, 2_600 + 3 * 32);

        let other = registered_key(Address::from_word(B256::repeat_byte(0x33)));
        assert_eq!(Call::new(&other).run(&mut ctx).gas_used, 2_609);
        let paid = Call { value: U256::from(1), ..Call::new(&lookup) }.run(&mut ctx);
        assert_reverted(&paid, &IPqKeyRegistry::NonPayable {}.abi_encode());
    }

    /// Calldata longer than a valid `register` reverts for the flat price without being decoded,
    /// and code other than the entry at the entry address is a revert, not a silent success.
    #[test]
    fn oversized_calldata_and_a_conflicting_entry_revert() {
        let signer = falcon();
        let mut ctx = context();
        let valid = register(PqScheme::Falcon512.authenticator(), signer.public_key());
        assert_eq!(valid.len(), PqKeyRegistryPrecompile::MAX_CALLDATA_LEN);
        let oversized = register(PqScheme::Falcon512.authenticator(), &[0x5a; 100_000]);
        let output = Call::new(&oversized).run(&mut ctx);
        assert_reverted(&output, &[]);
        assert_eq!(output.gas_used, 2_600);

        let entry = PqKeyRegistry::entry_address(signer.address());
        EvmInternals::from_context(&mut ctx)
            .set_code(entry, Bytecode::new_raw(Bytes::from_static(&[0x60, 0x00])))
            .unwrap();
        assert_reverted(&Call::new(&valid).run(&mut ctx), &[]);
        assert_eq!(account(&mut ctx, entry).0.as_ref(), &[0x60, 0x00]);
        assert!(ctx.journaled_state.logs.is_empty());
    }

    #[test]
    fn unknown_calldata_reverts() {
        let mut ctx = context();
        assert_reverted(&Call::new(&[1, 2, 3, 4]).run(&mut ctx), &[]);
        let output = Call { gas: 2_599, ..Call::new(&[]) }.run(&mut ctx);
        assert_eq!(output.status.halt_reason(), Some(&PrecompileHalt::OutOfGas));
    }
}
