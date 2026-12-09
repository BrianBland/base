use alloy_primitives::{Address, B256, Bytes, U64, U256, keccak256};
use alloy_sol_types::{SolCall, SolError};
use base_common_pq::PqScheme;
use base_pq_playground_wasm::{
    BaseTxSigner, Eip1559Request, PlaygroundCall, PlaygroundKey, PlaygroundScheme,
};
use base_precompile_abi::{ACTIVATION_REGISTRY_ADDRESS, ActivationFeature, IActivationRegistry};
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
        ensure!(
            matches!(admin.scheme().name(), "falcon512" | "leansphincs" | "slh-dsa-sha2-128s"),
            "admin key must use a post-quantum scheme (falcon512, leansphincs, or slh-dsa-sha2-128s)"
        );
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

    /// Runs every step, emitting one JSON line each, and fails if any step failed. Before the
    /// latch is tripped, a failed preflight step (reading the latch, matching the registry's
    /// admin, or `ecrecover` still recovering) stops the run before anything is funded or sent.
    pub async fn run(&self) -> Result<()> {
        let mut report = Report::default();
        let ecrecover_input = Self::ecrecover_input(&self.funder, B256::repeat_byte(0x84));

        let mut step = Step::new("Read tripwire latch");
        let active = self.is_active().await;
        let already_active = match &active {
            Ok(active) => *active,
            Err(_) => {
                report.push(step, active.map(|active| json!({"activated": active})));
                return report.complete(None);
            }
        };
        report.push(step, active.map(|active| json!({"activated": active})));

        if !already_active {
            step = Step::new("Admin key is the activation admin");
            let result = self.check_admin().await;
            let failed = result.is_err();
            report.push(step, result);
            if failed {
                return report.complete(None);
            }

            step = Step::new("ecrecover recovers before the tripwire");
            let result = self.ecrecover(&ecrecover_input).await.and_then(|output| {
                ensure!(
                    output.len() == 32 && output[12..] == self.funder.address()[..],
                    "ecrecover returned {output}"
                );
                Ok(json!({"recovered": self.funder.address()}))
            });
            let failed = result.is_err();
            report.push(step, result);
            if failed {
                return report.complete(None);
            }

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
            .expect_revert(
                "eth_call",
                json!([call, "latest"]),
                IActivationRegistry::IrreversibleFeature::SELECTOR,
            )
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

    /// Requires the registry's `admin()` to be the admin key's address, so a wrong seed fails
    /// before it is funded.
    async fn check_admin(&self) -> Result<Value> {
        let call = json!({
            "to": ACTIVATION_REGISTRY_ADDRESS,
            "data": Bytes::from(IActivationRegistry::adminCall {}.abi_encode()),
        });
        let output: Bytes = self.rpc.request("eth_call", json!([call, "latest"])).await?;
        let admin = IActivationRegistry::adminCall::abi_decode_returns(&output)
            .map_err(|error| eyre!("admin() returned {output}: {error}"))?;
        ensure!(
            admin == self.admin.address(),
            "the activation admin is {admin}, not the admin key's address {}",
            self.admin.address()
        );
        Ok(json!({"admin": admin}))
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
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use axum::{Json, Router, routing::post};
    use base_pq_playground_wasm::PlaygroundScheme;
    use tokio::net::TcpListener;

    use super::*;

    /// A devnet RPC answering the registry's `isActivated` with `latch` (an RPC error if `None`)
    /// and `admin` with `admin`, reverting `deactivate` with `IrreversibleFeature` and every other
    /// registry call with `0xdeadbeef`. The returned counter counts requests beyond the read-only
    /// preflight (`eth_chainId` and `eth_call`), such as the balance read that starts funding.
    async fn devnet(latch: Option<bool>, admin: Address) -> (Rpc, Arc<AtomicUsize>) {
        let beyond_preflight = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&beyond_preflight);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        let app = Router::new().route("/", post(move |Json(request): Json<Value>| {
            let counter = Arc::clone(&counter);
            async move {
                let mut response = json!({"jsonrpc": "2.0", "id": request["id"]});
                let data: Bytes =
                    serde_json::from_value(request["params"][0]["data"].clone()).unwrap_or_default();
                let selector = data.get(..4).unwrap_or_default();
                let revert = |data: Bytes| json!({"code": 3, "message": "execution reverted", "data": data});
                match request["method"].as_str().unwrap() {
                    "eth_chainId" => response["result"] = json!(U64::from(Rpc::DEVNET)),
                    "eth_call" if selector == IActivationRegistry::isActivatedCall::SELECTOR => {
                        match latch {
                            Some(active) => response["result"] = json!(B256::with_last_byte(active.into())),
                            None => response["error"] = json!({"code": -32000, "message": "header not found"}),
                        }
                    }
                    "eth_call" if selector == IActivationRegistry::adminCall::SELECTOR => {
                        response["result"] = json!(admin.into_word());
                    }
                    "eth_call" if selector == IActivationRegistry::deactivateCall::SELECTOR => {
                        let error = IActivationRegistry::IrreversibleFeature {
                            feature: ActivationFeature::Secp256k1Tripwire.id(),
                        };
                        response["error"] = revert(error.abi_encode().into());
                    }
                    "eth_call" => response["error"] = revert(Bytes::from_static(&[0xde, 0xad, 0xbe, 0xef])),
                    _ => {
                        counter.fetch_add(1, Ordering::SeqCst);
                        response["error"] = json!({"code": -32601, "message": "unsupported"});
                    }
                }
                Json(response)
            }
        }));
        tokio::spawn(async move { axum::serve(listener, app).await });
        (Rpc::connect(&url, None).await.unwrap(), beyond_preflight)
    }

    fn keys() -> (PlaygroundKey, PlaygroundKey) {
        (
            PlaygroundKey::from_seed(PlaygroundScheme::Pq(PqScheme::Falcon512), [5; 32]).unwrap(),
            PlaygroundKey::from_seed(PlaygroundScheme::Secp256k1, [6; 32]).unwrap(),
        )
    }

    #[tokio::test]
    async fn an_unreadable_latch_stops_the_run_before_funding() {
        let (admin, funder) = keys();
        let (rpc, beyond_preflight) = devnet(None, admin.address()).await;
        assert!(Tripwire::new(rpc, admin, funder).unwrap().run().await.is_err());
        assert_eq!(beyond_preflight.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_key_that_is_not_the_activation_admin_stops_the_run_before_funding() {
        let (admin, funder) = keys();
        let (rpc, beyond_preflight) = devnet(Some(false), Address::repeat_byte(0xad)).await;
        let tripwire = Tripwire::new(rpc, admin, funder).unwrap();
        let error = tripwire.check_admin().await.unwrap_err().to_string();
        assert!(error.contains("not the admin key's address"), "{error}");
        assert!(tripwire.run().await.is_err());
        assert_eq!(beyond_preflight.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn only_an_irreversible_feature_revert_counts_as_deactivate_reverting() {
        let (admin, _) = keys();
        let (rpc, _) = devnet(Some(true), admin.address()).await;
        let call =
            |data: Bytes| json!([{"to": ACTIVATION_REGISTRY_ADDRESS, "data": data}, "latest"]);
        let selector = IActivationRegistry::IrreversibleFeature::SELECTOR;
        let deactivate = Tripwire::feature_call("deactivate(bytes32)");
        assert!(rpc.expect_revert("eth_call", call(deactivate), selector).await.is_ok());
        let other = Tripwire::feature_call("checkActivated(bytes32)");
        assert!(rpc.expect_revert("eth_call", call(other), selector).await.is_err());
    }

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
