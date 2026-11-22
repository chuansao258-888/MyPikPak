use mypikpak_domain::error::{DomainError, RetryPolicy};
use serde::Serialize;
use specta::Type;

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct IpcError {
    pub code: &'static str,
    pub message_key: &'static str,
    pub retry: RetryPolicy,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
}

impl From<DomainError> for IpcError {
    fn from(error: DomainError) -> Self {
        use RetryPolicy::{Manual, None};
        let (code, message_key, retry) = match error {
            DomainError::UnsupportedCapability => {
                ("unsupported_capability", "ipc.unsupported_capability", None)
            }
            DomainError::PermissionDenied => ("permission_denied", "ipc.permission_denied", None),
            DomainError::InvalidInput => ("invalid_input", "ipc.invalid_input", None),
            DomainError::SessionChanged => ("session_changed", "session.changed", None),
            DomainError::RequestConflict => ("request_conflict", "ipc.request_conflict", None),
            DomainError::LaunchFailed => ("launch_failed", "auth.launch_failed", Manual),
            DomainError::AuthDenied => ("auth_denied", "auth.rejected", Manual),
            DomainError::AuthExpired => ("auth_expired", "auth.expired", Manual),
            DomainError::NetworkFailed => ("network_failed", "auth.network_failed", Manual),
            DomainError::StorageFailed => ("storage_failed", "auth.storage_failed", Manual),
            DomainError::Cancelled => ("cancelled", "auth.cancelled", Manual),
        };
        Self {
            code,
            message_key,
            retry,
            operation_id: Option::None,
        }
    }
}
