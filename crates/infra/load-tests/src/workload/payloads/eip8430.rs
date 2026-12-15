use alloy_network::TransactionBuilder;
use alloy_primitives::Address;
use alloy_rpc_types::TransactionRequest;
use async_trait::async_trait;
use base_common_base_tx::TxBaseGasSchedule;
use base_common_consensus::TxBaseConstants;
use base_common_pq::PqScheme;

use super::{Payload, TransferPayload};
use crate::workload::SeededRng;

/// EOA self-pay native transfer using the published EIP-8430 envelope.
/// The consensus types name it `TxBase`.
#[derive(Debug, Default)]
pub struct Eip8430TransferPayload;

/// Conservative declared ceiling for one native value-transfer call, including fresh recipients.
pub const EIP8430_TRANSFER_GAS_LIMIT: u64 = 200_000;

#[async_trait]
impl Payload for Eip8430TransferPayload {
    fn name(&self) -> &'static str {
        "eip8430_transfer"
    }

    fn uses_runner_recipient(&self) -> bool {
        true
    }

    fn generate(&self, rng: &mut SeededRng, from: Address, to: Address) -> TransactionRequest {
        let mut request = TransferPayload::default().generate(rng, from, to);
        // This is a signing discriminator, not an Ethereum typed request.
        request.transaction_type = Some(TxBaseConstants::BASE_TX_TYPE);
        // Ceiling, not a gas estimate: calibration uses an actual native receipt.
        request = request.with_gas_limit(EIP8430_TRANSFER_GAS_LIMIT);
        request
    }
}

/// Native value transfer with the declared ceiling for named authentication.
#[derive(Debug)]
pub struct Eip8430NamedTransferPayload(pub crate::NamedAuthKind);

impl Eip8430NamedTransferPayload {
    /// Declared ceiling of the leanSPHINCS workload.
    pub const GAS_LIMIT: u64 = 200_000;

    /// How much less intrinsic gas a signature-only Falcon-512 auth blob needs than the full form:
    /// the 897 metered key bytes, less the cost of loading the registered key.
    pub const REGISTERED_FALCON512_AUTH_SAVING: u64 = TxBaseGasSchedule::AUTH_BYTE_COST
        * PqScheme::Falcon512.public_key_len() as u64
        - TxBaseGasSchedule::KEY_LOAD_COST;

    /// Gas a single-key post-quantum transfer declares beyond its sender authentication: the rest
    /// of its intrinsic gas, a fresh recipient and margin.
    pub const PQ_TRANSFER_HEADROOM: u64 = 50_000;

    /// Granularity a derived ceiling is rounded up to.
    pub const GAS_LIMIT_ROUNDING: u64 = 10_000;

    /// Declared ceiling for a transfer authenticated by a full-form `scheme` auth blob: its
    /// authentication gas (`AUTH_EXEC[scheme] + COLD_SLOAD + AUTH_BYTE_COST * len(auth)`) plus
    /// [`Self::PQ_TRANSFER_HEADROOM`], rounded up to [`Self::GAS_LIMIT_ROUNDING`].
    pub const fn pq_gas_limit(scheme: PqScheme) -> u64 {
        let auth_len = size_of::<Address>() + scheme.public_key_len() + scheme.signature_len();
        let auth = TxBaseGasSchedule::auth_exec(scheme)
            + TxBaseGasSchedule::COLD_SLOAD
            + TxBaseGasSchedule::AUTH_BYTE_COST * auth_len as u64;
        (auth + Self::PQ_TRANSFER_HEADROOM).div_ceil(Self::GAS_LIMIT_ROUNDING)
            * Self::GAS_LIMIT_ROUNDING
    }

    /// Declared ceiling for one value transfer under `kind`.
    ///
    /// Gas-limit billing charges a block for the declared limit, so each workload declares what its
    /// authentication needs plus a margin rather than one shared ceiling; otherwise every workload
    /// would fill blocks at the same rate and their costs could not be compared.
    pub const fn gas_limit(kind: crate::NamedAuthKind) -> u64 {
        match kind {
            crate::NamedAuthKind::NamedK1 => 40_000,
            crate::NamedAuthKind::Falcon512 => 70_000,
            // The Falcon-512 ceiling less the intrinsic gas the omitted key saves, so both keep the
            // same margin over the node's intrinsic gas.
            crate::NamedAuthKind::Falcon512Registered => {
                Self::gas_limit(crate::NamedAuthKind::Falcon512)
                    - Self::REGISTERED_FALCON512_AUTH_SAVING
            }
            crate::NamedAuthKind::Config2Of2Falcon512 => 110_000,
            crate::NamedAuthKind::LeanSphincs => Self::GAS_LIMIT,
            crate::NamedAuthKind::SlhDsaSha2128s => Self::pq_gas_limit(PqScheme::SlhDsaSha2128s),
            crate::NamedAuthKind::MlDsa44 => Self::pq_gas_limit(PqScheme::MlDsa44),
            crate::NamedAuthKind::MlDsa65 => Self::pq_gas_limit(PqScheme::MlDsa65),
            crate::NamedAuthKind::MlDsa87 => Self::pq_gas_limit(PqScheme::MlDsa87),
            crate::NamedAuthKind::SlhDsaSha2128f => Self::pq_gas_limit(PqScheme::SlhDsaSha2128f),
            crate::NamedAuthKind::SlhDsaShake128s => Self::pq_gas_limit(PqScheme::SlhDsaShake128s),
            crate::NamedAuthKind::SlhDsaShake128f => Self::pq_gas_limit(PqScheme::SlhDsaShake128f),
            crate::NamedAuthKind::Faest128s => Self::pq_gas_limit(PqScheme::Faest128s),
            crate::NamedAuthKind::Faest128f => Self::pq_gas_limit(PqScheme::Faest128f),
        }
    }
}

#[async_trait]
impl Payload for Eip8430NamedTransferPayload {
    fn name(&self) -> &'static str {
        self.0.workload_name()
    }

    fn uses_runner_recipient(&self) -> bool {
        true
    }

    fn generate(&self, rng: &mut SeededRng, from: Address, to: Address) -> TransactionRequest {
        Eip8430TransferPayload.generate(rng, from, to).with_gas_limit(Self::gas_limit(self.0))
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Instant};

    use alloy_eips::eip2718::Decodable2718;
    use alloy_primitives::{Bytes, U256};
    use base_common_consensus::{BaseTxEnvelope, TxBaseSigned};
    use base_common_pq::PqKeyRegistry;
    use base_common_precompiles::PqKeyRegistryPrecompile;
    use base_execution_base_tx::{
        IntrinsicGas, RegisteredKeys, ResolvedSender, TransactionAuthorizer, TxAuthError,
        TxAuthFeatures,
    };

    use super::*;
    use crate::{
        AccountPool, Fees, NamedAuthKind, NamedSenderSigner, PreparedTransaction, SenderSigner,
        SubmissionPipeline, SubmitCohort, config::TestConfig, runner::TxType,
        workload::WorkloadGenerator,
    };

    #[test]
    fn named_native_profiles_parse_with_the_expected_mix() {
        use NamedAuthKind::{
            Config2Of2Falcon512, Faest128f, Faest128s, Falcon512, Falcon512Registered, LeanSphincs,
            MlDsa44, MlDsa65, MlDsa87, NamedK1, SlhDsaSha2128f, SlhDsaSha2128s, SlhDsaShake128f,
            SlhDsaShake128s,
        };

        for (yaml, expected) in [
            (include_str!("../../../examples/eip8430-named-k1.yaml"), vec![(NamedK1, 100)]),
            (include_str!("../../../examples/eip8430-falcon512.yaml"), vec![(Falcon512, 100)]),
            (
                include_str!("../../../examples/eip8430-falcon512-registered.yaml"),
                vec![(Falcon512Registered, 100)],
            ),
            (include_str!("../../../examples/eip8430-leansphincs.yaml"), vec![(LeanSphincs, 100)]),
            (
                include_str!("../../../examples/eip8430-slhdsa-sha2-128s.yaml"),
                vec![(SlhDsaSha2128s, 100)],
            ),
            (include_str!("../../../examples/eip8430-mldsa44.yaml"), vec![(MlDsa44, 100)]),
            (include_str!("../../../examples/eip8430-mldsa65.yaml"), vec![(MlDsa65, 100)]),
            (include_str!("../../../examples/eip8430-mldsa87.yaml"), vec![(MlDsa87, 100)]),
            (
                include_str!("../../../examples/eip8430-slhdsa-sha2-128f.yaml"),
                vec![(SlhDsaSha2128f, 100)],
            ),
            (
                include_str!("../../../examples/eip8430-slhdsa-shake-128s.yaml"),
                vec![(SlhDsaShake128s, 100)],
            ),
            (
                include_str!("../../../examples/eip8430-slhdsa-shake-128f.yaml"),
                vec![(SlhDsaShake128f, 100)],
            ),
            (include_str!("../../../examples/eip8430-faest-128s.yaml"), vec![(Faest128s, 100)]),
            (include_str!("../../../examples/eip8430-faest-128f.yaml"), vec![(Faest128f, 100)]),
            (
                include_str!("../../../examples/eip8430-config-2of2-falcon512.yaml"),
                vec![(Config2Of2Falcon512, 100)],
            ),
            (
                include_str!("../../../examples/eip8430-pq-mixed.yaml"),
                vec![(NamedK1, 70), (Falcon512, 25), (LeanSphincs, 5)],
            ),
        ] {
            let config = TestConfig::from_yaml(yaml).unwrap().to_load_config(Some(8453)).unwrap();
            let cohorts = config.sender_workloads().unwrap().unwrap();
            assert_eq!(config.block_time.as_millis(), 200);
            for (index, (kind, count)) in expected.into_iter().enumerate() {
                assert!(
                    matches!(config.transactions[index].tx_type, TxType::Eip8430NamedTransfer(actual) if actual == kind)
                );
                assert_eq!(cohorts.iter().filter(|&&cohort| cohort == index).count(), count);
            }
        }
    }

    #[test]
    fn named_native_workloads_authorize_and_cover_intrinsic_gas() {
        for (index, (kind, authenticator)) in [
            (NamedAuthKind::NamedK1, TxBaseConstants::K1_AUTHENTICATOR),
            (NamedAuthKind::Falcon512, base_common_pq::PqScheme::Falcon512.authenticator()),
            (NamedAuthKind::LeanSphincs, base_common_pq::PqScheme::LeanSphincs.authenticator()),
            (
                NamedAuthKind::SlhDsaSha2128s,
                base_common_pq::PqScheme::SlhDsaSha2128s.authenticator(),
            ),
            (NamedAuthKind::MlDsa44, PqScheme::MlDsa44.authenticator()),
            (NamedAuthKind::MlDsa65, PqScheme::MlDsa65.authenticator()),
            (NamedAuthKind::MlDsa87, PqScheme::MlDsa87.authenticator()),
            (NamedAuthKind::SlhDsaSha2128f, PqScheme::SlhDsaSha2128f.authenticator()),
            (NamedAuthKind::SlhDsaShake128s, PqScheme::SlhDsaShake128s.authenticator()),
            (NamedAuthKind::SlhDsaShake128f, PqScheme::SlhDsaShake128f.authenticator()),
            (NamedAuthKind::Faest128s, PqScheme::Faest128s.authenticator()),
            (NamedAuthKind::Faest128f, PqScheme::Faest128f.authenticator()),
            (
                NamedAuthKind::Config2Of2Falcon512,
                TxBaseConstants::CONFIGURABLE_ACCOUNT_AUTHENTICATOR,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let accounts = AccountPool::with_offset(12345, 1, index).unwrap();
            let key = accounts.accounts()[0].signer.clone();
            let named = NamedSenderSigner::derive(kind, key);
            let from = named.address();
            let signer = SenderSigner::Named(Arc::new(named));
            let to = Address::repeat_byte(0xab);
            let mut generator = WorkloadGenerator::from_tx_configs(
                crate::WorkloadConfig::new("test"),
                &[crate::TxConfig { weight: 100, tx_type: TxType::Eip8430NamedTransfer(kind) }],
                None,
            )
            .unwrap();
            assert_eq!(generator.payload_names(), [kind.workload_name()]);
            let request = generator.calibration_requests(from, to).unwrap().remove(0).0;
            let prepared = PreparedTransaction {
                native: request.transaction_type == Some(TxBaseConstants::BASE_TX_TYPE),
                from,
                to: request.to.and_then(|kind| kind.to().copied()),
                value: request.value.unwrap_or(U256::ZERO),
                data: Bytes::new(),
                gas_limit: request.gas.unwrap(),
                estimated_gas: 0,
                validity: Vec::new(),
                cohort: SubmitCohort::Plain,
            };
            let started = Instant::now();
            let signed = SubmissionPipeline::sign_account_at_nonce(
                &signer,
                &prepared,
                8453,
                17,
                Fees { max_fee: 100, priority_fee: 1 },
            )
            .unwrap();
            eprintln!(
                "{}: {:.2} signed tx/s/core (one full envelope)",
                kind.workload_name(),
                1.0 / started.elapsed().as_secs_f64()
            );
            let BaseTxEnvelope::Base(native) =
                BaseTxEnvelope::decode_2718(&mut signed.raw.as_ref()).unwrap()
            else {
                panic!("expected native transaction")
            };
            assert_eq!(native.tx().sender, Some(from));
            assert_eq!(native.tx().nonce_sequence, 17);
            assert!(native.sender_auth().starts_with(authenticator.as_slice()));
            let sender = ResolvedSender::resolve(&native).unwrap();
            assert_eq!(TransactionAuthorizer::authorize(&native, sender, PQ).unwrap().sender, from);
            let intrinsic = IntrinsicGas::compute(&native, from);
            assert!(
                native.tx().gas_limit >= intrinsic.sender_intrinsic().max(intrinsic.sender_floor())
            );
        }
    }

    const PQ: TxAuthFeatures =
        TxAuthFeatures { pq_auth: true, account_recovery: false, secp256k1_disabled: false };

    /// The first sender of a `kind` workload and the transfer it signs, decoded.
    fn named_transfer(kind: NamedAuthKind) -> (Arc<NamedSenderSigner>, TxBaseSigned) {
        let key = AccountPool::with_offset(12345, 1, 0).unwrap().accounts()[0].signer.clone();
        let named = Arc::new(NamedSenderSigner::derive(kind, key));
        let mut generator = WorkloadGenerator::from_tx_configs(
            crate::WorkloadConfig::new("test"),
            &[crate::TxConfig { weight: 100, tx_type: TxType::Eip8430NamedTransfer(kind) }],
            None,
        )
        .unwrap();
        let to = Address::repeat_byte(0xab);
        let request = generator.calibration_requests(named.address(), to).unwrap().remove(0).0;
        let prepared = PreparedTransaction {
            native: true,
            from: named.address(),
            to: Some(to),
            value: request.value.unwrap_or(U256::ZERO),
            data: Bytes::new(),
            gas_limit: request.gas.unwrap(),
            estimated_gas: 0,
            validity: Vec::new(),
            cohort: SubmitCohort::Plain,
        };
        let signer = SenderSigner::Named(Arc::clone(&named));
        let fees = Fees { max_fee: 100, priority_fee: 1 };
        let signed =
            SubmissionPipeline::sign_account_at_nonce(&signer, &prepared, 8453, 1, fees).unwrap();
        let BaseTxEnvelope::Base(native) =
            BaseTxEnvelope::decode_2718(&mut signed.raw.as_ref()).unwrap()
        else {
            panic!("expected native transaction")
        };
        (named, native)
    }

    /// Authorizes `signed` with the registry entries of `registered` loaded, as the pool does.
    fn authorize_registered(
        signed: &TxBaseSigned,
        registered: &[&NamedSenderSigner],
    ) -> Result<Address, TxAuthError> {
        let keys = RegisteredKeys::load(signed, |entry| {
            let code = registered.iter().find_map(|named| match named {
                NamedSenderSigner::RegisteredFalcon512(key, address)
                    if PqKeyRegistry::entry_address(*address) == entry =>
                {
                    Some(PqKeyRegistry::entry_code(key.scheme(), key.public_key()))
                }
                _ => None,
            });
            Ok::<_, ()>(Bytes::from(code.unwrap_or_default()))
        })
        .unwrap();
        let payer = ResolvedSender::resolve(signed)?.resolve_payer(signed)?;
        TransactionAuthorizer::authorize_with_payer(signed, payer, PQ, &keys)
            .map(|authorized| authorized.sender)
    }

    /// A registered Falcon-512 sender registers its key with a full-form transaction the node
    /// authorizes and prices, then sends signature-only transfers that the node accepts only once
    /// the key is registered, with the same margin over intrinsic gas as the Falcon-512 workload.
    #[test]
    fn registered_falcon512_workload_registers_then_sends_signature_only_transfers() {
        let (named, transfer) = named_transfer(NamedAuthKind::Falcon512Registered);
        let from = named.address();
        assert_eq!(transfer.tx().sender, Some(from));
        assert_eq!(transfer.sender_auth().len(), 686);
        assert_eq!(authorize_registered(&transfer, &[&named]), Ok(from));
        assert_eq!(authorize_registered(&transfer, &[]), Err(TxAuthError::KeyNotRegistered));

        let raw = named.registration(8453, 0, 100, 1).expect("registered workload registers");
        let BaseTxEnvelope::Base(registration) =
            BaseTxEnvelope::decode_2718(&mut raw.as_ref()).unwrap()
        else {
            panic!("expected native transaction")
        };
        assert_eq!(authorize_registered(&registration, &[]), Ok(from));
        let call = &registration.tx().calls[0][0];
        assert_eq!(call.to, PqKeyRegistry::ADDRESS);
        let NamedSenderSigner::RegisteredFalcon512(key, _) = &*named else {
            panic!("expected a registered Falcon-512 signer")
        };
        assert!(call.data.windows(key.public_key().len()).any(|window| window == key.public_key()));
        let intrinsic = IntrinsicGas::compute(&registration, from);
        assert_eq!(
            registration.tx().gas_limit,
            intrinsic.sender_intrinsic() + PqKeyRegistryPrecompile::REGISTER_COST
        );

        let (full_signer, full) = named_transfer(NamedAuthKind::Falcon512);
        assert!(full_signer.registration(8453, 0, 100, 1).is_none());
        let margin = |signed: &TxBaseSigned, sender| {
            signed.tx().gas_limit - IntrinsicGas::compute(signed, sender).sender_intrinsic()
        };
        assert_eq!(margin(&transfer, from), margin(&full, full_signer.address()));
    }

    /// Both published profiles must map to native payloads with their exact transaction weights.
    #[test]
    fn eip8430_profiles_parse_and_generate_native_requests() {
        for (yaml, weights, native_index) in [
            (include_str!("../../../examples/eip8430-transfer.yaml"), vec![100], 0),
            (
                include_str!("../../../examples/mainnet-mix-eip8430-mainnet-snapshot.yaml"),
                vec![21, 20, 75, 585, 150, 149],
                1,
            ),
        ] {
            let config: TestConfig = serde_yaml::from_str(yaml).expect("native profile must parse");
            let config = config.to_load_config(None).expect("native profile must convert");
            assert_eq!(
                config.transactions.iter().map(|tx| tx.weight).collect::<Vec<_>>(),
                weights,
                "profile must preserve exact transaction weights"
            );
            assert!(
                matches!(config.transactions[native_index].tx_type, TxType::Eip8430Transfer),
                "native workload must select EIP-8430 transfers"
            );
            if native_index == 1 {
                assert!(
                    matches!(config.transactions[0].tx_type, TxType::Transfer),
                    "mainnet mix must retain regular ETH transfers"
                );
                let regular = WorkloadGenerator::from_tx_configs(
                    crate::config::WorkloadConfig::new("test"),
                    &config.transactions[..1],
                    None,
                )
                .expect("regular transfer payload must install");
                assert_eq!(
                    regular.payload_names(),
                    vec!["transfer"],
                    "regular ETH transfers must retain their original payload"
                );
            }
            let generator = WorkloadGenerator::from_tx_configs(
                crate::config::WorkloadConfig::new("test"),
                &config.transactions[native_index..=native_index],
                None,
            )
            .expect("native payload must install");
            assert_eq!(
                generator.payload_names(),
                vec!["eip8430_transfer"],
                "native config must map to native payload"
            );
        }
        let baseline: TestConfig = serde_yaml::from_str(include_str!(
            "../../../examples/mainnet-mix-mainnet-snapshot.yaml"
        ))
        .expect("ordinary baseline must parse");
        let baseline = baseline.to_load_config(None).expect("ordinary baseline must convert");
        assert!(
            matches!(baseline.transactions[0].tx_type, TxType::Transfer),
            "baseline must retain ordinary transfers"
        );
        assert!(
            !baseline.transactions.iter().any(|tx| matches!(tx.tx_type, TxType::Eip8430Transfer)),
            "baseline must not require native support"
        );
        let to = Address::repeat_byte(0xab);
        let request = Eip8430TransferPayload.generate(&mut SeededRng::new(42), Address::ZERO, to);
        assert_eq!(request.transaction_type, Some(0x79), "native signing marker must be set");
        assert_eq!(request.to, Some(to.into()), "runner recipient must be preserved");
        assert_eq!(
            request.gas,
            Some(200_000),
            "native transfer must have the conservative gas ceiling"
        );
    }
}
