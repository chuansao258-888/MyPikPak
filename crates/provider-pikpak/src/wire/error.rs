use mypikpak_domain::error::DomainError;
use serde_json::Value;

#[derive(Clone, PartialEq, Eq)]
pub struct WireError {
    pub status: u16,
    pub code: Option<String>,
    pub description: Option<String>,
}

impl std::fmt::Debug for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WireError")
            .field("status", &self.status)
            .field("code", &self.code)
            .field("description", &"[REDACTED]")
            .finish()
    }
}

pub fn parse(status: u16, body: &Value) -> WireError {
    let code = body.get("error").and_then(Value::as_str).map(str::to_owned);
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
    WireError {
        status,
        code,
        description,
    }
}

pub fn map_error(error: &WireError) -> DomainError {
    if error.status == 401 || error.code.as_deref() == Some("unauthenticated") {
        return DomainError::AuthExpired;
    }
    if error.status == 403 {
        return DomainError::PermissionDenied;
    }
    if error.status == 404
        || error.code.as_deref() == Some("file_not_found")
        || error.code.as_deref() == Some("phrase_not_exists_in_share")
    {
        return DomainError::DriveNotFound;
    }
    if matches!(error.status, 429 | 500 | 502 | 503 | 504 | 509) {
        return DomainError::NetworkFailed;
    }
    if error.code.as_deref() == Some("file_space_not_enough") {
        return DomainError::UploadLimitExceeded;
    }
    if (400..500).contains(&error.status) {
        DomainError::InvalidInput
    } else {
        DomainError::DriveInvalidResponse
    }
}
