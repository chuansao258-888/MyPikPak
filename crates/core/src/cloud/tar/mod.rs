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
        // The server unpacks only what it packed itself.
        (TarAction::Unpack, DomainError::InvalidInput | DomainError::PermissionDenied) => {
            "tar_unpack_refused"
        }
        (TarAction::Pack, _) => "tar_pack_failed",
        (TarAction::Unpack, _) => "tar_unpack_failed",
    }
}
