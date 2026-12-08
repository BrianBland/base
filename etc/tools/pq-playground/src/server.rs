use std::{path::PathBuf, sync::Arc};

use alloy_primitives::{B256, Bytes};
use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base_common_pq::PqScheme;
use base_pq_playground_wasm::{PlaygroundKey, PlaygroundScheme};
use eyre::{bail, eyre};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::info;

use crate::{
    ApiError, DevnetRpc, Faucet, PlaygroundArgs, RecoveryProof, RecoveryProver, RecoveryRequest,
    RpcAllowlist,
};

/// The playground server: serves the page and module and the `/api` endpoints of the crate README.
#[derive(Debug)]
pub struct PlaygroundServer {
    rpc: DevnetRpc,
    chain_id: u64,
    faucet: Option<Faucet>,
    prover: RecoveryProver,
    static_dir: PathBuf,
    /// `message || public_key || signature` of a valid Falcon-512 signature, for the activation probe.
    falcon_probe: Bytes,
}

/// The body of `POST /api/faucet`.
#[derive(Debug, Clone, Deserialize)]
pub struct FaucetRequest {
    /// Recipient, `0x` and 40 hex digits.
    pub address: String,
}

impl PlaygroundServer {
    /// Files the page consists of, with their content types. Nothing else is served.
    pub const STATIC_FILES: &[(&str, &str)] = &[
        ("index.html", "text/html; charset=utf-8"),
        ("style.css", "text/css; charset=utf-8"),
        ("app.js", "text/javascript; charset=utf-8"),
        ("playground-wasm.js", "text/javascript; charset=utf-8"),
        ("pq_playground.wasm", "application/wasm"),
    ];

    /// The page may only load from and talk to this server.
    pub const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; object-src 'none'; base-uri 'none'";

    /// Connects to the devnet RPC and checks its chain id.
    ///
    /// # Errors
    /// When the RPC is unreachable or its chain id is neither the devnet's nor explicitly allowed.
    pub async fn connect(args: &PlaygroundArgs) -> eyre::Result<Self> {
        let rpc = DevnetRpc::new(args.rpc_url.clone())?;
        let chain_id = rpc
            .quantity("eth_chainId", json!([]))
            .await
            .map_err(|error| eyre!("cannot read the chain id of {}: {error}", args.rpc_url))?;
        if !args.allows_chain(chain_id) {
            bail!(
                "refusing to start: chain id {chain_id} is not the devnet's ({}); pass \
                 --allow-chain-id {chain_id} if it is a test network",
                PlaygroundArgs::DEVNET_CHAIN_ID
            );
        }
        let faucet = args
            .faucet_key
            .map(|key| Faucet::new(key, args.faucet_amount_wei, args.faucet_cooldown(), chain_id))
            .transpose()?;
        let probe_key =
            PlaygroundKey::from_seed(PlaygroundScheme::Pq(PqScheme::Falcon512), [0; 32])?;
        let message = B256::ZERO;
        let falcon_probe = [message.as_slice(), &probe_key.public_key(), &probe_key.sign(&message)]
            .concat()
            .into();
        Ok(Self {
            rpc,
            chain_id,
            faucet,
            prover: RecoveryProver {
                command: args.recovery_prover.clone(),
                timeout: args.recovery_timeout(),
            },
            static_dir: args.static_dir.clone(),
            falcon_probe,
        })
    }

    /// The HTTP routes.
    pub fn router(self) -> Router {
        Router::new()
            .route("/", get(Self::index))
            .route("/{file}", get(Self::file))
            .route("/api/config", get(Self::config))
            .route("/api/faucet", post(Self::faucet))
            .route("/api/rpc", post(Self::rpc))
            .route("/api/recovery/prove", post(Self::prove))
            .with_state(Arc::new(self))
    }

    async fn index(server: State<Arc<Self>>) -> Response {
        Self::file(server, Path("index.html".to_owned())).await
    }

    async fn file(State(server): State<Arc<Self>>, Path(file): Path<String>) -> Response {
        let Some((name, content_type)) = Self::STATIC_FILES.iter().find(|(name, _)| *name == file)
        else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let Ok(bytes) = tokio::fs::read(server.static_dir.join(name)).await else {
            return ApiError {
                status: StatusCode::NOT_FOUND,
                message: format!("{name} is not built; run etc/tools/pq-playground/build.sh"),
                code: None,
            }
            .into_response();
        };
        (
            [
                (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
                (header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
                (
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static(Self::CONTENT_SECURITY_POLICY),
                ),
            ],
            bytes,
        )
            .into_response()
    }

    async fn config(State(server): State<Arc<Self>>) -> Result<Json<Value>, ApiError> {
        let call = json!({
            "to": PqScheme::Falcon512.authenticator(),
            "data": server.falcon_probe,
        });
        let output = server
            .rpc
            .call("eth_call", json!([call, "latest"]))
            .await
            .map_err(|error| ApiError::rpc(&error))?;
        let success = serde_json::to_value(B256::with_last_byte(1)).expect("hashes serialize");
        Ok(Json(json!({
            "chain_id": server.chain_id,
            "pq_precompiles_active": output == success,
            "faucet_address": server.faucet.as_ref().map(Faucet::address),
            "faucet_amount_wei": server.faucet.as_ref().map(Faucet::amount),
            "recovery_prover_configured": server.prover.command.is_some(),
        })))
    }

    async fn faucet(
        State(server): State<Arc<Self>>,
        body: Result<Json<FaucetRequest>, JsonRejection>,
    ) -> Result<Json<Value>, ApiError> {
        let Json(request) = body.map_err(|error| ApiError::bad_request(error.body_text()))?;
        let address = ApiError::parse_address("address", &request.address)?;
        let faucet = server.faucet.as_ref().ok_or_else(|| ApiError {
            status: StatusCode::SERVICE_UNAVAILABLE,
            message: "faucet disabled: set PQ_PLAYGROUND_FAUCET_KEY".to_owned(),
            code: None,
        })?;
        let tx_hash = faucet.fund(&server.rpc, address).await?;
        info!(address = %address, tx_hash = %tx_hash, "faucet sent funds");
        Ok(Json(json!({ "tx_hash": tx_hash })))
    }

    async fn rpc(
        State(server): State<Arc<Self>>,
        body: Result<Json<Value>, JsonRejection>,
    ) -> Result<Json<Value>, ApiError> {
        let Json(request) = body.map_err(|error| ApiError::bad_request(error.body_text()))?;
        let method = request
            .get("method")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::bad_request("expected one JSON-RPC request object"))?;
        if !RpcAllowlist::allows(method) {
            return Err(ApiError {
                status: StatusCode::FORBIDDEN,
                message: format!("method {method} is not allowed"),
                code: None,
            });
        }
        let response = server.rpc.forward(&request).await.map_err(|error| ApiError::rpc(&error))?;
        Ok(Json(response))
    }

    async fn prove(
        State(server): State<Arc<Self>>,
        body: Result<Json<RecoveryRequest>, JsonRejection>,
    ) -> Result<Json<RecoveryProof>, ApiError> {
        let Json(request) = body.map_err(|error| ApiError::bad_request(error.body_text()))?;
        server.prover.prove(request).await.map(Json)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::{body::Body, http::Request};
    use clap::Parser;
    use http_body_util::BodyExt;
    use tokio::net::TcpListener;
    use tower::ServiceExt;

    use super::*;

    const ANVIL_KEY: &str = "0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";

    /// A JSON-RPC server on loopback that answers `eth_chainId` with `chain_id`, `eth_getBalance` with 5
    /// and everything else with `null`, recording every method it receives.
    async fn mock_rpc(chain_id: u64) -> (String, Arc<Mutex<Vec<String>>>) {
        let methods = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&methods);
        let app = Router::new().route(
            "/",
            post(move |Json(request): Json<Value>| {
                let recorded = Arc::clone(&recorded);
                async move {
                    let method = request["method"].as_str().unwrap_or_default().to_owned();
                    let result = match method.as_str() {
                        "eth_chainId" => json!(format!("{chain_id:#x}")),
                        "eth_getBalance" => json!("0x5"),
                        "eth_call" => json!("0x"),
                        _ => Value::Null,
                    };
                    recorded.lock().unwrap().push(method);
                    Json(json!({ "jsonrpc": "2.0", "id": request["id"], "result": result }))
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        (url, methods)
    }

    fn args(rpc_url: &str, extra: &[&str]) -> PlaygroundArgs {
        let base = ["pq-playground", "--rpc-url", rpc_url, "--faucet-key", ANVIL_KEY];
        PlaygroundArgs::parse_from(base.iter().chain(extra))
    }

    async fn router(chain_id: u64) -> (Router, Arc<Mutex<Vec<String>>>) {
        let (url, methods) = mock_rpc(chain_id).await;
        let server = PlaygroundServer::connect(&args(&url, &[])).await.unwrap();
        (server.router(), methods)
    }

    async fn request(router: &Router, method: &str, path: &str, body: &str) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn refuses_to_start_on_a_chain_that_is_not_the_devnet() {
        let (url, _) = mock_rpc(8453).await;
        let error = PlaygroundServer::connect(&args(&url, &[])).await.unwrap_err();
        assert!(error.to_string().contains("refusing to start: chain id 8453"), "{error}");
        assert!(
            PlaygroundServer::connect(&args(&url, &["--allow-chain-id", "8453"])).await.is_ok()
        );
    }

    #[tokio::test]
    async fn rpc_proxy_forwards_only_allowlisted_methods() {
        let (router, methods) = router(PlaygroundArgs::DEVNET_CHAIN_ID).await;
        for method in
            ["debug_traceTransaction", "admin_peers", "engine_newPayloadV4", "personal_sign"]
        {
            let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": [] });
            let (status, _) = request(&router, "POST", "/api/rpc", &body.to_string()).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method}");
        }
        let batch = json!([{ "jsonrpc": "2.0", "id": 1, "method": "eth_chainId" }]).to_string();
        assert_eq!(request(&router, "POST", "/api/rpc", &batch).await.0, StatusCode::BAD_REQUEST);

        let balance =
            json!({ "jsonrpc": "2.0", "id": 7, "method": "eth_getBalance", "params": [] });
        let (status, body) = request(&router, "POST", "/api/rpc", &balance.to_string()).await;
        assert_eq!(
            (status, body["result"].clone(), body["id"].clone()),
            (StatusCode::OK, json!("0x5"), json!(7))
        );
        assert_eq!(*methods.lock().unwrap(), ["eth_chainId", "eth_getBalance"]);
    }

    #[tokio::test]
    async fn faucet_rejects_malformed_addresses_without_sending() {
        let (router, methods) = router(PlaygroundArgs::DEVNET_CHAIN_ID).await;
        for address in [
            "0x1234",
            "f39Fd6e51aad88F6F4ce6aB8827279cffFb92266",
            "0xg39Fd6e51aad88F6F4ce6aB8827279cffFb92266",
            "0xf39Fd6e51aad88F6F4ce6aB8827279cffFb922661",
            "0x0000000000000000000000000000000000000000",
        ] {
            let body = json!({ "address": address }).to_string();
            let (status, response) = request(&router, "POST", "/api/faucet", &body).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{address}: {response}");
        }
        assert_eq!(request(&router, "POST", "/api/faucet", "{}").await.0, StatusCode::BAD_REQUEST);
        assert_eq!(*methods.lock().unwrap(), ["eth_chainId"]);
    }

    #[tokio::test]
    async fn recovery_checks_its_inputs_then_reports_a_missing_prover() {
        let (router, _) = router(PlaygroundArgs::DEVNET_CHAIN_ID).await;
        let prove = |account: &str| {
            json!({
                "mnemonic": "test test test test test test test test test test test junk",
                "index": 0,
                "chain_id": PlaygroundArgs::DEVNET_CHAIN_ID,
                "account": account,
                "new_owner": "0x445936ccf5f1596b0ad31d00f33f3113034b0bc3204bf0a2f75fed89c37b8ad6",
            })
            .to_string()
        };
        let other = prove("0x70997970C51812dc3A010C7d01b50e0d17dc79C8");
        assert_eq!(
            request(&router, "POST", "/api/recovery/prove", &other).await.0,
            StatusCode::BAD_REQUEST
        );

        let mut address_owner: serde_json::Value =
            serde_json::from_str(&prove("0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266")).unwrap();
        address_owner["new_owner"] = json!("0x5B38Da6a701c568545dCfcB03FcB875f56beddC4");
        assert_eq!(
            request(&router, "POST", "/api/recovery/prove", &address_owner.to_string()).await.0,
            StatusCode::BAD_REQUEST,
            "new_owner is a 32-byte commitment, not an address"
        );

        let own = prove("0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266");
        let (status, body) = request(&router, "POST", "/api/recovery/prove", &own).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
        assert_eq!(
            body,
            json!({ "error": "prover not configured", "code": "prover_not_configured" })
        );
    }

    #[tokio::test]
    async fn config_reports_the_chain_faucet_and_inactive_precompiles() {
        let (router, _) = router(PlaygroundArgs::DEVNET_CHAIN_ID).await;
        let (status, body) = request(&router, "GET", "/api/config", "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["chain_id"], PlaygroundArgs::DEVNET_CHAIN_ID);
        assert_eq!(body["pq_precompiles_active"], false);
        assert_eq!(body["faucet_address"], "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266");
        assert_eq!(body["recovery_prover_configured"], false);
    }
}
