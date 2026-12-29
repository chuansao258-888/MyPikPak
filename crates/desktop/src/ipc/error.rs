use mypikpak_domain::error::{DomainError, RetryPolicy};
use serde::Serialize;
use specta::Type;

#[derive(Clone, Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct IpcError {
    pub code: &'static str,
    pub message_key: &'static str,
    pub retry: RetryPolicy,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
}

#[derive(Clone, Copy)]
pub enum DriveContext {
    Initial,
    Append,
    Details,
}

impl DriveContext {
    pub fn from_cursor(cursor_present: bool) -> Self {
        if cursor_present {
            Self::Append
        } else {
            Self::Initial
        }
    }
}

pub enum SearchContext {
    Initial,
    Append,
    Index,
    History,
}

impl IpcError {
    pub fn search(error: DomainError, context: SearchContext, operation: &'static str) -> Self {
        let mut mapped = Self::from(error);
        mapped.operation_id = Some(operation.into());
        mapped.message_key = match error {
            DomainError::SearchCursorExpired => "search.cursor_expired",
            DomainError::NetworkFailed | DomainError::DriveTimeout => match context {
                SearchContext::Initial => "search.load_failed",
                SearchContext::Append => "search.append_failed",
                SearchContext::Index | SearchContext::History => "search.remote_failed",
            },
            DomainError::StorageFailed => match context {
                SearchContext::Index | SearchContext::History => "search.storage_failed",
                _ => "search.load_failed",
            },
            DomainError::InvalidInput => match context {
                SearchContext::History => "search.history_invalid",
                _ => "ipc.invalid_input",
            },
            DomainError::UnsupportedCapability => "ipc.unsupported_capability",
            _ => mapped.message_key,
        };
        if matches!(
            error,
            DomainError::StorageFailed | DomainError::NetworkFailed | DomainError::DriveTimeout
        ) {
            mapped.retry = RetryPolicy::Manual;
        }
        if matches!(
            error,
            DomainError::SearchCursorExpired | DomainError::InvalidInput
        ) {
            mapped.retry = RetryPolicy::None;
        }
        mapped
    }
}

impl IpcError {
    pub fn share(error: DomainError, operation: &'static str, failed_key: &'static str) -> Self {
        let mut mapped = Self::write(error, operation, failed_key);
        match error {
            DomainError::ConfirmationInvalidated => {
                mapped.message_key = "share.confirmation_invalidated"
            }
            DomainError::OperationNotFound => mapped.message_key = "share.operation_not_found",
            DomainError::DrivePaginationLimit => {
                mapped.code = "pagination_limit";
                mapped.message_key = "share.pagination_limit";
            }
            DomainError::DriveInvalidResponse => {
                mapped.code = "invalid_response";
                mapped.message_key = "ipc.invalid_response";
            }
            DomainError::RateLimited | DomainError::RateLimitedFor(_) => {
                mapped.message_key = "ipc.rate_limited"
            }
            _ => {}
        }
        mapped
    }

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

    pub fn trash(error: DomainError, context: DriveContext, operation: &'static str) -> Self {
        let mut mapped = Self::from(error);
        mapped.operation_id = Some(operation.into());
        mapped.message_key = match error {
            DomainError::NetworkFailed | DomainError::DriveTimeout => match context {
                DriveContext::Initial => "trash.load_failed",
                DriveContext::Append => "trash.append_failed",
                DriveContext::Details => "trash.details_failed",
            },
            DomainError::Cancelled => "trash.cancelled",
            _ => mapped.message_key,
        };
        mapped
    }

    pub fn write(error: DomainError, operation: &'static str, failed_key: &'static str) -> Self {
        let mut mapped = Self::from(error);
        mapped.operation_id = Some(operation.into());
        mapped.message_key = match error {
            DomainError::NetworkFailed | DomainError::DriveTimeout => failed_key,
            _ => mapped.message_key,
        };
        mapped
    }

    pub fn stale_request() -> Self {
        Self {
            code: "stale_request",
            message_key: "window.stale_request",
            retry: RetryPolicy::None,
            operation_id: Option::None,
        }
    }

    pub fn close_failed() -> Self {
        Self {
            code: "close_failed",
            message_key: "window.close_failed",
            retry: RetryPolicy::Manual,
            operation_id: Option::None,
        }
    }

    pub fn window_failed() -> Self {
        Self {
            code: "window_failed",
            message_key: "playback.window_failed",
            retry: RetryPolicy::Manual,
            operation_id: Some("playback_open".into()),
        }
    }

    pub fn too_many_viewers() -> Self {
        Self {
            code: "too_many_viewers",
            message_key: "playback.too_many_viewers",
            retry: RetryPolicy::None,
            operation_id: Some("playback_open".into()),
        }
    }

    pub fn playback(error: DomainError, operation: &'static str) -> Self {
        let mut mapped = Self::from(error);
        mapped.operation_id = Some(operation.into());
        if error == DomainError::DriveNotFound {
            mapped.code = "media_unavailable";
            mapped.message_key = "playback.media_unavailable";
            mapped.retry = RetryPolicy::None;
        } else if error == DomainError::ConfirmationInvalidated {
            mapped.message_key = "play_history.confirmation_invalidated";
        } else if error == DomainError::LaunchFailed {
            mapped.message_key = "playback.launch_failed";
        } else if error == DomainError::NetworkFailed {
            mapped.message_key = "playback.network_failed";
        }
        mapped
    }

    pub fn unknown(
        operation: &'static str,
        receipt: Option<String>,
        message_key: &'static str,
    ) -> Self {
        let mut mapped = Self::from(DomainError::MutationUnknown);
        mapped.operation_id = Some(receipt.unwrap_or_else(|| operation.into()));
        mapped.message_key = message_key;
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
            DomainError::IdentityUnavailable => {
                ("identity_unavailable", "ipc.identity_unavailable", None)
            }
            DomainError::AppleWebConfigUnavailable => (
                "apple_web_config_unavailable",
                "auth.apple_web_config_unavailable",
                Manual,
            ),
            DomainError::PermissionDenied => ("permission_denied", "ipc.permission_denied", None),
            DomainError::InvalidInput => ("invalid_input", "ipc.invalid_input", None),
            DomainError::InvalidCursor => ("invalid_cursor", "drive.invalid_cursor", None),
            DomainError::SessionChanged => ("session_changed", "session.changed", None),
            DomainError::StaleSession => ("stale_session", "session.stale", None),
            DomainError::OrganizeTooManyFailures => {
                ("too_many_failures", "ipc.storage_failed", None)
            }
            DomainError::UndoUnfinished => ("undo_unfinished", "ipc.request_conflict", None),
            DomainError::RequestConflict => ("request_conflict", "ipc.request_conflict", None),
            DomainError::LaunchFailed => ("launch_failed", "auth.launch_failed", Manual),
            DomainError::AuthDenied => ("auth_denied", "auth.rejected", Manual),
            DomainError::AuthExpired => ("auth_expired", "auth.expired", Manual),
            DomainError::PhoneNotRegistered => {
                ("phone_not_registered", "auth.phone_not_registered", Manual)
            }
            DomainError::CaptchaCancelled => {
                ("captcha_cancelled", "auth.captcha_cancelled", Manual)
            }
            DomainError::NetworkFailed => ("network_failed", "auth.network_failed", Manual),
            DomainError::ScrapeLoginRequired => (
                "scrape_login_required",
                "library.scrape.login_required",
                Manual,
            ),
            DomainError::ScrapeCheckRequired => (
                "scrape_check_required",
                "library.scrape.check_required",
                Manual,
            ),
            DomainError::ScrapeSourceUnavailable => (
                "scrape_source_unavailable",
                "library.scrape.source_unavailable",
                Manual,
            ),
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
            DomainError::DestinationUnavailable => (
                "destination_unavailable",
                "transfer.destination_unavailable",
                Manual,
            ),
            DomainError::FileFailed => ("file_failed", "transfer.file_failed", Manual),
            DomainError::RateLimited | DomainError::RateLimitedFor(_) => {
                ("rate_limited", "transfer.rate_limited", Manual)
            }
            DomainError::TransferNotFound => ("transfer_not_found", "transfer.not_found", None),
            DomainError::TransferSourceExpired => {
                ("transfer_source_expired", "transfer.source_expired", Manual)
            }
            DomainError::TransferSourceMismatch => (
                "transfer_source_mismatch",
                "transfer.source_mismatch",
                Manual,
            ),
            DomainError::TransferFolderLimit => {
                ("transfer_folder_limit", "transfer.folder_limit", None)
            }
            DomainError::MoveIntoSubtree => ("invalid_input", "drive.move_into_subtree", None),
            DomainError::ConfirmationInvalidated => (
                "confirmation_invalidated",
                "trash.confirmation_invalidated",
                None,
            ),
            DomainError::TrashNotFound => ("trash_not_found", "trash.not_found", None),
            DomainError::OperationNotFound => {
                ("operation_not_found", "drive.operation_not_found", None)
            }
            DomainError::MutationUnknown => (
                "outcome_unknown",
                "drive.mutation_unknown",
                RetryPolicy::Reconcile,
            ),
            DomainError::TrashScopeLimit => ("trash_scope_limit", "trash.scope_limit", None),
            DomainError::ShareNotFound => ("share_not_found", "share.not_found", None),
            DomainError::ShareRestoreOwn => ("share_restore_own", "share.restore_own", None),
            DomainError::PasscodeRequired => ("passcode_required", "share.passcode_required", None),
            DomainError::PasscodeInvalid => ("passcode_invalid", "share.passcode_invalid", Manual),
            DomainError::SourceChanged => ("source_changed", "upload.source_changed", None),
            DomainError::SourceUnreadable => {
                ("source_unreadable", "upload.source_unreadable", Manual)
            }
            DomainError::FileDialogUnavailable => (
                "file_dialog_unavailable",
                "ipc.file_dialog_unavailable",
                Manual,
            ),
            DomainError::CheckpointRejected => {
                ("checkpoint_rejected", "upload.checkpoint_rejected", Manual)
            }
            DomainError::OutcomeUnknown => (
                "outcome_unknown",
                "upload.outcome_unknown",
                RetryPolicy::Reconcile,
            ),
            DomainError::DriveSpaceFull => ("drive_space_full", "drive.space_full", Manual),
            DomainError::TrafficQuotaReached => {
                ("traffic_quota_reached", "drive.traffic_quota", Manual)
            }
            DomainError::DailyTaskLimit => ("daily_task_limit", "drive.daily_limit", Manual),
            DomainError::UploadLimitExceeded => {
                ("upload_limit_exceeded", "upload.limit_exceeded", None)
            }
            DomainError::TorrentInvalid => ("torrent_invalid", "cloud.torrent_invalid", None),
            DomainError::TorrentTooLarge => ("torrent_too_large", "cloud.torrent_too_large", None),
            DomainError::TaskNotFound => ("task_not_found", "cloud.task_not_found", None),
            DomainError::CloudInputInvalid => ("cloud_input_invalid", "cloud.input_invalid", None),
            DomainError::ArchivePasswordRequired => (
                "archive_password_required",
                "archive.password_required",
                Manual,
            ),
            DomainError::ArchivePasswordIncorrect => (
                "archive_password_incorrect",
                "archive.password_incorrect",
                Manual,
            ),
            DomainError::ArchiveUnsupported => ("archive_unsupported", "archive.unsupported", None),
            DomainError::ArchiveCorrupted => ("archive_corrupted", "archive.corrupted", None),
            DomainError::ArchiveNotReady => ("archive_not_ready", "archive.not_ready", Manual),
            DomainError::CloudPollingUnavailable => (
                "cloud_polling_unavailable",
                "cloud.polling_unavailable",
                Manual,
            ),
            DomainError::PaginationLimit => ("pagination_limit", "cloud.pagination_limit", None),
            DomainError::TarNameInvalid => ("tar_name_invalid", "cloud.tar_name_invalid", None),
            DomainError::TarFolderEmpty => ("tar_folder_empty", "cloud.tar_folder_empty", None),
            DomainError::TarOperationNotFound => (
                "tar_operation_not_found",
                "cloud.tar_operation_not_found",
                None,
            ),
            DomainError::TarOperationNamespaceMismatch => (
                "tar_operation_namespace_mismatch",
                "cloud.tar_operation_namespace_mismatch",
                None,
            ),
            DomainError::SearchCursorExpired => {
                ("search_cursor_expired", "search.cursor_expired", None)
            }
            DomainError::NoDefaultApp => ("no_default_app", "playback.no_default_app", None),
            DomainError::SubtitleUnavailable => (
                "subtitle_unavailable",
                "playback.subtitle_unavailable",
                None,
            ),
            DomainError::PreviewUnsupported => {
                ("preview_unsupported", "playback.preview_unsupported", None)
            }
            DomainError::PlaybackOpenTimeout => {
                ("playback_open_timeout", "playback.open_timeout", Manual)
            }
        };
        Self {
            code,
            message_key,
            retry,
            operation_id: Option::None,
        }
    }
}

impl From<std::io::Error> for IpcError {
    fn from(_: std::io::Error) -> Self {
        DomainError::FileFailed.into()
    }
}

impl IpcError {
    pub fn transfer(error: DomainError, operation: &'static str) -> Self {
        let mut mapped = Self::from(error);
        mapped.operation_id = Some(operation.into());
        mapped.message_key = match error {
            DomainError::NetworkFailed => "transfer.source_failed",
            DomainError::StorageFailed => "transfer.storage_failed",
            DomainError::Cancelled => "transfer.cancelled",
            _ => mapped.message_key,
        };
        if error == DomainError::Cancelled {
            mapped.retry = RetryPolicy::None;
        }
        mapped
    }

    pub fn cloud(error: DomainError, operation: &'static str) -> Self {
        let mut mapped = Self::from(error);
        mapped.operation_id = Some(operation.into());
        mapped.message_key = match error {
            DomainError::NetworkFailed => "cloud.network_failed",
            DomainError::StorageFailed => "cloud.storage_failed",
            _ => mapped.message_key,
        };
        mapped
    }

    pub fn from_stable_code(code: &str) -> Self {
        let error = match code {
            "restarted" => {
                return Self {
                    code: "restarted",
                    message_key: "transfer.restarted",
                    retry: RetryPolicy::None,
                    operation_id: Some("transfer.task".into()),
                };
            }
            "unsupported_capability" => DomainError::UnsupportedCapability,
            "identity_unavailable" => DomainError::IdentityUnavailable,
            "apple_web_config_unavailable" => DomainError::AppleWebConfigUnavailable,
            "permission_denied" => DomainError::PermissionDenied,
            "invalid_input" => DomainError::InvalidInput,
            "session_changed" => DomainError::SessionChanged,
            "undo_unfinished" => DomainError::UndoUnfinished,
            "request_conflict" => DomainError::RequestConflict,
            "network_failed" => DomainError::NetworkFailed,
            "scrape_login_required" => DomainError::ScrapeLoginRequired,
            "scrape_check_required" => DomainError::ScrapeCheckRequired,
            "storage_failed" => DomainError::StorageFailed,
            "cancelled" => DomainError::Cancelled,
            "destination_unavailable" => DomainError::DestinationUnavailable,
            "file_failed" => DomainError::FileFailed,
            "rate_limited" => DomainError::RateLimited,
            "transfer_not_found" => DomainError::TransferNotFound,
            "transfer_source_expired" => DomainError::TransferSourceExpired,
            "transfer_source_mismatch" => DomainError::TransferSourceMismatch,
            "transfer_folder_limit" => DomainError::TransferFolderLimit,
            "source_changed" => DomainError::SourceChanged,
            "source_unreadable" => DomainError::SourceUnreadable,
            "checkpoint_rejected" => DomainError::CheckpointRejected,
            "outcome_unknown" => DomainError::OutcomeUnknown,
            "drive_space_full" => DomainError::DriveSpaceFull,
            "traffic_quota_reached" => DomainError::TrafficQuotaReached,
            "daily_task_limit" => DomainError::DailyTaskLimit,
            "upload_limit_exceeded" => DomainError::UploadLimitExceeded,
            _ => {
                return Self {
                    code: "ipc_failed",
                    message_key: "ipc.failed",
                    retry: RetryPolicy::Manual,
                    operation_id: Option::None,
                };
            }
        };
        Self::transfer(error, "transfer.task")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lc85_login_error_mapping() {
        let error = IpcError::from(DomainError::ScrapeLoginRequired);
        assert_eq!(error.code, "scrape_login_required");
        assert_eq!(error.message_key, "library.scrape.login_required");
        assert_eq!(
            mypikpak_core::transfers::state::stable_code(DomainError::ScrapeLoginRequired),
            "scrape_login_required"
        );
    }

    #[test]
    fn ipc_error_maps_identity_unavailable() {
        let error = IpcError::from(DomainError::IdentityUnavailable);
        assert_eq!(error.code, "identity_unavailable");
        assert_eq!(error.message_key, "ipc.identity_unavailable");
    }

    #[test]
    fn ipc_error_maps_share_restore_own() {
        let error = IpcError::share(
            DomainError::ShareRestoreOwn,
            "share.save",
            "share.mutation_failed",
        );
        assert_eq!(error.code, "share_restore_own");
        assert_eq!(error.message_key, "share.restore_own");
        assert_eq!(error.retry, RetryPolicy::None);
        assert_eq!(error.operation_id.as_deref(), Some("share.save"));
    }

    /// SPC-B01/B04: one code, one message key and a manual retry for each
    /// refusal, on every wrapper the pages call.
    #[test]
    fn spc_b01_ipc_codes_message_keys_and_manual_retry() {
        for (error, code, key) in [
            (
                DomainError::DriveSpaceFull,
                "drive_space_full",
                "drive.space_full",
            ),
            (
                DomainError::TrafficQuotaReached,
                "traffic_quota_reached",
                "drive.traffic_quota",
            ),
            (
                DomainError::DailyTaskLimit,
                "daily_task_limit",
                "drive.daily_limit",
            ),
            (
                DomainError::ScrapeCheckRequired,
                "scrape_check_required",
                "library.scrape.check_required",
            ),
        ] {
            let plain = IpcError::from(error);
            assert_eq!((plain.code, plain.message_key), (code, key));
            assert_eq!(plain.retry, RetryPolicy::Manual);
            for mapped in [
                IpcError::write(error, "drive.copy", "drive.copy_failed"),
                IpcError::cloud(error, "cloud.create"),
                IpcError::share(error, "share.save", "share.mutation_failed"),
                IpcError::transfer(error, "transfer.task"),
                IpcError::drive(error, DriveContext::Initial, "drive.list"),
                IpcError::trash(error, DriveContext::Initial, "trash.list"),
            ] {
                assert_eq!((mapped.code, mapped.message_key), (code, key));
                assert_eq!(mapped.retry, RetryPolicy::Manual);
            }
            let persisted = IpcError::from_stable_code(code);
            assert_eq!(persisted.code, code);
            assert_eq!(persisted.message_key, key);
            assert_eq!(persisted.retry, RetryPolicy::Manual);
        }
    }
}
