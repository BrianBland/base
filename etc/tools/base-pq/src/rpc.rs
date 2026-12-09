use std::time::Duration;

use alloy_primitives::{Address, B256, Bytes, U64, U256};
use alloy_rpc_client::RpcClient;
use base_pq_playground_wasm::{
    BaseTxRequest, Eip1559Request, PlaygroundCall, PlaygroundKey, PlaygroundKeyRegistry,
};
use eyre::{Result, WrapErr, ensure, eyre};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};
use url::Url;

/// Builder or follower JSON-RPC connection, validated against the devnet chain id.
#[derive(Debug)]
pub struct Rpc {
    client: RpcClient,
    /// EIP-155 chain id returned by the endpoint.
    pub chain_id: u64,
}

/// Included transaction metadata.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    /// Included transaction hash.
    pub transaction_hash: B256,
    /// Height of the containing block.
    pub block_number: U64,
    /// Hash of the containing block.
    pub block_hash: B256,
    /// Gas charged to the transaction.
    pub gas_used: U64,
    /// EVM success flag (one indicates success).
    pub status: U64,
    /// Deployment address for a creation.
    pub contract_address: Option<Address>,
}

/// Block metadata from `eth_getBlockByNumber` (with transaction hashes only).
#[derive(Debug, Deserialize)]
pub struct Block {
    /// Block height.
    pub number: U64,
    /// Block hash.
    pub hash: B256,
    /// Unix timestamp in seconds.
    pub timestamp: U64,
    /// Encoded block size in bytes, reported by the RPC.
    pub size: U64,
    /// Transaction hashes.
    pub transactions: Vec<B256>,
}

impl Rpc {
    /// Default devnet chain id; the only implicit opt-in.
    pub const DEVNET: u64 = 84_538_453;
    /// Verify precompile return word for a valid signature.
    pub const VALID_SIGNATURE: B256 = B256::with_last_byte(1);
    /// Maximum time for one RPC request.
    pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
    /// Maximum wait for an individual receipt.
    pub const RECEIPT_TIMEOUT: Duration = Duration::from_secs(60);

    /// Opens an HTTP connection and refuses non-devnet chains unless the exact id is allowed.
    pub async fn connect(url: &Url, allow_chain_id: Option<u64>) -> Result<Self> {
        ensure!(matches!(url.scheme(), "http" | "https"), "expected an HTTP(S) RPC URL");
        let client = RpcClient::new_http(url.clone());
        let mut rpc = Self { client, chain_id: 0 };
        rpc.chain_id = rpc.request::<U64>("eth_chainId", json!([])).await?.to();
        ensure!(
            rpc.chain_id == Self::DEVNET || Some(rpc.chain_id) == allow_chain_id,
            "refusing to use chain id {}; pass --allow-chain-id {} if it is a test network",
            rpc.chain_id,
            rpc.chain_id
        );
        Ok(rpc)
    }

    /// Requests an RPC result with a bounded wait.
    pub async fn request<
        T: serde::de::DeserializeOwned + std::fmt::Debug + Send + Sync + Unpin + 'static,
    >(
        &self,
        method: &'static str,
        params: Value,
    ) -> Result<T> {
        timeout(Self::REQUEST_TIMEOUT, self.client.request(method, params))
            .await
            .wrap_err_with(|| format!("{method} timed out"))?
            .wrap_err(method)
    }

    /// Requires a method-level JSON-RPC error with the specified reason, not a transport failure.
    pub async fn expect_error(
        &self,
        method: &'static str,
        params: Value,
        reason: &str,
    ) -> Result<String> {
        let result =
            timeout(Self::REQUEST_TIMEOUT, self.client.request::<_, Value>(method, params))
                .await
                .wrap_err_with(|| format!("{method} timed out"))?;
        match result {
            Ok(value) => Err(eyre!("{method} unexpectedly accepted the request: {value}")),
            Err(error) => {
                let rejection = error.as_error_resp().ok_or_else(|| eyre!("{method}: {error}"))?;
                ensure!(
                    rejection.message.to_ascii_lowercase().contains(reason),
                    "{method} expected {reason:?}, got {error}"
                );
                Ok(format!("{method}: {error}"))
            }
        }
    }

    /// Requires a method-level JSON-RPC error whose revert data starts with the custom error
    /// `selector`, so an unrelated revert does not count.
    pub async fn expect_revert(
        &self,
        method: &'static str,
        params: Value,
        selector: [u8; 4],
    ) -> Result<String> {
        let result =
            timeout(Self::REQUEST_TIMEOUT, self.client.request::<_, Value>(method, params))
                .await
                .wrap_err_with(|| format!("{method} timed out"))?;
        let error = match result {
            Ok(value) => return Err(eyre!("{method} unexpectedly succeeded: {value}")),
            Err(error) => error,
        };
        let rejection = error.as_error_resp().ok_or_else(|| eyre!("{method}: {error}"))?;
        let data: Option<Bytes> =
            rejection.data.as_ref().and_then(|data| serde_json::from_str(data.get()).ok());
        ensure!(
            data.as_ref().is_some_and(|data| data.starts_with(&selector)),
            "{method} expected a revert with selector {}, got {error}",
            Bytes::copy_from_slice(&selector)
        );
        Ok(format!("{method}: {error}"))
    }

    /// Whether a pending value transfer would need to create the recipient account.
    pub async fn is_empty_account(&self, address: Address) -> Result<bool> {
        let (balance, nonce, code) = tokio::try_join!(
            self.request::<U256>("eth_getBalance", json!([address, "pending"])),
            self.request::<U64>("eth_getTransactionCount", json!([address, "pending"])),
            self.request::<Bytes>("eth_getCode", json!([address, "pending"])),
        )?;
        Ok(balance.is_zero() && nonce.is_zero() && code.is_empty())
    }

    /// The public key the Falcon-512 key registry holds for `account` at the latest block, `None`
    /// when it holds none.
    pub async fn registered_key(&self, account: Address) -> Result<Option<Bytes>> {
        let call = PlaygroundKeyRegistry::lookup_call(account);
        let output: Bytes =
            self.request("eth_call", json!([{"to": call.to, "data": call.data}, "latest"])).await?;
        Ok(PlaygroundKeyRegistry::decode_lookup(&output))
    }

    /// Nonce and fee quote for a Base transaction.
    pub async fn base_request(
        &self,
        sender: Address,
        call: PlaygroundCall,
        execution_gas: u64,
    ) -> Result<BaseTxRequest> {
        let (nonce, max_fee_per_gas, max_priority_fee_per_gas) = self.quote(sender).await?;
        Ok(BaseTxRequest {
            chain_id: self.chain_id,
            nonce,
            max_fee_per_gas,
            max_priority_fee_per_gas,
            calls: vec![call],
            execution_gas,
        })
    }

    /// Nonce, fee quote and estimated gas for an EIP-1559 transfer, call or deployment.
    pub async fn eip1559_request(
        &self,
        key: &PlaygroundKey,
        to: Option<Address>,
        value: U256,
        data: Bytes,
    ) -> Result<Eip1559Request> {
        let from = key.address();
        let (nonce, max_fee_per_gas, max_priority_fee_per_gas) = self.quote(from).await?;
        let mut call = json!({"from": from, "value": value, "data": data});
        if let Some(to) = to {
            call["to"] = json!(to);
        }
        let estimate: U64 = self.request("eth_estimateGas", json!([call, "latest"])).await?;
        let gas_limit: u64 = estimate.to();
        Ok(Eip1559Request {
            chain_id: self.chain_id,
            nonce,
            max_fee_per_gas,
            max_priority_fee_per_gas,
            gas_limit: gas_limit.saturating_mul(12) / 10,
            to,
            value,
            data,
        })
    }

    /// Pending nonce, max fee per gas and priority fee for a transaction from `address`.
    pub async fn quote(&self, address: Address) -> Result<(u64, u64, u64)> {
        let (nonce, gas_price, tip) = tokio::try_join!(
            self.request::<U64>("eth_getTransactionCount", json!([address, "pending"])),
            self.request::<U64>("eth_gasPrice", json!([])),
            self.request::<U64>("eth_maxPriorityFeePerGas", json!([])),
        )?;
        let tip: u64 = tip.to();
        Ok((nonce.to(), gas_price.to::<u64>().saturating_mul(2).saturating_add(tip), tip))
    }

    /// Waits for inclusion, returning the receipt even if the calls reverted.
    pub async fn receipt(&self, hash: B256) -> Result<Receipt> {
        timeout(Self::RECEIPT_TIMEOUT, async {
            loop {
                if let Some(receipt) =
                    self.request("eth_getTransactionReceipt", json!([hash])).await?
                {
                    return Ok(receipt);
                }
                sleep(Duration::from_millis(500)).await;
            }
        })
        .await
        .wrap_err_with(|| {
            format!(
                "eth_getTransactionReceipt: no receipt for {hash} after {} s",
                Self::RECEIPT_TIMEOUT.as_secs()
            )
        })?
    }

    /// Reads an existing block by numeric height or the `latest` tag.
    pub async fn block(&self, number: Value) -> Result<Block> {
        self.request::<Option<Block>>("eth_getBlockByNumber", json!([number, false]))
            .await?
            .ok_or_else(|| eyre!("eth_getBlockByNumber: no block at {number}"))
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::keccak256;
    use axum::{Json, Router, routing::post};
    use base_pq_playground_wasm::PlaygroundScheme;
    use serde_json::{Value, json};
    use tokio::net::TcpListener;

    use super::*;
    use crate::Step;

    #[tokio::test]
    async fn guards_chain_id_and_reports_transaction_inclusion_and_rejection() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap()).parse().unwrap();
        let app = Router::new().route("/", post(|Json(request): Json<Value>| async move {
            let mut response = json!({"jsonrpc": "2.0", "id": request["id"]});
            match request["method"].as_str().unwrap() {
                "eth_chainId" => response["result"] = json!("0x7b"),
                "eth_getBalance" | "eth_getTransactionCount" => response["result"] = json!("0x0"),
                "eth_getCode" | "eth_call" => response["result"] = json!("0x"),
                "eth_gasPrice" => response["result"] = json!("0x10"),
                "eth_maxPriorityFeePerGas" => response["result"] = json!("0x1"),
                "eth_estimateGas" => response["result"] = json!("0x5208"),
                "eth_sendRawTransaction" if request["params"] == json!(["0x42"]) => {
                    response["error"] = json!({"code": -32000, "message": "signature recovery or verification failed"});
                }
                "eth_sendRawTransaction" => {
                    let raw: Bytes = serde_json::from_value(request["params"][0].clone()).unwrap();
                    response["result"] = json!(keccak256(raw));
                }
                "eth_getTransactionReceipt" => {
                    response["result"] = json!({"transactionHash": request["params"][0],
                        "blockHash": B256::repeat_byte(1), "blockNumber": "0x64", "gasUsed": "0x5208", "status": "0x1"});
                }
                _ => panic!("unexpected request {request}"),
            }
            Json(response)
        }));
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        assert!(Rpc::connect(&url, None).await.unwrap_err().to_string().contains("refusing"));
        let rpc = Rpc::connect(&url, Some(123)).await.unwrap();
        let rejected = rpc
            .expect_error("eth_sendRawTransaction", json!(["0x42"]), "signature recovery")
            .await
            .unwrap();
        assert!(rejected.contains("signature recovery or verification failed"));
        assert!(rpc.expect_error("eth_call", json!([]), "revert").await.is_err());
        let recipient = Address::repeat_byte(2);
        assert!(rpc.is_empty_account(recipient).await.unwrap());
        let key = PlaygroundKey::from_seed(PlaygroundScheme::Secp256k1, [7; 32]).unwrap();
        let tx = rpc
            .eip1559_request(&key, Some(recipient), U256::from(1), Bytes::new())
            .await
            .unwrap()
            .sign(&key)
            .unwrap();
        let mut step = Step::new("fund");
        let hash = tx.hash;
        step.submit_eip1559(&rpc, tx).await.unwrap();
        let record = step.transaction.unwrap();
        assert_eq!(record.hash, hash);
        assert_eq!(record.block_number, Some(100));
        assert_eq!(record.gas_used, Some(21_000));
        server.abort();
        assert!(server.await.unwrap_err().is_cancelled());
    }
}
