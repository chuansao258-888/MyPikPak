pub mod ports;
pub mod power;
pub mod rate;
pub mod scheduler;
pub mod state;

mod download;
mod engine;
mod runtime;
mod service;
mod store_call;
mod views;

mod upload;

pub(crate) use state::sanitize_segment;
pub use state::{is_quota_code, quota_error, stable_code};
pub use upload::conflicts::{
    ConflictDecision, ConflictPlan, TargetConflictError, check_target_conflicts, resolve_conflicts,
};
pub use upload::{
    ListingStamp, UPLOAD_ENQUEUE_OPERATION, UPLOAD_RESULT_OPERATION, UploadAdmissionMetrics,
    UploadAnswer, UploadAssembly, UploadCompletionObserver, UploadCompletionSlot,
    UploadCountersSnapshot, UploadInput, UploadPace, UploadPass, UploadQuota, UploadTargetListing,
    drain_upload_admission_diag, drain_upload_folder_stopped_diag, join_bounded_tokens,
    part_parallelism, select_bounded_items, set_upload_open_counts_for_test,
    upload_counters_snapshot,
};

pub use power::PowerSignal;
pub use service::facade::TransferService;
pub use views::{
    ControlAction, ControlOutcome, Destination, ENQUEUE_OPERATION, EnqueueOutcome,
    FailedFileDelete, FolderControlAction, PartialFailure, RemoveOutcome, RevealResult,
    RevealStatus, TransferEvent, TransferSnapshot, TransferTaskView, TransferUpdate,
    UploadEnqueueOutcome, UploadFolderJobView, UploadFolderJobViewState, UploadFolderTotalView,
    UploadFoldersView, UploadPaceReason, UploadPaceState, UploadPaceView, UploadTaskView,
};

pub use upload::folder_jobs::files::{
    FolderFileCounts, FolderFileFailure, FolderFileFilter, FolderFileOpen, FolderFileRow,
    FolderFileSource, FolderFileState, FolderFilesQuery, FolderFilesSnapshot, FolderFilesWindow,
    folder_files_window,
};
