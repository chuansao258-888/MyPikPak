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
