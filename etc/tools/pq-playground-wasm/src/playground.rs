use alloy_primitives::{Address, B256, Bytes, U256};
use base_common_pq::PqScheme;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    BaseTxRequest, BaseTxSigner, ConfigurableAccount, Eip1559Request, MultisigSigners,
    PlaygroundCall, PlaygroundError, PlaygroundKey, PlaygroundKeyRegistry, PlaygroundScheme,
    PqMultisig, RecoveryTxRequest,
};

/// One playground operation; see the crate README for each operation's result.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PlaygroundRequest {
    /// List every scheme keys can be generated for.
    Schemes,
    /// Execution gas a value transfer needs when it creates its recipient.
    NewAccountGas,
    /// Generate a key from 32 random bytes.
    KeyFromSeed {
        /// Scheme of the new key.
        scheme: PlaygroundScheme,
        /// The page's random bytes.
        seed: B256,
    },
    /// Derive a secp256k1 key from a BIP-39 mnemonic at `m/44'/60'/0'/0/{index}`.
    KeyFromMnemonic {
        /// English BIP-39 phrase.
        mnemonic: String,
        /// Address index.
        index: u32,
    },
    /// Sign a 32-byte hash.
    Sign {
        /// Key handle.
        key: usize,
        /// Message.
        hash: B256,
    },
    /// Verify a signature by a generated key.
    Verify {
        /// Key handle.
        key: usize,
        /// Message.
        hash: B256,
        /// Signature to check.
        signature: Bytes,
    },
    /// Sign a Base transaction.
    BaseTx {
        /// Key handle of the sender.
        key: usize,
        /// The transaction.
        tx: BaseTxRequest,
        /// Authenticate with the signature alone, for a Falcon-512 key that is registered.
        #[serde(default)]
        omit_key: bool,
    },
    /// The registry calls for a Falcon-512 key: its registration and the lookup of its account.
    KeyRegistration {
        /// Falcon-512 key handle.
        key: usize,
    },
    /// Sign an EIP-1559 transaction with a secp256k1 key.
    Eip1559Tx {
        /// Key handle of the sender.
        key: usize,
        /// The transaction.
        tx: Eip1559Request,
    },
    /// The body and `new_owner` commitment of a seed-ownership recovery and, with a proof, its
    /// transaction.
    RecoveryTx {
        /// The recovery.
        tx: RecoveryTxRequest,
    },
    /// Input for the verify precompile of a PQ key's scheme.
    PrecompileInput {
        /// PQ key handle.
        key: usize,
        /// Message.
        hash: B256,
    },
    /// Creation code of a 2-of-2 `PqMultisigAccount`.
    MultisigInitCode {
        /// The secp256k1 owner.
        k1_owner: Address,
        /// Handle of the PQ owner key.
        pq_key: usize,
    },
    /// Signatures and calldata for one 2-of-2 call.
    MultisigExecute {
        /// Chain id.
        chain_id: u64,
        /// The account contract.
        account: Address,
        /// The account's current `nonce()`.
        nonce: U256,
        /// The call to make.
        call: PlaygroundCall,
        /// Handle of the secp256k1 owner key.
        k1_key: usize,
        /// Handle of the PQ owner key.
        pq_key: usize,
        /// Which owners sign.
        signers: MultisigSigners,
    },
    /// Derive a native configurable account from weighted owners.
    ConfigDerive {
        /// Genesis salt.
        salt: B256,
        /// Required weight.
        threshold: u8,
        /// Address and weight of each owner.
        owners: Vec<(Address, u8)>,
    },
    /// Sign with the selected owners of a native configurable sender.
    ConfigTx {
        /// Stable account address.
        account: Address,
        /// Current configuration RLP.
        config: Bytes,
        /// Key handles of the signers.
        keys: Vec<usize>,
        /// Transaction details.
        tx: BaseTxRequest,
    },
    /// Build the owner rotation call and the next configuration.
    ConfigUpdate {
        /// Stable account address.
        account: Address,
        /// Current configuration RLP.
        config: Bytes,
        /// Required weight for the next configuration.
        threshold: u8,
        /// Address and weight of each new owner.
        owners: Vec<(Address, u8)>,
    },
}

/// A generated key as the page sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyInfo {
    /// Handle for later requests.
    pub key: usize,
    /// Scheme.
    pub scheme: PlaygroundScheme,
    /// The account the key controls.
    pub address: Address,
    /// Public key.
    pub public_key: Bytes,
    /// Length of [`Self::public_key`].
    pub public_key_len: usize,
    /// Length of a signature by this key.
    pub signature_len: usize,
}

/// A scheme as the page sees it, from [`PlaygroundScheme::ALL`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SchemeInfo {
    /// Identifier for requests.
    pub scheme: PlaygroundScheme,
    /// Name to show, see [`PlaygroundScheme::label`].
    pub label: &'static str,
    /// Length of a public key as [`KeyInfo::public_key`] shows it.
    pub public_key_len: usize,
    /// Length of a signature.
    pub signature_len: usize,
    /// Address of the scheme's verify precompile, `None` for secp256k1.
    pub precompile: Option<Address>,
    /// Whether the Solidity 2-of-2 account accepts a PQ owner of this scheme.
    pub solidity_pq_owner: bool,
}

impl From<PlaygroundScheme> for SchemeInfo {
    fn from(scheme: PlaygroundScheme) -> Self {
        let pq = scheme.pq();
        Self {
            scheme,
            label: scheme.label(),
            public_key_len: pq
                .map_or(PlaygroundKey::SECP256K1_PUBLIC_KEY_LEN, PqScheme::public_key_len),
            signature_len: pq
                .map_or(PlaygroundKey::SECP256K1_SIGNATURE_LEN, PqScheme::signature_len),
            precompile: pq.map(PqScheme::authenticator),
            solidity_pq_owner: pq.is_some_and(|pq| PqMultisig::PQ_OWNER_SCHEMES.contains(&pq)),
        }
    }
}

/// The keys generated in this page session, and the requests over them.
#[derive(Debug, Default)]
pub struct Playground {
    keys: Vec<PlaygroundKey>,
}

impl Playground {
    /// Handles a JSON request, returning `{"ok": result}` or `{"error": message}`.
    pub fn handle_json(&mut self, request: &str) -> String {
        let response = serde_json::from_str(request)
            .map_err(PlaygroundError::from)
            .and_then(|request| self.handle(request))
            .map_or_else(|error| json!({ "error": error.to_string() }), |ok| json!({ "ok": ok }));
        response.to_string()
    }

    /// Handles one request.
    ///
    /// # Errors
    /// Any [`PlaygroundError`] of the operation.
    pub fn handle(&mut self, request: PlaygroundRequest) -> Result<Value, PlaygroundError> {
        let value = match request {
            PlaygroundRequest::Schemes => to_value(PlaygroundScheme::ALL.map(SchemeInfo::from)),
            PlaygroundRequest::NewAccountGas => json!(BaseTxRequest::NEW_ACCOUNT_GAS),
            PlaygroundRequest::KeyFromSeed { scheme, seed } => {
                self.insert(PlaygroundKey::from_seed(scheme, seed.0)?)
            }
            PlaygroundRequest::KeyFromMnemonic { mnemonic, index } => {
                self.insert(PlaygroundKey::from_mnemonic(&mnemonic, index)?)
            }
            PlaygroundRequest::Sign { key, hash } => {
                let signature = self.key(key)?.sign(&hash);
                json!({ "signature_len": signature.len(), "signature": signature })
            }
            PlaygroundRequest::Verify { key, hash, signature } => {
                json!({ "valid": self.key(key)?.verify(&hash, &signature) })
            }
            PlaygroundRequest::BaseTx { key, tx, omit_key } => {
                let key = self.key(key)?;
                let signer = if omit_key {
                    BaseTxSigner::RegisteredKey(key)
                } else {
                    BaseTxSigner::Key(key)
                };
                to_value(tx.sign_with(signer, None)?)
            }
            PlaygroundRequest::KeyRegistration { key } => {
                let key = self.key(key)?;
                let register = PlaygroundKeyRegistry::register_call(key)?;
                let lookup = PlaygroundKeyRegistry::lookup_call(key.address());
                json!({
                    "register": {"to": register.to, "value": register.value, "data": register.data},
                    "register_execution_gas": PlaygroundKeyRegistry::REGISTER_EXECUTION_GAS,
                    "lookup": {"to": lookup.to, "data": lookup.data},
                })
            }
            PlaygroundRequest::Eip1559Tx { key, tx } => to_value(tx.sign(self.key(key)?)?),
            PlaygroundRequest::RecoveryTx { tx } => to_value(tx.build()),
            PlaygroundRequest::PrecompileInput { key, hash } => {
                let (precompile, input) = self.key(key)?.precompile_input(hash)?;
                json!({
                    "precompile": precompile,
                    "input_len": input.len(),
                    "input": input,
                })
            }
            PlaygroundRequest::MultisigInitCode { k1_owner, pq_key } => {
                json!({ "init_code": PqMultisig::init_code(k1_owner, self.key(pq_key)?)? })
            }
            PlaygroundRequest::MultisigExecute {
                chain_id,
                account,
                nonce,
                call,
                k1_key,
                pq_key,
                signers,
            } => to_value(PqMultisig { chain_id, account }.execute(
                nonce,
                &call,
                self.key(k1_key)?,
                self.key(pq_key)?,
                signers,
            )?),
            PlaygroundRequest::ConfigDerive { salt, threshold, owners } => {
                let account = ConfigurableAccount::derive(salt, threshold, owners)?;
                json!({ "address": account.address(), "hash": account.config().hash(),
                    "config": Bytes::from(account.config().encoded()),
                    "new_account_gas": BaseTxRequest::NEW_ACCOUNT_GAS })
            }
            PlaygroundRequest::ConfigTx { account, config, keys, tx } => {
                let account = ConfigurableAccount::from_encoded(account, &config)?;
                let keys =
                    keys.into_iter().map(|key| self.key(key)).collect::<Result<Vec<_>, _>>()?;
                to_value(tx.sign_with(BaseTxSigner::Configurable(&account, &keys), None)?)
            }
            PlaygroundRequest::ConfigUpdate { account, config, threshold, owners } => {
                let account = ConfigurableAccount::from_encoded(account, &config)?;
                let (call, next) = account.update_config(threshold, owners)?;
                json!({ "call": {"to": call.to, "value": call.value, "data": call.data},
                    "hash": next.config().hash(), "config": Bytes::from(next.config().encoded()) })
            }
        };
        Ok(value)
    }

    fn key(&self, key: usize) -> Result<&PlaygroundKey, PlaygroundError> {
        self.keys.get(key).ok_or(PlaygroundError::UnknownKey(key))
    }

    fn insert(&mut self, key: PlaygroundKey) -> Value {
        let public_key = key.public_key();
        let info = KeyInfo {
            key: self.keys.len(),
            scheme: key.scheme(),
            address: key.address(),
            public_key_len: public_key.len(),
            public_key,
            signature_len: key.signature_len(),
        };
        self.keys.push(key);
        to_value(info)
    }
}

fn to_value(value: impl Serialize) -> Value {
    serde_json::to_value(value).expect("playground results serialize to JSON")
}

#[cfg(test)]
mod tests {
    use alloy_primitives::hex;
    use base_common_pq::PqScheme;

    use super::*;

    fn ok(playground: &mut Playground, request: Value) -> Value {
        let response: Value =
            serde_json::from_str(&playground.handle_json(&request.to_string())).unwrap();
        assert!(response.get("error").is_none(), "{response}");
        response["ok"].clone()
    }

    fn error(playground: &mut Playground, request: &str) -> String {
        let response: Value = serde_json::from_str(&playground.handle_json(request)).unwrap();
        response["error"].as_str().unwrap().to_owned()
    }

    #[test]
    fn precompile_input_is_message_key_and_a_verifying_signature() {
        let mut playground = Playground::default();
        let seed = format!("0x{}", hex::encode([3u8; 32]));
        let key = ok(
            &mut playground,
            json!({ "op": "key_from_seed", "scheme": "falcon512", "seed": seed }),
        );
        assert_eq!(key["public_key_len"], 897);
        assert_eq!(key["signature_len"], 666);

        let hash = B256::repeat_byte(0x44);
        let out = ok(
            &mut playground,
            json!({ "op": "precompile_input", "key": key["key"], "hash": hash }),
        );
        assert_eq!(out["precompile"], json!(PqScheme::Falcon512.authenticator()));
        assert_eq!(out["input_len"], 1595);
        let input: Bytes = serde_json::from_value(out["input"].clone()).unwrap();
        assert_eq!(
            PqScheme::Falcon512.verify_precompile_output(&input),
            Bytes::from(B256::with_last_byte(1))
        );
        let mut corrupted = input.to_vec();
        corrupted[1000] ^= 1;
        assert!(PqScheme::Falcon512.verify_precompile_output(&corrupted).is_empty());
    }

    /// Transaction requests go through JSON as the page sends them, fees as JSON numbers.
    #[test]
    fn transactions_are_built_from_page_json() {
        let mut playground = Playground::default();
        let seed = format!("0x{}", hex::encode([3u8; 32]));
        let pq = ok(
            &mut playground,
            json!({ "op": "key_from_seed", "scheme": "falcon512", "seed": seed }),
        );
        let k1 = ok(
            &mut playground,
            json!({ "op": "key_from_seed", "scheme": "secp256k1", "seed": seed }),
        );
        let fees = json!({ "chain_id": 84538453, "nonce": 0, "max_fee_per_gas": 2_000_000_000u64, "max_priority_fee_per_gas": 1 });
        let mut base = fees.clone();
        base["calls"] = json!([{ "to": k1["address"], "value": "0x1" }]);
        let tx = ok(&mut playground, json!({ "op": "base_tx", "key": pq["key"], "tx": base }));
        assert_eq!(tx["sender_auth_len"], 1583);
        assert_eq!(tx["sender"], pq["address"]);

        let mut deploy = fees;
        deploy["gas_limit"] = json!(1_000_000);
        deploy["to"] = Value::Null;
        deploy["data"] = ok(
            &mut playground,
            json!({ "op": "multisig_init_code", "k1_owner": k1["address"], "pq_key": pq["key"] }),
        )["init_code"]
            .clone();
        let created =
            ok(&mut playground, json!({ "op": "eip1559_tx", "key": k1["key"], "tx": deploy }));
        let deployer: Address = serde_json::from_value(k1["address"].clone()).unwrap();
        assert_eq!(created["created"], json!(deployer.create(0)));
    }

    /// The page's registry flow: the registration call of a Falcon-512 key, then a signature-only
    /// transfer and the full form on request.
    #[test]
    fn key_registration_and_signature_only_transfers_from_page_json() {
        let mut playground = Playground::default();
        let seed = format!("0x{}", hex::encode([3u8; 32]));
        let pq = ok(
            &mut playground,
            json!({ "op": "key_from_seed", "scheme": "falcon512", "seed": seed }),
        );
        let registration =
            ok(&mut playground, json!({ "op": "key_registration", "key": pq["key"] }));
        let registry = json!(base_common_pq::PqKeyRegistry::ADDRESS);
        assert_eq!(registration["register"]["to"], registry);
        assert_eq!(registration["lookup"]["to"], registry);
        assert_eq!(
            registration["register_execution_gas"],
            PlaygroundKeyRegistry::REGISTER_EXECUTION_GAS
        );

        let tx = json!({ "chain_id": 84538453, "nonce": 1, "max_fee_per_gas": 2_000_000_000u64,
            "max_priority_fee_per_gas": 1, "calls": [{ "to": pq["address"], "value": "0x1" }] });
        let omitted = ok(
            &mut playground,
            json!({ "op": "base_tx", "key": pq["key"], "tx": tx, "omit_key": true }),
        );
        let full = ok(&mut playground, json!({ "op": "base_tx", "key": pq["key"], "tx": tx }));
        assert_eq!(omitted["sender_auth_len"], 686);
        assert_eq!(full["sender_auth_len"], 1583);

        let k1 = ok(
            &mut playground,
            json!({ "op": "key_from_seed", "scheme": "secp256k1", "seed": seed }),
        );
        let refused = json!({ "op": "key_registration", "key": k1["key"] }).to_string();
        assert!(error(&mut playground, &refused).contains("Secp256k1"));
    }

    #[test]
    fn schemes_list_every_node_scheme_with_its_sizes_and_precompile() {
        let schemes = ok(&mut Playground::default(), json!({ "op": "schemes" }));
        let schemes = schemes.as_array().unwrap();
        assert_eq!(schemes[0]["scheme"], "secp256k1");
        assert_eq!(schemes[0]["precompile"], Value::Null);
        for scheme in PqScheme::ALL {
            let info = schemes
                .iter()
                .find(|info| info["precompile"] == json!(scheme.authenticator()))
                .unwrap();
            assert_eq!(info["signature_len"], scheme.signature_len());
            assert_eq!(info["public_key_len"], scheme.public_key_len());
        }
        let p521 = schemes.iter().find(|info| info["scheme"] == "p521").unwrap();
        assert!(p521["label"].as_str().unwrap().contains("classical"));
    }

    /// The page's M-of-N flow: derive from weighted owners, then sign with chosen owners.
    #[test]
    fn config_tx_refuses_a_non_minimal_signer_set_from_page_json() {
        let mut playground = Playground::default();
        let keys: Vec<Value> = (1u8..=2)
            .map(|seed| {
                let seed = format!("0x{}", hex::encode([seed; 32]));
                ok(
                    &mut playground,
                    json!({ "op": "key_from_seed", "scheme": "secp256k1", "seed": seed }),
                )
            })
            .collect();
        let account = ok(
            &mut playground,
            json!({ "op": "config_derive", "salt": B256::ZERO, "threshold": 2,
                "owners": [[keys[0]["address"], 2], [keys[1]["address"], 1]] }),
        );
        let tx = json!({ "chain_id": 84538453, "nonce": 0, "max_fee_per_gas": 2_000_000_000u64,
            "max_priority_fee_per_gas": 1, "calls": [{ "to": keys[1]["address"], "value": "0x1" }] });
        let request = |signers: &[&Value]| {
            json!({ "op": "config_tx", "account": account["address"], "config": account["config"],
                "keys": signers.iter().map(|key| key["key"].clone()).collect::<Vec<_>>(), "tx": tx })
        };
        let heavy = ok(&mut playground, request(&[&keys[0]]));
        assert_eq!(heavy["sender"], account["address"]);
        let refused = error(&mut playground, &request(&[&keys[0], &keys[1]]).to_string());
        assert!(refused.contains("not minimal"), "{refused}");
    }

    #[test]
    fn bad_requests_are_errors() {
        let mut playground = Playground::default();
        assert!(error(&mut playground, "not json").starts_with("invalid request"));
        assert_eq!(
            error(
                &mut playground,
                r#"{"op":"sign","key":0,"hash":"0x0000000000000000000000000000000000000000000000000000000000000000"}"#
            ),
            "unknown key 0"
        );
        let seed = format!("0x{}", hex::encode([3u8; 32]));
        let k1 = ok(
            &mut playground,
            json!({ "op": "key_from_seed", "scheme": "secp256k1", "seed": seed }),
        );
        let request =
            json!({ "op": "precompile_input", "key": k1["key"], "hash": B256::ZERO }).to_string();
        assert!(error(&mut playground, &request).contains("Secp256k1"));
    }
}
