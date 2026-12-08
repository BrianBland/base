use std::{collections::BTreeSet, path::Path, time::Duration};

use alloy_primitives::{Address, B256, Bytes, U64, U256, bytes};
use base_common_pq::PqScheme;
use base_pq_playground_wasm::{
    BaseTxSigner, ConfigurableAccount, MultisigSigners, PlaygroundCall, PlaygroundError,
    PlaygroundKey, PlaygroundKeyRegistry, PlaygroundScheme, PqMultisig,
};
use eyre::{Result, WrapErr, ensure, eyre};
use serde_json::{Value, json};
use tokio::time::{Instant, sleep, timeout};
use url::Url;

use crate::{Cli, Report, Rpc, Step};

macro_rules! check {
    ($report:expr, $label:expr, $step:ident, $body:block) => {{
        let mut check_step = Step::new($label);
        let $step = &mut check_step;
        let result = async $body.await;
        $report.push(check_step, result);
    }};
}

/// Live devnet workflow with fresh keys and a report of independent checks.
#[derive(Debug)]
pub struct Runner {
    rpc: Rpc,
    funder: PlaygroundKey,
    k1: PlaygroundKey,
    /// One key per scheme of [`PqScheme::ALL`], in that order.
    pq: Vec<PlaygroundKey>,
    transfer: PlaygroundCall,
}

impl Runner {
    const FUND_WEI: u64 = 100_000_000_000_000_000;
    const ACTIVATION_TIMEOUT: Duration = Duration::from_secs(180);
    const FOLLOWER_TIMEOUT: Duration = Duration::from_secs(60);
    const FOLLOWER_BLOCK_TOLERANCE: u64 = 3;
    const UPDATE_EXECUTION_GAS: u64 = 50_000;
    const BLOCK_TIME_WINDOW: u64 = 100;
    const NAMED_K1_AUTH_BYTES: usize = 85;
    /// The pool's message for `TxAuthError::KeyNotRegistered`, its `Display` text.
    const KEY_NOT_REGISTERED: &str = "no public key is registered";

    /// Prepares fresh account keys for this run.
    pub fn new(rpc: Rpc, funder: PlaygroundKey) -> Result<Self> {
        funder.secp256k1()?;
        let to = Address::from_slice(&Cli::random()?[12..]);
        Ok(Self {
            rpc,
            funder,
            k1: Self::fresh(PlaygroundScheme::Secp256k1)?,
            pq: PqScheme::ALL
                .into_iter()
                .map(|scheme| Self::fresh(PlaygroundScheme::Pq(scheme)))
                .collect::<Result<_>>()?,
            transfer: PlaygroundCall { to, value: U256::from(1), data: Bytes::new() },
        })
    }

    /// Runs all steps in order, writing the optional Markdown report even when a check fails.
    pub async fn run(
        &self,
        follower: Option<&Url>,
        allow_chain_id: Option<u64>,
        out: Option<&Path>,
    ) -> Result<()> {
        let mut report = Report::default();
        let rpc = &self.rpc;
        let pq_keys: Vec<_> = self.pq.iter().map(|key| (key.scheme().label(), key)).collect();
        // The Solidity and native 2-of-2 steps run for the schemes the contract accepts, so the two
        // account kinds are compared like for like; the M-of-N steps cover the other schemes.
        let two_of_two: Vec<_> = pq_keys
            .iter()
            .copied()
            .filter(|(_, key)| {
                key.pq().is_ok_and(|pq| PqMultisig::PQ_OWNER_SCHEMES.contains(&pq.scheme()))
            })
            .collect();
        check!(report, "Wait for PQ activation", _step, { self.await_activation().await });

        for &(name, key) in pq_keys.iter().chain(&[("secp256k1", &self.k1)]) {
            check!(report, format!("Fund {name}"), step, { self.fund(step, key.address()).await });
        }
        check!(report, "EIP-1559 baseline", step, {
            let tx = rpc
                .eip1559_request(
                    &self.k1,
                    Some(self.transfer.to),
                    self.transfer.value,
                    Bytes::new(),
                )
                .await?
                .sign(&self.k1)?;
            step.submit_eip1559(rpc, tx).await?;
            Ok(json!({"sender": self.k1.address()}))
        });
        check!(report, "Bare secp256k1 Base baseline", step, {
            self.send_base(step, BaseTxSigner::Key(&self.k1), None, self.transfer.clone(), 0).await
        });
        for &(name, key) in &pq_keys {
            check!(report, format!("{name} transfer"), step, {
                self.send_base(step, BaseTxSigner::Key(key), None, self.transfer.clone(), 0).await
            });
        }
        for &(name, key) in &pq_keys {
            check!(report, format!("{name} named payer"), step, {
                self.send_base(
                    step,
                    BaseTxSigner::Key(&self.k1),
                    Some(BaseTxSigner::Key(key)),
                    self.transfer.clone(),
                    0,
                )
                .await
            });
        }
        for &(name, key) in &pq_keys {
            check!(report, format!("{name} corrupted signature rejected"), step, {
                let tx = rpc
                    .base_request(key.address(), self.transfer.clone(), 0)
                    .await?
                    .sign_corrupted_pq(key)?;
                step.reject_base(rpc, tx, "signature recovery or verification failed").await
            });
        }
        for &(name, key) in &pq_keys {
            let vector = key.precompile_input(B256::ZERO)?;
            for valid in [true, false] {
                let (to, mut data) = vector.clone();
                if !valid {
                    let mut corrupted = data.to_vec();
                    corrupted[vector.1.len() - key.signature_len()] ^= 1;
                    data = corrupted.into();
                }
                check!(
                    report,
                    format!(
                        "{name} verify precompile ({})",
                        if valid { "valid" } else { "corrupted" }
                    ),
                    _step,
                    { self.verify_precompile(to, data, valid).await }
                );
            }
        }
        for &(name, key) in &two_of_two {
            self.solidity(&mut report, name, key).await;
        }
        for &(name, key) in &two_of_two {
            self.native(&mut report, name, key).await;
        }
        self.two_of_three(&mut report).await;
        self.weighted(&mut report).await;
        self.registry(&mut report).await;
        if let Some(follower) = follower {
            check!(report, "Follower converges and exposes included transactions", _step, {
                self.follower(follower, allow_chain_id, &report).await
            });
        }
        let step = Step::new("Read chain summary");
        let summary = self.chain_summary(&report).await;
        let result = match summary {
            Ok(summary) => {
                report.chain = Some(summary);
                Ok(json!("see chain summary"))
            }
            Err(error) => Err(error),
        };
        report.push(step, result);
        report.complete(out)
    }

    fn fresh(scheme: PlaygroundScheme) -> Result<PlaygroundKey> {
        Ok(PlaygroundKey::from_seed(scheme, Cli::random()?.0)?)
    }

    fn pq(&self, scheme: PqScheme) -> &PlaygroundKey {
        self.pq
            .iter()
            .find(|key| key.scheme() == PlaygroundScheme::Pq(scheme))
            .expect("the runner holds one key per PqScheme::ALL")
    }

    async fn await_activation(&self) -> Result<Value> {
        let (to, data) = self.pq(PqScheme::Falcon512).precompile_input(B256::ZERO)?;
        let until = Instant::now() + Self::ACTIVATION_TIMEOUT;
        loop {
            let remaining = until.saturating_duration_since(Instant::now());
            let last = timeout(
                remaining,
                self.rpc.request::<Bytes>("eth_call", json!([{"to": to, "data": data}, "latest"])),
            )
            .await;
            match last {
                Ok(Ok(output)) if output.as_ref() == Rpc::VALID_SIGNATURE.as_slice() => {
                    return Ok(json!({"method": "eth_call", "precompile": to, "output": output}));
                }
                Ok(result) if Instant::now() + Duration::from_secs(1) >= until => {
                    return Err(eyre!(
                        "eth_call: Falcon-512 precompile did not activate: last result {result:?}"
                    ));
                }
                Err(_) => {
                    return Err(eyre!("eth_call: Falcon-512 precompile activation timed out"));
                }
                _ => sleep(Duration::from_secs(1)).await,
            }
        }
    }

    async fn fund(&self, step: &mut Step, address: Address) -> Result<Value> {
        let value = U256::from(Self::FUND_WEI);
        let tx = self
            .rpc
            .eip1559_request(&self.funder, Some(address), value, Bytes::new())
            .await?
            .sign(&self.funder)?;
        step.submit_eip1559(&self.rpc, tx).await?;
        Ok(json!({"funded_address": address, "funded_wei": value}))
    }

    async fn send_base(
        &self,
        step: &mut Step,
        sender: BaseTxSigner<'_>,
        payer: Option<BaseTxSigner<'_>>,
        call: PlaygroundCall,
        gas: u64,
    ) -> Result<Value> {
        let request = self.rpc.base_request(sender.address(), call, gas).await?;
        let tx = request.sign_with(sender, payer)?;
        step.submit_base(&self.rpc, tx).await?;
        Ok(json!({"sender": sender.address(), "payer": payer.map(BaseTxSigner::address)}))
    }

    async fn verify_precompile(&self, to: Address, data: Bytes, valid: bool) -> Result<Value> {
        let call = json!({"to": to, "data": data});
        let (output, gas) = tokio::try_join!(
            self.rpc.request::<Bytes>("eth_call", json!([call, "latest"])),
            self.rpc.request::<U64>("eth_estimateGas", json!([call, "latest"])),
        )?;
        let expected = if valid { Rpc::VALID_SIGNATURE.as_slice() } else { &[] };
        ensure!(output.as_ref() == expected, "eth_call: unexpected verify output {output}");
        Ok(
            json!({"precompile": to, "input_bytes": data.len(), "output": output, "gas_estimate": gas.to::<u64>()}),
        )
    }

    async fn solidity(&self, report: &mut Report, name: &str, key: &PlaygroundKey) {
        let rpc = &self.rpc;
        let mut multisig = None;
        check!(report, format!("Solidity deploy {name}"), step, {
            let init = PqMultisig::init_code(self.k1.address(), key)?;
            let signed =
                rpc.eip1559_request(&self.k1, None, U256::ZERO, init).await?.sign(&self.k1)?;
            let receipt = step.submit_eip1559(rpc, signed).await?;
            let account = receipt
                .contract_address
                .ok_or_else(|| eyre!("eth_getTransactionReceipt: missing contract address"))?;
            multisig = Some(PqMultisig { chain_id: rpc.chain_id, account });
            Ok(json!({"contract": account}))
        });
        let multisig = || multisig.ok_or_else(|| eyre!("Solidity deployment did not succeed"));
        check!(report, format!("Solidity fund {name}"), step, {
            self.fund(step, multisig()?.account).await
        });
        check!(report, format!("Solidity execute {name}"), step, {
            let account = multisig()?;
            let data = self.solidity_calldata(account, key, MultisigSigners::Both).await?;
            let signed = rpc
                .eip1559_request(&self.k1, Some(account.account), U256::ZERO, data)
                .await?
                .sign(&self.k1)?;
            step.submit_eip1559(rpc, signed).await?;
            Ok(json!({"contract": account.account}))
        });
        check!(report, format!("Solidity corrupted PQ signature reverts ({name})"), _step, {
            let account = multisig()?;
            let calldata =
                self.solidity_calldata(account, key, MultisigSigners::CorruptedPq).await?;
            let error = rpc.expect_error("eth_call", json!([{"from": self.k1.address(), "to": account.account, "data": calldata}, "latest"]), "revert").await?;
            Ok(json!({"rpc_error": error}))
        });
    }

    async fn solidity_calldata(
        &self,
        account: PqMultisig,
        key: &PlaygroundKey,
        signers: MultisigSigners,
    ) -> Result<Bytes> {
        const NONCE_SELECTOR: Bytes = bytes!("affed0e0");
        let nonce: B256 = self
            .rpc
            .request("eth_call", json!([{"to": account.account, "data": NONCE_SELECTOR}, "latest"]))
            .await?;
        Ok(account
            .execute(U256::from_be_bytes(nonce.0), &self.transfer, &self.k1, key, signers)?
            .calldata)
    }

    async fn native(&self, report: &mut Report, name: &str, key: &PlaygroundKey) {
        let owners = |key: &PlaygroundKey| vec![(self.k1.address(), 1), (key.address(), 1)];
        let account =
            Cli::random().and_then(|salt| Ok(ConfigurableAccount::derive(salt, 2, owners(key))?));
        let account =
            || account.as_ref().map_err(|error| eyre!("deriving native account failed: {error}"));
        let keys = [&self.k1, key];
        let sender = || Ok::<_, eyre::Report>(BaseTxSigner::Configurable(account()?, &keys));
        check!(report, format!("Native fund {name}"), step, {
            self.fund(step, account()?.address()).await
        });
        check!(report, format!("Native {name} config hash before first transfer"), _step, {
            self.check_config_hash(account()?, B256::ZERO).await
        });
        check!(report, format!("Native {name} first transfer"), step, {
            self.send_base(step, sender()?, None, self.transfer.clone(), 0).await
        });
        check!(report, format!("Native {name} config hash after first transfer"), _step, {
            self.check_config_hash(account()?, account()?.config().hash()).await
        });
        check!(report, format!("Native {name} one signature rejected"), step, {
            let account = account()?;
            let request =
                self.rpc.base_request(account.address(), self.transfer.clone(), 0).await?;
            let signed =
                request.sign_with(BaseTxSigner::Configurable(account, &[&self.k1]), None)?;
            step.reject_base(&self.rpc, signed, "signer weights do not reach the threshold").await
        });
        let new_key = Self::fresh(key.scheme());
        let new_key = || new_key.as_ref().map_err(|error| eyre!("key generation failed: {error}"));
        let mut next = None;
        check!(report, format!("Native {name} updateConfig"), step, {
            let (call, replacement) = account()?.update_config(2, owners(new_key()?))?;
            next = Some(replacement);
            self.send_base(step, sender()?, None, call, Self::UPDATE_EXECUTION_GAS).await
        });
        check!(report, format!("Native {name} old config rejected"), step, {
            let request =
                self.rpc.base_request(account()?.address(), self.transfer.clone(), 0).await?;
            let signed = request.sign_with(sender()?, None)?;
            step.reject_base(
                &self.rpc,
                signed,
                "configuration does not match the stored configuration hash",
            )
            .await
        });
        check!(report, format!("Native {name} new owners accepted"), step, {
            let next =
                next.as_ref().ok_or_else(|| eyre!("replacement configuration was not built"))?;
            let keys = [&self.k1, new_key()?];
            self.send_base(
                step,
                BaseTxSigner::Configurable(next, &keys),
                None,
                self.transfer.clone(),
                0,
            )
            .await
        });
    }

    /// A 2-of-3 account whose owners use three different schemes: each pair signs, one owner alone
    /// and all three are rejected.
    async fn two_of_three(&self, report: &mut Report) {
        let owners = [PqScheme::Falcon512, PqScheme::SlhDsaSha2128s, PqScheme::P521]
            .map(|scheme| self.pq(scheme));
        let account = Self::m_of_n_account(2, owners.map(|key| (key, 1)));
        let account = || {
            account.as_ref().map_err(|error| eyre!("deriving the 2-of-3 account failed: {error}"))
        };
        check!(report, "M-of-N 2-of-3 fund", step, { self.fund(step, account()?.address()).await });
        for pair in [[owners[0], owners[1]], [owners[1], owners[2]], [owners[0], owners[2]]] {
            let label = format!(
                "M-of-N 2-of-3 {} + {} accepted",
                pair[0].scheme().label(),
                pair[1].scheme().label()
            );
            check!(report, label, step, {
                self.send_base(
                    step,
                    BaseTxSigner::Configurable(account()?, &pair),
                    None,
                    self.transfer.clone(),
                    0,
                )
                .await
            });
        }
        let single = [owners[2]];
        check!(
            report,
            format!("M-of-N 2-of-3 {} alone rejected", single[0].scheme().label()),
            step,
            {
                self.reject_signers(
                    step,
                    BaseTxSigner::Configurable(account()?, &single),
                    "signer weights do not reach the threshold",
                )
                .await
            }
        );
        check!(report, "M-of-N 2-of-3 all three rejected as non-minimal", step, {
            self.reject_non_minimal(step, account()?, &owners).await
        });
    }

    /// Weights 2, 1, 1 and threshold 2: the heavy owner alone signs; heavy plus light is not minimal.
    async fn weighted(&self, report: &mut Report) {
        let heavy = &self.k1;
        let light = [self.pq(PqScheme::Falcon512), self.pq(PqScheme::P521)];
        let account = Self::m_of_n_account(2, [(heavy, 2), (light[0], 1), (light[1], 1)]);
        let account = || {
            account.as_ref().map_err(|error| eyre!("deriving the weighted account failed: {error}"))
        };
        check!(report, "M-of-N weighted 2,1,1 fund", step, {
            self.fund(step, account()?.address()).await
        });
        check!(report, "M-of-N weighted heavy owner alone accepted", step, {
            self.send_base(
                step,
                BaseTxSigner::Configurable(account()?, &[heavy]),
                None,
                self.transfer.clone(),
                0,
            )
            .await
        });
        check!(report, "M-of-N weighted heavy + light rejected as non-minimal", step, {
            self.reject_non_minimal(step, account()?, &[heavy, light[0]]).await
        });
    }

    /// The Falcon-512 key registry (spec section 3, "Registered public keys") with the funded
    /// Falcon-512 key: a signature-only transaction is refused until the key is registered, then
    /// accepted as sender and as named payer and 897 bytes smaller than the full form, which still
    /// works; registering again succeeds and leaves the entry as it was.
    async fn registry(&self, report: &mut Report) {
        let falcon = self.pq(PqScheme::Falcon512);
        let account = falcon.address();
        check!(report, "Registry: Falcon-512 signature-only rejected before registration", step, {
            let request = self.rpc.base_request(account, self.transfer.clone(), 0).await?;
            let signed = request.sign_with(BaseTxSigner::RegisteredKey(falcon), None)?;
            step.reject_base(&self.rpc, signed, Self::KEY_NOT_REGISTERED).await
        });
        check!(report, "Registry: register the Falcon-512 key", step, {
            let mut details = self.register(step, falcon).await?;
            let entry = self.rpc.registered_key(account).await?;
            ensure!(
                entry.as_ref() == Some(&falcon.public_key()),
                "eth_call registeredKey({account}): expected the registered 897-byte key, got {entry:?}"
            );
            details["registered_key_bytes"] = json!(falcon.public_key().len());
            Ok(details)
        });
        check!(report, "Registry: Falcon-512 signature-only transfer", step, {
            let request = self.rpc.base_request(account, self.transfer.clone(), 0).await?;
            let full = request.sign(falcon);
            let omitted = request.sign_with(BaseTxSigner::RegisteredKey(falcon), None)?;
            let (full_bytes, omitted_bytes) = (full.raw_len, omitted.raw_len);
            ensure!(
                full_bytes.checked_sub(omitted_bytes) == Some(falcon.public_key().len()),
                "signature-only transaction is {omitted_bytes} bytes and the same transfer in full form \
                 {full_bytes} bytes; expected exactly the 897-byte public key less"
            );
            step.submit_base(&self.rpc, omitted).await?;
            Ok(
                json!({"sender": account, "raw_bytes": omitted_bytes, "full_form_raw_bytes": full_bytes}),
            )
        });
        check!(report, "Registry: Falcon-512 full form still accepted", step, {
            self.send_base(step, BaseTxSigner::Key(falcon), None, self.transfer.clone(), 0).await
        });
        check!(report, "Registry: registering again changes nothing", step, {
            let before = self.rpc.registered_key(account).await?;
            let details = self.register(step, falcon).await?;
            let after = self.rpc.registered_key(account).await?;
            ensure!(
                before.is_some() && after == before,
                "eth_call registeredKey({account}): {before:?} before the second registration, {after:?} after"
            );
            Ok(details)
        });
        check!(report, "Registry: Falcon-512 signature-only named payer", step, {
            self.send_base(
                step,
                BaseTxSigner::Key(&self.k1),
                Some(BaseTxSigner::RegisteredKey(falcon)),
                self.transfer.clone(),
                0,
            )
            .await
        });
    }

    /// Sends the registration of `key` from its own account, requiring a successful receipt.
    async fn register(&self, step: &mut Step, key: &PlaygroundKey) -> Result<Value> {
        let call = PlaygroundKeyRegistry::register_call(key)?;
        let request = self
            .rpc
            .base_request(key.address(), call, PlaygroundKeyRegistry::REGISTER_EXECUTION_GAS)
            .await?;
        let receipt = step.submit_base(&self.rpc, request.sign(key)).await?;
        Ok(json!({"account": key.address(), "gas_used": receipt.gas_used.to::<u64>()}))
    }

    /// A fresh-salt account owned by `owners` with their weights.
    fn m_of_n_account<const N: usize>(
        threshold: u8,
        owners: [(&PlaygroundKey, u8); N],
    ) -> Result<ConfigurableAccount> {
        let owners = owners.map(|(key, weight)| (key.address(), weight)).to_vec();
        Ok(ConfigurableAccount::derive(Cli::random()?, threshold, owners)?)
    }

    /// Requires the node to reject a transfer signed by `signer` for `reason`.
    async fn reject_signers(
        &self,
        step: &mut Step,
        signer: BaseTxSigner<'_>,
        reason: &str,
    ) -> Result<Value> {
        let request = self.rpc.base_request(signer.address(), self.transfer.clone(), 0).await?;
        step.reject_base(&self.rpc, request.sign_with(signer, None)?, reason).await
    }

    /// Requires the playground crate to refuse signing with the non-minimal `signers`, and the node
    /// to reject the transaction when it is built anyway.
    async fn reject_non_minimal(
        &self,
        step: &mut Step,
        account: &ConfigurableAccount,
        signers: &[&PlaygroundKey],
    ) -> Result<Value> {
        let request = self.rpc.base_request(account.address(), self.transfer.clone(), 0).await?;
        match request.sign_with(BaseTxSigner::Configurable(account, signers), None) {
            Err(PlaygroundError::NonMinimalSigners(_)) => {}
            Ok(_) => return Err(eyre!("the playground crate signed a non-minimal signer set")),
            Err(error) => {
                return Err(eyre!("expected a non-minimal signer refusal, got: {error}"));
            }
        }
        let signed =
            request.sign_with(BaseTxSigner::ConfigurableNonMinimal(account, signers), None)?;
        step.reject_base(&self.rpc, signed, "superfluous signature").await
    }

    async fn check_config_hash(
        &self,
        account: &ConfigurableAccount,
        expected: B256,
    ) -> Result<Value> {
        let call = account.get_config_hash();
        let hash: B256 = self
            .rpc
            .request("eth_call", json!([{"to": call.to, "data": call.data}, "latest"]))
            .await?;
        ensure!(hash == expected, "eth_call getConfigHash: expected {expected}, got {hash}");
        Ok(json!({"account": account.address(), "config_hash": hash}))
    }

    async fn follower(
        &self,
        url: &Url,
        allow_chain_id: Option<u64>,
        report: &Report,
    ) -> Result<Value> {
        let follower = Rpc::connect(url, allow_chain_id).await?;
        ensure!(
            follower.chain_id == self.rpc.chain_id,
            "eth_chainId: follower and builder disagree"
        );
        let mut last_error = None;
        let outcome = timeout(Self::FOLLOWER_TIMEOUT, async {
            loop {
                match self.check_follower(&follower, report).await {
                    Ok(value) => return value,
                    Err(error) => last_error = Some(error),
                }
                sleep(Duration::from_secs(1)).await;
            }
        })
        .await;
        outcome.wrap_err_with(|| {
            last_error.map_or_else(
                || "follower did not converge".into(),
                |error| format!("follower did not converge: {error:#}"),
            )
        })
    }

    async fn check_follower(&self, follower: &Rpc, report: &Report) -> Result<Value> {
        let (builder_block, follower_block) =
            tokio::try_join!(self.rpc.block(json!("latest")), follower.block(json!("latest")))?;
        let builder_number = builder_block.number.to::<u64>();
        let follower_number = follower_block.number.to::<u64>();
        ensure!(
            builder_number.abs_diff(follower_number) <= Self::FOLLOWER_BLOCK_TOLERANCE,
            "eth_getBlockByNumber: builder at {builder_number}, follower at {follower_number}"
        );
        let height = builder_number.min(follower_number);
        let number = json!(U64::from(height));
        let (builder, replica) =
            tokio::try_join!(self.rpc.block(number.clone()), follower.block(number))?;
        ensure!(
            builder.hash == replica.hash,
            "eth_getBlockByNumber: block hashes differ at {height}"
        );
        let mut transactions = 0;
        for tx in report
            .steps
            .iter()
            .filter_map(|step| step.transaction.as_ref())
            .filter(|tx| tx.block_hash.is_some())
        {
            let result: Option<Value> =
                follower.request("eth_getTransactionByHash", json!([tx.hash])).await?;
            let result = result
                .ok_or_else(|| eyre!("eth_getTransactionByHash: follower missing {}", tx.hash))?;
            ensure!(
                result["hash"] == json!(tx.hash) && result["blockHash"] == json!(tx.block_hash),
                "eth_getTransactionByHash: follower transaction {} is not in builder block {:?}",
                tx.hash,
                tx.block_hash
            );
            transactions += 1;
        }
        Ok(
            json!({"builder_height": builder_number, "follower_height": follower_number, "common_height": height,
            "common_block_hash": builder.hash, "transactions_checked": transactions}),
        )
    }

    async fn chain_summary(&self, report: &Report) -> Result<Value> {
        let rpc = &self.rpc;
        let latest = rpc.block(json!("latest")).await?;
        let height = latest.number.to::<u64>();
        let start = height.saturating_sub(Self::BLOCK_TIME_WINDOW);
        let earlier = rpc.block(json!(U64::from(start))).await?;
        let elapsed = latest
            .timestamp
            .to::<u64>()
            .checked_sub(earlier.timestamp.to())
            .ok_or_else(|| eyre!("eth_getBlockByNumber: timestamps went backwards"))?;
        let intervals = height - start;
        let sample_count = u32::try_from(intervals)?;
        let average = (sample_count > 0)
            .then(|| Duration::from_secs(elapsed).as_secs_f64() / f64::from(sample_count));
        let heights: BTreeSet<_> = report
            .steps
            .iter()
            .filter_map(|step| {
                let tx = step.transaction.as_ref()?;
                let uses_pq = tx.sender_auth_bytes.unwrap_or_default() > Self::NAMED_K1_AUTH_BYTES
                    || tx.payer_auth_bytes.unwrap_or_default() > Self::NAMED_K1_AUTH_BYTES
                    || step.step.starts_with("Solidity execute ");
                uses_pq.then_some(tx.block_number).flatten()
            })
            .collect();
        let mut blocks = Vec::new();
        for height in heights {
            let block = rpc.block(json!(U64::from(height))).await?;
            blocks.push(json!({"number": height, "hash": block.hash, "transaction_count": block.transactions.len(), "size_bytes": block.size.to::<u64>()}));
        }
        Ok(
            json!({"chain_id": rpc.chain_id, "latest_block": height, "latest_timestamp_unix_s": latest.timestamp.to::<u64>(),
            "average_block_time_s": average, "block_intervals_sampled": intervals, "pq_transaction_blocks": blocks}),
        )
    }
}
