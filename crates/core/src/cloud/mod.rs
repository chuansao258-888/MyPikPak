//! Cloud download tasks, shared polling and archive extraction orchestration.

pub(crate) mod links;
pub mod ports;
pub mod precheck;
pub mod preview;
pub mod state;
pub mod torrent;

mod archive;
mod polling;
mod runtime;
mod service;
mod subscription;
mod tar;
mod tasks;
mod views;

pub use ports::{CloudRemote, ResourceStatus};
pub use precheck::{LineCheck, LineStatus, LinkInput, TorrentInput, precheck_lines};
pub use preview::{
    LinkPreview, LinkPreviewOutcome, LinkPreviewService, LinkPreviewSource, PreviewCover,
    RawLinkPreview,
};
pub use service::CloudService;
pub use subscription::CloudSubscription;
pub use torrent::{TorrentParseError, torrent_to_magnet};
pub use views::{
    ARCHIVE_EXTRACT_OPERATION, ARCHIVE_LIST_OPERATION, ARCHIVE_STATUS_OPERATION, ArchiveIssueInput,
    ArchiveListInput, ArchiveListing, CLOUD_CREATE_OPERATION, CLOUD_LIST_OPERATION,
    CLOUD_REMOVE_OPERATION, CLOUD_RESOURCE_STATUS_OPERATION, CLOUD_STATUS_OPERATION,
    CloudCreateInput, CloudCreateLine, CloudEvent, CloudListing, CloudReconcile, CloudSnapshot,
    CloudTaskView, ExtractInput, ExtractStart, ExtractStatusView, PendingSubmission,
    ReconcileOutcome, TAR_CREATE_OPERATION, TAR_STATUS_OPERATION, TAR_UNPACK_OPERATION,
    TarCreateInput, TarCreateResult,
};
