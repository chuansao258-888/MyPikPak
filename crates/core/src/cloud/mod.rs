//! Cloud download tasks, shared polling and archive extraction orchestration.

pub(crate) mod links;
pub mod ports;
pub mod precheck;
pub mod state;

mod archive;
mod polling;
mod runtime;
mod service;
mod tar;
mod tasks;
mod views;

pub use precheck::{LineCheck, LineStatus, LinkInput, TorrentInput, precheck_lines};
pub use service::CloudService;
pub use views::{
    ARCHIVE_EXTRACT_OPERATION, ARCHIVE_LIST_OPERATION, ARCHIVE_STATUS_OPERATION, ArchiveIssueInput,
    ArchiveListInput, ArchiveListing, CLOUD_CREATE_OPERATION, CLOUD_LIST_OPERATION,
    CLOUD_REMOVE_OPERATION, CLOUD_STATUS_OPERATION, CloudCreateInput, CloudCreateLine, CloudEvent,
    CloudListing, CloudReconcile, CloudSnapshot, CloudTaskView, ExtractInput, ExtractStart,
    ExtractStatusView, PendingSubmission, ReconcileOutcome, TAR_CREATE_OPERATION,
    TAR_STATUS_OPERATION, TarCreateInput, TarCreateResult,
};
