use alloy_primitives::{Address, Bytes, U256};
use alloy_sol_types::SolCall;
use base_common_pq::{PqKeyRegistry, PqSigner};
use base_common_precompiles::{IPqKeyRegistry, PqKeyRegistryPrecompile};

use crate::{PlaygroundCall, PlaygroundError, PlaygroundKey};

/// Calls to the Falcon-512 public key registry precompile (spec section 3, "Registered public
/// keys"). A registered account can sign Base transactions with
/// [`BaseTxSigner::RegisteredKey`](crate::BaseTxSigner::RegisteredKey), which omits its 897-byte key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaygroundKeyRegistry;

impl PlaygroundKeyRegistry {
    /// Execution gas a `register` call needs beyond intrinsic gas: the node's price of storing a new
    /// entry. Registering a key that is already registered costs less and succeeds.
    pub const REGISTER_EXECUTION_GAS: u64 = PqKeyRegistryPrecompile::REGISTER_COST;

    /// `register(authenticator, publicKey)` for `key`, to send from any funded account.
    ///
    /// # Errors
    /// [`PlaygroundError::WrongScheme`] for a key of a scheme other than Falcon-512, the only one the
    /// registry holds.
    pub fn register_call(key: &PlaygroundKey) -> Result<PlaygroundCall, PlaygroundError> {
        let signer = Self::signer(key)?;
        let data = IPqKeyRegistry::registerCall {
            authenticator: signer.scheme().authenticator(),
            publicKey: Bytes::copy_from_slice(signer.public_key()),
        }
        .abi_encode();
        Ok(PlaygroundCall { to: PqKeyRegistry::ADDRESS, value: U256::ZERO, data: data.into() })
    }

    /// The Falcon-512 signer of `key`, the only scheme the registry holds.
    ///
    /// # Errors
    /// [`PlaygroundError::WrongScheme`] for a key of any other scheme.
    pub fn signer(key: &PlaygroundKey) -> Result<&PqSigner, PlaygroundError> {
        key.pq()
            .ok()
            .filter(|signer| signer.scheme() == PqKeyRegistry::SCHEME)
            .ok_or_else(|| PlaygroundError::WrongScheme(key.scheme()))
    }

    /// `registeredKey(account)`, for `eth_call`.
    pub fn lookup_call(account: Address) -> PlaygroundCall {
        let data = IPqKeyRegistry::registeredKeyCall { account }.abi_encode();
        PlaygroundCall { to: PqKeyRegistry::ADDRESS, value: U256::ZERO, data: data.into() }
    }

    /// The public key a [`Self::lookup_call`] output holds, `None` for an account with no entry or
    /// output that is not a `registeredKey` return value.
    pub fn decode_lookup(output: &[u8]) -> Option<Bytes> {
        let entry = IPqKeyRegistry::registeredKeyCall::abi_decode_returns(output).ok()?;
        (entry.authenticator != Address::ZERO).then_some(entry.publicKey)
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::{TxKind, address};
    use base_common_evm::{BaseSpecId, BaseTransaction, Builder, DefaultBase, L1BlockInfo};
    use base_common_genesis::RollupConfig;
    use base_common_pq::PqScheme;
    use revm::{
        ExecuteCommitEvm,
        context::{CfgEnv, Context, TxEnv},
        database::InMemoryDB,
    };

    use super::*;
    use crate::PlaygroundScheme;

    const CALLER: Address = address!("0x1111111111111111111111111111111111111111");

    fn tx(nonce: u64, call: &PlaygroundCall) -> BaseTransaction<TxEnv> {
        let base = TxEnv::builder()
            .caller(CALLER)
            .chain_id(Some(1))
            .nonce(nonce)
            .kind(TxKind::Call(call.to))
            .data(call.data.clone())
            .gas_limit(1_000_000);
        let mut tx = BaseTransaction::builder().base(base).build_fill();
        tx.enveloped_tx = Some(Bytes::from_static(&[0x02]));
        tx
    }

    /// The node's registry precompile, at Zenith on the Base revm engine, stores the key the
    /// registration call carries, returns it from the lookup, and accepts the same registration
    /// again without changing it.
    #[test]
    fn registry_precompile_accepts_the_registration_call() {
        let mut config = RollupConfig::default();
        config.upgrades.base.everest = Some(0);
        config.upgrades.base.zenith = Some(0);
        let mut evm = Context::base()
            .with_db(InMemoryDB::default())
            .with_chain(L1BlockInfo {
                l2_block: Some(U256::ZERO),
                operator_fee_scalar: Some(U256::ZERO),
                operator_fee_constant: Some(U256::ZERO),
                ..Default::default()
            })
            .with_cfg(CfgEnv::new_with_spec(BaseSpecId::from_timestamp(config, 0)).with_chain_id(1))
            .build_base();
        let falcon =
            PlaygroundKey::from_seed(PlaygroundScheme::Pq(PqScheme::Falcon512), [5; 32]).unwrap();
        let register = PlaygroundKeyRegistry::register_call(&falcon).unwrap();
        let lookup = PlaygroundKeyRegistry::lookup_call(falcon.address());

        let before = evm.transact_commit(tx(0, &lookup)).unwrap();
        assert_eq!(PlaygroundKeyRegistry::decode_lookup(before.output().unwrap()), None);
        for nonce in [1, 3] {
            let registered = evm.transact_commit(tx(nonce, &register)).unwrap();
            assert!(registered.is_success(), "{registered:?}");
            let found = evm.transact_commit(tx(nonce + 1, &lookup)).unwrap();
            assert_eq!(
                PlaygroundKeyRegistry::decode_lookup(found.output().unwrap()),
                Some(falcon.public_key())
            );
        }
    }

    #[test]
    fn only_falcon_keys_register() {
        for scheme in [PqScheme::LeanSphincs, PqScheme::SlhDsaSha2128s, PqScheme::P521] {
            let key = PlaygroundKey::from_seed(PlaygroundScheme::Pq(scheme), [5; 32]).unwrap();
            assert!(matches!(
                PlaygroundKeyRegistry::register_call(&key),
                Err(PlaygroundError::WrongScheme(_))
            ));
        }
        let k1 = PlaygroundKey::from_seed(PlaygroundScheme::Secp256k1, [5; 32]).unwrap();
        assert!(PlaygroundKeyRegistry::register_call(&k1).is_err());
    }
}
