use alloy_primitives::{Address, B256, Bytes, U64, U256, keccak256};
use base_common_pq::PqScheme;
use base_pq_playground_wasm::{
    BaseTxSigner, Eip1559Request, PlaygroundCall, PlaygroundKey, PlaygroundScheme,
};
use base_precompile_abi::{ACTIVATION_REGISTRY_ADDRESS, ActivationFeature};
use eyre::{Result, ensure, eyre};
use serde_json::{Value, json};
use tokio::time::{Duration, sleep, timeout};

use crate::{Cli, Report, Rpc, Step};

/// Trips the `secp256k1` and `ecrecover` tripwire on a live devnet (`docs/pq/SPEC.md`, section 8.3)
/// as the activation admin, then checks its effects one block later.
#[derive(Debug)]
pub struct Tripwire {
    rpc: Rpc,
    admin: PlaygroundKey,
    funder: PlaygroundKey,
}

impl Tripwire {
    /// The `ecrecover` precompile.
    pub const ECRECOVER: Address = Address::with_last_byte(1);
    /// Execution gas of the admin's `activate` call.
    pub const ACTIVATE_EXECUTION_GAS: u64 = 100_000;
    /// Balance the admin is topped up to before it pays for the activation and the PQ check.
    pub const ADMIN_FUND_WEI: u64 = 100_000_000_000_000_000;
    /// Gas limit of the secp256k1 transfer that must be refused. Fixed, because gas estimation of a
    /// secp256k1 transaction may itself be refused once the tripwire is active.
    pub const TRANSFER_GAS: u64 = 21_000;
    /// How long to wait for the block after the activation.
    pub const NEXT_BLOCK_TIMEOUT: Duration = Duration::from_secs(60);
    /// The pool's message for `TxAuthError::Secp256k1Disabled`.
    pub const SECP256K1_DISABLED: &'static str = "secp256k1 authentication is disabled";

    /// Checks the keys: `admin` is the activation admin and `funder` a funded secp256k1 key.
    pub fn new(rpc: Rpc, admin: PlaygroundKey, funder: PlaygroundKey) -> Result<Self> {
        funder.secp256k1()?;
        Ok(Self { rpc, admin, funder })
    }

    /// `selector(signature) || feature`, a call taking the tripwire's feature id.
    pub fn feature_call(signature: &str) -> Bytes {
        [&keccak256(signature)[..4], ActivationFeature::Secp256k1Tripwire.id().as_slice()]
            .concat()
            .into()
    }

    /// `hash || v(32) || r || s`: `ecrecover` input recovering `key`'s address while secp256k1 is
    /// enabled.
    pub fn ecrecover_input(key: &PlaygroundKey, hash: B256) -> Bytes {
        let signature = key.sign(&hash);
        let (rs, v) = signature.split_at(64);
        [hash.as_slice(), B256::with_last_byte(v[0]).as_slice(), rs].concat().into()
    }

    /// Runs every step, emitting one JSON line each, and fails if any step failed.
    pub async fn run(&self) -> Result<()> {
        let mut report = Report::default();
        let ecrecover_input = Self::ecrecover_input(&self.funder, B256::repeat_byte(0x84));

        let mut step = Step::new("Read tripwire latch");
        let active = self.is_active().await;
        let already_active = matches!(active, Ok(true));
        report.push(step, active.map(|active| json!({"activated": active})));

        if !already_active {
            step = Step::new("ecrecover recovers before the tripwire");
            let result = self.ecrecover(&ecrecover_input).await.and_then(|output| {
                ensure!(
                    output.len() == 32 && output[12..] == self.funder.address()[..],
                    "ecrecover returned {output}"
                );
                Ok(json!({"recovered": self.funder.address()}))
            });
            report.push(step, result);

            step = Step::new("Fund activation admin");
            let result = self.fund_admin(&mut step).await;
            report.push(step, result);

            step = Step::new("Activate Secp256k1Tripwire");
            let result = self.activate(&mut step).await;
            report.push(step, result);
        }

        step = Step::new("ecrecover returns empty output");
        let result = self.ecrecover(&ecrecover_input).await.and_then(|output| {
            ensure!(output.is_empty(), "ecrecover returned {output}");
            Ok(json!({"output": output}))
        });
        report.push(step, result);

        step = Step::new("deactivate reverts");
        let call = json!({
            "from": self.admin.address(),
            "to": ACTIVATION_REGISTRY_ADDRESS,
            "data": Self::feature_call("deactivate(bytes32)"),
        });
        let result = self
            .rpc
            .expect_error("eth_call", json!([call, "latest"]), "revert")
            .await
            .map(|error| json!({"rpc_error": error}));
        report.push(step, result);

        step = Step::new("secp256k1 transaction rejected");
        let result = self.reject_secp256k1(&mut step).await;
        report.push(step, result);

        step = Step::new("Falcon-512 transaction succeeds");
        let result = self.falcon_transfer(&mut step).await;
        report.push(step, result);

        report.complete(None)
    }

    async fn is_active(&self) -> Result<bool> {
        let call = json!({
            "to": ACTIVATION_REGISTRY_ADDRESS,
            "data": Self::feature_call("isActivated(bytes32)"),
        });
        let output: Bytes = self.rpc.request("eth_call", json!([call, "latest"])).await?;
        ensure!(output.len() == 32, "isActivated returned {output}");
        Ok(output[31] == 1)
    }

    async fn ecrecover(&self, input: &Bytes) -> Result<Bytes> {
        self.rpc
            .request("eth_call", json!([{"to": Self::ECRECOVER, "data": input}, "latest"]))
            .await
    }

    async fn fund_admin(&self, step: &mut Step) -> Result<Value> {
        let admin = self.admin.address();
        let balance: U256 = self.rpc.request("eth_getBalance", json!([admin, "latest"])).await?;
        let target = U256::from(Self::ADMIN_FUND_WEI);
        if balance >= target {
            return Ok(json!({"admin": admin, "balance": balance, "funded_wei": 0}));
        }
        let value = target - balance;
        let tx = self
            .rpc
            .eip1559_request(&self.funder, Some(admin), value, Bytes::new())
            .await?
            .sign(&self.funder)?;
        step.submit_eip1559(&self.rpc, tx).await?;
        Ok(json!({"admin": admin, "funded_wei": value}))
    }

    /// Activates the latch, then waits for the next block, the first it applies to.
    async fn activate(&self, step: &mut Step) -> Result<Value> {
        let call = PlaygroundCall {
            to: ACTIVATION_REGISTRY_ADDRESS,
            value: U256::ZERO,
            data: Self::feature_call("activate(bytes32)"),
        };
        let request =
            self.rpc.base_request(self.admin.address(), call, Self::ACTIVATE_EXECUTION_GAS).await?;
        let receipt = step.submit_base(&self.rpc, request.sign(&self.admin)).await?;
        let activated_in: u64 = receipt.block_number.to();
        timeout(Self::NEXT_BLOCK_TIMEOUT, async {
            while self.rpc.request::<U64>("eth_blockNumber", json!([])).await?.to::<u64>()
                <= activated_in
            {
                sleep(Duration::from_millis(500)).await;
            }
            Result::<()>::Ok(())
        })
        .await
        .map_err(|_| eyre!("no block after the activation block {activated_in}"))??;
        Ok(json!({"admin": self.admin.address(), "activated_in_block": activated_in}))
    }

    async fn reject_secp256k1(&self, step: &mut Step) -> Result<Value> {
        let (nonce, max_fee_per_gas, max_priority_fee_per_gas) =
            self.rpc.quote(self.funder.address()).await?;
        let request = Eip1559Request {
            chain_id: self.rpc.chain_id,
            nonce,
            max_fee_per_gas,
            max_priority_fee_per_gas,
            gas_limit: Self::TRANSFER_GAS,
            to: Some(self.funder.address()),
            value: U256::from(1),
            data: Bytes::new(),
        };
        step.reject_eip1559(&self.rpc, request.sign(&self.funder)?, Self::SECP256K1_DISABLED).await
    }

    /// A fresh Falcon-512 key sends a zero-value transfer, paid by the admin: the key needs no
    /// balance, which no secp256k1 transfer could give it any more.
    async fn falcon_transfer(&self, step: &mut Step) -> Result<Value> {
        let falcon =
            PlaygroundKey::from_seed(PlaygroundScheme::Pq(PqScheme::Falcon512), Cli::random()?.0)?;
        let call =
            PlaygroundCall { to: self.admin.address(), value: U256::ZERO, data: Bytes::new() };
        let request = self.rpc.base_request(falcon.address(), call, 0).await?;
        let signed =
            request.sign_with(BaseTxSigner::Key(&falcon), Some(BaseTxSigner::Key(&self.admin)))?;
        step.submit_base(&self.rpc, signed).await?;
        Ok(json!({"sender": falcon.address(), "payer": self.admin.address()}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_calls_carry_the_registry_selector_and_the_tripwire_id() {
        let activate = Tripwire::feature_call("activate(bytes32)");
        assert_eq!(activate.len(), 36);
        assert_eq!(&activate[4..], ActivationFeature::Secp256k1Tripwire.id().as_slice());
        assert_eq!(
            ActivationFeature::Secp256k1Tripwire.id(),
            keccak256("base.pq.secp256k1_tripwire")
        );
        assert_ne!(activate[..4], Tripwire::feature_call("deactivate(bytes32)")[..4]);
    }

    #[test]
    fn ecrecover_input_is_hash_then_v_word_then_r_and_s() {
        let key = PlaygroundKey::from_seed(PlaygroundScheme::Secp256k1, [7; 32]).unwrap();
        let hash = B256::repeat_byte(9);
        let input = Tripwire::ecrecover_input(&key, hash);
        assert_eq!(input.len(), 128);
        assert_eq!(&input[..32], hash.as_slice());
        assert!(input[32..63].iter().all(|byte| *byte == 0));
        assert!(matches!(input[63], 27 | 28));
        let signature = key.sign(&hash);
        assert_eq!(&input[64..], &signature[..64]);
        assert!(key.verify(&hash, &[&input[64..], &input[63..64]].concat()));
    }
}
