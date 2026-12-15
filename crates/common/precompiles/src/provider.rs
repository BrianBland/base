use alloy_evm::precompiles::PrecompilesMap;
use alloy_primitives::Address;
use base_common_chains::BaseUpgradeExt;
use base_common_genesis::{BaseFeature, BaseUpgrade};
use base_precompile_storage::StorageFeatures;
use revm::{
    handler::EthPrecompiles,
    precompile::{self, Precompiles, bn254, modexp, secp256r1},
    primitives::{OnceLock, hardfork::SpecId},
};

use crate::{
    ActivationAdminConfig, ActivationRegistry, B20Factory, BasePrecompileSpec, BerylLookup,
    ConfigurableAccounts, NonceManager, NoopPrecompileCallObserver, PolicyRegistryPrecompile,
    PqKeyRegistryPrecompile, PqVerifyPrecompiles, PrecompileCallObserver, Secp256k1Tripwire,
    Secp256k1TripwireSwitch, TxContext, UpgradeGatedStorageFeatures, bls12_381, bn254_pair,
};

/// Static Base precompile table for a [`BasePrecompileSpec`].
///
/// This type selects the fork's Ethereum-style precompiles. It is not a
/// [`revm::handler::PrecompileProvider`]. Call [`Self::install`] or
/// [`Self::install_with_observer`] to build the executable [`PrecompilesMap`].
#[derive(Debug, Clone)]
pub struct BasePrecompiles<S = BaseUpgrade> {
    /// Inner static Ethereum-style precompile table.
    inner: EthPrecompiles,
    /// Spec id of the precompile table.
    spec: S,
    /// Activation registry admin address.
    activation_admin_address: Option<Address>,
    /// Whether the chain-wide `secp256k1` tripwire disables `ecrecover` and B-20 `permit`.
    secp256k1_tripwire: Secp256k1TripwireSwitch,
}

impl<S: BasePrecompileSpec> BasePrecompiles<S> {
    /// Create the static precompile table for the given spec.
    ///
    /// The returned value does not include Beryl or later dynamic precompiles.
    /// Call [`Self::install`] before using the set for EVM execution.
    #[inline]
    pub fn new_with_spec(spec: S) -> Self {
        let upgrade = spec.upgrade();
        // Cache each resolved execution spec once. Feature selection and table cloning stay
        // out of the per-EVM hot path, while each Base rule remains independently selected.
        static INSTANCES: [OnceLock<Precompiles>; BaseUpgrade::VARIANTS.len()] =
            [const { OnceLock::new() }; BaseUpgrade::VARIANTS.len()];
        let precompiles = INSTANCES[upgrade as usize].get_or_init(|| {
            let mut precompiles = Precompiles::new(Self::eth_spec(upgrade).into()).clone();
            if upgrade.is_feature_enabled(BaseFeature::RepricedP256Precompile) {
                precompiles.extend([secp256r1::P256VERIFY_OSAKA]);
            } else if upgrade.is_feature_enabled(BaseFeature::Rip7212Precompile) {
                precompiles.extend([secp256r1::P256VERIFY]);
            }
            if upgrade.is_feature_enabled(BaseFeature::PqVerifyPrecompiles) {
                precompiles.extend(PqVerifyPrecompiles::entries());
            }
            if upgrade.is_feature_enabled(BaseFeature::TightBn254PairingInputLimit) {
                precompiles.extend([bn254_pair::JOVIAN]);
            } else if upgrade.is_feature_enabled(BaseFeature::Bn254PairingInputLimit) {
                precompiles.extend([bn254_pair::GRANITE]);
            }
            if upgrade.is_feature_enabled(BaseFeature::TightBlsInputLimits) {
                precompiles.extend([
                    bls12_381::JOVIAN_G1_MSM,
                    bls12_381::JOVIAN_G2_MSM,
                    bls12_381::JOVIAN_PAIRING,
                ]);
            } else if upgrade.is_feature_enabled(BaseFeature::BlsInputLimits) {
                precompiles.extend([
                    bls12_381::ISTHMUS_G1_MSM,
                    bls12_381::ISTHMUS_G2_MSM,
                    bls12_381::ISTHMUS_PAIRING,
                ]);
            }
            precompiles
        });

        Self {
            inner: EthPrecompiles { precompiles, spec: SpecId::default() },
            spec,
            activation_admin_address: None,
            secp256k1_tripwire: Secp256k1TripwireSwitch::default(),
        }
    }

    /// Sets the activation registry admin address.
    #[must_use = "with_activation_admin_address returns a new BasePrecompiles value"]
    pub const fn with_activation_admin_address(
        mut self,
        activation_admin_address: Option<Address>,
    ) -> Self {
        self.activation_admin_address = activation_admin_address;
        self
    }

    /// Returns the activation registry admin address.
    pub const fn activation_admin_address(&self) -> Option<Address> {
        self.activation_admin_address
    }

    /// Sets the switch saying whether the chain-wide `secp256k1` tripwire is tripped for the
    /// block these precompiles execute. Once `PqSecp256k1Tripwire` is active, [`Self::install`]
    /// installs [`Secp256k1Tripwire::ecrecover_precompile`], and B-20 `permit` recovery follows
    /// the switch.
    #[must_use = "with_secp256k1_tripwire returns a new BasePrecompiles value"]
    pub fn with_secp256k1_tripwire(mut self, secp256k1_tripwire: Secp256k1TripwireSwitch) -> Self {
        self.secp256k1_tripwire = secp256k1_tripwire;
        self
    }

    /// Returns the persistent-storage features selected by this Base upgrade.
    pub fn storage_features(&self) -> StorageFeatures {
        UpgradeGatedStorageFeatures::from_upgrade(self.spec.upgrade())
    }

    /// Converts a Base upgrade into its Ethereum precompile spec.
    pub fn eth_spec(upgrade: BaseUpgrade) -> SpecId {
        upgrade.into_eth_spec()
    }

    /// Precompiles getter.
    #[inline]
    pub const fn precompiles(&self) -> &'static Precompiles {
        self.inner.precompiles
    }

    /// Returns precompiles for Fjord spec.
    pub fn fjord() -> &'static Precompiles {
        static INSTANCE: OnceLock<Precompiles> = OnceLock::new();
        INSTANCE.get_or_init(|| {
            let mut precompiles = Precompiles::cancun().clone();
            // RIP-7212: secp256r1 P256verify
            precompiles.extend([secp256r1::P256VERIFY]);
            precompiles
        })
    }

    /// Returns precompiles for Granite spec.
    pub fn granite() -> &'static Precompiles {
        static INSTANCE: OnceLock<Precompiles> = OnceLock::new();
        INSTANCE.get_or_init(|| {
            let mut precompiles = Self::fjord().clone();
            // Restrict bn254Pairing input size
            precompiles.extend([bn254_pair::GRANITE]);
            precompiles
        })
    }

    /// Returns precompiles for Isthmus spec.
    pub fn isthmus() -> &'static Precompiles {
        static INSTANCE: OnceLock<Precompiles> = OnceLock::new();
        INSTANCE.get_or_init(|| {
            let mut precompiles = Self::granite().clone();
            // Prague bls12 precompiles
            precompiles.extend(precompile::bls12_381::precompiles());
            // Isthmus bls12 precompile modifications
            precompiles.extend([
                bls12_381::ISTHMUS_G1_MSM,
                bls12_381::ISTHMUS_G2_MSM,
                bls12_381::ISTHMUS_PAIRING,
            ]);
            precompiles
        })
    }

    /// Returns precompiles for Jovian spec.
    pub fn jovian() -> &'static Precompiles {
        static INSTANCE: OnceLock<Precompiles> = OnceLock::new();
        INSTANCE.get_or_init(|| {
            let mut precompiles = Self::isthmus().clone();

            let mut to_remove = Precompiles::default();
            to_remove.extend([
                bn254::pair::ISTANBUL,
                bls12_381::ISTHMUS_G1_MSM,
                bls12_381::ISTHMUS_G2_MSM,
                bls12_381::ISTHMUS_PAIRING,
            ]);

            // Replace the 4 variable-input precompiles with Jovian versions (reduced limits)
            precompiles.difference(&to_remove);

            precompiles.extend([
                bn254_pair::JOVIAN,
                bls12_381::JOVIAN_G1_MSM,
                bls12_381::JOVIAN_G2_MSM,
                bls12_381::JOVIAN_PAIRING,
            ]);

            precompiles
        })
    }

    /// Returns precompiles for the Base Azul spec.
    pub fn azul() -> &'static Precompiles {
        static INSTANCE: OnceLock<Precompiles> = OnceLock::new();
        INSTANCE.get_or_init(|| {
            let mut precompiles = Self::jovian().clone();

            // Base Azul adopts Osaka pricing and bounds for MODEXP and P256VERIFY.
            precompiles.extend([modexp::OSAKA, secp256r1::P256VERIFY_OSAKA]);

            precompiles
        })
    }

    /// Returns precompiles for the Base Beryl spec.
    ///
    /// Static precompiles are the same as Azul; Beryl adds dynamic precompiles at install time.
    pub fn beryl() -> &'static Precompiles {
        Self::azul()
    }

    /// Returns precompiles for the Base Cobalt spec.
    ///
    /// Static precompiles are the same as Beryl; Cobalt adds dynamic precompiles at install time.
    pub fn cobalt() -> &'static Precompiles {
        Self::beryl()
    }

    /// Builds a [`PrecompilesMap`] with all Base precompiles for this spec installed.
    ///
    /// For Beryl and later, this also installs the dynamic token and registry precompiles.
    #[must_use = "install returns the PrecompilesMap containing all installed Base precompiles"]
    pub fn install(self) -> PrecompilesMap {
        self.install_with_observer(NoopPrecompileCallObserver)
    }

    /// Builds a [`PrecompilesMap`] with all Base precompiles for this spec installed and observed.
    ///
    /// For Beryl and later, this also installs the dynamic token and registry precompiles.
    #[must_use = "install_with_observer returns the PrecompilesMap containing all installed Base precompiles"]
    pub fn install_with_observer<O>(self, observer: O) -> PrecompilesMap
    where
        O: PrecompileCallObserver,
    {
        let mut precompiles = PrecompilesMap::from_static(self.precompiles());
        if self.spec.upgrade().is_feature_enabled(BaseFeature::PqSecp256k1Tripwire) {
            precompiles.extend_precompiles([(
                Secp256k1Tripwire::ECRECOVER_ADDRESS,
                Secp256k1Tripwire::ecrecover_precompile(self.secp256k1_tripwire.clone()),
            )]);
        }
        if self.spec.upgrade().is_feature_enabled(BaseFeature::TokenFactoryPrecompile) {
            B20Factory::install_with_observer(
                &mut precompiles,
                self.spec.upgrade(),
                observer.clone(),
            );
        }
        if self.spec.upgrade().is_feature_enabled(BaseFeature::TokenPrecompiles) {
            BerylLookup::install_with_observer(
                &mut precompiles,
                self.spec.upgrade(),
                observer.clone(),
                self.secp256k1_tripwire.clone(),
            );
        }
        if self.spec.upgrade().is_feature_enabled(BaseFeature::PolicyPrecompile) {
            PolicyRegistryPrecompile::install_with_observer(
                &mut precompiles,
                self.spec.upgrade(),
                observer.clone(),
            );
        }
        if self.spec.upgrade().is_feature_enabled(BaseFeature::ActivationRegistry) {
            ActivationRegistry::install_with_observer(
                &mut precompiles,
                ActivationAdminConfig::new(
                    self.activation_admin_address,
                    self.spec.upgrade().is_feature_enabled(BaseFeature::StatefulActivationAdmin),
                ),
                self.spec.upgrade(),
                observer,
            );
        }
        if self.spec.upgrade().is_feature_enabled(BaseFeature::TransactionContextPrecompile) {
            TxContext::install(&mut precompiles, self.spec.upgrade());
        }
        if self.spec.upgrade().is_feature_enabled(BaseFeature::NonceManagerPrecompile) {
            NonceManager::install(&mut precompiles, self.spec.upgrade());
        }
        if self.spec.upgrade().is_feature_enabled(BaseFeature::PqTransactionAuth) {
            ConfigurableAccounts::install(&mut precompiles, self.spec.upgrade());
            PqKeyRegistryPrecompile::install(&mut precompiles);
        }
        precompiles
    }
}

impl<S: BasePrecompileSpec> Default for BasePrecompiles<S> {
    fn default() -> Self {
        Self::new_with_spec(S::default_precompile_spec())
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::HashMap, rc::Rc, vec, vec::Vec};

    use alloy_evm::{
        EvmInternals,
        eth::EthEvmContext,
        precompiles::{DynPrecompile, Precompile, PrecompileInput, PrecompilesMap},
    };
    use alloy_primitives::{Address, B256, Bytes, U256, hex, keccak256};
    use base_common_chains::BaseUpgradeExt;
    use base_common_genesis::{BaseUpgrade, RollupConfig};
    use base_common_pq::{PqKeyRegistry, PqScheme, PqSigner};
    use base_precompile_storage::StorageFeatures;
    use k256::ecdsa::SigningKey;
    use revm::{
        database::EmptyDB,
        precompile::{
            PrecompileHalt, PrecompileOutput, Precompiles, bls12_381_const, bn254, modexp,
            secp256r1,
        },
        primitives::{eip7823, hardfork::SpecId},
    };
    use rstest::rstest;

    use crate::{
        ActivationRegistryStorage, B20FactoryStorage, B20Variant, BasePrecompiles,
        ConfigurableAccountsStorage, NonceManagerStorage, PolicyRegistryStorage, Secp256k1Tripwire,
        Secp256k1TripwireSwitch, TxContextStorage, bls12_381, bn254_pair,
    };

    type TestPrecompiles = BasePrecompiles<BaseUpgrade>;

    fn encode_length(len: usize) -> [u8; 32] {
        let mut encoded = [0u8; 32];
        encoded[24..].copy_from_slice(&(len as u64).to_be_bytes());
        encoded
    }

    fn oversized_modexp_input() -> Vec<u8> {
        let mut input = Vec::with_capacity(96);
        input.extend_from_slice(&encode_length(eip7823::INPUT_SIZE_LIMIT + 1));
        input.extend_from_slice(&encode_length(0));
        input.extend_from_slice(&encode_length(1));
        input
    }

    fn modexp_input(base_len: usize, exp_len: usize, mod_len: usize) -> Vec<u8> {
        let mut input = Vec::new();
        input.extend_from_slice(&encode_length(base_len));
        input.extend_from_slice(&encode_length(exp_len));
        input.extend_from_slice(&encode_length(mod_len));
        input.extend(vec![1u8; base_len + exp_len + mod_len]);
        input
    }

    fn assert_precompile_accepts_input_len(
        precompiles: &Precompiles,
        address: Address,
        input_len: usize,
    ) {
        let precompile = precompiles.get(&address).unwrap();
        let input = vec![0u8; input_len];
        assert!(
            precompile.execute(&input, u64::MAX, 0).is_ok(),
            "precompile {address} should succeed at max input size"
        );
    }

    fn assert_jovian_input_limits_accept_max(spec: BaseUpgrade) {
        let precompiles = BasePrecompiles::new_with_spec(spec);

        assert_precompile_accepts_input_len(
            precompiles.precompiles(),
            bn254::pair::ADDRESS,
            bn254_pair::JOVIAN_MAX_INPUT_SIZE,
        );
        assert_precompile_accepts_input_len(
            precompiles.precompiles(),
            bls12_381_const::G1_MSM_ADDRESS,
            bls12_381::JOVIAN_G1_MSM_MAX_INPUT_SIZE,
        );
        assert_precompile_accepts_input_len(
            precompiles.precompiles(),
            bls12_381_const::G2_MSM_ADDRESS,
            bls12_381::JOVIAN_G2_MSM_MAX_INPUT_SIZE,
        );
        assert_precompile_accepts_input_len(
            precompiles.precompiles(),
            bls12_381_const::PAIRING_ADDRESS,
            bls12_381::JOVIAN_PAIRING_MAX_INPUT_SIZE,
        );
    }

    fn assert_jovian_input_limits(spec: BaseUpgrade) {
        let precompiles = BasePrecompiles::new_with_spec(spec);
        let bn254_pair_precompile = precompiles.precompiles().get(&bn254::pair::ADDRESS).unwrap();

        let mut bad_input_len = bn254_pair::JOVIAN_MAX_INPUT_SIZE + 1;
        assert!(bad_input_len < bn254_pair::GRANITE_MAX_INPUT_SIZE);
        let input = vec![0u8; bad_input_len];
        assert!(matches!(
            bn254_pair_precompile.execute(&input, u64::MAX, 0),
            Ok(output) if output.halt_reason().is_some()
        ));

        let g1_msm = precompiles.precompiles().get(&bls12_381_const::G1_MSM_ADDRESS).unwrap();
        bad_input_len = bls12_381::JOVIAN_G1_MSM_MAX_INPUT_SIZE + 1;
        assert!(bad_input_len < bls12_381::ISTHMUS_G1_MSM_MAX_INPUT_SIZE);
        let input = vec![0u8; bad_input_len];
        assert!(matches!(
            g1_msm.execute(&input, u64::MAX, 0),
            Ok(output) if output.halt_reason().is_some()
        ));

        let g2_msm = precompiles.precompiles().get(&bls12_381_const::G2_MSM_ADDRESS).unwrap();
        bad_input_len = bls12_381::JOVIAN_G2_MSM_MAX_INPUT_SIZE + 1;
        assert!(bad_input_len < bls12_381::ISTHMUS_G2_MSM_MAX_INPUT_SIZE);
        let input = vec![0u8; bad_input_len];
        assert!(matches!(
            g2_msm.execute(&input, u64::MAX, 0),
            Ok(output) if output.halt_reason().is_some()
        ));

        let pairing = precompiles.precompiles().get(&bls12_381_const::PAIRING_ADDRESS).unwrap();
        bad_input_len = bls12_381::JOVIAN_PAIRING_MAX_INPUT_SIZE + 1;
        assert!(bad_input_len < bls12_381::ISTHMUS_PAIRING_MAX_INPUT_SIZE);
        let input = vec![0u8; bad_input_len];
        assert!(matches!(
            pairing.execute(&input, u64::MAX, 0),
            Ok(output) if output.halt_reason().is_some()
        ));
    }

    #[test]
    fn test_get_jovian_precompile_at_max_input_len() {
        assert_jovian_input_limits_accept_max(BaseUpgrade::Jovian);
    }

    #[test]
    fn test_get_jovian_precompile_with_bad_input_len() {
        assert_jovian_input_limits(BaseUpgrade::Jovian);
    }

    #[test]
    fn test_get_azul_precompile_at_max_input_len() {
        assert_jovian_input_limits_accept_max(BaseUpgrade::Azul);
    }

    #[test]
    fn test_get_azul_precompile_with_bad_input_len() {
        assert_jovian_input_limits(BaseUpgrade::Azul);
    }

    #[test]
    fn test_get_azul_precompile_with_osaka_rules() {
        let jovian_precompiles = BasePrecompiles::new_with_spec(BaseUpgrade::Jovian);
        let azul_precompiles = BasePrecompiles::new_with_spec(BaseUpgrade::Azul);

        let jovian_p256 =
            jovian_precompiles.precompiles().get(secp256r1::P256VERIFY.address()).unwrap();
        let azul_p256 =
            azul_precompiles.precompiles().get(secp256r1::P256VERIFY_OSAKA.address()).unwrap();

        assert!(matches!(
            jovian_p256.execute(&[], 5_000, 0),
            Ok(output) if output.gas_used == secp256r1::P256VERIFY_BASE_GAS_FEE
        ));
        assert!(
            matches!(azul_p256.execute(&[], 5_000, 0), Ok(output) if output.halt_reason().is_some())
        );

        let jovian_modexp = jovian_precompiles.precompiles().get(modexp::BERLIN.address()).unwrap();
        let azul_modexp = azul_precompiles.precompiles().get(modexp::OSAKA.address()).unwrap();
        let oversized_input = oversized_modexp_input();

        assert!(jovian_modexp.execute(&oversized_input, u64::MAX, 0).is_ok());
        assert!(matches!(
            azul_modexp.execute(&oversized_input, u64::MAX, 0),
            Ok(output) if output.halt_reason().is_some()
        ));
    }

    #[test]
    fn test_cancun_precompiles_in_fjord() {
        // additional to cancun, fjord has p256verify
        assert_eq!(TestPrecompiles::fjord().difference(Precompiles::cancun()).len(), 1)
    }

    #[test]
    fn test_cancun_precompiles_in_granite() {
        // granite has p256verify (fjord)
        // granite has modification of cancun's bn254 pair (doesn't count as new precompile)
        assert_eq!(TestPrecompiles::granite().difference(Precompiles::cancun()).len(), 1)
    }

    #[test]
    fn test_prague_precompiles_in_isthmus() {
        let new_prague_precompiles = Precompiles::prague().difference(Precompiles::cancun());

        // isthmus contains all precompiles that were new in prague, without modifications
        assert!(new_prague_precompiles.difference(TestPrecompiles::isthmus()).is_empty())
    }

    #[test]
    fn test_prague_precompiles_in_jovian() {
        let new_prague_precompiles = Precompiles::prague().difference(Precompiles::cancun());

        // jovian contains all precompiles that were new in prague, without modifications
        assert!(new_prague_precompiles.difference(TestPrecompiles::jovian()).is_empty())
    }

    #[test]
    fn test_isthmus_precompiles_in_jovian() {
        let new_isthmus_precompiles = TestPrecompiles::isthmus().difference(Precompiles::cancun());

        // jovian contains all precompiles that were new in isthmus, without modifications
        assert!(new_isthmus_precompiles.difference(TestPrecompiles::jovian()).is_empty())
    }

    #[test]
    fn test_default_precompiles_matches_latest() {
        let latest = BasePrecompiles::new_with_spec(BaseUpgrade::LATEST).inner.precompiles;
        let default = TestPrecompiles::default().inner.precompiles;
        assert_eq!(latest.len(), default.len());

        let intersection = default.intersection(latest);
        assert_eq!(intersection.len(), latest.len())
    }

    #[test]
    fn test_all_base_upgrades_have_precompile_sets() {
        for upgrade in BaseUpgrade::VARIANTS {
            let _ = BasePrecompiles::new_with_spec(*upgrade);
        }
    }

    #[test]
    fn feature_selected_precompiles_match_historical_execution() {
        for &upgrade in BaseUpgrade::VARIANTS {
            let historical = match upgrade {
                BaseUpgrade::Bedrock
                | BaseUpgrade::Regolith
                | BaseUpgrade::Canyon
                | BaseUpgrade::Delta
                | BaseUpgrade::Ecotone => {
                    Precompiles::new(TestPrecompiles::eth_spec(upgrade).into())
                }
                BaseUpgrade::Fjord => TestPrecompiles::fjord(),
                BaseUpgrade::Granite | BaseUpgrade::Holocene | BaseUpgrade::PectraBlobSchedule => {
                    TestPrecompiles::granite()
                }
                BaseUpgrade::Isthmus => TestPrecompiles::isthmus(),
                BaseUpgrade::Jovian => TestPrecompiles::jovian(),
                _ => TestPrecompiles::azul(),
            };
            let selected = TestPrecompiles::new_with_spec(upgrade);
            let new_entries = if upgrade == BaseUpgrade::Zenith { 12 } else { 0 };
            assert_eq!(selected.precompiles().len(), historical.len() + new_entries);
            for address in historical.addresses() {
                let expected = historical.get(address).unwrap();
                let actual = selected.precompiles().get(address).unwrap();
                for input in [&[][..], &[0u8; 192][..]] {
                    for gas in [0, 5_000, 1_000_000] {
                        assert_eq!(
                            actual.execute(input, gas, 0),
                            expected.execute(input, gas, 0),
                            "{upgrade:?} precompile {address} at gas {gas}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn test_modexp_eip7823_boundary() {
        let input_ok = modexp_input(eip7823::INPUT_SIZE_LIMIT, 1, 1);
        assert!(
            modexp::osaka_run(&input_ok, u64::MAX).is_ok(),
            "base_len=1024 should not hit size limit"
        );

        let input_too_large = modexp_input(eip7823::INPUT_SIZE_LIMIT + 1, 1, 1);
        assert!(modexp::osaka_run(&input_too_large, u64::MAX).is_err());
    }

    #[test]
    fn test_modexp_eip7823_all_fields_at_limit() {
        let limit = eip7823::INPUT_SIZE_LIMIT;
        assert!(
            modexp::osaka_run(&modexp_input(limit, limit, limit), u64::MAX).is_ok(),
            "all fields at limit should not trigger size error"
        );
    }

    #[test]
    fn test_modexp_eip7883_min_gas_increase() {
        let input = modexp_input(2, 3, 5);
        let berlin = modexp::berlin_run(&input, u64::MAX).unwrap();
        let osaka = modexp::osaka_run(&input, u64::MAX).unwrap();

        assert!(berlin.gas_used >= 200, "Berlin min gas is 200");
        assert!(osaka.gas_used >= 500, "Osaka min gas is 500");
        assert!(osaka.gas_used > berlin.gas_used, "Osaka gas should exceed Berlin gas");
    }

    #[test]
    fn test_modexp_eip7883_larger_input_gas_increase() {
        let input = modexp_input(32, 32, 32);
        let berlin = modexp::berlin_run(&input, u64::MAX).unwrap();
        let osaka = modexp::osaka_run(&input, u64::MAX).unwrap();
        assert!(osaka.gas_used > berlin.gas_used);
    }

    #[test]
    fn test_p256verify_osaka_exact_gas() {
        assert!(matches!(
            secp256r1::p256_verify_osaka(&[], 6_900),
            Ok(output) if output.gas_used == 6_900
        ));
        assert!(secp256r1::p256_verify_osaka(&[], 6_899).is_err());
    }

    #[test]
    fn test_p256verify_gas_doubled() {
        assert_eq!(
            secp256r1::P256VERIFY_BASE_GAS_FEE_OSAKA,
            secp256r1::P256VERIFY_BASE_GAS_FEE * 2
        );
    }

    #[test]
    fn install_preserves_base_precompile_set() {
        let precompiles = BasePrecompiles::new_with_spec(BaseUpgrade::Jovian).install();

        assert!(precompiles.get(&bn254::pair::ADDRESS).is_some());
        assert!(precompiles.get(secp256r1::P256VERIFY.address()).is_some());
    }

    // Static table only. Factory, lookup, registries, nonce manager, and tx context
    // are registered later by install() / install_with_observer().
    #[rstest]
    #[case::beryl(BaseUpgrade::Beryl)]
    #[case::cobalt(BaseUpgrade::Cobalt)]
    fn new_with_spec_omits_dynamic_precompiles(#[case] spec: BaseUpgrade) {
        let precompiles = BasePrecompiles::new_with_spec(spec);
        let static_table = precompiles.precompiles();
        let (token, _) =
            B20Variant::Asset.compute_address(Address::repeat_byte(0x11), B256::repeat_byte(0x22));

        assert!(static_table.get(&B20FactoryStorage::ADDRESS).is_none());
        assert!(static_table.get(&token).is_none());
        assert!(static_table.get(&PolicyRegistryStorage::ADDRESS).is_none());
        assert!(static_table.get(&ActivationRegistryStorage::ADDRESS).is_none());
        assert!(static_table.get(&TxContextStorage::ADDRESS).is_none());
        assert!(static_table.get(&NonceManagerStorage::ADDRESS).is_none());
    }

    #[rstest]
    #[case::azul(BaseUpgrade::Azul, false)]
    #[case::beryl(BaseUpgrade::Beryl, true)]
    #[case::cobalt(BaseUpgrade::Cobalt, true)]
    fn install_routes_b20_precompiles_by_fork(#[case] spec: BaseUpgrade, #[case] expected: bool) {
        let precompiles = BasePrecompiles::new_with_spec(spec).install();
        let (token, _) =
            B20Variant::Asset.compute_address(Address::repeat_byte(0x11), B256::repeat_byte(0x22));

        assert_eq!(precompiles.get(&B20FactoryStorage::ADDRESS).is_some(), expected);
        assert_eq!(precompiles.get(&token).is_some(), expected);
        assert!(precompiles.get(&Address::repeat_byte(0x42)).is_none());
    }

    #[rstest]
    #[case::beryl(BaseUpgrade::Beryl, StorageFeatures::Legacy)]
    #[case::cobalt(BaseUpgrade::Cobalt, StorageFeatures::Cobalt)]
    fn storage_features_activate_at_cobalt(
        #[case] spec: BaseUpgrade,
        #[case] expected: StorageFeatures,
    ) {
        assert_eq!(BasePrecompiles::new_with_spec(spec).storage_features(), expected);
    }

    #[test]
    fn activation_registry_is_not_installed_before_beryl() {
        let precompiles = BasePrecompiles::new_with_spec(BaseUpgrade::Azul).install();

        assert!(precompiles.get(&ActivationRegistryStorage::ADDRESS).is_none());
    }

    #[test]
    fn activation_registry_is_installed_at_beryl() {
        let precompiles = BasePrecompiles::new_with_spec(BaseUpgrade::Beryl).install();

        assert!(precompiles.get(&ActivationRegistryStorage::ADDRESS).is_some());
    }

    #[rstest]
    #[case::azul(BaseUpgrade::Azul, false)]
    #[case::beryl(BaseUpgrade::Beryl, false)]
    #[case::cobalt(BaseUpgrade::Cobalt, true)]
    fn tx_context_is_installed_at_cobalt(#[case] spec: BaseUpgrade, #[case] expected: bool) {
        let precompiles = BasePrecompiles::new_with_spec(spec).install();

        assert_eq!(precompiles.get(&TxContextStorage::ADDRESS).is_some(), expected);
    }

    #[rstest]
    #[case::azul(BaseUpgrade::Azul, false)]
    #[case::beryl(BaseUpgrade::Beryl, false)]
    #[case::cobalt(BaseUpgrade::Cobalt, true)]
    fn nonce_manager_is_installed_at_cobalt(#[case] spec: BaseUpgrade, #[case] expected: bool) {
        let precompiles = BasePrecompiles::new_with_spec(spec).install();

        assert_eq!(precompiles.get(&NonceManagerStorage::ADDRESS).is_some(), expected);
    }

    #[rstest]
    #[case::everest(BaseUpgrade::Everest, false)]
    #[case::zenith(BaseUpgrade::Zenith, true)]
    fn configurable_accounts_and_key_registry_are_installed_from_pq_transaction_auth(
        #[case] spec: BaseUpgrade,
        #[case] expected: bool,
    ) {
        let precompiles = BasePrecompiles::new_with_spec(spec).install();

        assert_eq!(precompiles.get(&ConfigurableAccountsStorage::ADDRESS).is_some(), expected);
        assert_eq!(precompiles.get(&PqKeyRegistry::ADDRESS).is_some(), expected);
    }

    #[test]
    fn pq_verify_follows_genesis_zenith_activation() {
        let mut config = RollupConfig::default();
        config.upgrades.base.everest = Some(0);
        config.upgrades.base.zenith = Some(42);
        let before = BaseUpgrade::from_timestamp(config.clone(), 41);
        let active = BaseUpgrade::from_timestamp(config, 42);
        assert_eq!(before, BaseUpgrade::Everest);
        assert_eq!(active, BaseUpgrade::Zenith);

        for (scheme, cost) in [
            (PqScheme::Falcon512, 3_000),
            (PqScheme::LeanSphincs, 17_000),
            (PqScheme::SlhDsaSha2128s, 30_000),
            (PqScheme::P521, 40_000),
            (PqScheme::MlDsa44, 3_000),
            (PqScheme::MlDsa65, 5_000),
            (PqScheme::MlDsa87, 8_000),
            (PqScheme::SlhDsaSha2128f, 100_000),
            (PqScheme::SlhDsaShake128s, 131_000),
            (PqScheme::SlhDsaShake128f, 390_000),
            (PqScheme::Faest128s, 2_273_000),
            (PqScheme::Faest128f, 599_000),
        ] {
            let address = scheme.authenticator();
            assert!(!BasePrecompiles::new_with_spec(before).precompiles().contains(&address));
            let table = BasePrecompiles::new_with_spec(active).precompiles();
            let verify = table.get(&address).expect("Zenith must install PQ verify");
            let valid = match scheme {
                PqScheme::Falcon512
                | PqScheme::P521
                | PqScheme::MlDsa44
                | PqScheme::MlDsa65
                | PqScheme::MlDsa87
                | PqScheme::SlhDsaSha2128f
                | PqScheme::SlhDsaShake128s
                | PqScheme::SlhDsaShake128f
                | PqScheme::Faest128s
                | PqScheme::Faest128f => {
                    let signer = PqSigner::from_seed(scheme, [42; 32]);
                    let digest = B256::repeat_byte(0xab);
                    [digest.as_slice(), signer.public_key(), &signer.sign(&digest)].concat()
                }
                PqScheme::LeanSphincs => {
                    let digest = core::array::from_fn::<_, 32, _>(|i| (7 * i + 3) as u8);
                    let mut input = digest.to_vec();
                    for part in
                        include_str!("../../pq/testdata/lean_sphincs_known_answer.hex").lines()
                    {
                        input.extend(hex::decode(part).unwrap());
                    }
                    input
                }
                PqScheme::SlhDsaSha2128s => {
                    include_str!("../../pq/testdata/slh_dsa_sha2_128s_known_answer.hex")
                        .lines()
                        .flat_map(|part| hex::decode(part).unwrap())
                        .collect()
                }
            };
            let mut cases = vec![(valid.clone(), B256::with_last_byte(1).to_vec())];
            for i in [31, 33, 32 + scheme.public_key_len()] {
                let mut corrupted = valid.clone();
                corrupted[i] ^= 1;
                cases.push((corrupted, vec![]));
            }
            cases.push((valid[..valid.len() - 1].to_vec(), vec![]));
            cases.push(([valid.as_slice(), &[0]].concat(), vec![]));

            for (input, expected) in cases {
                let output = verify.execute(&input, cost, 0).unwrap();
                assert_eq!(output.halt_reason(), None);
                assert_eq!(output.gas_used, cost);
                assert_eq!(output.bytes.as_ref(), expected);
                let underfunded = verify.execute(&input, cost - 1, 0).unwrap();
                assert_eq!(underfunded.halt_reason(), Some(&PrecompileHalt::OutOfGas));
            }
        }
    }

    /// A precompile result cache shared across blocks and keyed by address and input only, as
    /// Reth's payload validator keys its cache within one spec.
    type CrossBlockCache = Rc<RefCell<HashMap<(Address, Vec<u8>), PrecompileOutput>>>;

    /// Wraps every cacheable precompile of `precompiles` with `cache`, as Reth does for each
    /// block it executes.
    fn wrap_with_cache(precompiles: &mut PrecompilesMap, cache: &CrossBlockCache) {
        precompiles.map_cacheable_precompiles(|address, precompile| {
            let (address, cache) = (*address, Rc::clone(cache));
            DynPrecompile::new(precompile.precompile_id().clone(), move |input| {
                let key = (address, input.data.to_vec());
                if let Some(output) = cache.borrow().get(&key) {
                    return Ok(output.clone());
                }
                let output = precompile.call(input)?;
                cache.borrow_mut().insert(key, output.clone());
                Ok(output)
            })
        });
    }

    /// `ecrecover` input for a valid signature by a fixed key, and the key's address word.
    fn ecrecover_input() -> (Vec<u8>, Bytes) {
        let key = SigningKey::from_slice(&[0x42; 32]).unwrap();
        let digest = B256::repeat_byte(0x11);
        let (signature, recid) = key.sign_prehash_recoverable(digest.as_slice()).unwrap();
        let mut input = digest.to_vec();
        input.extend_from_slice(&U256::from(27 + recid.to_byte()).to_be_bytes::<32>());
        input.extend_from_slice(&signature.to_bytes());
        let point = key.verifying_key().to_encoded_point(false);
        let mut word = [0u8; 32];
        word[12..].copy_from_slice(&keccak256(&point.as_bytes()[1..])[12..]);
        (input, Bytes::copy_from_slice(&word))
    }

    fn call(precompiles: &PrecompilesMap, address: Address, data: &[u8]) -> PrecompileOutput {
        let mut ctx = EthEvmContext::new(EmptyDB::default(), SpecId::OSAKA);
        precompiles
            .get(&address)
            .unwrap()
            .call(PrecompileInput {
                data,
                gas: 100_000,
                caller: Address::ZERO,
                value: U256::ZERO,
                is_static: false,
                target_address: address,
                bytecode_address: address,
                reservoir: 0,
                internals: EvmInternals::from_context(&mut ctx),
            })
            .unwrap()
    }

    /// Blocks `N` and `N + 1` share the Zenith spec, so a cross-block precompile cache keyed by
    /// address, spec and input cannot tell them apart. `ecrecover` must recover the signer in
    /// block `N`, before the tripwire latch, and nothing in block `N + 1`, after it, for the
    /// same input; B-20 `permit` holders must not be cacheable either.
    #[test]
    fn zenith_ecrecover_is_not_served_from_a_cross_block_cache_across_the_tripwire() {
        let (input, signer) = ecrecover_input();
        let cache = CrossBlockCache::default();
        let block = |disabled| {
            let mut precompiles = BasePrecompiles::new_with_spec(BaseUpgrade::Zenith)
                .with_secp256k1_tripwire(Secp256k1TripwireSwitch::new(disabled))
                .install();
            wrap_with_cache(&mut precompiles, &cache);
            precompiles
        };

        let before = block(false);
        assert_eq!(call(&before, Secp256k1Tripwire::ECRECOVER_ADDRESS, &input).bytes, signer);
        let after = block(true);
        let output = call(&after, Secp256k1Tripwire::ECRECOVER_ADDRESS, &input);
        assert_eq!(output.bytes, Bytes::new());
        assert_eq!(output.gas_used, Secp256k1Tripwire::ECRECOVER_GAS);

        assert!(!after.get(&b20_token_address()).unwrap().supports_caching());
    }

    fn b20_token_address() -> Address {
        B20Variant::Asset.compute_address(Address::repeat_byte(0x11), B256::repeat_byte(0x22)).0
    }

    /// A tripwire switch flipped after installation reaches the installed `ecrecover`, so an
    /// EVM moved to the next block follows that block's tripwire state.
    #[test]
    fn zenith_ecrecover_follows_its_tripwire_switch() {
        let (input, signer) = ecrecover_input();
        let tripwire = Secp256k1TripwireSwitch::default();
        let precompiles = BasePrecompiles::new_with_spec(BaseUpgrade::Zenith)
            .with_secp256k1_tripwire(tripwire.clone())
            .install();

        assert_eq!(call(&precompiles, Secp256k1Tripwire::ECRECOVER_ADDRESS, &input).bytes, signer);
        tripwire.set_disabled(true);
        assert!(call(&precompiles, Secp256k1Tripwire::ECRECOVER_ADDRESS, &input).bytes.is_empty());
    }
}
