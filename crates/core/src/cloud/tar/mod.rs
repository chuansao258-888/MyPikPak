//! Tar conversion lifecycle: creation and status.
//!
//! Packing and unpacking are one path; the functions here are all that differs.
mod create;
pub(in crate::cloud) mod status;

use mypikpak_domain::{cloud::TarAction, error::DomainError};

use super::views::{TAR_CREATE_OPERATION, TAR_UNPACK_OPERATION};

fn capability(action: TarAction) -> &'static str {
    match action {
        TarAction::Pack => TAR_CREATE_OPERATION,
        TarAction::Unpack => TAR_UNPACK_OPERATION,
    }
}

fn ledger_key(action: TarAction) -> &'static str {
    match action {
        TarAction::Pack => "tar:pack",
        TarAction::Unpack => "tar:unpack",
    }
}

/// The stable code of a definite failure. The page turns it into a sentence.
fn failure_code(action: TarAction, error: DomainError) -> &'static str {
    match (action, error) {
        (_, DomainError::TarFolderEmpty) => "tar_folder_empty",
        // SPC-B01: a quota refusal keeps the code every page reads.
        (_, DomainError::DriveSpaceFull) => "drive_space_full",
        (_, DomainError::TrafficQuotaReached) => "traffic_quota_reached",
        (_, DomainError::DailyTaskLimit) => "daily_task_limit",
        // The server unpacks only what it packed itself.
        (TarAction::Unpack, DomainError::InvalidInput | DomainError::PermissionDenied) => {
            "tar_unpack_refused"
        }
        (TarAction::Pack, _) => "tar_pack_failed",
        (TarAction::Unpack, _) => "tar_unpack_failed",
    }
}

/// SPC-B02: the one place a read-back tar status decides which error code
/// crosses to the page. A quota refusal keeps its own code; any other provider
/// code collapses to the generic pack failure, and no code stays no code.
pub(in crate::cloud) fn status_error_code(raw: Option<&str>) -> Option<String> {
    let code = raw?;
    Some(
        if code == "tar_rejected" || crate::transfers::is_quota_code(Some(code)) {
            code
        } else {
            "tar_pack_failed"
        }
        .to_owned(),
    )
}
