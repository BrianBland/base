use alloy_primitives::{Address, B256, Bytes, U256, hex, keccak256};
use alloy_sol_types::{SolCall, SolValue, sol};
use base_common_pq::PqScheme;
use serde::{Deserialize, Serialize};

use crate::{PlaygroundCall, PlaygroundError, PlaygroundKey};

sol! {
    function execute(address to, uint256 value, bytes data, bytes k1Signature, bytes pqPublicKey, bytes pqSignature)
        external returns (bytes);
}

/// Creation bytecode of `PqMultisigAccount`, shared with the node's EVM tests so the playground deploys
/// exactly the contract they exercise.
const INIT_CODE: &str =
    include_str!("../../../../crates/common/evm2/tests/fixtures/pq_multisig_account.hex");

/// Which owners sign a 2-of-2 call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MultisigSigners {
    /// Both owners: the call succeeds.
    Both,
    /// Both sign, then one bit of the PQ signature is flipped.
    CorruptedPq,
    /// Only the secp256k1 owner: the PQ signature is zeroed and the call reverts.
    K1,
    /// Only the PQ owner: the secp256k1 signature is zeroed and the call reverts.
    Pq,
}

/// A deployed `PqMultisigAccount` (spec section 4, "Solidity account").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PqMultisig {
    /// Chain id the account signs over.
    pub chain_id: u64,
    /// The account contract.
    pub account: Address,
}

/// The digest, signatures and calldata of one 2-of-2 call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MultisigExecution {
    /// `keccak256(abi.encode(chainid, account, nonce, to, value, keccak256(data)))`.
    pub digest: B256,
    /// secp256k1 owner signature, `r || s || v`.
    pub k1_signature: Bytes,
    /// PQ owner signature.
    pub pq_signature: Bytes,
    /// `execute(to, value, data, k1Signature, pqPublicKey, pqSignature)` calldata.
    pub calldata: Bytes,
}

impl PqMultisig {
    /// The schemes whose verify precompile the contract's constructor accepts for its PQ owner.
    pub const PQ_OWNER_SCHEMES: [PqScheme; 2] = [PqScheme::Falcon512, PqScheme::LeanSphincs];

    /// Creation code deploying an account owned by `k1_owner` and the PQ key `pq_owner`.
    ///
    /// # Errors
    /// [`PlaygroundError::WrongScheme`] when `pq_owner` is not of a [`Self::PQ_OWNER_SCHEMES`]
    /// scheme.
    pub fn init_code(
        k1_owner: Address,
        pq_owner: &PlaygroundKey,
    ) -> Result<Bytes, PlaygroundError> {
        let pq = pq_owner.pq()?;
        if !Self::PQ_OWNER_SCHEMES.contains(&pq.scheme()) {
            return Err(PlaygroundError::WrongScheme(pq_owner.scheme()));
        }
        let code = hex::decode(INIT_CODE.trim()).expect("the fixture is hex");
        let args = (k1_owner, pq.scheme().authenticator(), pq.address()).abi_encode();
        Ok([code, args].concat().into())
    }

    /// The digest both owners sign for `call` at account nonce `nonce`.
    pub fn digest(&self, nonce: U256, call: &PlaygroundCall) -> B256 {
        keccak256(
            (
                U256::from(self.chain_id),
                self.account,
                nonce,
                call.to,
                call.value,
                keccak256(&call.data),
            )
                .abi_encode(),
        )
    }

    /// Signs `call` with the owners selected by `signers` and encodes the `execute` calldata. A missing
    /// signature is all zero bytes of the right length.
    ///
    /// # Errors
    /// [`PlaygroundError::WrongScheme`] when `k1` is not secp256k1 or `pq` is not PQ.
    pub fn execute(
        &self,
        nonce: U256,
        call: &PlaygroundCall,
        k1: &PlaygroundKey,
        pq: &PlaygroundKey,
        signers: MultisigSigners,
    ) -> Result<MultisigExecution, PlaygroundError> {
        k1.secp256k1()?;
        let pq_signer = pq.pq()?;
        let digest = self.digest(nonce, call);
        let k1_signature = if signers == MultisigSigners::Pq {
            vec![0; k1.signature_len()].into()
        } else {
            k1.sign(&digest)
        };
        let pq_signature = if signers == MultisigSigners::K1 {
            vec![0; pq.signature_len()].into()
        } else {
            pq.sign(&digest)
        };
        let pq_signature = if signers == MultisigSigners::CorruptedPq {
            let mut bytes = pq_signature.to_vec();
            bytes[0] ^= 1;
            bytes.into()
        } else {
            pq_signature
        };
        let calldata = executeCall {
            to: call.to,
            value: call.value,
            data: call.data.clone(),
            k1Signature: k1_signature.clone(),
            pqPublicKey: Bytes::copy_from_slice(pq_signer.public_key()),
            pqSignature: pq_signature.clone(),
        }
        .abi_encode()
        .into();
        Ok(MultisigExecution { digest, k1_signature, pq_signature, calldata })
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::{TxKind, hex};
    use base_common_evm::{BaseSpecId, BaseTransaction, Builder, DefaultBase, L1BlockInfo};
    use base_common_genesis::RollupConfig;
    use revm::{
        ExecuteCommitEvm,
        bytecode::Bytecode,
        context::{CfgEnv, Context, TxEnv},
        database::InMemoryDB,
        state::AccountInfo,
    };

    use super::*;
    use crate::PlaygroundScheme;

    const RELAYER: Address = Address::repeat_byte(0x11);
    const TARGET: Address = Address::repeat_byte(0x22);
    const CHAIN_ID: u64 = 1;

    fn tx(nonce: u64, kind: TxKind, data: Bytes) -> BaseTransaction<TxEnv> {
        let base = TxEnv::builder()
            .caller(RELAYER)
            .chain_id(Some(CHAIN_ID))
            .nonce(nonce)
            .kind(kind)
            .data(data)
            .gas_limit(2_000_000);
        let mut tx = BaseTransaction::builder().base(base).build_fill();
        tx.enveloped_tx = Some(Bytes::from_static(&[0x02]));
        tx
    }

    /// Deploys the module's init code on the Base revm engine at Zenith and runs its calldata, as
    /// `crates/common/evm2/tests/pq_multisig.rs` does for the contract itself.
    #[test]
    fn contract_accepts_both_signatures_and_rejects_either_alone() {
        let mut config = RollupConfig::default();
        config.upgrades.base.everest = Some(0);
        config.upgrades.base.zenith = Some(0);
        let k1 = PlaygroundKey::from_seed(PlaygroundScheme::Secp256k1, [7; 32]).unwrap();
        let pq =
            PlaygroundKey::from_seed(PlaygroundScheme::Pq(PqScheme::Falcon512), [42; 32]).unwrap();
        let multisig = PqMultisig { chain_id: CHAIN_ID, account: RELAYER.create(0) };
        let call =
            PlaygroundCall { to: TARGET, value: U256::ZERO, data: Bytes::from_static(b"hello") };

        let mut db = InMemoryDB::default();
        // Echo calldata so the account's return value proves the target was called.
        db.insert_account_info(
            TARGET,
            AccountInfo {
                code: Some(Bytecode::new_raw(hex!("365f5f37365ff3").into())),
                ..Default::default()
            },
        );
        let mut evm = Context::base()
            .with_db(db)
            .with_chain(L1BlockInfo {
                l2_block: Some(U256::ZERO),
                operator_fee_scalar: Some(U256::ZERO),
                operator_fee_constant: Some(U256::ZERO),
                ..Default::default()
            })
            .with_cfg(
                CfgEnv::new_with_spec(BaseSpecId::from_timestamp(config, 0))
                    .with_chain_id(CHAIN_ID),
            )
            .build_base();
        let p521 =
            PlaygroundKey::from_seed(PlaygroundScheme::Pq(PqScheme::P521), [42; 32]).unwrap();
        assert!(matches!(
            PqMultisig::init_code(k1.address(), &p521),
            Err(PlaygroundError::WrongScheme(_))
        ));
        let init_code = PqMultisig::init_code(k1.address(), &pq).unwrap();
        let deployed = evm.transact_commit(tx(0, TxKind::Create, init_code)).unwrap();
        assert_eq!(deployed.created_address(), Some(multisig.account));

        for (nonce, signers) in [(1, MultisigSigners::K1), (2, MultisigSigners::Pq)] {
            let execution = multisig.execute(U256::ZERO, &call, &k1, &pq, signers).unwrap();
            let result =
                evm.transact_commit(tx(nonce, TxKind::Call(multisig.account), execution.calldata));
            assert!(!result.unwrap().is_success(), "{signers:?}");
        }
        let execution =
            multisig.execute(U256::ZERO, &call, &k1, &pq, MultisigSigners::Both).unwrap();
        assert!(pq.verify(&execution.digest, &execution.pq_signature));
        let result =
            evm.transact_commit(tx(3, TxKind::Call(multisig.account), execution.calldata)).unwrap();
        assert!(result.is_success(), "{result:?}");
        assert_eq!(executeCall::abi_decode_returns(result.output().unwrap()).unwrap(), call.data);
    }
}
