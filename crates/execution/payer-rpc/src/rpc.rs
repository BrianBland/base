//! `payer_getTerms` and `payer_sendTransaction` proxy.

use std::fmt;

use alloy_consensus::BlockHeader;
use alloy_primitives::{Address, B256};
use base_common_chains::{BaseFeature, Upgrades};
use base_common_precompiles::{
    ConfigurableAccountsStorage, NonceManagerStorage, Secp256k1Tripwire,
};
use base_execution_base_tx::TxAuthFeatures;
use base_execution_rpc::SequencerClient;
use jsonrpsee::{
    core::{RpcResult, async_trait},
    proc_macros::rpc,
    types::{ErrorCode, ErrorObjectOwned},
};
use reth_chainspec::{ChainSpecProvider, EthChainSpec};
use reth_storage_api::{BlockReaderIdExt, StateProviderFactory};
use serde_json::Value;
use tracing::{debug, warn};

use crate::{PayerChainState, PayerRejection, PayerRequestFilter, PayerTransaction};

/// Rejection returned when `payer_*` is called before Everest activates EIP-8430.
pub const PAYER_PRE_EVEREST_RPC_ERROR: &str = "payer methods require EIP-8430, which is gated \
     behind Everest; they are not accepted before Everest is active";

/// `TEMPORARILY_UNAVAILABLE` reason for a request the payer did not answer.
pub const PAYER_UNREACHABLE_RPC_ERROR: &str = "payer unreachable";

/// Payer methods exposed on the execution RPC.
///
/// `payer_signTransaction` and `payer_getSponsorshipBalance` are intentionally
/// absent, so callers receive JSON-RPC method-not-found.
#[rpc(server, namespace = "payer")]
pub trait PayerApi {
    /// Quotes token-payment terms and forwards the request upstream.
    #[method(name = "getTerms")]
    async fn get_terms(&self, request: Value) -> RpcResult<Value>;

    /// Checks a sender-signed transaction and forwards it for the payer to co-sign and submit.
    #[method(name = "sendTransaction")]
    async fn send_transaction(&self, request: Value) -> RpcResult<Value>;
}

/// Proxies payer methods to the upstream payer service.
pub struct PayerApiImpl<Provider, State> {
    provider: Provider,
    client: SequencerClient,
    state: State,
}

impl<Provider, State> fmt::Debug for PayerApiImpl<Provider, State> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PayerApiImpl").finish_non_exhaustive()
    }
}

impl<Provider, State> PayerApiImpl<Provider, State> {
    /// Creates a proxy that forwards payer methods through `client` and checks each
    /// `payer_sendTransaction` against `state`.
    pub const fn new(provider: Provider, client: SequencerClient, state: State) -> Self {
        Self { provider, client, state }
    }
}

impl<Provider, State> PayerApiImpl<Provider, State>
where
    Provider: BlockReaderIdExt + ChainSpecProvider + StateProviderFactory + Clone,
    Provider::ChainSpec: Upgrades + EthChainSpec,
    State: PayerChainState,
{
    fn chain_id(&self) -> u64 {
        self.provider.chain_spec().chain().id()
    }

    /// Rejects the call unless Everest is active at the latest block, returning
    /// that block's timestamp.
    fn check_everest(&self) -> RpcResult<u64> {
        let header = self.provider.latest_header().map_err(|error| {
            warn!(error = %error, "failed to read latest header for payer fork gate");
            PayerRejection::temporarily_unavailable("failed to resolve latest header")
        })?;
        header
            .map(|header| header.timestamp())
            .filter(|timestamp| {
                self.provider
                    .chain_spec()
                    .is_feature_active_at_timestamp(BaseFeature::Eip8430, *timestamp)
            })
            .ok_or_else(|| invalid_params(PAYER_PRE_EVEREST_RPC_ERROR))
    }

    /// Rejects a transaction the payer would reject as `INVALID_TRANSACTION`, without forwarding
    /// it: one that does not decode, does not leave a payer to co-sign, reuses a nonce, or lacks
    /// a valid sender signature. The sender's signatures or recovery proof are verified last,
    /// after the stored configuration hash, a recovered sender's code and the nonce, so a stale
    /// or inadmissible transaction buys no verification.
    ///
    /// Execution is left to the payer, which simulates before co-signing and answers a failed
    /// payment with a more specific rejection than the node could, such as
    /// `SENDER_BALANCE_INSUFFICIENT` with other offers to switch to. A nonce that cannot be read
    /// passes the transaction on, since the payer checks it too, except for a recovery, whose
    /// proof is verified only once its nonce is known to be fresh: it is refused as
    /// `TEMPORARILY_UNAVAILABLE`. A nonce-free recovery is checked against its validity window,
    /// at the latest block's whole second, and the replay record of its replay id.
    ///
    /// The sender is authenticated as at `timestamp`, the latest block's, so a
    /// post-quantum or configurable-account sender is accepted once
    /// `PqTransactionAuth` is active there, and the claim its authorization
    /// makes on its stored configuration hash is checked against the latest
    /// state.
    async fn check_transaction(&self, raw: &[u8], timestamp: u64) -> RpcResult<()> {
        let chain_spec = self.provider.chain_spec();
        let features = TxAuthFeatures {
            pq_auth: chain_spec
                .is_feature_active_at_timestamp(BaseFeature::PqTransactionAuth, timestamp),
            account_recovery: chain_spec
                .is_feature_active_at_timestamp(BaseFeature::PqAccountRecovery, timestamp),
            secp256k1_disabled: self.secp256k1_disabled(timestamp)?,
        };
        let transaction =
            PayerTransaction::decode(raw, self.chain_id(), features).map_err(|error| {
                debug!(error = %error, "rejected payer_sendTransaction transaction before forward");
                PayerRejection::invalid_transaction(error)
            })?;
        if let Some(account) = transaction.claimed_account() {
            let stored = self.stored_config_hash(account)?;
            transaction.check_sender_claim(stored).map_err(|error| {
                debug!(error = %error, "rejected payer_sendTransaction configuration before forward");
                PayerRejection::invalid_transaction(error)
            })?;
        }
        if let Some(account) = transaction.code_checked_account() {
            transaction.check_sender_code(self.code_hash(account)?).map_err(|error| {
                debug!(error = %error, "rejected payer_sendTransaction recovered sender code before forward");
                PayerRejection::invalid_transaction(error)
            })?;
        }
        let nonce_check = if let Some((sender, nonce_key)) = transaction.nonce_channel() {
            match self.state.nonce(sender, nonce_key).await {
                Ok(next) => transaction.check_nonce(next),
                Err(error) if transaction.is_recovery() => {
                    warn!(error = %error, "payer_sendTransaction recovery nonce could not be read");
                    return Err(PayerRejection::temporarily_unavailable(
                        "failed to read the nonce",
                    ));
                }
                Err(error) => {
                    warn!(error = %error, "payer_sendTransaction nonce could not be read");
                    Ok(())
                }
            }
        } else if transaction.is_recovery() {
            let replay_expiry_ms = self.replay_expiry_ms(transaction.replay_id())?;
            transaction.check_nonce_free(timestamp.saturating_mul(1_000), replay_expiry_ms)
        } else {
            Ok(())
        };
        nonce_check.map_err(|error| {
            debug!(error = %error, "rejected payer_sendTransaction nonce before forward");
            PayerRejection::invalid_transaction(error)
        })?;
        transaction.authorize_sender().map_err(|error| {
            debug!(error = %error, "rejected payer_sendTransaction sender before forward");
            PayerRejection::invalid_transaction(error)
        })
    }

    /// Whether the chain-wide `secp256k1` tripwire is tripped for the block after the latest
    /// one, at the latest block's `timestamp`, as the pool decides admission.
    fn secp256k1_disabled(&self, timestamp: u64) -> RpcResult<bool> {
        let chain_spec = self.provider.chain_spec();
        Secp256k1Tripwire::is_disabled(
            chain_spec.is_feature_active_at_timestamp(BaseFeature::PqSecp256k1Tripwire, timestamp),
            chain_spec.is_secp256k1_tripwire_scheduled_at_timestamp(timestamp),
            |address, slot| {
                self.provider
                    .latest()
                    .and_then(|state| state.storage(address, B256::from(slot)))
                    .map(Option::unwrap_or_default)
            },
        )
        .map_err(|error| {
            warn!(error = %error, "failed to read the secp256k1 tripwire for payer_sendTransaction");
            PayerRejection::temporarily_unavailable("failed to read the secp256k1 tripwire")
        })
    }

    /// `account`'s configuration hash in the latest state, zero when none is
    /// stored.
    fn stored_config_hash(&self, account: Address) -> RpcResult<B256> {
        let slot = B256::from(ConfigurableAccountsStorage::config_hash_slot(account));
        self.provider
            .latest()
            .and_then(|state| state.storage(ConfigurableAccountsStorage::ADDRESS, slot))
            .map(|stored| B256::from(stored.unwrap_or_default()))
            .map_err(|error| {
                warn!(error = %error, "failed to read the configuration hash for payer_sendTransaction");
                PayerRejection::temporarily_unavailable("failed to read the configuration hash")
            })
    }

    /// The Unix millisecond until which `replay_id` is recorded as included in the latest state,
    /// zero when it is not recorded.
    fn replay_expiry_ms(&self, replay_id: B256) -> RpcResult<u64> {
        let slot = B256::from(NonceManagerStorage::expiring_nonce_seen_slot(replay_id));
        self.provider
            .latest()
            .and_then(|state| state.storage(NonceManagerStorage::ADDRESS, slot))
            .map(|expiry| expiry.unwrap_or_default().saturating_to())
            .map_err(|error| {
                warn!(error = %error, "failed to read the replay record for payer_sendTransaction");
                PayerRejection::temporarily_unavailable("failed to read the replay record")
            })
    }

    /// `account`'s code hash in the latest state, zero when it does not exist.
    fn code_hash(&self, account: Address) -> RpcResult<B256> {
        self.provider
            .latest()
            .and_then(|state| state.basic_account(&account))
            .map(|account| account.and_then(|account| account.bytecode_hash).unwrap_or_default())
            .map_err(|error| {
                warn!(error = %error, "failed to read the sender's code for payer_sendTransaction");
                PayerRejection::temporarily_unavailable("failed to read the sender's code")
            })
    }

    /// Forwards `method`, rejecting it as `TEMPORARILY_UNAVAILABLE` when the payer does not
    /// answer. The payer's own errors pass through unchanged.
    async fn forward(&self, method: &'static str, request: &Value) -> RpcResult<Value> {
        self.client.request(method, (request,)).await.map_err(|error| {
            PayerRejection::from_upstream(&error).unwrap_or_else(|| {
                debug!(error = %error, method, "payer did not answer");
                PayerRejection::temporarily_unavailable(PAYER_UNREACHABLE_RPC_ERROR)
            })
        })
    }
}

#[async_trait]
impl<Provider, State> PayerApiServer for PayerApiImpl<Provider, State>
where
    Provider:
        BlockReaderIdExt + ChainSpecProvider + StateProviderFactory + Clone + Send + Sync + 'static,
    Provider::ChainSpec: Upgrades + EthChainSpec,
    State: PayerChainState,
{
    async fn get_terms(&self, request: Value) -> RpcResult<Value> {
        self.check_everest()?;
        PayerRequestFilter::validate_get_terms(&request, self.chain_id()).map_err(|error| {
            debug!(error = %error, "rejected payer_getTerms before forward");
            invalid_params(error)
        })?;
        self.forward("payer_getTerms", &request).await
    }

    async fn send_transaction(&self, request: Value) -> RpcResult<Value> {
        let timestamp = self.check_everest()?;
        let raw = PayerRequestFilter::validate_send_transaction(&request).map_err(|error| {
            debug!(error = %error, "rejected payer_sendTransaction before forward");
            invalid_params(error)
        })?;
        self.check_transaction(&raw, timestamp).await?;
        self.forward("payer_sendTransaction", &request).await
    }
}

fn invalid_params(error: impl ToString) -> ErrorObjectOwned {
    ErrorObjectOwned::owned(ErrorCode::InvalidParams.code(), error.to_string(), None::<()>)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use alloy_eips::Encodable2718;
    use alloy_primitives::{Bytes, U256, hex};
    use alloy_signer::SignerSync;
    use alloy_signer_local::PrivateKeySigner;
    use base_common_chains::ChainConfig;
    use base_common_consensus::{
        BasePrimitives, BaseTxEnvelope, Call, TxBase, TxBaseAccountConfig, TxBaseAccountOwner,
        TxBaseConfigAuth, TxBaseConstants, TxBaseRecoveryAuth, TxBaseSigned, TxBaseTimestampError,
    };
    use base_common_pq_recovery::test_utils::RecoveryFixture;
    use base_common_precompiles::ActivationRegistryStorage;
    use base_execution_chainspec::{BaseChainSpec, BaseChainSpecBuilder};
    use base_test_utils::build_test_genesis_everest;
    use httpmock::prelude::*;
    use reth_provider::test_utils::{ExtendedAccount, MockEthProvider};
    use serde_json::json;

    use super::*;
    use crate::{PayerTransactionError, state::MockPayerChainState};

    fn everest_provider() -> MockEthProvider<BasePrimitives, Arc<BaseChainSpec>> {
        let mut genesis = build_test_genesis_everest();
        genesis.config.chain_id = ChainConfig::mainnet().chain_id;
        MockEthProvider::<BasePrimitives>::new()
            .with_chain_spec(Arc::new(BaseChainSpec::from_genesis(genesis)))
            .with_genesis_block()
    }

    fn pre_everest_provider() -> MockEthProvider<BasePrimitives, Arc<BaseChainSpec>> {
        MockEthProvider::<BasePrimitives>::new()
            .with_chain_spec(Arc::new(
                BaseChainSpecBuilder::base_mainnet().cobalt_activated().build(),
            ))
            .with_genesis_block()
    }

    fn client(sequencer: &MockServer) -> SequencerClient {
        SequencerClient::new_http_with_headers(sequencer.base_url(), vec![]).unwrap()
    }

    fn terms_request(from_byte: u8) -> Value {
        json!({
            "chainId": "0x2105",
            "from": format!("0x{:040x}", from_byte),
            "calls": [{ "to": "0x0000000000000000000000000000000000000002" }]
        })
    }

    fn terms_response() -> Value {
        json!({
            "options": [{
                "kind": "token",
                "ttl": 60,
                "tokens": [{ "token": "native", "symbol": "ETH", "decimals": 18, "rate": "0x1" }]
            }]
        })
    }

    fn state_error(code: i32, message: &'static str) -> ErrorObjectOwned {
        ErrorObjectOwned::owned(code, message, Some("0x"))
    }

    /// State under which every nonce is unused.
    fn passing_state() -> MockPayerChainState {
        let mut state = MockPayerChainState::new();
        state.expect_nonce().returning(|_, _| Ok(U256::ZERO));
        state
    }

    /// A `payer_sendTransaction` request for an EOA-signed transaction paid by `payer`.
    fn send_request_paid_by(payer: Option<Address>) -> Value {
        let signer = PrivateKeySigner::random();
        let call = Call { to: Address::repeat_byte(0x11), value: U256::ZERO, data: Bytes::new() };
        let tx = TxBase {
            chain_id: ChainConfig::mainnet().chain_id,
            max_fee_per_gas: 1,
            gas_limit: 100_000,
            calls: vec![vec![call]],
            payer,
            ..Default::default()
        };
        let sender_auth = signer.sign_hash_sync(&tx.sender_signature_hash()).unwrap().as_bytes();
        let signed = TxBaseSigned::new(tx, Bytes::from(sender_auth.to_vec()), Bytes::new());
        json!({ "transaction": hex::encode_prefixed(BaseTxEnvelope::Base(signed).encoded_2718()) })
    }

    fn send_request() -> Value {
        send_request_paid_by(Some(Address::repeat_byte(0xaa)))
    }

    fn rejection_data(error: &ErrorObjectOwned) -> Value {
        assert_eq!(error.code(), PayerRejection::CODE);
        serde_json::from_str(error.data().expect("rejection data").get()).unwrap()
    }

    fn rpc_result(then: httpmock::Then, result: Value) {
        then.status(200)
            .header("content-type", "application/json")
            .json_body(json!({ "jsonrpc": "2.0", "id": 0, "result": result }));
    }

    /// Answers as a gateway such as proxyd does when no payer backend is healthy.
    fn gateway_payer_down(then: httpmock::Then) {
        then.status(503).header("content-type", "application/json").json_body(json!({
            "jsonrpc": "2.0",
            "id": 0,
            "error": {
                "code": -32011,
                "message": "no backend is currently healthy to serve traffic"
            }
        }));
    }

    #[tokio::test]
    async fn rejects_get_terms_before_everest_without_forwarding() {
        let sequencer = MockServer::start();
        let mock = sequencer.mock(|when, then| {
            when.method(POST).path("/");
            then.status(500);
        });
        let api = PayerApiImpl::new(
            pre_everest_provider(),
            client(&sequencer),
            MockPayerChainState::new(),
        );

        let error = api.get_terms(terms_request(1)).await.expect_err("pre-everest rejection");

        assert_eq!(error.code(), ErrorCode::InvalidParams.code());
        assert_eq!(error.message(), PAYER_PRE_EVEREST_RPC_ERROR);
        mock.assert_calls(0);
    }

    #[tokio::test]
    async fn forwards_each_get_terms() {
        let sequencer = MockServer::start();
        let mock = sequencer.mock(|when, then| {
            when.method(POST).body_includes("payer_getTerms");
            rpc_result(then, terms_response());
        });
        let api = PayerApiImpl::new(everest_provider(), client(&sequencer), passing_state());

        assert_eq!(api.get_terms(terms_request(1)).await.unwrap(), terms_response());
        assert_eq!(api.get_terms(terms_request(1)).await.unwrap(), terms_response());

        mock.assert_calls(2);
    }

    #[tokio::test]
    async fn answers_get_terms_temporarily_unavailable_when_the_payer_does_not_answer() {
        let sequencer = MockServer::start();
        sequencer.mock(|when, then| {
            when.method(POST).body_includes("payer_getTerms");
            gateway_payer_down(then);
        });
        let api = PayerApiImpl::new(everest_provider(), client(&sequencer), passing_state());

        let error = api.get_terms(terms_request(1)).await.expect_err("payer down");

        assert_eq!(rejection_data(&error)["code"], "TEMPORARILY_UNAVAILABLE");
    }

    #[tokio::test]
    async fn forwards_each_send_transaction() {
        let sequencer = MockServer::start();
        let hash = format!("0x{}", "11".repeat(32));
        let mock = sequencer.mock(|when, then| {
            when.method(POST).body_includes("payer_sendTransaction");
            rpc_result(then, json!({ "transactionHash": hash }));
        });
        let api = PayerApiImpl::new(everest_provider(), client(&sequencer), passing_state());

        let result = api.send_transaction(send_request()).await.unwrap();
        api.send_transaction(send_request()).await.unwrap();

        assert_eq!(result["transactionHash"], hash);
        mock.assert_calls(2);
    }

    #[tokio::test]
    async fn passes_the_payer_rejection_through_unchanged_whatever_its_http_status() {
        let rejection = json!({ "code": "PAYMENT_INSUFFICIENT", "reason": "rate moved" });

        for status in [200, 400, 500] {
            let sequencer = MockServer::start();
            sequencer.mock(|when, then| {
                when.method(POST).body_includes("payer_sendTransaction");
                then.status(status).header("content-type", "application/json").json_body(json!({
                    "jsonrpc": "2.0",
                    "id": 0,
                    "error": { "code": -32000, "message": "PAYER_REJECTED", "data": rejection }
                }));
            });
            let api = PayerApiImpl::new(everest_provider(), client(&sequencer), passing_state());

            let error = api.send_transaction(send_request()).await.expect_err("rejected");

            assert_eq!(rejection_data(&error), rejection, "status {status}");
        }
    }

    #[tokio::test]
    async fn answers_temporarily_unavailable_only_when_the_payer_does_not_answer() {
        let sequencer = MockServer::start();
        let mut payer_down = sequencer.mock(|when, then| {
            when.method(POST).body_includes("payer_sendTransaction");
            gateway_payer_down(then);
        });
        let api = PayerApiImpl::new(everest_provider(), client(&sequencer), passing_state());
        let error = api.send_transaction(send_request()).await.expect_err("payer down");
        assert_eq!(rejection_data(&error)["code"], "TEMPORARILY_UNAVAILABLE");
        payer_down.delete();

        let unreachable =
            SequencerClient::new_http_with_headers("http://127.0.0.1:9", vec![]).unwrap();
        let api = PayerApiImpl::new(everest_provider(), unreachable, passing_state());
        let error = api.send_transaction(send_request()).await.expect_err("unreachable");
        assert_eq!(rejection_data(&error)["code"], "TEMPORARILY_UNAVAILABLE");

        sequencer.mock(|when, then| {
            when.method(POST).body_includes("payer_sendTransaction");
            then.status(200).header("content-type", "application/json").json_body(json!({
                "jsonrpc": "2.0",
                "id": 0,
                "error": { "code": -32601, "message": "Method not found" }
            }));
        });
        let api = PayerApiImpl::new(everest_provider(), client(&sequencer), passing_state());
        let error = api.send_transaction(send_request()).await.expect_err("no payer");
        assert_eq!(error.code(), ErrorCode::MethodNotFound.code());
    }

    #[tokio::test]
    async fn rejects_a_transaction_without_a_payer_without_forwarding() {
        let sequencer = MockServer::start();
        let mock = sequencer.mock(|when, then| {
            when.method(POST);
            then.status(500);
        });
        let api =
            PayerApiImpl::new(everest_provider(), client(&sequencer), MockPayerChainState::new());

        let error = api.send_transaction(send_request_paid_by(None)).await.expect_err("no payer");

        assert_eq!(rejection_data(&error)["code"], "INVALID_TRANSACTION");
        mock.assert_calls(0);
    }

    #[tokio::test]
    async fn rejects_a_transaction_whose_nonce_was_used_without_forwarding() {
        let sequencer = MockServer::start();
        let mock = sequencer.mock(|when, then| {
            when.method(POST);
            then.status(500);
        });
        let mut state = MockPayerChainState::new();
        state.expect_nonce().returning(|_, _| Ok(U256::from(1)));
        let api = PayerApiImpl::new(everest_provider(), client(&sequencer), state);

        let error = api.send_transaction(send_request()).await.expect_err("replayed");

        let data = rejection_data(&error);
        assert_eq!(data["code"], "INVALID_TRANSACTION");
        assert_eq!(data["reason"], PayerTransactionError::NonceUsed.to_string());
        mock.assert_calls(0);
    }

    /// The nonce is checked before the sender's signature is verified: a
    /// replayed transaction whose named sender did not sign it is rejected
    /// for its nonce.
    #[tokio::test]
    async fn checks_the_nonce_before_verifying_the_sender() {
        let sequencer = MockServer::start();
        let mut state = MockPayerChainState::new();
        state.expect_nonce().returning(|_, _| Ok(U256::from(1)));
        let api = PayerApiImpl::new(everest_provider(), client(&sequencer), state);
        let sender = Address::repeat_byte(0x5d);
        let tx = TxBase {
            chain_id: ChainConfig::mainnet().chain_id,
            sender: Some(sender),
            max_fee_per_gas: 1,
            gas_limit: 100_000,
            payer: Some(Address::repeat_byte(0xaa)),
            ..Default::default()
        };
        let other_key = PrivateKeySigner::random();
        let signature = other_key.sign_hash_sync(&tx.sender_signature_hash()).unwrap().as_bytes();
        let auth = [TxBaseConstants::K1_AUTHENTICATOR.as_slice(), &signature].concat();
        let signed = TxBaseSigned::new(tx, Bytes::from(auth), Bytes::new());
        let request = json!({ "transaction": hex::encode_prefixed(BaseTxEnvelope::Base(signed).encoded_2718()) });

        let error = api.send_transaction(request).await.expect_err("replayed");

        assert_eq!(rejection_data(&error)["reason"], PayerTransactionError::NonceUsed.to_string());
    }

    #[tokio::test]
    async fn forwards_a_transaction_whose_nonce_cannot_be_read() {
        let sequencer = MockServer::start();
        let mock = sequencer.mock(|when, then| {
            when.method(POST).body_includes("payer_sendTransaction");
            rpc_result(then, json!({ "transactionHash": format!("0x{}", "11".repeat(32)) }));
        });
        let mut state = MockPayerChainState::new();
        state.expect_nonce().returning(|_, _| {
            Err(state_error(ErrorCode::InternalError.code(), "state unavailable"))
        });
        let api = PayerApiImpl::new(everest_provider(), client(&sequencer), state);

        api.send_transaction(send_request()).await.unwrap();

        mock.assert_calls(1);
    }

    /// A provider at Zenith, where `PqAccountRecovery` is active.
    fn zenith_provider() -> MockEthProvider<BasePrimitives, Arc<BaseChainSpec>> {
        let mut genesis = build_test_genesis_everest();
        genesis.config.chain_id = ChainConfig::mainnet().chain_id;
        genesis.config.extra_fields.get_mut("base").unwrap()["zenith"] = 0.into();
        MockEthProvider::<BasePrimitives>::new()
            .with_chain_spec(Arc::new(BaseChainSpec::from_genesis(genesis)))
            .with_genesis_block()
    }

    /// Once the latest state holds the `secp256k1` tripwire latch, a
    /// `secp256k1`-signed sender is rejected without forwarding.
    #[tokio::test]
    async fn rejects_a_secp256k1_sender_once_the_tripwire_is_tripped() {
        let sequencer = MockServer::start();
        let mock = sequencer.mock(|when, then| {
            when.method(POST);
            then.status(500);
        });
        let provider = zenith_provider();
        provider.add_account(
            ActivationRegistryStorage::ADDRESS,
            ExtendedAccount::new(0, U256::ZERO)
                .extend_storage([(B256::from(Secp256k1Tripwire::latch_slot()), U256::ONE)]),
        );
        let api = PayerApiImpl::new(provider, client(&sequencer), passing_state());

        let error = api.send_transaction(send_request()).await.expect_err("tripped");

        let data = rejection_data(&error);
        assert_eq!(data["code"], "INVALID_TRANSACTION");
        assert!(
            data["reason"].as_str().unwrap().contains("secp256k1 authentication is disabled"),
            "got {data}"
        );
        mock.assert_calls(0);
    }

    /// A sponsored recovery of `tx.sender` with body `tx` and the committed fixture's proof,
    /// which does not verify for this body.
    fn recovery_request(tx: TxBase) -> Value {
        let config = TxBaseAccountConfig {
            salt: B256::ZERO,
            version: 1,
            threshold: 1,
            owners: vec![TxBaseAccountOwner { owner: Address::repeat_byte(0x22), weight: 1 }],
        };
        let auth = TxBaseRecoveryAuth::encode(1, &config, RecoveryFixture::PROOF);
        let signed = TxBaseSigned::new(tx, Bytes::from(auth), Bytes::new());
        json!({ "transaction": hex::encode_prefixed(BaseTxEnvelope::Base(signed).encoded_2718()) })
    }

    fn recovery_tx(sender: Address) -> TxBase {
        TxBase {
            chain_id: ChainConfig::mainnet().chain_id,
            sender: Some(sender),
            payer: Some(Address::repeat_byte(0xaa)),
            ..Default::default()
        }
    }

    /// A sponsored recovery the size of the committed fixture passes the request size caps and
    /// reaches the state checks, where a sender with code is rejected before the proof is
    /// verified.
    #[tokio::test]
    async fn rejects_recovery_of_a_sender_with_code_before_verifying_the_proof() {
        let sender = Address::repeat_byte(0x55);
        let provider = zenith_provider();
        provider.add_account(
            sender,
            ExtendedAccount::new(0, U256::ZERO).with_bytecode(Bytes::from_static(&[0])),
        );
        let api = PayerApiImpl::new(
            provider,
            SequencerClient::new_http_with_headers("http://127.0.0.1:9", vec![]).unwrap(),
            passing_state(),
        );
        let error =
            api.send_transaction(recovery_request(recovery_tx(sender))).await.expect_err("coded");
        let data = rejection_data(&error);
        assert_eq!(data["code"], "INVALID_TRANSACTION");
        assert!(data["reason"].as_str().unwrap().contains("must have no code"), "{data}");
    }

    /// A recovery's proof is not verified, nor the recovery forwarded, while its nonce cannot be
    /// read: it is refused as temporarily unavailable.
    #[tokio::test]
    async fn refuses_a_recovery_whose_nonce_cannot_be_read() {
        let mut state = MockPayerChainState::new();
        state.expect_nonce().returning(|_, _| {
            Err(state_error(ErrorCode::InternalError.code(), "state unavailable"))
        });
        let api = PayerApiImpl::new(
            zenith_provider(),
            SequencerClient::new_http_with_headers("http://127.0.0.1:9", vec![]).unwrap(),
            state,
        );
        let request = recovery_request(recovery_tx(Address::repeat_byte(0x55)));

        let error = api.send_transaction(request).await.expect_err("nonce unreadable");

        let data = rejection_data(&error);
        assert_eq!(data["code"], "TEMPORARILY_UNAVAILABLE");
        assert_eq!(data["reason"], "failed to read the nonce");
    }

    /// A nonce-free recovery is checked for its nonce-free fields and its replay record before
    /// its proof is verified.
    #[tokio::test]
    async fn checks_a_nonce_free_recovery_before_verifying_the_proof() {
        let sender = Address::repeat_byte(0x55);
        let latest = build_test_genesis_everest().timestamp;
        let nonce_free = TxBase {
            nonce_key: TxBaseConstants::NONCE_KEY_MAX,
            valid_before: latest + 10,
            ..recovery_tx(sender)
        };
        let unreachable = || SequencerClient::new_http_with_headers("http://127.0.0.1:9", vec![]);
        let api = PayerApiImpl::new(zenith_provider(), unreachable().unwrap(), passing_state());

        let malformed = TxBase { nonce_sequence: 1, ..nonce_free.clone() };
        let error = api.send_transaction(recovery_request(malformed)).await.expect_err("sequence");
        assert_eq!(
            rejection_data(&error)["reason"],
            PayerTransactionError::ValidityWindow(TxBaseTimestampError::NonceFreeMalformed)
                .to_string()
        );

        let recorded = zenith_provider();
        let replay_id = nonce_free.replay_id(sender);
        recorded.add_account(
            NonceManagerStorage::ADDRESS,
            ExtendedAccount::new(0, U256::ZERO).extend_storage([(
                B256::from(NonceManagerStorage::expiring_nonce_seen_slot(replay_id)),
                U256::from(u64::MAX),
            )]),
        );
        let api = PayerApiImpl::new(recorded, unreachable().unwrap(), passing_state());
        let error = api.send_transaction(recovery_request(nonce_free)).await.expect_err("replay");
        assert_eq!(rejection_data(&error)["reason"], PayerTransactionError::NonceUsed.to_string());
    }

    /// A configurable sender is checked against its stored configuration hash
    /// before the transaction is forwarded: a configuration the account no
    /// longer has is rejected, the stored one is forwarded.
    #[tokio::test]
    async fn checks_a_configurable_sender_against_its_stored_configuration() {
        let owner = PrivateKeySigner::random();
        let config = TxBaseAccountConfig {
            salt: B256::repeat_byte(0x71),
            version: 1,
            threshold: 1,
            owners: vec![TxBaseAccountOwner { owner: owner.address(), weight: 1 }],
        };
        let account = Address::repeat_byte(0x5c);
        let tx = TxBase {
            chain_id: ChainConfig::mainnet().chain_id,
            sender: Some(account),
            max_fee_per_gas: 1,
            gas_limit: 100_000,
            payer: Some(Address::repeat_byte(0xaa)),
            ..Default::default()
        };
        let digest = config.owner_digest(tx.sender_signature_hash(), account);
        let signature = owner.sign_hash_sync(&digest).unwrap().as_bytes();
        let auth = TxBaseConfigAuth::encode(&config, &[&signature]);
        let signed = TxBaseSigned::new(tx, Bytes::from(auth), Bytes::new());
        let request = json!({ "transaction": hex::encode_prefixed(BaseTxEnvelope::Base(signed).encoded_2718()) });
        let zenith_with_stored = |stored: B256| {
            let mut genesis = build_test_genesis_everest();
            genesis.config.chain_id = ChainConfig::mainnet().chain_id;
            genesis.config.extra_fields.get_mut("base").unwrap()["zenith"] = 0.into();
            let provider = MockEthProvider::<BasePrimitives>::new()
                .with_chain_spec(Arc::new(BaseChainSpec::from_genesis(genesis)))
                .with_genesis_block();
            provider.add_account(
                ConfigurableAccountsStorage::ADDRESS,
                ExtendedAccount::new(0, U256::ZERO).extend_storage([(
                    B256::from(ConfigurableAccountsStorage::config_hash_slot(account)),
                    U256::from_be_bytes(stored.0),
                )]),
            );
            provider
        };
        let sequencer = MockServer::start();
        let mock = sequencer.mock(|when, then| {
            when.method(POST).body_includes("payer_sendTransaction");
            rpc_result(then, json!({ "transactionHash": format!("0x{}", "11".repeat(32)) }));
        });

        let rotated = PayerApiImpl::new(
            zenith_with_stored(B256::repeat_byte(0xee)),
            client(&sequencer),
            passing_state(),
        );
        let error =
            rotated.send_transaction(request.clone()).await.expect_err("stale configuration");
        let data = rejection_data(&error);
        assert_eq!(data["code"], "INVALID_TRANSACTION");
        assert!(data["reason"].as_str().unwrap().contains("stored configuration hash"), "{data}");
        mock.assert_calls(0);

        let current = PayerApiImpl::new(
            zenith_with_stored(config.hash()),
            client(&sequencer),
            passing_state(),
        );
        current.send_transaction(request).await.unwrap();
        mock.assert_calls(1);
    }

    #[test]
    fn registers_only_the_enabled_payer_methods() {
        let client = SequencerClient::new_http_with_headers("http://127.0.0.1:9", vec![]).unwrap();
        let module =
            PayerApiImpl::new(everest_provider(), client, MockPayerChainState::new()).into_rpc();
        let names: Vec<_> = module.method_names().collect();

        assert!(names.contains(&"payer_getTerms"));
        assert!(names.contains(&"payer_sendTransaction"));
        assert!(!names.contains(&"payer_signTransaction"));
        assert!(!names.contains(&"payer_getSponsorshipBalance"));
    }
}
