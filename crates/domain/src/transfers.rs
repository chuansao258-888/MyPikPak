use std::{future::Future, pin::Pin};

use crate::{
    drive::{DriveEntry, EntryCategory, EntryId},
    error::DomainError,
    session::AccountScope,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TransferId(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum TransferState {
    Queued,
    Running,
    Pausing,
    Paused,
    Completed,
    Failed,
    Removed,
}

impl TransferState {
    pub fn is_active(self) -> bool {
        matches!(self, Self::Queued | Self::Running | Self::Pausing)
    }

    pub fn accepts_remove(self) -> bool {
        matches!(self, Self::Paused | Self::Failed | Self::Completed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StagingState {
    None,
    Owned,
    Committing,
    Absent,
}

/// Local filesystem path that must never leave the privileged layer.
#[derive(Clone, PartialEq, Eq)]
pub struct PrivatePath(pub String);

impl std::fmt::Debug for PrivatePath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileIdentity {
    pub volume_serial: String,
    pub file_index: String,
}

/// Opaque provider download token; never persisted or logged.
#[derive(Clone, PartialEq, Eq)]
pub struct DownloadSourceToken(pub String);

impl std::fmt::Debug for DownloadSourceToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadSourceKind {
    File,
    Folder,
}

#[derive(Clone, Debug)]
pub struct DownloadSource {
    pub kind: DownloadSourceKind,
    pub name: String,
    pub category: EntryCategory,
    pub token: Option<DownloadSourceToken>,
    pub size_bytes: Option<u64>,
    pub identity: String,
    pub expires_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderPage {
    pub items: Vec<DriveEntry>,
    pub next_cursor: Option<String>,
}

pub type ChunkFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Option<Vec<u8>>, DomainError>> + Send + 'a>>;

pub trait ChunkSource: Send {
    fn next_chunk<'a>(&'a mut self, max_len: u64) -> ChunkFuture<'a>;
}

pub struct DownloadStream {
    pub start: u64,
    pub end: u64,
    pub total: u64,
    pub identity: String,
    pub chunks: Box<dyn ChunkSource>,
}

#[derive(Clone, Debug)]
pub struct StagingFile {
    pub path: PrivatePath,
    pub owner: String,
    pub identity: Option<FileIdentity>,
}

#[derive(Clone, Debug)]
pub struct CommitIntent {
    pub candidate: String,
    pub expected_size: u64,
    pub source_path: PrivatePath,
    pub source_identity: Option<FileIdentity>,
}

#[derive(Clone, Debug)]
pub struct FinalFile {
    pub path: PrivatePath,
    pub identity: Option<FileIdentity>,
}

#[derive(Clone, Debug)]
pub struct TransferTask {
    pub transfer_id: TransferId,
    pub account_scope: AccountScope,
    pub request_id: String,
    pub source_entry_id: EntryId,
    pub source_identity: String,
    pub display_name: String,
    pub category: EntryCategory,
    pub relative_dir: String,
    pub total_bytes: Option<u64>,
    pub transferred_bytes: u64,
    pub state: TransferState,
    pub staging_state: StagingState,
    pub staging: Option<StagingFile>,
    pub destination_path: PrivatePath,
    pub destination_label: String,
    pub commit: Option<CommitIntent>,
    pub final_file: Option<FinalFile>,
    pub removal_intent: bool,
    pub error_code: Option<String>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub completed_at_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestItemOutcome {
    Accepted,
    Rejected,
}

#[derive(Clone, Debug)]
pub struct RequestItem {
    pub item_key: String,
    pub source_entry_id: EntryId,
    pub outcome: RequestItemOutcome,
    pub transfer_id: Option<TransferId>,
    pub error_code: Option<String>,
}

#[derive(Clone, Debug)]
pub struct TransferRequestRecord {
    pub account_scope: AccountScope,
    pub request_id: String,
    pub request_digest: String,
    pub created_at_ms: u64,
    pub items: Vec<RequestItem>,
}
