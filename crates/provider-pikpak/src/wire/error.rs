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
    if let Some(password) = unzip_password_error(error) {
        return password;
    }
    if error.status == 401 || error.code.as_deref() == Some("unauthenticated") {
        return DomainError::AuthExpired;
    }
    if error.status == 403 {
        return DomainError::PermissionDenied;
    }
    if error.status == 400
        && error
            .description
            .as_deref()
            .is_some_and(|text| text.to_ascii_lowercase().contains("already in recycler"))
    {
        return DomainError::DriveNotFound;
    }
    if error.status == 404
        || error.code.as_deref() == Some("file_not_found")
        || error.code.as_deref() == Some("phrase_not_exists_in_share")
    {
        return DomainError::DriveNotFound;
    }
    if error.status == 429 {
        return DomainError::RateLimited;
    }
    if matches!(error.status, 500 | 502 | 503 | 504 | 509) {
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

/// The `unzip_password_*` family (ARC chain, §2.8) — the generic PV-04 table
/// cannot express these and core prompts on the two distinct codes. Only the
/// code name is inspected; server description text never leaves `WireError`
/// (PV-03). `global_file_token_invalid` is NOT a password answer (PV4-10):
/// `token_invalid` renews the chain instead.
pub fn unzip_password_error(error: &WireError) -> Option<DomainError> {
    let code = error.code.as_deref()?;
    if code == "unzip_password_required" {
        return Some(DomainError::ArchivePasswordRequired);
    }
    // Only `unzip_password_required` is evidenced; the other
    // `unzip_password_*` values map to Incorrect inferentially (reported).
    // `global_file_token_invalid` is NOT a password answer (PV4-10).
    code.starts_with("unzip_password_")
        .then_some(DomainError::ArchivePasswordIncorrect)
}

/// `global_file_token_invalid`: the `x-global-file-token` of the chain
/// expired while the password itself says nothing (PV4-10).
pub fn token_invalid(error: &WireError) -> bool {
    error.code.as_deref() == Some("global_file_token_invalid")
}
