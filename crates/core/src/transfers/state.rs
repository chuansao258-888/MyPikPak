use mypikpak_domain::{error::DomainError, transfers::TransferState};

use crate::transfers::ports::StorageError;

pub use crate::limits::MAX_ACTIVE_DOWNLOADS;
pub use crate::limits::SEGMENT_THRESHOLD_BYTES;
pub const SEGMENTS_PER_FILE: usize = 4;
pub use crate::limits::MAX_FOLDER_FILES;
pub use crate::limits::MAX_GLOBAL_DOWNLOAD_CONNECTIONS;
pub use crate::limits::MAX_GLOBAL_UPLOAD_CONNECTIONS;
pub use crate::limits::MAX_GLOBAL_UPLOAD_IN_FLIGHT_BYTES;
/// Download segment retries stay at 3 (UPL-PR-3); uploads have their own ceiling.
pub use crate::limits::MAX_SEGMENT_RETRIES;
pub use crate::limits::MAX_UPLOAD_PART_PARALLELISM;
pub use crate::limits::OSS_PART_MAX_BYTES;
/// TRF-U05 (f): one automatic reconcile of an ambiguous upload settles after 10 s.
pub use crate::limits::UPLOAD_AUTO_RECONCILE_DELAY_MS;
/// TRF-U05 (f): task-level automatic re-queue delays (UPL-PR-4).
pub use crate::limits::UPLOAD_AUTO_RETRY_DELAY_MS;
/// TRF-U05 (b): upload-only part retry ceiling (1/2/4/8/16 s backoff).
pub use crate::limits::UPLOAD_PART_MAX_RETRIES;
/// TRF-U05 (a): in-worker backoff for a retryable whole PUT, capped at 8 s.
pub use crate::limits::UPLOAD_RETRY_BACKOFF_MS;
pub use crate::limits::WRITE_BUFFER_BYTES;
pub const MAX_FOLDER_DEPTH: usize = mypikpak_domain::limits::FOLDER_MAX_DEPTH;
pub use crate::limits::CHECKPOINT_BYTES;
pub use crate::limits::CHECKPOINT_INTERVAL_MS;
pub use crate::limits::MAX_BURST_BYTES;
pub use crate::limits::MAX_CHUNK_BYTES;
pub use crate::limits::MIN_BURST_BYTES;
pub use crate::limits::PROGRESS_TICK_MS;
pub const SUBSCRIPTION_BUFFER: usize = 256;
pub use crate::limits::MAX_CANDIDATE_ATTEMPTS;
pub const MAX_NAME_CHARS: usize = mypikpak_domain::limits::NAME_MAX_UTF16;

pub fn transition_allowed(from: TransferState, to: TransferState) -> bool {
    use TransferState::{Completed, Failed, Paused, Pausing, Queued, Removed, Running};
    matches!(
        (from, to),
        (Queued, Running)
            | (Queued, Paused)
            | (Queued, Removed)
            | (Running, Pausing)
            | (Running, Completed)
            | (Running, Failed)
            | (Pausing, Paused)
            | (Pausing, Completed)
            | (Pausing, Failed)
            | (Pausing, Removed)
            | (Paused, Queued)
            | (Paused, Removed)
            | (Failed, Queued)
            | (Failed, Removed)
            | (Completed, Removed)
    )
}

/// Produces the on-disk segment for a cloud display name, or `None` when the
/// name cannot be represented safely on Windows.
pub fn sanitize_segment(name: &str) -> Option<String> {
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '/' | '\\'))
    {
        return None;
    }
    let replaced: String = name
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = replaced.trim_end_matches(['.', ' ']);
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return None;
    }
    if trimmed.encode_utf16().count() > MAX_NAME_CHARS {
        return None;
    }
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    let upper = stem.trim_end().to_ascii_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    if reserved {
        return None;
    }
    Some(trimmed.to_string())
}

/// `name(1).ext` numbering; a leading dot (`.env`) is not an extension.
pub fn candidate_name(disk_name: &str, attempt: u32) -> String {
    if attempt == 0 {
        return disk_name.to_string();
    }
    match disk_name.rfind('.') {
        Some(pos) if pos > 0 => {
            format!("{}({}){}", &disk_name[..pos], attempt, &disk_name[pos..])
        }
        _ => format!("{disk_name}({attempt})"),
    }
}

pub fn item_key(source_entry_id: &str, relative_dir: &str) -> String {
    format!("{source_entry_id}\u{1f}{relative_dir}")
}

/// LUP-B18: a file that was sent again and is still not in the cloud. No `DomainError` stands
/// behind it, the comparison at the end finds it.
pub const MISSING_AFTER_RETRY: &str = "missing_after_retry";

pub fn stable_code(error: DomainError) -> &'static str {
    match error {
        DomainError::UnsupportedCapability => "unsupported_capability",
        DomainError::PermissionDenied => "permission_denied",
        DomainError::InvalidInput => "invalid_input",
        DomainError::SessionChanged => "session_changed",
        DomainError::OrganizeTooManyFailures => "too_many_failures",
        DomainError::UndoUnfinished => "undo_unfinished",
        DomainError::RequestConflict => "request_conflict",
        DomainError::NetworkFailed => "network_failed",
        DomainError::ScrapeSourceUnavailable => "scrape_source_unavailable",
        DomainError::ScrapeLoginRequired => "scrape_login_required",
        DomainError::ScrapeCheckRequired => "scrape_check_required",
        DomainError::StorageFailed => "storage_failed",
        DomainError::Cancelled => "cancelled",
        DomainError::DriveNotFound => "drive_not_found",
        DomainError::DriveTimeout => "drive_timeout",
        // TRF-U06 (I-06): an ambiguous write is the ambiguous upload outcome.
        DomainError::MutationUnknown => "outcome_unknown",
        DomainError::DriveInvalidResponse => "drive_invalid_response",
        DomainError::DrivePaginationLimit => "drive_pagination_limit",
        DomainError::DestinationUnavailable => "destination_unavailable",
        DomainError::FileFailed => "file_failed",
        DomainError::RateLimited | DomainError::RateLimitedFor(_) => "rate_limited",
        DomainError::TransferNotFound => "transfer_not_found",
        DomainError::TransferSourceExpired => "transfer_source_expired",
        DomainError::TransferSourceMismatch => "transfer_source_mismatch",
        DomainError::TransferFolderLimit => "transfer_folder_limit",
        DomainError::SourceChanged => "source_changed",
        DomainError::SourceUnreadable => "source_unreadable",
        DomainError::CheckpointRejected => "checkpoint_rejected",
        DomainError::OutcomeUnknown => "outcome_unknown",
        DomainError::DriveSpaceFull => "drive_space_full",
        DomainError::TrafficQuotaReached => "traffic_quota_reached",
        DomainError::DailyTaskLimit => "daily_task_limit",
        DomainError::UploadLimitExceeded => "upload_limit_exceeded",
        _ => "ipc_failed",
    }
}

/// SPC-B01/B03: the typed refusal behind a stable page code. The server wrote
/// nothing and would refuse the next request the same way.
// reuse-ignore: SPC-B02 maps page codes back to typed refusals; not the server-code table
pub fn quota_error(code: Option<&str>) -> Option<DomainError> {
    match code {
        Some("drive_space_full") => Some(DomainError::DriveSpaceFull),
        Some("traffic_quota_reached") => Some(DomainError::TrafficQuotaReached),
        Some("daily_task_limit") => Some(DomainError::DailyTaskLimit),
        _ => None,
    }
}

/// SPC-B03: the row codes that end a multi-request job. The server wrote
/// nothing and would refuse the next request the same way.
pub fn is_quota_code(code: Option<&str>) -> bool {
    quota_error(code).is_some()
}

/// TRF-U05: errors the upload worker may retry with backoff. A drive timeout
/// is transient for uploads (mapped to `drive_timeout`, also re-queueable).
pub(in crate::transfers) fn transient_upload_error(error: &DomainError) -> bool {
    matches!(
        error,
        DomainError::NetworkFailed
            | DomainError::RateLimited
            | DomainError::RateLimitedFor(_)
            | DomainError::DriveTimeout
    )
}

/// The row-level error codes the automatic re-queue accepts.
pub(in crate::transfers) fn transient_upload_code(code: Option<&str>) -> bool {
    matches!(
        code,
        Some("network_failed") | Some("rate_limited") | Some("drive_timeout")
    )
}

pub(in crate::transfers) fn storage_error(error: StorageError) -> DomainError {
    match error {
        StorageError::Failed | StorageError::MigrationFailed => DomainError::StorageFailed,
    }
}

pub(in crate::transfers) fn valid_key(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().any(char::is_control)
}
