use std::{future::Future, pin::Pin};

use crate::{
    drive::{DriveEntry, EntryCategory, EntryId},
    error::DomainError,
    session::AccountScope,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TransferId(pub String);

/// The queue has one state machine for local downloads and uploads.  The
/// direction is deliberately a value on the task rather than a second queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum TransferKind {
    Download,
    Upload,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceGrantId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UploadId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OperationId(pub String);

/// Metadata captured by the privileged picker and rechecked before each
/// upload.  It is never serialised to the webview.
#[derive(Clone, PartialEq, Eq)]
pub struct SourceFingerprint {
    pub size_bytes: u64,
    pub modified_at_unix_ms: i64,
    pub identity: Option<String>,
    pub content_hash: Option<String>,
}

impl std::fmt::Debug for SourceFingerprint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SourceFingerprint")
            .field("size_bytes", &self.size_bytes)
            .field("modified_at_unix_ms", &self.modified_at_unix_ms)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadCandidateKind {
    File,
    Directory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadCandidate {
    pub source_grant_id: SourceGrantId,
    pub kind: UploadCandidateKind,
    pub display_name: String,
    pub relative_dir: String,
    pub file_count: u32,
    pub total_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadAdmissionItem {
    pub candidate: UploadCandidate,
    pub upload_id: Option<UploadId>,
    pub error_code: Option<String>,
    pub empty_directory: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadAdmission {
    pub request_id: String,
    pub items: Vec<UploadAdmissionItem>,
    pub expanded_file_count: u32,
    pub empty_directory_count: u32,
}

#[derive(Clone, Debug)]
pub struct UploadTaskRecord {
    pub transfer_id: TransferId,
    pub account: AccountScope,
    pub request_id: String,
    pub item_key: String,
    pub grant_id: SourceGrantId,
    pub source: PrivatePath,
    pub fingerprint: SourceFingerprint,
    pub target: Option<EntryId>,
    pub target_label: String,
    pub relative_dir: String,
    pub name: String,
    pub operation: OperationId,
    pub state: TransferState,
    pub bytes: u64,
    pub attempt: u64,
    pub error: Option<String>,
    pub created_at: u64,
    pub completed_at: Option<u64>,
    pub receipt: Option<UploadReceipt>,
    pub needs_reprobe: bool,
    /// TRF-U01: the create write for this operation was durably issued.
    pub create_issued: bool,
    /// TRF-U01: server entry id returned by the create, kept for recovery.
    pub remote_file_id: Option<String>,
    /// TRF-U01: server upload task id returned by the create.
    pub remote_task_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadReceipt {
    pub remote_entry_id: EntryId,
    pub final_name: String,
}

/// LUP-B11: the operation-id prefix of a folder-job file. It is the one marker
/// that travels from the engine through the worker to the provider: the worker
/// skips the per-file target-label read and the provider skips the receipt read
/// (LUP-B18). Normal uploads keep the `upload-` prefix without `job-`.
pub const UPLOAD_JOB_OPERATION_PREFIX: &str = "upload-job-";
/// LUP-B18: a re-send row of a folder job. It stays a job operation (same
/// provider skips) but its end does not count again.
pub const UPLOAD_JOB_RESEND_OPERATION_PREFIX: &str = "upload-job-resend-";

pub fn is_upload_job_operation(operation: &OperationId) -> bool {
    operation.0.starts_with(UPLOAD_JOB_OPERATION_PREFIX)
}

pub fn is_upload_job_resend_operation(operation: &OperationId) -> bool {
    operation.0.starts_with(UPLOAD_JOB_RESEND_OPERATION_PREFIX)
}

/// LUP L1: one top folder of a large drop. `files_failed` is deliberately not a
/// field: it is counted from the failed `upload_tasks` rows (LUP-B15).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum UploadFolderJobState {
    Counting,
    Running,
    Paused,
    Stopped,
    Done,
}

impl UploadFolderJobState {
    /// The feeder may take files from a job in these states (LUP-B11).
    pub fn feedable(self) -> bool {
        matches!(self, Self::Counting | Self::Running)
    }
}

#[derive(Clone, Debug)]
pub struct UploadFolderJobRecord {
    pub job_id: String,
    pub account: AccountScope,
    pub request_id: String,
    pub position: u32,
    /// The job row itself is the permission to read this folder after a
    /// restart (LUP-B13); no live grant is needed.
    pub source_root: PrivatePath,
    pub display_name: String,
    pub target: Option<EntryId>,
    /// Parent of `target`, kept so 「继续」 can recreate a deleted target
    /// folder (LUP-B1A). `None` for the root.
    pub target_parent: Option<EntryId>,
    pub target_label: String,
    pub state: UploadFolderJobState,
    pub reason: Option<String>,
    /// Last admitted path relative to `source_root`, '/'-separated (LUP-B11).
    pub cursor: Option<String>,
    pub files_total: Option<u64>,
    pub bytes_total: Option<u64>,
    pub files_done: u64,
    pub bytes_done: u64,
    pub files_skipped: u64,
    /// LUP-B18: the job already got its one re-send; a restart only compares.
    pub resent: bool,
    pub created_at: u64,
    pub updated_at: u64,
    pub completed_at: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type)]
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

/// One DRV-01 listing row plus the provider's download identity for it, when
/// the row carries enough to compute one (TRF-D05). `None` for folders and for
/// rows the provider cannot identify, which sends core back to the per-file
/// resolve for that row only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderItem {
    pub entry: DriveEntry,
    pub identity: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderPage {
    pub items: Vec<FolderItem>,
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
