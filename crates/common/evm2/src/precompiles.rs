//! Base precompile set selection.

use alloy_primitives::{Address, address};
use base_common_genesis::BaseFeature;
use base_common_pq::PqScheme;
use evm2::{
    Evm, Precompiles,
    evm::precompile::PrecompileOutput,
    interpreter::{GasTracker, Message},
    precompiles::{
        P256VERIFY, Precompile, PrecompileFn, PrecompileHalt, PrecompileId, PrecompileResult,
        bls12_381, bn254,
    },
};

use crate::{BaseEvmTypes, BaseSpecId};

// Precompile addresses whose Base variants override the stock Ethereum entries.
const BN254_PAIR_ADDRESS: Address = address!("0x0000000000000000000000000000000000000008");
const BLS12_G1_MSM_ADDRESS: Address = address!("0x000000000000000000000000000000000000000c");
const BLS12_G2_MSM_ADDRESS: Address = address!("0x000000000000000000000000000000000000000e");
const BLS12_PAIRING_ADDRESS: Address = address!("0x000000000000000000000000000000000000000f");

// Base bn254 pairing input caps (bytes): Granite introduces the cap, Jovian tightens it.
const BN254_PAIR_GRANITE_MAX: usize = 112_687;
const BN254_PAIR_JOVIAN_MAX: usize = 81_984;

// Base BLS12-381 input caps (bytes): Isthmus introduces them, Jovian tightens them.
const BLS_G1_MSM_ISTHMUS_MAX: usize = 513_760;
const BLS_G1_MSM_JOVIAN_MAX: usize = 288_960;
const BLS_G2_MSM_ISTHMUS_MAX: usize = 488_448;
const BLS_G2_MSM_JOVIAN_MAX: usize = 278_784;
const BLS_PAIRING_ISTHMUS_MAX: usize = 235_008;
const BLS_PAIRING_JOVIAN_MAX: usize = 156_672;

/// Defines an input-capped precompile that halts when the input exceeds `$max` and otherwise
/// delegates to the stock evm2 precompile `$inner`. Mirrors the OP-stack precompile variants that
/// bound calldata size at Granite/Isthmus/Jovian.
macro_rules! capped_precompile {
    ($(#[$attr:meta])* $name:ident, $max:expr, $halt:ident, $inner:path) => {
        $(#[$attr])*
        pub fn $name(
            _evm: &mut Evm<'_, BaseEvmTypes>,
            message: &Message<BaseEvmTypes>,
            gas: &mut GasTracker,
        ) -> PrecompileResult {
            let input = message.input.as_ref();
            if input.len() > $max {
                return Err(PrecompileHalt::$halt.into());
            }
            $inner(input, gas)
        }
    };
}

impl BaseEvmTypes {
    capped_precompile!(
        /// bn254 pairing with the Granite input cap.
        run_bn254_pair_granite,
        BN254_PAIR_GRANITE_MAX,
        Bn254PairLength,
        bn254::pair::run_istanbul
    );
    capped_precompile!(
        /// bn254 pairing with the Jovian input cap.
        run_bn254_pair_jovian,
        BN254_PAIR_JOVIAN_MAX,
        Bn254PairLength,
        bn254::pair::run_istanbul
    );
    capped_precompile!(
        /// BLS12-381 G1 MSM with the Isthmus input cap.
        run_bls_g1_msm_isthmus,
        BLS_G1_MSM_ISTHMUS_MAX,
        Bls12381G1MsmInputLength,
        bls12_381::g1_msm::run
    );
    capped_precompile!(
        /// BLS12-381 G1 MSM with the Jovian input cap.
        run_bls_g1_msm_jovian,
        BLS_G1_MSM_JOVIAN_MAX,
        Bls12381G1MsmInputLength,
        bls12_381::g1_msm::run
    );
    capped_precompile!(
        /// BLS12-381 G2 MSM with the Isthmus input cap.
        run_bls_g2_msm_isthmus,
        BLS_G2_MSM_ISTHMUS_MAX,
        Bls12381G2MsmInputLength,
        bls12_381::g2_msm::run
    );
    capped_precompile!(
        /// BLS12-381 G2 MSM with the Jovian input cap.
        run_bls_g2_msm_jovian,
        BLS_G2_MSM_JOVIAN_MAX,
        Bls12381G2MsmInputLength,
        bls12_381::g2_msm::run
    );
    capped_precompile!(
        /// BLS12-381 pairing with the Isthmus input cap.
        run_bls_pairing_isthmus,
        BLS_PAIRING_ISTHMUS_MAX,
        Bls12381PairingInputLength,
        bls12_381::pairing::run
    );
    capped_precompile!(
        /// BLS12-381 pairing with the Jovian input cap.
        run_bls_pairing_jovian,
        BLS_PAIRING_JOVIAN_MAX,
        Bls12381PairingInputLength,
        bls12_381::pairing::run
    );

    /// Verifies a Falcon-512 signature over a 32-byte digest.
    pub fn run_falcon512_verify(
        _evm: &mut Evm<'_, Self>,
        message: &Message<Self>,
        gas: &mut GasTracker,
    ) -> PrecompileResult {
        Self::run_pq_verify(PqScheme::Falcon512, message, gas)
    }

    /// Verifies a leanSPHINCS signature over a 32-byte digest.
    pub fn run_leansphincs_verify(
        _evm: &mut Evm<'_, Self>,
        message: &Message<Self>,
        gas: &mut GasTracker,
    ) -> PrecompileResult {
        Self::run_pq_verify(PqScheme::LeanSphincs, message, gas)
    }

    /// Verifies an SLH-DSA-SHA2-128s signature over a 32-byte digest.
    pub fn run_slh_dsa_sha2_128s_verify(
        _evm: &mut Evm<'_, Self>,
        message: &Message<Self>,
        gas: &mut GasTracker,
    ) -> PrecompileResult {
        Self::run_pq_verify(PqScheme::SlhDsaSha2128s, message, gas)
    }

    /// Verifies a P-521 ECDSA signature over a 32-byte digest.
    pub fn run_p521_verify(
        _evm: &mut Evm<'_, Self>,
        message: &Message<Self>,
        gas: &mut GasTracker,
    ) -> PrecompileResult {
        Self::run_pq_verify(PqScheme::P521, message, gas)
    }

    /// Verifies an ML-DSA-44 signature over a 32-byte digest.
    pub fn run_ml_dsa_44_verify(
        _evm: &mut Evm<'_, Self>,
        message: &Message<Self>,
        gas: &mut GasTracker,
    ) -> PrecompileResult {
        Self::run_pq_verify(PqScheme::MlDsa44, message, gas)
    }

    /// Verifies an ML-DSA-65 signature over a 32-byte digest.
    pub fn run_ml_dsa_65_verify(
        _evm: &mut Evm<'_, Self>,
        message: &Message<Self>,
        gas: &mut GasTracker,
    ) -> PrecompileResult {
        Self::run_pq_verify(PqScheme::MlDsa65, message, gas)
    }

    /// Verifies an ML-DSA-87 signature over a 32-byte digest.
    pub fn run_ml_dsa_87_verify(
        _evm: &mut Evm<'_, Self>,
        message: &Message<Self>,
        gas: &mut GasTracker,
    ) -> PrecompileResult {
        Self::run_pq_verify(PqScheme::MlDsa87, message, gas)
    }

    /// Verifies an SLH-DSA-SHA2-128f signature over a 32-byte digest.
    pub fn run_slh_dsa_sha2_128f_verify(
        _evm: &mut Evm<'_, Self>,
        message: &Message<Self>,
        gas: &mut GasTracker,
    ) -> PrecompileResult {
        Self::run_pq_verify(PqScheme::SlhDsaSha2128f, message, gas)
    }

    /// Verifies an SLH-DSA-SHAKE-128s signature over a 32-byte digest.
    pub fn run_slh_dsa_shake_128s_verify(
        _evm: &mut Evm<'_, Self>,
        message: &Message<Self>,
        gas: &mut GasTracker,
    ) -> PrecompileResult {
        Self::run_pq_verify(PqScheme::SlhDsaShake128s, message, gas)
    }

    /// Verifies an SLH-DSA-SHAKE-128f signature over a 32-byte digest.
    pub fn run_slh_dsa_shake_128f_verify(
        _evm: &mut Evm<'_, Self>,
        message: &Message<Self>,
        gas: &mut GasTracker,
    ) -> PrecompileResult {
        Self::run_pq_verify(PqScheme::SlhDsaShake128f, message, gas)
    }

    /// Verifies a FAEST-128s signature over a 32-byte digest.
    pub fn run_faest_128s_verify(
        _evm: &mut Evm<'_, Self>,
        message: &Message<Self>,
        gas: &mut GasTracker,
    ) -> PrecompileResult {
        Self::run_pq_verify(PqScheme::Faest128s, message, gas)
    }

    /// Verifies a FAEST-128f signature over a 32-byte digest.
    pub fn run_faest_128f_verify(
        _evm: &mut Evm<'_, Self>,
        message: &Message<Self>,
        gas: &mut GasTracker,
    ) -> PrecompileResult {
        Self::run_pq_verify(PqScheme::Faest128f, message, gas)
    }

    fn run_pq_verify(
        scheme: PqScheme,
        message: &Message<Self>,
        gas: &mut GasTracker,
    ) -> PrecompileResult {
        gas.spend(scheme.verify_precompile_gas())?;
        Ok(PrecompileOutput::new(scheme.verify_precompile_output(message.input.as_ref())))
    }

    /// Returns the Base precompile set for `spec`.
    ///
    /// Starts from the stock Ethereum set for the mapped EVM2 spec ([`Precompiles::base`]) and
    /// layers the Base-specific differences on top:
    ///
    /// - **Fjord** enables RIP-7212 `P256VERIFY` (secp256r1, `0x100`), ahead of its upstream Osaka
    ///   introduction; from **Azul** (which maps to Osaka) the Osaka-priced variant is already
    ///   installed by [`Precompiles::base`].
    /// - **Granite** caps the bn254 pairing (`0x08`) input; **Jovian** tightens the cap.
    /// - **Isthmus** caps the BLS12-381 G1/G2 MSM and pairing (`0x0c`/`0x0e`/`0x0f`) inputs;
    ///   **Jovian** tightens those caps.
    /// - **Zenith** enables Falcon-512 (`0x0201`), leanSPHINCS (`0x0202`), SLH-DSA-SHA2-128s
    ///   (`0x0203`), P-521 (`0x0205`), ML-DSA-44/65/87 (`0x0206` to `0x0208`), SLH-DSA-SHA2-128f
    ///   and SLH-DSA-SHAKE-128s/f (`0x0209` to `0x020b`) and FAEST-128s/f (`0x020c`, `0x020d`)
    ///   verification.
    ///
    /// The Beryl/Cobalt dynamic precompiles (B20 factory, registries, `TxContext`, `NonceManager`)
    /// remain follow-up work.
    pub fn precompiles(spec: BaseSpecId) -> Precompiles<Self> {
        let mut precompiles = Precompiles::base(spec.into());
        let map = precompiles.as_map_mut();

        if spec.is_feature_enabled(BaseFeature::Rip7212Precompile)
            && !spec.is_feature_enabled(BaseFeature::RepricedP256Precompile)
        {
            map.insert(P256VERIFY());
        }

        if spec.is_feature_enabled(BaseFeature::PqVerifyPrecompiles) {
            for (scheme, run) in [
                (PqScheme::Falcon512, Self::run_falcon512_verify as PrecompileFn<Self>),
                (PqScheme::LeanSphincs, Self::run_leansphincs_verify),
                (PqScheme::SlhDsaSha2128s, Self::run_slh_dsa_sha2_128s_verify),
                (PqScheme::P521, Self::run_p521_verify),
                (PqScheme::MlDsa44, Self::run_ml_dsa_44_verify),
                (PqScheme::MlDsa65, Self::run_ml_dsa_65_verify),
                (PqScheme::MlDsa87, Self::run_ml_dsa_87_verify),
                (PqScheme::SlhDsaSha2128f, Self::run_slh_dsa_sha2_128f_verify),
                (PqScheme::SlhDsaShake128s, Self::run_slh_dsa_shake_128s_verify),
                (PqScheme::SlhDsaShake128f, Self::run_slh_dsa_shake_128f_verify),
                (PqScheme::Faest128s, Self::run_faest_128s_verify),
                (PqScheme::Faest128f, Self::run_faest_128f_verify),
            ] {
                map.insert(Precompile::new(
                    scheme.authenticator(),
                    PrecompileId::custom(scheme.verify_precompile_name()),
                    run,
                ));
            }
        }

        // bn254 pairing input cap: Jovian tightens the Granite cap.
        if spec.is_feature_enabled(BaseFeature::TightBn254PairingInputLimit) {
            map.insert(Precompile::new(
                BN254_PAIR_ADDRESS,
                PrecompileId::Bn254Pairing,
                Self::run_bn254_pair_jovian,
            ));
        } else if spec.is_feature_enabled(BaseFeature::Bn254PairingInputLimit) {
            map.insert(Precompile::new(
                BN254_PAIR_ADDRESS,
                PrecompileId::Bn254Pairing,
                Self::run_bn254_pair_granite,
            ));
        }

        // BLS12-381 MSM/pairing input caps: present from Isthmus (Prague BLS), tightened at Jovian.
        if spec.is_feature_enabled(BaseFeature::TightBlsInputLimits) {
            map.insert(Precompile::new(
                BLS12_G1_MSM_ADDRESS,
                PrecompileId::Bls12G1Msm,
                Self::run_bls_g1_msm_jovian,
            ));
            map.insert(Precompile::new(
                BLS12_G2_MSM_ADDRESS,
                PrecompileId::Bls12G2Msm,
                Self::run_bls_g2_msm_jovian,
            ));
            map.insert(Precompile::new(
                BLS12_PAIRING_ADDRESS,
                PrecompileId::Bls12Pairing,
                Self::run_bls_pairing_jovian,
            ));
        } else if spec.is_feature_enabled(BaseFeature::BlsInputLimits) {
            map.insert(Precompile::new(
                BLS12_G1_MSM_ADDRESS,
                PrecompileId::Bls12G1Msm,
                Self::run_bls_g1_msm_isthmus,
            ));
            map.insert(Precompile::new(
                BLS12_G2_MSM_ADDRESS,
                PrecompileId::Bls12G2Msm,
                Self::run_bls_g2_msm_isthmus,
            ));
            map.insert(Precompile::new(
                BLS12_PAIRING_ADDRESS,
                PrecompileId::Bls12Pairing,
                Self::run_bls_pairing_isthmus,
            ));
        }

        precompiles
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::{B256, hex};
    use base_common_chains::BaseUpgradeExt;
    use base_common_genesis::{BaseUpgrade, RollupConfig};
    use base_common_pq::{PqScheme, PqSigner};
    use evm2::{
        env::BlockEnv,
        evm::{InMemoryDB, precompile::PrecompileProvider},
    };

    use super::*;

    /// The RIP-7212 secp256r1 `P256VERIFY` precompile address.
    const P256_ADDRESS: Address = address!("0x0000000000000000000000000000000000000100");

    /// Builds a minimal EVM at `upgrade` (the capped precompile fns ignore the EVM, but their
    /// signature requires one).
    fn evm(upgrade: BaseUpgrade) -> Evm<'static, BaseEvmTypes> {
        let spec = BaseSpecId::new(upgrade);
        Evm::new(
            spec,
            BlockEnv::<BaseEvmTypes>::default(),
            BaseEvmTypes::tx_registry(spec),
            InMemoryDB::default(),
            Precompiles::base(spec.into()),
        )
    }

    #[test]
    fn p256_absent_before_fjord() {
        let mut precompiles = BaseEvmTypes::precompiles(BaseSpecId::new(BaseUpgrade::Ecotone));
        assert!(!precompiles.as_map_mut().contains(&P256_ADDRESS), "no P256 before Fjord");
    }

    #[test]
    fn p256_present_from_fjord() {
        for upgrade in [BaseUpgrade::Fjord, BaseUpgrade::Granite, BaseUpgrade::Isthmus] {
            let mut precompiles = BaseEvmTypes::precompiles(BaseSpecId::new(upgrade));
            assert!(
                precompiles.as_map_mut().contains(&P256_ADDRESS),
                "P256 present at {upgrade:?}",
            );
        }
    }

    #[test]
    fn p256_present_at_azul_via_osaka() {
        // Azul maps to Osaka, where `Precompiles::base` already installs the Osaka-priced P256.
        let mut precompiles = BaseEvmTypes::precompiles(BaseSpecId::new(BaseUpgrade::Azul));
        assert!(precompiles.as_map_mut().contains(&P256_ADDRESS), "P256 present at Azul");
    }

    /// Builds a message carrying `input` bytes, for driving a precompile.
    fn message(input: Vec<u8>) -> Message<BaseEvmTypes> {
        Message::<BaseEvmTypes> { input: input.into(), ..Default::default() }
    }

    #[test]
    fn bn254_pairing_granite_cap_halts_oversized_input() {
        let mut gas = GasTracker::new(u64::MAX);
        let mut evm = evm(BaseUpgrade::Granite);
        // One byte over the Granite cap halts before doing any pairing work.
        let over = message(vec![0u8; BN254_PAIR_GRANITE_MAX + 1]);
        let err = BaseEvmTypes::run_bn254_pair_granite(&mut evm, &over, &mut gas).unwrap_err();
        assert_eq!(err.as_halt(), Some(&PrecompileHalt::Bn254PairLength));
    }

    #[test]
    fn bn254_pairing_jovian_cap_halts_oversized_input() {
        // The Jovian cap is tighter than Granite: an input between the two caps is allowed under
        // Granite but halts under the Jovian variant.
        let mut gas = GasTracker::new(u64::MAX);
        let mut evm = evm(BaseUpgrade::Jovian);
        let over = message(vec![0u8; BN254_PAIR_JOVIAN_MAX + 1]);
        let err = BaseEvmTypes::run_bn254_pair_jovian(&mut evm, &over, &mut gas).unwrap_err();
        assert_eq!(err.as_halt(), Some(&PrecompileHalt::Bn254PairLength));
    }

    #[test]
    fn bls_pairing_isthmus_cap_halts_oversized_input() {
        let mut gas = GasTracker::new(u64::MAX);
        let mut evm = evm(BaseUpgrade::Isthmus);
        let over = message(vec![0u8; BLS_PAIRING_ISTHMUS_MAX + 1]);
        let err = BaseEvmTypes::run_bls_pairing_isthmus(&mut evm, &over, &mut gas).unwrap_err();
        assert_eq!(err.as_halt(), Some(&PrecompileHalt::Bls12381PairingInputLength));
    }

    #[test]
    fn cap_constants_match_the_revm_reference() {
        // Pin every input cap to the revm `base-common-precompiles` source of truth so the two
        // engines can never silently diverge on the OP-stack calldata-size bounds.
        assert_eq!(BN254_PAIR_GRANITE_MAX, base_common_precompiles::GRANITE_MAX_INPUT_SIZE);
        assert_eq!(BN254_PAIR_JOVIAN_MAX, base_common_precompiles::JOVIAN_MAX_INPUT_SIZE);
        assert_eq!(BLS_G1_MSM_ISTHMUS_MAX, base_common_precompiles::ISTHMUS_G1_MSM_MAX_INPUT_SIZE);
        assert_eq!(BLS_G1_MSM_JOVIAN_MAX, base_common_precompiles::JOVIAN_G1_MSM_MAX_INPUT_SIZE);
        assert_eq!(BLS_G2_MSM_ISTHMUS_MAX, base_common_precompiles::ISTHMUS_G2_MSM_MAX_INPUT_SIZE);
        assert_eq!(BLS_G2_MSM_JOVIAN_MAX, base_common_precompiles::JOVIAN_G2_MSM_MAX_INPUT_SIZE);
        assert_eq!(
            BLS_PAIRING_ISTHMUS_MAX,
            base_common_precompiles::ISTHMUS_PAIRING_MAX_INPUT_SIZE
        );
        assert_eq!(BLS_PAIRING_JOVIAN_MAX, base_common_precompiles::JOVIAN_PAIRING_MAX_INPUT_SIZE);
    }

    #[test]
    fn base_precompiles_install_bn254_and_bls_caps() {
        // Granite installs the bn254 pairing cap; Isthmus additionally installs the BLS caps.
        let mut isthmus = BaseEvmTypes::precompiles(BaseSpecId::new(BaseUpgrade::Isthmus));
        let map = isthmus.as_map_mut();
        for address in
            [BN254_PAIR_ADDRESS, BLS12_G1_MSM_ADDRESS, BLS12_G2_MSM_ADDRESS, BLS12_PAIRING_ADDRESS]
        {
            assert!(map.contains(&address), "expected a precompile at {address}");
        }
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
            assert!(!BaseEvmTypes::precompiles(before.into()).as_map().contains(&address));
            let mut table = BaseEvmTypes::precompiles(active.into());
            assert!(table.as_map().contains(&address), "Zenith must install PQ verify");
            let mut evm = evm(active);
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
                let message = Message::<BaseEvmTypes> {
                    code_address: address,
                    input: input.into(),
                    ..Default::default()
                };
                let mut gas = GasTracker::new(cost);
                let output = table.execute(&mut evm, &message, &mut gas).unwrap().unwrap();
                assert_eq!(gas.spent(), cost);
                assert_eq!(output.bytes(), expected);
                let mut gas = GasTracker::new(cost - 1);
                let err = table.execute(&mut evm, &message, &mut gas).unwrap().unwrap_err();
                assert_eq!(err.as_halt(), Some(&PrecompileHalt::OutOfGas));
            }
        }
    }
}
