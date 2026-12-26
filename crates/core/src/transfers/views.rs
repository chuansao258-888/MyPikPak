use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    transfers::{OperationId, PrivatePath, TransferId, TransferState},
};

pub const ENQUEUE_OPERATION: &str = "transfer.download.enqueue";

/// Resolved destination grant; `path` and `key` never leave the privileged layer.
#[derive(Clone, Debug)]
pub struct Destination {
    pub label: String,
    pub path: PrivatePath,
    pub key: String,
}

#[derive(Clone, Debug)]
pub struct TransferTaskView {
    pub transfer_id: TransferId,
    pub upload: Option<Box<UploadTaskView>>,
    pub source_entry_id: EntryId,
    pub name: String,
    pub category: EntryCategory,
    pub transferred_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bytes_per_sec: Option<u64>,
    pub state: TransferState,
    pub destination_label: String,
    pub completed_at_ms: Option<u64>,
    pub can_delete_local_file: bool,
    pub error_code: Option<String>,
}

#[derive(Clone, Debug)]
pub struct UploadTaskView {
    pub operation_id: OperationId,
    pub target_folder_id: Option<EntryId>,
    pub source_reverify_required: bool,
    pub hashing: bool,
}

#[derive(Clone, Debug)]
pub struct TransferSnapshot {
    pub session_id: String,
    pub revision: u64,
    pub tasks: Vec<TransferTaskView>,
}

#[derive(Clone, Debug)]
pub enum TransferUpdate {
    Task(TransferTaskView),
    Removed(TransferId),
}

#[derive(Clone, Debug)]
pub enum TransferEvent {
    Snapshot(TransferSnapshot),
    Delta {
        session_id: String,
        revision: u64,
        update: TransferUpdate,
    },
    ResyncRequired {
        session_id: String,
        revision: u64,
    },
    /// LUP-B17: job files send no task event; the page gets `folders` only.
    Folders {
        session_id: String,
        revision: u64,
        changed: Vec<UploadFolderJobView>,
        removed: Vec<String>,
        total: UploadFolderTotalView,
    },
    /// LUP-B32: the state of the one pace, when it has changed.
    Pace {
        session_id: String,
        revision: u64,
        pace: UploadPaceView,
    },
    /// LUP-B10: count progress of a large drop while the dialog is open.
    FolderScan {
        session_id: String,
        /// Unused on the wire; carries the current task revision without advancing it.
        revision: u64,
        grant_id: String,
        files: u64,
        bytes: u64,
        done: bool,
    },
}

/// Wire §9 `UploadFolderJob`. `Waiting` is a view state: a running job behind
/// the one the feeder is working on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadFolderJobViewState {
    Counting,
    Waiting,
    Running,
    Paused,
    Stopped,
    Done,
}

#[derive(Clone, Debug)]
pub struct UploadFolderJobView {
    pub job_id: String,
    pub position: u32,
    pub name: String,
    pub target_folder_id: Option<EntryId>,
    pub target_label: String,
    pub state: UploadFolderJobViewState,
    pub reason: Option<String>,
    pub files_total: Option<u64>,
    pub bytes_total: Option<u64>,
    pub files_done: u64,
    pub bytes_done: u64,
    pub files_failed: u64,
    pub files_skipped: u64,
    pub speed_bps: u64,
    /// A file, a portion or the end check of the job is under way.
    pub sending: bool,
    pub created_at_ms: u64,
    pub completed_at_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadPaceState {
    Open,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadPaceReason {
    Slowed,
    Network,
    Space,
    Traffic,
    Daily,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadPaceView {
    pub state: UploadPaceState,
    pub reason: Option<UploadPaceReason>,
    pub resumes_at_ms: Option<u64>,
}

impl Default for UploadPaceView {
    fn default() -> Self {
        Self {
            state: UploadPaceState::Open,
            reason: None,
            resumes_at_ms: None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct UploadFolderTotalView {
    pub folders_total: u64,
    pub folders_done: u64,
    pub files_total: Option<u64>,
    pub files_done: u64,
    pub files_failed: u64,
    pub bytes_total: Option<u64>,
    pub bytes_done: u64,
    pub speed_bps: u64,
    pub seconds_left: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct UploadFoldersView {
    /// LUP-B36: one counter per engine session, +1 with each folders/pace
    /// change sent; the matching `folders`/`pace` events carry the same value.
    pub revision: u64,
    pub jobs: Vec<UploadFolderJobView>,
    pub pace: UploadPaceView,
    pub total: UploadFolderTotalView,
}

/// Wire §9 `transfer_upload_folder_control`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderControlAction {
    Pause,
    Resume,
    Cancel,
    RetryFailed,
    Remove,
}

/// `transfer_enqueue_upload` answers `folders` next to `items` (wire §9).
#[derive(Clone, Debug)]
pub struct UploadEnqueueOutcome {
    pub admission: mypikpak_domain::transfers::UploadAdmission,
    pub folders: Vec<UploadFolderJobView>,
}

#[derive(Clone, Debug)]
pub struct PartialFailure {
    pub entry_id: EntryId,
    pub name: String,
    pub code: String,
}

#[derive(Clone, Debug)]
pub struct EnqueueOutcome {
    pub accepted_transfer_ids: Vec<TransferId>,
    pub snapshot: TransferSnapshot,
    pub partial_failures: Vec<PartialFailure>,
    /// FB-24: files skipped because their final destination already exists.
    pub skipped_existing_count: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlAction {
    Pause,
    Resume,
    Retry,
    Cancel,
}

#[derive(Clone, Debug)]
pub struct ControlOutcome {
    pub snapshot: TransferSnapshot,
    pub skipped_count: u64,
}

#[derive(Clone, Debug)]
pub struct FailedFileDelete {
    pub transfer_id: TransferId,
    pub name: String,
    pub code: String,
}

#[derive(Clone, Debug)]
pub struct RemoveOutcome {
    pub snapshot: TransferSnapshot,
    pub missing_local_file_names: Vec<String>,
    pub failed_file_deletes: Vec<FailedFileDelete>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealStatus {
    Revealed,
    MissingOrReplaced,
}

#[derive(Clone, Debug)]
pub struct RevealResult {
    pub status: RevealStatus,
    pub target_name: String,
}
