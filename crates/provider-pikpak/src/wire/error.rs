use mypikpak_domain::error::DomainError;
use serde_json::Value;

use crate::transport::classify;

#[derive(Clone, PartialEq, Eq)]
pub struct WireError {
    pub status: u16,
    pub code: Option<String>,
    pub error_code: Option<i64>,
    pub description: Option<String>,
    pub retry_after_ms: Option<u64>,
}

impl std::fmt::Debug for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WireError")
            .field("status", &self.status)
            .field("code", &self.code)
            .field("error_code", &self.error_code)
            .field("description", &"[REDACTED]")
            .field("retry_after_ms", &self.retry_after_ms)
            .finish()
    }
}

pub fn parse(status: u16, body: &Value) -> WireError {
    let code = body.get("error").and_then(Value::as_str).map(str::to_owned);
    let error_code = body.get("error_code").and_then(|value| {
        value
            .as_i64()
            .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
    });
    let description = body
        .get("error_description")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            body.get("error_details")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(|v| v.get("detail"))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            body.get("details")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(|v| v.get("detail"))
                .and_then(Value::as_str)
        })
        .or_else(|| body.get("message").and_then(Value::as_str))
        .map(str::to_owned);
    let retry_after_ms = body
        .get(crate::http_port::RETRY_AFTER_MS_FIELD)
        .and_then(Value::as_u64);
    WireError {
        status,
        code,
        error_code,
        description,
        retry_after_ms,
    }
}

/// Adapter for the public `WireError` shape; the classification table lives
/// in [`crate::transport::classify::map_signal`] (BE-R1).
pub fn map_error(error: &WireError) -> DomainError {
    classify::map_signal(
        &classify::signal_from_wire(error),
        false,
        classify::ErrorPolicy::Api,
    )
}

/// `global_file_token_invalid`: the `x-global-file-token` of the chain
/// expired while the password itself says nothing (PV4-10).
pub fn token_invalid(error: &WireError) -> bool {
    error.code.as_deref() == Some("global_file_token_invalid")
}
