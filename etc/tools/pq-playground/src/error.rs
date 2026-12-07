use std::str::FromStr;

use alloy_primitives::Address;
use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

/// An HTTP API failure, rendered as `{"error": message}` (plus `"code"` when set).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    /// Response status.
    pub status: StatusCode,
    /// Human-readable message.
    pub message: String,
    /// Stable machine-readable code, for errors the page reacts to.
    pub code: Option<&'static str>,
}

impl ApiError {
    /// A 400 for an invalid request.
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self { status: StatusCode::BAD_REQUEST, message: message.into(), code: None }
    }

    /// A 502 for a failed devnet RPC call. The message names the failure, never the request.
    pub fn rpc(error: &eyre::Report) -> Self {
        Self {
            status: StatusCode::BAD_GATEWAY,
            message: format!("devnet RPC failed: {error}"),
            code: None,
        }
    }

    /// Parses a `0x`-prefixed 40-digit hex address, rejecting the zero address.
    pub fn parse_address(field: &str, value: &str) -> Result<Address, Self> {
        let invalid = || Self::bad_request(format!("{field} must be 0x and 40 hex digits"));
        let digits = value.strip_prefix("0x").ok_or_else(invalid)?;
        if digits.len() != 40 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        let address = Address::from_str(digits).map_err(|_| invalid())?;
        if address.is_zero() {
            return Err(Self::bad_request(format!("{field} must not be the zero address")));
        }
        Ok(address)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = match self.code {
            Some(code) => json!({ "error": self.message, "code": code }),
            None => json!({ "error": self.message }),
        };
        (self.status, Json(body)).into_response()
    }
}
