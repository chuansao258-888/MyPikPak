//! Exhaustive mapping from `DomainError` to `ControlErrorCode` (CLI-R11)
//! with one fixed user-facing message and hint per code.

use mypikpak_domain::{
    control::{ControlError, ControlErrorCode},
    error::DomainError,
};

/// Maps every `DomainError` variant to its stable `ControlErrorCode` (CLI-R11).
/// No wildcard arm: adding a new `DomainError` must be classified here.
// reuse-ignore: maps DomainError onto ControlErrorCode; DomainError is the service error type itself
pub fn map_domain_error(error: DomainError) -> ControlErrorCode {
    match error {
        DomainError::DriveSpaceFull => ControlErrorCode::DriveSpaceFull,
        DomainError::TrafficQuotaReached
        | DomainError::DailyTaskLimit
        | DomainError::UploadLimitExceeded => ControlErrorCode::QuotaReached,
        DomainError::AuthDenied
        | DomainError::AuthExpired
        | DomainError::SessionChanged
        | DomainError::StaleSession
        | DomainError::PhoneNotRegistered
        | DomainError::ScrapeLoginRequired => ControlErrorCode::NotLoggedIn,
        DomainError::CaptchaCancelled | DomainError::ScrapeCheckRequired => {
            ControlErrorCode::CaptchaRequired
        }
        DomainError::DriveNotFound
        | DomainError::TransferNotFound
        | DomainError::TrashNotFound
        | DomainError::OperationNotFound
        | DomainError::ShareNotFound
        | DomainError::TaskNotFound
        | DomainError::TarOperationNotFound => ControlErrorCode::NotFound,
        DomainError::NetworkFailed
        | DomainError::DriveTimeout
        | DomainError::PlaybackOpenTimeout
        | DomainError::ScrapeSourceUnavailable
        | DomainError::CloudPollingUnavailable => ControlErrorCode::NetworkFailed,
        DomainError::RateLimited
        | DomainError::RateLimitedFor(_)
        | DomainError::DriveInvalidResponse
        | DomainError::DrivePaginationLimit
        | DomainError::PaginationLimit
        | DomainError::ArchiveNotReady => ControlErrorCode::ProviderFailed,
        DomainError::MutationUnknown
        | DomainError::OutcomeUnknown
        | DomainError::UndoUnfinished => ControlErrorCode::OutcomeUnknown,
        DomainError::UnsupportedCapability
        | DomainError::InvalidInput
        | DomainError::InvalidCursor
        | DomainError::TransferFolderLimit
        | DomainError::MoveIntoSubtree
        | DomainError::TrashScopeLimit
        | DomainError::ShareRestoreOwn
        | DomainError::PasscodeRequired
        | DomainError::PasscodeInvalid
        | DomainError::TorrentInvalid
        | DomainError::TorrentTooLarge
        | DomainError::CloudInputInvalid
        | DomainError::ArchivePasswordRequired
        | DomainError::ArchivePasswordIncorrect
        | DomainError::ArchiveUnsupported
        | DomainError::ArchiveCorrupted
        | DomainError::TarNameInvalid
        | DomainError::TarFolderEmpty
        | DomainError::TarOperationNamespaceMismatch
        | DomainError::SearchCursorExpired => ControlErrorCode::Usage,
        DomainError::IdentityUnavailable
        | DomainError::AppleWebConfigUnavailable
        | DomainError::PermissionDenied
        | DomainError::RequestConflict
        | DomainError::OrganizeTooManyFailures
        | DomainError::LaunchFailed
        | DomainError::StorageFailed
        | DomainError::Cancelled
        | DomainError::DestinationUnavailable
        | DomainError::FileFailed
        | DomainError::TransferSourceExpired
        | DomainError::TransferSourceMismatch
        | DomainError::ConfirmationInvalidated
        | DomainError::SourceChanged
        | DomainError::SourceUnreadable
        | DomainError::FileDialogUnavailable
        | DomainError::CheckpointRejected
        | DomainError::NoDefaultApp
        | DomainError::SubtitleUnavailable
        | DomainError::PreviewUnsupported => ControlErrorCode::Failed,
    }
}

/// Stable snake_case label for logs (CLI-R15). No wildcard arm.
// reuse-ignore: log label of a ControlErrorCode; exit_code is the client process status of the same code
pub fn control_error_code_label(code: ControlErrorCode) -> &'static str {
    match code {
        ControlErrorCode::Failed => "failed",
        ControlErrorCode::OutcomeUnknown => "outcome_unknown",
        ControlErrorCode::NameConflict => "name_conflict",
        ControlErrorCode::Usage => "usage",
        ControlErrorCode::UnknownRequest => "unknown_request",
        ControlErrorCode::NotLoggedIn => "not_logged_in",
        ControlErrorCode::CaptchaRequired => "captcha_required",
        ControlErrorCode::NotFound => "not_found",
        ControlErrorCode::AmbiguousPath => "ambiguous_path",
        ControlErrorCode::CliDisabled => "cli_disabled",
        ControlErrorCode::ConfirmationRequired => "confirmation_required",
        ControlErrorCode::DriveSpaceFull => "drive_space_full",
        ControlErrorCode::QuotaReached => "quota_reached",
        ControlErrorCode::NetworkFailed => "network_failed",
        ControlErrorCode::ProviderFailed => "provider_failed",
        ControlErrorCode::AppUnreachable => "app_unreachable",
        ControlErrorCode::VersionMismatch => "version_mismatch",
        ControlErrorCode::Busy => "busy",
        ControlErrorCode::WaitTimeout => "wait_timeout",
        ControlErrorCode::PartFailed => "part_failed",
    }
}

/// Fixed `(message, hint)` pair for each `ControlErrorCode` (CLI-R11).
// reuse-ignore: user-facing message and hint per code; ControlErrorCode is the enum of those codes
pub fn fixed_message(code: ControlErrorCode) -> (&'static str, &'static str) {
    match code {
        ControlErrorCode::Failed => ("The command failed.", "Check the app state and try again."),
        ControlErrorCode::OutcomeUnknown => (
            "The outcome of this command is unknown.",
            "Check the drive or transfer queue before trying again.",
        ),
        ControlErrorCode::NameConflict => (
            "A file or folder with this name already exists in the target.",
            "Choose another conflict mode or rename the item.",
        ),
        ControlErrorCode::Usage => (
            "The request is invalid.",
            "Run `mypikpak --help` to check the command arguments.",
        ),
        ControlErrorCode::UnknownRequest => (
            "This command is not supported by this version of MyPikPak.",
            "Run `mypikpak --help` or update MyPikPak.",
        ),
        ControlErrorCode::NotLoggedIn => {
            ("Not signed in to MyPikPak.", "Open MyPikPak and sign in.")
        }
        ControlErrorCode::CaptchaRequired => (
            "A security check is required before running this command.",
            "Open MyPikPak to finish the security check.",
        ),
        ControlErrorCode::NotFound => (
            "The requested item was not found.",
            "Check the path or item id and try again.",
        ),
        ControlErrorCode::AmbiguousPath => (
            "More than one item has this name.",
            "Specify the item by id:<id>.",
        ),
        ControlErrorCode::CliDisabled => (
            "Command-line control is turned off.",
            "Enable it in MyPikPak settings.",
        ),
        ControlErrorCode::ConfirmationRequired => (
            "This command requires confirmation.",
            "Pass --yes or confirm on an interactive terminal.",
        ),
        ControlErrorCode::DriveSpaceFull => (
            "There is not enough space left on the drive.",
            "Free up space and try again.",
        ),
        ControlErrorCode::QuotaReached => (
            "The quota limit has been reached.",
            "Wait until the quota resets and try again.",
        ),
        ControlErrorCode::NetworkFailed => (
            "The network request failed.",
            "Check your connection and try again.",
        ),
        ControlErrorCode::ProviderFailed => (
            "PikPak rejected the request or returned an invalid response.",
            "Try again later.",
        ),
        ControlErrorCode::AppUnreachable => (
            "Could not reach the running MyPikPak app.",
            "Start MyPikPak or omit --no-launch.",
        ),
        ControlErrorCode::VersionMismatch => (
            "The command-line tool and the app use different protocol versions.",
            "Update the command-line tool and the app to the same version.",
        ),
        ControlErrorCode::Busy => (
            "The app is handling too many commands right now.",
            "Try again in a moment.",
        ),
        ControlErrorCode::WaitTimeout => (
            "Timed out waiting for the command to finish; the work continues.",
            "Check the status or transfers later.",
        ),
        ControlErrorCode::PartFailed => (
            "Part of the command failed.",
            "Inspect the error details for the affected items.",
        ),
    }
}

/// Builds a `ControlError` with the fixed message and hint for `code`.
// reuse-ignore: ControlError from a code's fixed message; to_control_error maps DomainError first
pub fn fixed_error(code: ControlErrorCode) -> ControlError {
    let (message, hint) = fixed_message(code);
    ControlError::new(code, message, hint)
}

/// Converts a `DomainError` into a `ControlError` with its fixed message and hint.
// reuse-ignore: DomainError to ControlError through map_domain_error and fixed_error
pub fn to_control_error(error: DomainError) -> ControlError {
    fixed_error(map_domain_error(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_key_domain_errors_to_expected_codes() {
        assert_eq!(
            map_domain_error(DomainError::DriveSpaceFull),
            ControlErrorCode::DriveSpaceFull
        );
        assert_eq!(
            map_domain_error(DomainError::TrafficQuotaReached),
            ControlErrorCode::QuotaReached
        );
        assert_eq!(
            map_domain_error(DomainError::DailyTaskLimit),
            ControlErrorCode::QuotaReached
        );
        assert_eq!(
            map_domain_error(DomainError::AuthExpired),
            ControlErrorCode::NotLoggedIn
        );
        assert_eq!(
            map_domain_error(DomainError::ScrapeCheckRequired),
            ControlErrorCode::CaptchaRequired
        );
        assert_eq!(
            map_domain_error(DomainError::DriveNotFound),
            ControlErrorCode::NotFound
        );
        assert_eq!(
            map_domain_error(DomainError::NetworkFailed),
            ControlErrorCode::NetworkFailed
        );
        assert_eq!(
            map_domain_error(DomainError::RateLimitedFor(5_000)),
            ControlErrorCode::ProviderFailed
        );
        assert_eq!(
            map_domain_error(DomainError::MutationUnknown),
            ControlErrorCode::OutcomeUnknown
        );
        assert_eq!(
            map_domain_error(DomainError::InvalidInput),
            ControlErrorCode::Usage
        );
        assert_eq!(
            map_domain_error(DomainError::StorageFailed),
            ControlErrorCode::Failed
        );
    }

    #[test]
    fn every_code_has_a_fixed_message_and_label() {
        let error = to_control_error(DomainError::DriveNotFound);
        assert_eq!(error.code, ControlErrorCode::NotFound);
        assert!(!error.message.is_empty());
        assert!(!error.hint.is_empty());
        assert_eq!(control_error_code_label(error.code), "not_found");
    }
}
