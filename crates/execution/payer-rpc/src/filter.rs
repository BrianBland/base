//! Local checks applied before a payer request is forwarded.

use std::str::FromStr;

use alloy_primitives::{Address, hex};
use base_common_consensus::{
    BaseTxEnvelope, TxBaseConstants, TxBaseRecoveryAuth, decode_2718_canonical,
};
use serde_json::{Map, Value};
use thiserror::Error;

/// Rejects payer requests that should not be forwarded.
#[derive(Debug)]
pub struct PayerRequestFilter;

impl PayerRequestFilter {
    /// Maximum decoded `payer_sendTransaction` payload, in bytes.
    pub const MAX_TRANSACTION_BYTES: usize = 128 * 1024;

    /// Maximum JSON size of a payer request, in bytes: a hex-encoded
    /// [`Self::MAX_TRANSACTION_BYTES`] payload plus 32 kibibytes for `context` and framing.
    pub const MAX_REQUEST_BYTES: usize = 2 * Self::MAX_TRANSACTION_BYTES + 32 * 1024;

    /// Most bytes a recovery's sender auth blob can take: the recovery proof limit plus room for
    /// the authenticator, the RLP framing, `hash_id` and a configuration of at most 48 owners.
    /// A transaction's recovery auth blob counts towards neither [`Self::MAX_TRANSACTION_BYTES`]
    /// nor [`Self::MAX_REQUEST_BYTES`], as it does not count towards the pool's input limit.
    pub const MAX_RECOVERY_AUTH_BYTES: usize = TxBaseRecoveryAuth::MAX_PROOF_LEN + 4 * 1024;

    /// Checks a `payer_getTerms` body against `chain_id`.
    pub fn validate_get_terms(request: &Value, chain_id: u64) -> Result<(), PayerRequestError> {
        let object = Self::object(request)?;
        let request_chain_id = object
            .get("chainId")
            .and_then(Self::parse_chain_id)
            .ok_or(PayerRequestError::MissingChainId)?;
        if request_chain_id != chain_id {
            return Err(PayerRequestError::ChainIdMismatch);
        }
        let from =
            object.get("from").and_then(Value::as_str).ok_or(PayerRequestError::MissingFrom)?;
        if Address::from_str(from).is_err() {
            return Err(PayerRequestError::MissingFrom);
        }

        match (Self::intent_field(object.get("calls"))?, Self::intent_field(object.get("frames"))?)
        {
            (IntentField::Absent, IntentField::Absent) => Ok(()),
            (IntentField::Array(calls), IntentField::Absent) => Self::validate_calls(calls),
            (IntentField::Absent, IntentField::Array(frames)) => Self::validate_frames(frames),
            (IntentField::Array(_), IntentField::Array(_)) => Err(PayerRequestError::IntentShape),
        }
    }

    /// Checks a `payer_sendTransaction` body and returns its decoded transaction bytes.
    pub fn validate_send_transaction(request: &Value) -> Result<Vec<u8>, PayerRequestError> {
        let size = Self::size(request);
        if size > Self::MAX_REQUEST_BYTES + 2 * Self::MAX_RECOVERY_AUTH_BYTES {
            return Err(PayerRequestError::TooLarge);
        }
        let object = request.as_object().ok_or(PayerRequestError::NotAnObject)?;
        let transaction = object
            .get("transaction")
            .and_then(Value::as_str)
            .ok_or(PayerRequestError::InvalidTransaction)?;
        let bytes = hex::decode(transaction).map_err(|_| PayerRequestError::InvalidTransaction)?;
        let recovery_auth_len = Self::recovery_auth_len(&bytes);
        if size > Self::MAX_REQUEST_BYTES + 2 * recovery_auth_len {
            return Err(PayerRequestError::TooLarge);
        }
        if bytes.is_empty() || bytes.len() > Self::MAX_TRANSACTION_BYTES + recovery_auth_len {
            return Err(PayerRequestError::InvalidTransaction);
        }
        if let Some(context) = object.get("context")
            && !context.is_null()
            && !context.is_object()
        {
            return Err(PayerRequestError::InvalidContext);
        }
        Ok(bytes)
    }

    fn object(request: &Value) -> Result<&Map<String, Value>, PayerRequestError> {
        if Self::size(request) > Self::MAX_REQUEST_BYTES {
            return Err(PayerRequestError::TooLarge);
        }
        request.as_object().ok_or(PayerRequestError::NotAnObject)
    }

    fn size(request: &Value) -> usize {
        serde_json::to_vec(request).map(|bytes| bytes.len()).unwrap_or(usize::MAX)
    }

    /// The length of `transaction`'s sender auth blob when it is a well-formed recovery, whose
    /// proof [`TxBaseRecoveryAuth::parse`] bounds; zero otherwise.
    fn recovery_auth_len(transaction: &[u8]) -> usize {
        match decode_2718_canonical::<BaseTxEnvelope>(transaction) {
            Ok(BaseTxEnvelope::Base(signed)) => TxBaseRecoveryAuth::parse(signed.sender_auth())
                .map_or(0, |_| signed.sender_auth().len()),
            _ => 0,
        }
    }

    fn parse_chain_id(value: &Value) -> Option<u64> {
        let raw = value.as_str()?;
        let hex_digits = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X"))?;
        if hex_digits.is_empty() || !hex_digits.chars().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        u64::from_str_radix(hex_digits, 16).ok()
    }

    const fn intent_field(value: Option<&Value>) -> Result<IntentField<'_>, PayerRequestError> {
        match value {
            None | Some(Value::Null) => Ok(IntentField::Absent),
            Some(Value::Array(items)) => Ok(IntentField::Array(items)),
            Some(_) => Err(PayerRequestError::IntentShape),
        }
    }

    fn validate_calls(calls: &[Value]) -> Result<(), PayerRequestError> {
        if calls.iter().any(|call| call.get("to").and_then(Value::as_str).is_none()) {
            return Err(PayerRequestError::InvalidCalls);
        }
        Ok(())
    }

    const fn validate_frames(frames: &[Value]) -> Result<(), PayerRequestError> {
        if frames.is_empty() || frames.len() > TxBaseConstants::MAX_CALL_PHASES_PER_TX {
            return Err(PayerRequestError::InvalidFrames);
        }
        Ok(())
    }
}

enum IntentField<'a> {
    Absent,
    Array(&'a Vec<Value>),
}

/// A payer request rejected before it is forwarded.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PayerRequestError {
    /// The JSON body exceeds [`PayerRequestFilter::MAX_REQUEST_BYTES`], plus twice the length of a
    /// recovery's sender auth blob.
    #[error("payer request exceeds the size limit")]
    TooLarge,
    /// The parameter is not a JSON object.
    #[error("payer request must be an object")]
    NotAnObject,
    /// `payer_getTerms` is missing `chainId`.
    #[error("payer_getTerms requires chainId")]
    MissingChainId,
    /// `chainId` is not this node's chain.
    #[error("payer request chainId does not match this node")]
    ChainIdMismatch,
    /// `payer_getTerms` is missing a sender address.
    #[error("payer_getTerms requires from")]
    MissingFrom,
    /// `payer_getTerms` carries both `calls` and `frames`, or one of them is not a list.
    #[error("payer_getTerms accepts at most one of calls or frames, as a list")]
    IntentShape,
    /// A call in `calls` is missing `to`.
    #[error("payer_getTerms calls must be a list of call objects")]
    InvalidCalls,
    /// `frames` is empty or has more entries than a Base transaction has call phases.
    #[error("payer_getTerms frames must be a non-empty list")]
    InvalidFrames,
    /// `transaction` is missing, empty, or larger than the size cap, which does not count a
    /// recovery's sender auth blob.
    #[error("payer_sendTransaction requires a hex-encoded transaction")]
    InvalidTransaction,
    /// `context` is present and is not an object.
    #[error("payer request context must be an object")]
    InvalidContext,
}

#[cfg(test)]
mod tests {
    use alloy_eips::Encodable2718;
    use alloy_primitives::Bytes;
    use base_common_consensus::{TxBaseAccountConfig, TxBaseAccountOwner, TxBaseSigned};
    use base_common_pq_recovery::test_utils::RecoveryFixture;
    use serde_json::json;

    use super::*;

    const CHAIN_ID: u64 = 8453;

    fn terms() -> Value {
        json!({
            "chainId": "0x2105",
            "from": "0x0000000000000000000000000000000000000001",
            "calls": [{ "to": "0x0000000000000000000000000000000000000002" }]
        })
    }

    #[test]
    fn get_terms_accepts_a_call_intent() {
        assert!(PayerRequestFilter::validate_get_terms(&terms(), CHAIN_ID).is_ok());
    }

    #[test]
    fn get_terms_rejects_a_different_chain() {
        let mut request = terms();
        request["chainId"] = json!("0x14a34");

        assert_eq!(
            PayerRequestFilter::validate_get_terms(&request, CHAIN_ID),
            Err(PayerRequestError::ChainIdMismatch)
        );
    }

    #[test]
    fn get_terms_accepts_at_most_one_intent() {
        let mut both = terms();
        both["frames"] = json!([{ "mode": "0x2" }]);
        assert_eq!(
            PayerRequestFilter::validate_get_terms(&both, CHAIN_ID),
            Err(PayerRequestError::IntentShape)
        );

        let mut neither = terms();
        neither.as_object_mut().unwrap().remove("calls");
        assert!(PayerRequestFilter::validate_get_terms(&neither, CHAIN_ID).is_ok());

        let mut no_calls = terms();
        no_calls["calls"] = json!([]);
        assert!(PayerRequestFilter::validate_get_terms(&no_calls, CHAIN_ID).is_ok());
    }

    #[test]
    fn get_terms_accepts_frames_up_to_the_call_phase_limit() {
        let mut request = terms();
        request.as_object_mut().unwrap().remove("calls");
        request["frames"] = json!(vec![json!({}); TxBaseConstants::MAX_CALL_PHASES_PER_TX]);
        assert!(PayerRequestFilter::validate_get_terms(&request, CHAIN_ID).is_ok());

        request["frames"] = json!(vec![json!({}); TxBaseConstants::MAX_CALL_PHASES_PER_TX + 1]);
        assert_eq!(
            PayerRequestFilter::validate_get_terms(&request, CHAIN_ID),
            Err(PayerRequestError::InvalidFrames)
        );
    }

    #[test]
    fn send_transaction_rejects_empty_and_accepts_a_payload() {
        assert_eq!(
            PayerRequestFilter::validate_send_transaction(&json!({ "transaction": "0x" })),
            Err(PayerRequestError::InvalidTransaction)
        );
        assert!(
            PayerRequestFilter::validate_send_transaction(&json!({
                "transaction": "0x02",
                "context": { "appId": "demo" }
            }))
            .is_ok()
        );
    }

    #[test]
    fn send_transaction_accepts_exactly_the_transaction_size_cap() {
        let at_cap = hex::encode_prefixed(vec![0x02; PayerRequestFilter::MAX_TRANSACTION_BYTES]);
        assert!(
            PayerRequestFilter::validate_send_transaction(&json!({ "transaction": at_cap }))
                .is_ok()
        );

        let over = hex::encode_prefixed(vec![0x02; PayerRequestFilter::MAX_TRANSACTION_BYTES + 1]);
        assert_eq!(
            PayerRequestFilter::validate_send_transaction(&json!({ "transaction": over })),
            Err(PayerRequestError::InvalidTransaction)
        );
    }

    /// A sponsored recovery carrying the committed fixture proof (about 223 KB, 446 KB of hex)
    /// passes both size caps, which do not count its sender auth blob; the rest of the
    /// transaction is still held to the transaction cap.
    #[test]
    fn send_transaction_exempts_only_a_recovery_auth_blob_from_the_size_caps() {
        let config = TxBaseAccountConfig {
            salt: RecoveryFixture::SALT,
            version: 0,
            threshold: 1,
            owners: vec![TxBaseAccountOwner { owner: Address::repeat_byte(0x22), weight: 1 }],
        };
        let auth = Bytes::from(TxBaseRecoveryAuth::encode(
            RecoveryFixture::HASH_ID,
            &config,
            RecoveryFixture::PROOF,
        ));
        let request = |tx| {
            let signed = TxBaseSigned::new(tx, auth.clone(), Bytes::new());
            let raw = BaseTxEnvelope::Base(signed).encoded_2718();
            json!({ "transaction": hex::encode_prefixed(raw), "context": { "appId": "demo" } })
        };
        let mut tx = RecoveryFixture::tx();
        tx.payer = Some(Address::repeat_byte(0xaa));

        let sponsored = request(tx.clone());
        assert!(PayerRequestFilter::size(&sponsored) > PayerRequestFilter::MAX_REQUEST_BYTES);
        assert!(PayerRequestFilter::validate_send_transaction(&sponsored).is_ok());

        tx.metadata = Bytes::from(vec![0xab; PayerRequestFilter::MAX_TRANSACTION_BYTES]);
        assert_eq!(
            PayerRequestFilter::validate_send_transaction(&request(tx)),
            Err(PayerRequestError::InvalidTransaction)
        );
    }
}
