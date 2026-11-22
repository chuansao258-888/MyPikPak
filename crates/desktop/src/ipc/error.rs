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

pub enum DriveContext {
    Initial,
    Append,
    Details,
}

impl IpcError {
    pub fn drive(error: DomainError, context: DriveContext, operation: &'static str) -> Self {
        let mut mapped = Self::from(error);
        mapped.operation_id = Some(operation.into());
        mapped.message_key = match error {
            DomainError::NetworkFailed | DomainError::DriveTimeout => match context {
                DriveContext::Initial => "drive.load_failed",
                DriveContext::Append => "drive.append_failed",
                DriveContext::Details => "drive.details_failed",
            },
            DomainError::Cancelled => "drive.cancelled",
            _ => mapped.message_key,
        };
        mapped
    }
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
            DomainError::DriveNotFound => ("drive_not_found", "drive.not_found", None),
            DomainError::DriveTimeout => ("drive_timeout", "drive.load_failed", Manual),
            DomainError::DriveInvalidResponse => {
                ("drive_invalid_response", "drive.invalid_response", None)
            }
            DomainError::DrivePaginationLimit => {
                ("drive_pagination_limit", "drive.pagination_limit", None)
            }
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
