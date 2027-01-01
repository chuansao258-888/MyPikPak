//! Cloud download, archive extraction values and transient secrets.

use crate::{error::DomainError, settings::SecretText, transfers::OperationId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudTaskKind {
    Url,
    Magnet,
    Torrent,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CloudTaskId(pub String);

/// One input line before submission; the raw text never leaves the request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudSubmissionLine {
    pub index: u32,
    pub kind: CloudTaskKind,
    pub display_hint: String,
}

/// CLIP-3b: the preview metadata a CLD-01 reply carries with the admitted
/// task. Every member is optional — an older or partial server reply simply
/// yields `None` and the surface falls back to the submitted display name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudTaskPreview {
    pub file_name: Option<String>,
    pub file_size: Option<u64>,
    /// Signed CDN link (PV-12): it stops at the desktop boundary, where it is
    /// exchanged for a `mypikpak-thumb://` handle. `Debug` never prints it.
    pub thumbnail_url: Option<SecretText>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudAdmission {
    pub operation_id: OperationId,
    pub task_id: Option<CloudTaskId>,
    pub error: Option<DomainError>,
    pub preview: CloudTaskPreview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudTaskState {
    Queued,
    Running,
    Paused,
    Completed,
    Failed,
    Removed,
    OutcomeUnknown,
}

impl CloudTaskState {
    pub fn is_active(self) -> bool {
        matches!(self, Self::Queued | Self::Running | Self::Paused)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudTaskRecord {
    pub task_id: CloudTaskId,
    pub kind: CloudTaskKind,
    pub state: CloudTaskState,
    pub file_name: String,
    pub file_id: Option<String>,
    pub size_bytes: Option<u64>,
    pub progress_permille: u32,
    pub created_at_unix_ms: Option<i64>,
    pub error_code: Option<String>,
}

/// The two in-place tar conversions of DRV-11. Both keep the entry id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TarAction {
    /// Folder to `.tar` file.
    Pack,
    /// `.tar` file to folder.
    Unpack,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TarPackRequest {
    pub action: TarAction,
    pub entry_ids: Vec<String>,
    pub origin_folder_id: Option<String>,
    pub file_name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TarTaskState {
    Pending,
    Running,
    Confirmed,
    Failed,
    OutcomeUnknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TarTaskSnapshot {
    pub operation_id: OperationId,
    pub state: TarTaskState,
    pub file_name: Option<String>,
    pub origin_label: Option<String>,
    pub error_code: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TarPackReceipt {
    pub remote_task_id: Option<String>,
    /// LC-54: set when the run ended early, `None` when every entry was sent.
    pub stopped: Option<TarStop>,
}

/// Where a run ended: the entries before `converted` are done, the one at
/// `converted` got `error`, and the ones after it were never sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TarStop {
    pub converted: usize,
    pub error: DomainError,
}

/// An entry inside an archive; `path` is always relative and normalized.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveEntry {
    pub path: String,
    pub is_directory: bool,
    pub size_bytes: u64,
    pub modified_at_unix_ms: Option<i64>,
}

/// Archive password that only lives on the call stack.
pub struct SecretPassword(String);

impl SecretPassword {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// Only provider boundaries may read the raw value.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SecretPassword {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SecretPassword(***)")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveExtractState {
    Extracting,
    Completed,
    Failed,
    FailedWrongPassword,
    FailedCorrupted,
    OutcomeUnknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveExtractTask {
    pub operation_id: OperationId,
    pub archive_file_id: String,
    pub target_folder_id: Option<String>,
    pub selected_paths: Vec<String>,
    pub state: ArchiveExtractState,
    pub extract_id: Option<String>,
    pub completed_count: u32,
    pub total_count: u32,
}
