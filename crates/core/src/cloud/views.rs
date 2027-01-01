//! Operation names and public inputs/outputs of the cloud module.

use mypikpak_domain::{
    cloud::{
        ArchiveExtractState, CloudTaskId, CloudTaskKind, CloudTaskState, SecretPassword,
        TarPackRequest, TarTaskSnapshot, TarTaskState,
    },
    drive::EntryId,
    transfers::OperationId,
};

pub const CLOUD_CREATE_OPERATION: &str = "cloud.task.create";
pub const CLOUD_LIST_OPERATION: &str = "cloud.task.list";
pub const CLOUD_STATUS_OPERATION: &str = "cloud.task.status";
pub const CLOUD_REMOVE_OPERATION: &str = "cloud.task.remove";
pub const CLOUD_RESOURCE_STATUS_OPERATION: &str = "cloud.resource.status";
pub const ARCHIVE_LIST_OPERATION: &str = "archive.list";
pub const ARCHIVE_EXTRACT_OPERATION: &str = "archive.extract";
pub const ARCHIVE_STATUS_OPERATION: &str = "archive.status";
pub const TAR_CREATE_OPERATION: &str = "cloud.tar.create";
pub const TAR_UNPACK_OPERATION: &str = "cloud.tar.unpack";
pub const TAR_STATUS_OPERATION: &str = "cloud.tar.status";

#[derive(Clone, Debug)]
pub struct TarCreateInput {
    pub request_id: String,
    pub request: TarPackRequest,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TarCreateResult {
    pub operation_id: OperationId,
    pub state: TarTaskState,
    pub replayed: bool,
    pub error_code: Option<String>,
    /// LC-54: what the notice names. `converted_ids` are done, `stopped_id` is
    /// the entry that ended the run, and every other entry was not sent.
    pub converted_ids: Vec<String>,
    pub stopped_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct CloudCreateLine {
    pub index: u32,
    pub kind: CloudTaskKind,
    pub text: Option<String>,
    pub torrent_display_name: Option<String>,
    pub operation_id: OperationId,
}

#[derive(Clone, Debug)]
pub struct CloudCreateInput {
    pub request_id: String,
    pub target_folder_id: Option<String>,
    pub lines: Vec<CloudCreateLine>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudTaskView {
    pub task_id: CloudTaskId,
    pub kind: CloudTaskKind,
    pub state: CloudTaskState,
    pub file_name: String,
    pub file_id: Option<String>,
    pub size_bytes: Option<u64>,
    pub progress_permille: u32,
    pub error_code: Option<String>,
    /// UI-64: wall clock of the poll that saw the task end; only set in
    /// [`CloudSnapshot::finished`].
    pub completed_at_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingSubmission {
    pub operation_id: OperationId,
    pub line_index: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudSnapshot {
    pub session_id: String,
    pub revision: u64,
    pub polling: bool,
    pub unavailable: bool,
    pub active: Vec<CloudTaskView>,
    pub unresolved: Vec<CloudTaskView>,
    /// Tasks that ended while this session watched them, newest first.
    pub finished: Vec<CloudTaskView>,
    pub completed_count: u32,
    pub failed_count: u32,
    pub transferred_bytes: u64,
    pub total_bytes: u64,
    pub tar_tasks: Vec<TarTaskSnapshot>,
}

#[derive(Clone, Debug)]
pub enum CloudEvent {
    Snapshot(CloudSnapshot),
}

#[derive(Clone, Debug)]
pub struct CloudListing {
    pub tasks: Vec<CloudTaskView>,
    pub next_cursor: Option<String>,
    pub pending: Vec<PendingSubmission>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReconcileOutcome {
    Confirmed(CloudTaskId),
    Failed,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudReconcile {
    pub operation_id: OperationId,
    pub outcome: ReconcileOutcome,
}

#[derive(Debug)]
pub struct ArchiveListInput {
    pub archive_file_id: String,
    pub inner_path: String,
    pub cursor: Option<String>,
    pub password: Option<SecretPassword>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveListing {
    pub archive_name: String,
    pub encrypted: bool,
    pub uses_default_destination: bool,
    pub entries: Vec<mypikpak_domain::cloud::ArchiveEntry>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ArchiveIssueInput {
    pub archive_file_id: String,
    pub target_folder_id: Option<String>,
    pub selected_paths: Vec<String>,
}

#[derive(Debug)]
pub struct ExtractInput {
    pub operation_id: OperationId,
    pub archive_file_id: String,
    pub target_folder_id: Option<String>,
    pub selected_paths: Vec<String>,
    pub password: Option<SecretPassword>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractStart {
    pub operation_id: OperationId,
    pub extract_id: Option<String>,
    pub state: ArchiveExtractState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractStatusView {
    pub state: ArchiveExtractState,
    pub completed_count: u32,
    pub total_count: u32,
    pub extract_id: Option<String>,
    pub result_folder_id: Option<String>,
    /// SPC-B02: the stable code of the quota refusal that ended the task.
    pub error_code: Option<String>,
    /// LC-131: ARC-03 wire progress (0..=100); `None` on the chain route.
    pub progress: Option<u8>,
    /// LC-30 (a): non-`None` once when the extraction first settles
    /// `Completed`, so the desktop command refreshes the archive's folder.
    pub refresh_archive_id: Option<EntryId>,
}
