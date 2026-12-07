use std::time::Duration;

use alloy_primitives::U64;
use eyre::{WrapErr, eyre};
use serde_json::{Value, json};

/// A JSON-RPC client for the devnet.
#[derive(Debug, Clone)]
pub struct DevnetRpc {
    client: reqwest::Client,
    url: String,
}

impl DevnetRpc {
    /// Time after which a devnet request fails.
    pub const TIMEOUT: Duration = Duration::from_secs(30);

    /// A client for the JSON-RPC endpoint at `url`.
    pub fn new(url: String) -> eyre::Result<Self> {
        let client = reqwest::Client::builder().timeout(Self::TIMEOUT).build()?;
        Ok(Self { client, url })
    }

    /// Sends a JSON-RPC request object and returns the node's response object unchanged.
    pub async fn forward(&self, request: &Value) -> eyre::Result<Value> {
        let response = self.client.post(&self.url).json(request).send().await?;
        response.json().await.wrap_err("devnet RPC returned a non-JSON response")
    }

    /// Calls `method` and returns its `result`, failing on a JSON-RPC error.
    pub async fn call(&self, method: &str, params: Value) -> eyre::Result<Value> {
        let mut response = self
            .forward(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }))
            .await?;
        if let Some(error) = response.get("error") {
            return Err(eyre!("{method} failed: {error}"));
        }
        response
            .get_mut("result")
            .map(Value::take)
            .ok_or_else(|| eyre!("{method} returned no result"))
    }

    /// Calls `method` and decodes its quantity result.
    pub async fn quantity(&self, method: &str, params: Value) -> eyre::Result<u64> {
        let result = self.call(method, params).await?;
        let quantity: U64 = serde_json::from_value(result)
            .wrap_err_with(|| format!("{method} returned a non-quantity"))?;
        Ok(quantity.to())
    }
}

/// The JSON-RPC methods the page may call through `/api/rpc`: reads, calls, estimates, and sending signed
/// transactions. Node administration, debugging, engine and account-management namespaces are excluded.
#[derive(Debug, Clone, Copy)]
pub struct RpcAllowlist;

impl RpcAllowlist {
    /// Every allowed method.
    pub const METHODS: &[&str] = &[
        "eth_chainId",
        "eth_blockNumber",
        "eth_getBlockByNumber",
        "eth_getBalance",
        "eth_getCode",
        "eth_getTransactionCount",
        "eth_gasPrice",
        "eth_maxPriorityFeePerGas",
        "eth_call",
        "eth_estimateGas",
        "eth_sendRawTransaction",
        "eth_getTransactionByHash",
        "eth_getTransactionReceipt",
    ];

    /// Whether the page may call `method`.
    pub fn allows(method: &str) -> bool {
        Self::METHODS.contains(&method)
    }
}
