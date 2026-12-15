use alloy_eips::Encodable2718;
use alloy_primitives::{Address, B256, Bytes, U256};
use base_common_base_tx::{IntrinsicGas, TxBaseGasSchedule};
use base_common_consensus::{Call, TxBase, TxBaseSigned};
use serde::{Deserialize, Serialize};

use crate::{ConfigurableAccount, PlaygroundCall, PlaygroundError, PlaygroundKey};

/// A Base transaction to sign, on the account nonce (nonce key 0).
#[derive(Debug, Clone, Deserialize)]
pub struct BaseTxRequest {
    /// EIP-155 chain id.
    pub chain_id: u64,
    /// The sender's account nonce.
    pub nonce: u64,
    /// Fee cap per gas, in wei. `u64` because the request JSON cannot carry `u128`.
    pub max_fee_per_gas: u64,
    /// Tip cap per gas, in wei.
    pub max_priority_fee_per_gas: u64,
    /// Calls, executed in one phase.
    pub calls: Vec<PlaygroundCall>,
    /// Gas beyond intrinsic, including account creation for value transfers to fresh addresses.
    #[serde(default)]
    pub execution_gas: u64,
}

/// A signed Base transaction and what it costs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignedBaseTx {
    /// EIP-2718 encoding, ready for `eth_sendRawTransaction`.
    pub raw: Bytes,
    /// Transaction hash.
    pub hash: B256,
    /// The sender account.
    pub sender: Address,
    /// Length of [`Self::raw`].
    pub raw_len: usize,
    /// Length of `sender_auth`.
    pub sender_auth_len: usize,
    /// Length of `payer_auth`, zero for a self-paid transaction.
    pub payer_auth_len: usize,
    /// Payer authentication gas, billed outside the sender gas limit.
    pub payer_auth_gas: u64,
    /// Signed gas limit.
    pub gas_limit: u64,
    /// Sender-intrinsic gas ([`IntrinsicGas::sender_intrinsic`]).
    pub intrinsic_gas: u64,
    /// Authentication component of the intrinsic gas.
    pub sender_auth_gas: u64,
    /// Calldata component of the intrinsic gas.
    pub payload_gas: u64,
    /// EIP-7623 minimum gas ([`IntrinsicGas::sender_floor`]).
    pub sender_floor: u64,
}

/// The key or configurable-account owners authorizing a transaction role.
#[derive(Debug, Clone, Copy)]
pub enum BaseTxSigner<'a> {
    /// A single key; bare for a secp256k1 sender, named otherwise.
    Key(&'a PlaygroundKey),
    /// A named Falcon-512 key whose public key is registered, authenticating with its signature
    /// alone (spec section 3, "Registered public keys"). Any other scheme is refused with
    /// [`PlaygroundError::WrongScheme`]; an unregistered key is signed anyway, so the node's
    /// `KeyNotRegistered` rejection can be shown.
    RegisteredKey(&'a PlaygroundKey),
    /// A named configurable account and the owner keys that sign. A signer set that is not
    /// minimal is refused with [`PlaygroundError::NonMinimalSigners`]; signers below the threshold
    /// are signed anyway, so the node's rejection can be shown.
    Configurable(&'a ConfigurableAccount, &'a [&'a PlaygroundKey]),
    /// Negative test vector: [`Self::Configurable`] without the minimality check, so the node's
    /// `SuperfluousSignature` rejection can be shown.
    ConfigurableNonMinimal(&'a ConfigurableAccount, &'a [&'a PlaygroundKey]),
}

impl BaseTxSigner<'_> {
    /// The address of the signing account.
    pub fn address(self) -> Address {
        match self {
            Self::Key(key) | Self::RegisteredKey(key) => key.address(),
            Self::Configurable(account, _) | Self::ConfigurableNonMinimal(account, _) => {
                account.address()
            }
        }
    }

    fn auth(
        self,
        hash: Option<B256>,
        named: bool,
        corrupt: bool,
    ) -> Result<Bytes, PlaygroundError> {
        match self {
            Self::Key(key) => Ok(key.tx_auth(hash, named, corrupt)),
            Self::RegisteredKey(key) => key.key_omitted_auth(hash),
            Self::Configurable(account, keys) => account.auth(keys, hash, true),
            Self::ConfigurableNonMinimal(account, keys) => account.auth(keys, hash, false),
        }
    }
}

impl BaseTxRequest {
    /// Execution gas to create a previously empty recipient via a value transfer.
    pub const NEW_ACCOUNT_GAS: u64 = TxBaseGasSchedule::NEW_ACCOUNT_COST;

    /// Signs a self-paid Base transaction with a PQ named sender or secp256k1 bare sender.
    pub fn sign(&self, key: &PlaygroundKey) -> SignedBaseTx {
        self.sign_with(BaseTxSigner::Key(key), None).expect("single-key signing is infallible")
    }

    /// Signs a Base transaction with an optional named payer. The sender gas limit excludes payer
    /// authorization gas, which the protocol bills separately.
    pub fn sign_with(
        &self,
        sender: BaseTxSigner<'_>,
        payer: Option<BaseTxSigner<'_>>,
    ) -> Result<SignedBaseTx, PlaygroundError> {
        self.build(sender, payer, false)
    }

    /// Builds a negative test vector with one PQ sender signature bit flipped.
    pub fn sign_corrupted_pq(&self, key: &PlaygroundKey) -> Result<SignedBaseTx, PlaygroundError> {
        key.pq()?;
        self.build(BaseTxSigner::Key(key), None, true)
    }

    fn build(
        &self,
        signer: BaseTxSigner<'_>,
        payer: Option<BaseTxSigner<'_>>,
        corrupt: bool,
    ) -> Result<SignedBaseTx, PlaygroundError> {
        let sender = signer.address();
        let named = !matches!(signer, BaseTxSigner::Key(PlaygroundKey::Secp256k1(_)));
        let mut tx = TxBase {
            chain_id: self.chain_id,
            sender: named.then_some(sender),
            payer: payer.map(BaseTxSigner::address),
            nonce_key: U256::ZERO,
            nonce_sequence: self.nonce,
            max_fee_per_gas: self.max_fee_per_gas.into(),
            max_priority_fee_per_gas: self.max_priority_fee_per_gas.into(),
            calls: vec![
                self.calls
                    .iter()
                    .map(|call| Call { to: call.to, value: call.value, data: call.data.clone() })
                    .collect(),
            ],
            ..Default::default()
        };
        // Intrinsic gas depends on the auth blob's scheme and length only, not on its signature or on
        // the gas limit, so an unsigned blob of the final shape prices the signed transaction.
        let unsigned_auth = signer.auth(None, named, false)?;
        let priced = IntrinsicGas::compute(
            &TxBaseSigned::new(tx.clone(), unsigned_auth, Bytes::new()),
            sender,
        );
        tx.gas_limit =
            priced.sender_intrinsic().saturating_add(self.execution_gas).max(priced.sender_floor());

        let sender_auth = signer.auth(Some(tx.sender_signature_hash()), named, corrupt)?;
        let payer_auth = payer
            .map(|payer| payer.auth(Some(tx.payer_signature_hash(sender)), true, false))
            .transpose()?
            .unwrap_or_default();
        let signed = TxBaseSigned::new(tx, sender_auth, payer_auth);
        let gas = IntrinsicGas::compute(&signed, sender);
        let raw: Bytes = signed.encoded_2718().into();
        Ok(SignedBaseTx {
            raw_len: raw.len(),
            raw,
            hash: *signed.hash(),
            sender,
            sender_auth_len: signed.sender_auth().len(),
            payer_auth_len: signed.payer_auth().len(),
            payer_auth_gas: gas.payer_auth_cost,
            gas_limit: signed.tx().gas_limit,
            intrinsic_gas: gas.sender_intrinsic(),
            sender_auth_gas: gas.sender_auth,
            payload_gas: gas.payload,
            sender_floor: gas.sender_floor(),
        })
    }
}

#[cfg(test)]
mod tests {
    use alloy_eips::Decodable2718;
    use alloy_primitives::address;
    use base_common_consensus::TxBaseConfigAuth;
    use base_common_pq::{PqKeyRegistry, PqScheme};
    use base_execution_base_tx::{
        RegisteredKeys, ResolvedSender, TransactionAuthorizer, TxAuthError, TxAuthFeatures,
    };

    use super::*;
    use crate::PlaygroundScheme;

    const DEVNET: u64 = 84_538_453;

    fn transfer() -> BaseTxRequest {
        BaseTxRequest {
            chain_id: DEVNET,
            nonce: 3,
            max_fee_per_gas: 2_000_000_000,
            max_priority_fee_per_gas: 1_000_000,
            calls: vec![PlaygroundCall {
                to: address!("0x3333333333333333333333333333333333333333"),
                value: U256::from(10u64).pow(U256::from(15u64)),
                data: Bytes::new(),
            }],
            execution_gas: 0,
        }
    }

    fn authorize(signed: &TxBaseSigned, pq_auth: bool) -> Result<Address, TxAuthError> {
        let sender = ResolvedSender::resolve(signed)?;
        TransactionAuthorizer::authorize(
            signed,
            sender,
            TxAuthFeatures { pq_auth, account_recovery: false },
        )
        .map(|authorized| authorized.sender)
    }

    /// Signs `transfer()` from `signer`, returning the decoded transaction and the node's verdict.
    fn send(
        signer: BaseTxSigner<'_>,
    ) -> (SignedBaseTx, TxBaseSigned, Result<Address, TxAuthError>) {
        let out = transfer().sign_with(signer, None).unwrap();
        let signed = TxBaseSigned::decode_2718(&mut out.raw.as_ref()).unwrap();
        let verdict = authorize(&signed, true);
        (out, signed, verdict)
    }

    /// The node's verdict on `signed` in a state where each key of `registered` is registered.
    fn authorize_registered(
        signed: &TxBaseSigned,
        registered: &[&PlaygroundKey],
    ) -> Result<Address, TxAuthError> {
        let keys = RegisteredKeys::load(signed, |entry| {
            let code = registered
                .iter()
                .find(|key| PqKeyRegistry::entry_address(key.address()) == entry)
                .map(|key| PqKeyRegistry::entry_code(PqKeyRegistry::SCHEME, &key.public_key()));
            Ok::<_, ()>(Bytes::from(code.unwrap_or_default()))
        })
        .unwrap();
        let payer = ResolvedSender::resolve(signed)?.resolve_payer(signed)?;
        TransactionAuthorizer::authorize_with_payer(
            signed,
            payer,
            TxAuthFeatures { pq_auth: true, account_recovery: false },
            &keys,
        )
        .map(|authorized| authorized.sender)
    }

    fn key(scheme: PqScheme, seed: u8) -> PlaygroundKey {
        PlaygroundKey::from_seed(PlaygroundScheme::Pq(scheme), [seed; 32]).unwrap()
    }

    #[test]
    fn signed_transactions_are_authorized_and_priced_by_the_node() {
        for scheme in PlaygroundScheme::ALL {
            // Spec section 3, examples.
            let auth_len = match scheme {
                PlaygroundScheme::Secp256k1 => 65,
                PlaygroundScheme::Pq(PqScheme::Falcon512) => 1583,
                PlaygroundScheme::Pq(PqScheme::LeanSphincs) => 7792,
                PlaygroundScheme::Pq(PqScheme::SlhDsaSha2128s) => 7908,
                PlaygroundScheme::Pq(PqScheme::P521) => 219,
                PlaygroundScheme::Pq(scheme) => {
                    20 + scheme.public_key_len() + scheme.signature_len()
                }
            };
            let key = PlaygroundKey::from_seed(scheme, [9; 32]).unwrap();
            let out = transfer().sign(&key);
            let signed = TxBaseSigned::decode_2718(&mut out.raw.as_ref()).unwrap();

            assert_eq!(authorize(&signed, true), Ok(key.address()), "{scheme:?}");
            assert_eq!(*signed.hash(), out.hash);
            assert_eq!(signed.tx().nonce_sequence, 3);
            assert_eq!(out.raw_len, out.raw.len());
            assert_eq!(out.sender_auth_len, auth_len, "{scheme:?}");

            let gas = IntrinsicGas::compute(&signed, key.address());
            assert_eq!(out.intrinsic_gas, gas.sender_intrinsic());
            assert_eq!(out.sender_auth_gas, gas.sender_auth);
            assert_eq!(out.sender_floor, gas.sender_floor());
            assert_eq!(out.gas_limit, gas.sender_intrinsic().max(gas.sender_floor()));
        }
    }

    #[test]
    fn configurable_sender_and_payer_authorize_and_match_intrinsic_gas() {
        let k1 = PlaygroundKey::from_seed(PlaygroundScheme::Secp256k1, [3; 32]).unwrap();
        for scheme in [PqScheme::Falcon512, PqScheme::LeanSphincs] {
            let pq = key(scheme, 9);
            let account = ConfigurableAccount::derive(
                B256::repeat_byte(1),
                2,
                vec![(k1.address(), 1), (pq.address(), 1)],
            )
            .unwrap();
            let keys = [&pq, &k1];
            let config = BaseTxSigner::Configurable(&account, &keys);
            for (sender, payer, expected_sender, expected_payer) in [
                (config, None, account.address(), account.address()),
                (BaseTxSigner::Key(&k1), Some(config), k1.address(), account.address()),
            ] {
                let out = transfer().sign_with(sender, payer).unwrap();
                let signed = TxBaseSigned::decode_2718(&mut out.raw.as_ref()).unwrap();
                let resolved = ResolvedSender::resolve(&signed).unwrap();
                let auth = TransactionAuthorizer::authorize(
                    &signed,
                    resolved,
                    TxAuthFeatures { pq_auth: true, account_recovery: false },
                )
                .unwrap();
                assert_eq!((auth.sender, auth.payer), (expected_sender, expected_payer));
                assert_eq!(
                    auth.account_configs().next().unwrap().config_hash,
                    account.config().hash()
                );
                let gas = IntrinsicGas::compute(&signed, auth.sender);
                assert_eq!(out.intrinsic_gas, gas.sender_intrinsic());
                assert_eq!(out.payer_auth_gas, gas.payer_auth_cost);
                assert_eq!(out.gas_limit, gas.sender_intrinsic().max(gas.sender_floor()));
            }
            let single = [&k1];
            let (_, _, verdict) = send(BaseTxSigner::Configurable(&account, &single));
            assert_eq!(verdict, Err(TxAuthError::ThresholdNotMet));
        }
    }

    /// A 2-of-3 account whose owners use three different schemes.
    #[test]
    fn mixed_scheme_two_of_three_accepts_minimal_pairs_and_refuses_all_three() {
        let falcon = key(PqScheme::Falcon512, 1);
        let slh_dsa = key(PqScheme::SlhDsaSha2128s, 2);
        let p521 = key(PqScheme::P521, 3);
        let account = ConfigurableAccount::derive(
            B256::repeat_byte(2),
            2,
            [&falcon, &slh_dsa, &p521].map(|key| (key.address(), 1)).to_vec(),
        )
        .unwrap();
        for pair in [[&falcon, &slh_dsa], [&slh_dsa, &p521], [&p521, &falcon]] {
            let (out, signed, verdict) = send(BaseTxSigner::Configurable(&account, &pair));
            assert_eq!(verdict, Ok(account.address()), "{:?}", pair.map(PlaygroundKey::scheme));
            let gas = IntrinsicGas::compute(&signed, account.address());
            assert_eq!(out.intrinsic_gas, gas.sender_intrinsic());
            assert_eq!(out.sender_auth_gas, gas.sender_auth);
        }
        let (_, _, verdict) = send(BaseTxSigner::Configurable(&account, &[&p521]));
        assert_eq!(verdict, Err(TxAuthError::ThresholdNotMet));

        let all = [&falcon, &slh_dsa, &p521];
        assert!(matches!(
            transfer().sign_with(BaseTxSigner::Configurable(&account, &all), None),
            Err(PlaygroundError::NonMinimalSigners(1))
        ));
        let (_, _, verdict) = send(BaseTxSigner::ConfigurableNonMinimal(&account, &all));
        assert_eq!(verdict, Err(TxAuthError::SuperfluousSignature));
    }

    /// Weights 2, 1, 1 and threshold 2: the heavy owner alone or both light owners sign; heavy plus
    /// light is not minimal.
    #[test]
    fn weighted_account_accepts_the_heavy_owner_alone_and_refuses_heavy_plus_light() {
        let heavy = PlaygroundKey::from_seed(PlaygroundScheme::Secp256k1, [3; 32]).unwrap();
        let light = key(PqScheme::Falcon512, 4);
        let other = key(PqScheme::P521, 5);
        let account = ConfigurableAccount::derive(
            B256::ZERO,
            2,
            vec![(heavy.address(), 2), (light.address(), 1), (other.address(), 1)],
        )
        .unwrap();
        let (_, signed, verdict) = send(BaseTxSigner::Configurable(&account, &[&heavy]));
        assert_eq!(verdict, Ok(account.address()));
        assert_eq!(TxBaseConfigAuth::parse(signed.sender_auth()).unwrap().signatures.len(), 1);
        let (_, _, verdict) = send(BaseTxSigner::Configurable(&account, &[&light, &other]));
        assert_eq!(verdict, Ok(account.address()));

        let heavy_and_light = [&light, &heavy];
        assert!(matches!(
            transfer().sign_with(BaseTxSigner::Configurable(&account, &heavy_and_light), None),
            Err(PlaygroundError::NonMinimalSigners(1))
        ));
        let (_, _, verdict) =
            send(BaseTxSigner::ConfigurableNonMinimal(&account, &heavy_and_light));
        assert_eq!(verdict, Err(TxAuthError::SuperfluousSignature));
    }

    /// Spec section 3, "Registered public keys": a 686-byte signature-only Falcon-512 blob is
    /// accepted as sender and as payer once the key is registered, is `KeyNotRegistered` before,
    /// makes the transaction 897 bytes smaller, and is priced as the node prices it.
    #[test]
    fn signature_only_falcon_is_authorized_only_when_registered() {
        let falcon = key(PqScheme::Falcon512, 9);
        let k1 = PlaygroundKey::from_seed(PlaygroundScheme::Secp256k1, [3; 32]).unwrap();
        let full = transfer().sign(&falcon);
        let omitted = transfer().sign_with(BaseTxSigner::RegisteredKey(&falcon), None).unwrap();
        assert_eq!(omitted.sender_auth_len, 686);
        assert_eq!(full.raw_len - omitted.raw_len, 897);

        let named_k1 = transfer()
            .sign_with(BaseTxSigner::Key(&k1), Some(BaseTxSigner::RegisteredKey(&falcon)))
            .unwrap();
        assert_eq!(named_k1.payer_auth_len, 686);
        for (out, sender) in [(&omitted, falcon.address()), (&named_k1, k1.address())] {
            let signed = TxBaseSigned::decode_2718(&mut out.raw.as_ref()).unwrap();
            assert_eq!(authorize_registered(&signed, &[&falcon]), Ok(sender));
            assert_eq!(authorize_registered(&signed, &[]), Err(TxAuthError::KeyNotRegistered));
            let gas = IntrinsicGas::compute(&signed, sender);
            assert_eq!(out.intrinsic_gas, gas.sender_intrinsic());
            assert_eq!(out.payer_auth_gas, gas.payer_auth_cost);
            assert_eq!(out.gas_limit, gas.sender_intrinsic().max(gas.sender_floor()));
        }

        let p521 = key(PqScheme::P521, 9);
        assert!(matches!(
            transfer().sign_with(BaseTxSigner::RegisteredKey(&p521), None),
            Err(PlaygroundError::WrongScheme(PlaygroundScheme::Pq(PqScheme::P521)))
        ));
    }

    /// A signature-only blob signs a different digest from the full form, so a full-form
    /// signature with its key stripped is rejected even when the key is registered.
    #[test]
    fn full_form_signature_with_its_key_stripped_is_rejected() {
        let falcon = key(PqScheme::Falcon512, 9);
        let full = TxBaseSigned::decode_2718(&mut transfer().sign(&falcon).raw.as_ref()).unwrap();
        let auth = full.sender_auth();
        let stripped = [&auth[..20], &auth[20 + 897..]].concat();
        let stripped = TxBaseSigned::new(full.tx().clone(), stripped.into(), Bytes::new());
        assert_eq!(stripped.sender_auth().len(), 686);
        assert_eq!(
            authorize_registered(&stripped, &[&falcon]),
            Err(TxAuthError::SignatureRecovery)
        );
    }

    #[test]
    fn pq_sender_needs_the_feature_and_execution_gas_raises_the_limit() {
        let key = key(PqScheme::Falcon512, 9);
        let mut request = transfer();
        let plain = request.sign(&key);
        let signed = TxBaseSigned::decode_2718(&mut plain.raw.as_ref()).unwrap();
        assert_eq!(authorize(&signed, false), Err(TxAuthError::UnsupportedAuthenticator));

        request.execution_gas = 100_000;
        let funded = request.sign(&key);
        assert_eq!(funded.gas_limit, plain.intrinsic_gas + 100_000);
    }
}
