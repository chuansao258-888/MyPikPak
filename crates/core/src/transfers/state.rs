use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
};

use mypikpak_domain::{error::DomainError, transfers::TransferState};

use crate::transfers::ports::StorageError;

pub const MAX_ACTIVE_DOWNLOADS: usize = 3;
pub const SEGMENT_THRESHOLD_BYTES: u64 = 64 * 1024 * 1024;
pub const SEGMENTS_PER_FILE: usize = 4;
pub const MAX_GLOBAL_DOWNLOAD_CONNECTIONS: usize = 12;
pub const MAX_UPLOAD_PART_PARALLELISM: usize = 5;
pub const MAX_GLOBAL_UPLOAD_CONNECTIONS: usize = 8;
pub const MAX_GLOBAL_UPLOAD_IN_FLIGHT_BYTES: usize = 96 * 1024 * 1024;
pub const OSS_PART_MAX_BYTES: u64 = 5 * 1024 * 1024 * 1024;
pub const WRITE_BUFFER_BYTES: usize = 2 * 1024 * 1024;
/// Download segment retries stay at 3 (UPL-PR-3); uploads have their own ceiling.
pub const MAX_SEGMENT_RETRIES: u32 = 3;
/// TRF-U05 (b): upload-only part retry ceiling (1/2/4/8/16 s backoff).
pub const UPLOAD_PART_MAX_RETRIES: u32 = 5;
/// TRF-U05 (a): in-worker backoff for a retryable whole PUT, capped at 8 s.
pub const UPLOAD_RETRY_BACKOFF_MS: [u64; 4] = [1_000, 2_000, 4_000, 8_000];
/// TRF-U05 (f): task-level automatic re-queue delays (UPL-PR-4).
pub const UPLOAD_AUTO_RETRY_DELAY_MS: [u64; 3] = [5_000, 15_000, 45_000];
/// TRF-U05 (f): one automatic reconcile of an ambiguous upload settles after 10 s.
pub const UPLOAD_AUTO_RECONCILE_DELAY_MS: u64 = 10_000;
pub const MAX_FOLDER_FILES: usize = 5_000;
pub const MAX_FOLDER_DEPTH: usize = 32;
pub const MAX_CHUNK_BYTES: u64 = 64 * 1024;
pub const MIN_BURST_BYTES: u64 = 64 * 1024;
pub const MAX_BURST_BYTES: u64 = 8 * 1024 * 1024;
pub const PROGRESS_TICK_MS: u64 = 250;
pub const CHECKPOINT_INTERVAL_MS: u64 = 5_000;
pub const CHECKPOINT_BYTES: u64 = 16 * 1024 * 1024;
pub const SUBSCRIPTION_BUFFER: usize = 256;
pub const MAX_CANDIDATE_ATTEMPTS: u32 = 100;
pub const MAX_NAME_CHARS: usize = 200;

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

pub fn stable_code(error: DomainError) -> &'static str {
    match error {
        DomainError::UnsupportedCapability => "unsupported_capability",
        DomainError::PermissionDenied => "permission_denied",
        DomainError::InvalidInput => "invalid_input",
        DomainError::SessionChanged => "session_changed",
        DomainError::RequestConflict => "request_conflict",
        DomainError::NetworkFailed => "network_failed",
        DomainError::StorageFailed => "storage_failed",
        DomainError::Cancelled => "cancelled",
        DomainError::DriveNotFound => "drive_not_found",
        DomainError::DriveTimeout => "drive_timeout",
        // TRF-U06 (I-06): an ambiguous write is the ambiguous upload outcome.
        DomainError::MutationUnknown => "outcome_unknown",
        DomainError::DriveInvalidResponse => "drive_invalid_response",
        DomainError::DestinationUnavailable => "destination_unavailable",
        DomainError::FileFailed => "file_failed",
        DomainError::RateLimited => "rate_limited",
        DomainError::TransferNotFound => "transfer_not_found",
        DomainError::TransferSourceExpired => "transfer_source_expired",
        DomainError::TransferSourceMismatch => "transfer_source_mismatch",
        DomainError::TransferFolderLimit => "transfer_folder_limit",
        DomainError::SourceChanged => "source_changed",
        DomainError::SourceUnreadable => "source_unreadable",
        DomainError::CheckpointRejected => "checkpoint_rejected",
        DomainError::OutcomeUnknown => "outcome_unknown",
        DomainError::UploadLimitExceeded => "upload_limit_exceeded",
        _ => "ipc_failed",
    }
}

/// TRF-U05: errors the upload worker may retry with backoff. A drive timeout
/// is transient for uploads (mapped to `drive_timeout`, also re-queueable).
pub(in crate::transfers) fn transient_upload_error(error: &DomainError) -> bool {
    matches!(
        error,
        DomainError::NetworkFailed | DomainError::RateLimited | DomainError::DriveTimeout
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

pub(in crate::transfers) fn random_tag(parts: &[&str]) -> String {
    let mut hasher = RandomState::new().build_hasher();
    for part in parts {
        hasher.write(part.as_bytes());
        hasher.write_u8(0x1f);
    }
    format!("{:016x}", hasher.finish())
}
