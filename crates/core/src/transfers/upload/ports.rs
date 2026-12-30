use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

use bytes::Bytes;
use mypikpak_domain::{
    drive::{DriveEntry, EntryId},
    error::DomainError,
    session::AccountScope,
    transfers::{
        OperationId, PrivatePath, SourceFingerprint, SourceGrantId, TransferId, UploadCandidate,
        UploadReceipt,
    },
};

use crate::{
    cloud::CloudRemote, drive::DriveService, transfers::ports::TransferFuture, trash::TrashRemote,
};

pub const UPLOAD_ENQUEUE_OPERATION: &str = "transfer.upload.enqueue";
pub const UPLOAD_RESULT_OPERATION: &str = "transfer.upload.result";

pub struct UploadInput {
    pub request_id: String,
    pub grants: Vec<SourceGrantId>,
    pub target: Option<EntryId>,
}

#[derive(Clone, Debug)]
pub struct ResolvedUpload {
    pub path: PrivatePath,
    pub fingerprint: SourceFingerprint,
    pub name: String,
    pub relative_dir: String,
}

/// LUP-B10: a path-only folder grant of a large drop. The root stays private;
/// the job row persists it as the restart read permission (LUP-B13).
#[derive(Clone, Debug)]
pub struct FolderJobSource {
    pub root: PrivatePath,
    pub name: String,
}

/// Metadata-only totals of one job folder (sizes from the directory listing).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FolderCount {
    pub files: u64,
    pub bytes: u64,
    pub empty_dirs: u32,
}

/// One file of a portion, fingerprinted by the single open the feeder makes
/// (LUP-B11). `ordinal` is the position in the sorted walk of the folder.
#[derive(Clone, Debug)]
pub struct FolderPortionFile {
    pub path: PrivatePath,
    pub name: String,
    pub relative_dir: String,
    pub ordinal: u64,
    pub fingerprint: SourceFingerprint,
}

#[derive(Clone, Debug)]
pub struct FolderPortion {
    pub files: Vec<FolderPortionFile>,
    /// The walk reached the end of the folder with this portion.
    pub exhausted: bool,
}

/// One source file as the directory listing sees it (no open), for the
/// end-of-directory comparison of LUP-B18. `path` is the native private path
/// the one re-send opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderDirEntry {
    pub name: String,
    pub size: u64,
    pub path: PrivatePath,
}

/// One cloud folder as the target-directory listing sees it, every page read
/// (LUP-B14/B18). `folder` is `None` for the root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadTargetListing {
    pub folder: Option<EntryId>,
    pub entries: Vec<DriveEntry>,
}

/// LIB-B68: the state of the index before a folder is listed; a listing whose
/// stamp is out of date is not written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListingStamp {
    pub fence: u64,
    pub opened: u64,
}

pub trait SourceGrants: Send + Sync {
    fn resolve(
        &self,
        session: &str,
        grant: &SourceGrantId,
    ) -> Result<(UploadCandidate, Vec<ResolvedUpload>, u32), DomainError>;
    /// LUP-B10: `Some` when this grant is a path-only folder of a large drop
    /// (one job), `None` for every grant that resolves as today.
    fn folder_job_source(
        &self,
        _session: &str,
        _grant: &SourceGrantId,
    ) -> Result<Option<FolderJobSource>, DomainError> {
        Ok(None)
    }
    /// Progress of the background count started at drop/pick time:
    /// `(files, bytes, done)` while the confirm dialog is open.
    fn folder_scan_progress(
        &self,
        _session: &str,
        _grant: &SourceGrantId,
    ) -> Option<(u64, u64, bool)> {
        None
    }
    /// Full metadata-only count of a job folder (restart of a `counting` job).
    fn count_folder<'a>(&'a self, _root: &'a PrivatePath) -> TransferFuture<'a, FolderCount> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    /// The next `limit` files after `cursor` in sorted-path order, each opened
    /// once for its fingerprint (LUP-B11).
    fn folder_portion<'a>(
        &'a self,
        _root: &'a PrivatePath,
        _cursor: Option<&'a str>,
        _limit: usize,
    ) -> TransferFuture<'a, FolderPortion> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    /// Open the requested job-relative paths in order, omitting paths that disappeared.
    fn folder_portion_for_paths<'a>(
        &'a self,
        _root: &'a PrivatePath,
        _paths: &'a [String],
    ) -> TransferFuture<'a, Vec<FolderPortionFile>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }

    /// Every relative directory of the job folder, `""` for the root itself.
    fn folder_dirs<'a>(&'a self, _root: &'a PrivatePath) -> TransferFuture<'a, Vec<String>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    /// The files of one relative directory, metadata only (LUP-B18 compare).
    fn folder_dir_entries<'a>(
        &'a self,
        _root: &'a PrivatePath,
        _dir: &'a str,
    ) -> TransferFuture<'a, Vec<FolderDirEntry>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    /// LUP-B05: scan duration (ms) recorded by the host when these grants were
    /// scanned before admission. Synthetic sources keep the default `0`.
    fn scan_ms(&self, _session: &str, _grants: &[SourceGrantId]) -> u64 {
        0
    }
    fn consume(&self, session: &str, grants: &[SourceGrantId]);
    fn fingerprint<'a>(&'a self, path: &'a PrivatePath) -> TransferFuture<'a, SourceFingerprint>;
    fn hash<'a>(&'a self, path: &'a PrivatePath) -> TransferFuture<'a, String>;
    fn hash_with_control<'a>(
        &'a self,
        path: &'a PrivatePath,
        cancel: Arc<AtomicBool>,
        on_progress: Arc<dyn Fn(u64) + Send + Sync>,
    ) -> TransferFuture<'a, String> {
        let _ = (cancel, on_progress);
        self.hash(path)
    }
    fn read<'a>(
        &'a self,
        path: &'a PrivatePath,
        offset: u64,
        len: usize,
    ) -> TransferFuture<'a, Vec<u8>>;
}

#[derive(Clone, Debug)]
pub struct UploadTarget {
    pub folder: Option<EntryId>,
    pub folder_group: String,
    pub relative_dir: String,
    pub name: String,
}

#[derive(Clone, Copy)]
pub enum UploadPlan {
    InstantHit,
    Whole,
    Parts { part_bytes: usize },
}

#[derive(Clone)]
pub struct UploadCheckpoint {
    pub next_offset: u64,
    pub part_bytes: usize,
    pub session: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultipartDonePart {
    pub part_number: u32,
    pub etag: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultipartSessionInfo {
    pub session: String,
    pub upload_id: String,
    pub remote_file_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadMultipartCheckpoint {
    pub transfer_id: TransferId,
    pub upload_id: String,
    pub remote_file_id: String,
    pub part_bytes: usize,
    pub done_parts: Vec<MultipartDonePart>,
}

pub struct UploadWrite<'a> {
    pub operation: &'a OperationId,
    pub target: &'a UploadTarget,
    pub size: u64,
    pub hash: &'a str,
}

pub struct UploadPart<'a> {
    pub offset: u64,
    pub bytes: Bytes,
    pub session: Option<&'a str>,
    pub last: bool,
    pub part_number: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UploadResult {
    Confirmed(UploadReceipt),
    Unknown,
    Failed {
        retryable: bool,
    },
    /// The adapter can prove the original operation did not complete.
    Absent,
}

/// The remote references a create write produced (TRF-U01). They are the only
/// way a restarted worker can name the entry it may already have created.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UploadRemoteRef {
    pub remote_file_id: Option<String>,
    pub task_id: Option<String>,
    pub receipt: Option<UploadReceipt>,
}

pub trait UploadRemote: Send + Sync {
    /// LUP-B20: the gate the provider takes its passes from and reports to.
    fn bind_pace(&self, _pace: Arc<super::pace::UploadPace>) {}
    fn upload_target_entry<'a>(
        &'a self,
        _operation: &'a OperationId,
        _id: &'a EntryId,
    ) -> Option<TransferFuture<'a, mypikpak_domain::drive::DriveEntry>> {
        None
    }
    fn probe_instant<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadPlan>;
    fn commit_instant<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, UploadReceipt>;
    fn upload_whole<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        bytes: Vec<u8>,
    ) -> TransferFuture<'a, UploadReceipt>;
    fn upload_part<'a>(
        &'a self,
        account: &'a AccountScope,
        request: &'a UploadWrite<'a>,
        part: UploadPart<'a>,
    ) -> TransferFuture<'a, (String, u64, Option<UploadReceipt>)>;
    fn get_upload_result<'a>(
        &'a self,
        account: &'a AccountScope,
        operation: &'a OperationId,
    ) -> TransferFuture<'a, UploadResult>;
    /// TRF-U01: whether `probe_instant` for this operation would be answered
    /// from a live in-memory session instead of sending the create write.
    fn has_live_session(&self, _account: &AccountScope, _operation: &OperationId) -> bool {
        false
    }
    /// TRF-U01: the references the in-memory session holds after a probe.
    fn upload_remote_ref<'a>(
        &'a self,
        _account: &'a AccountScope,
        _operation: &'a OperationId,
    ) -> TransferFuture<'a, Option<UploadRemoteRef>> {
        Box::pin(async { Ok(None) })
    }
    /// TRF-U02: settle a previous attempt by its persisted reference, without
    /// any live session.
    fn get_upload_result_by_ref<'a>(
        &'a self,
        _account: &'a AccountScope,
        _operation: &'a OperationId,
        _remote: &'a UploadRemoteRef,
    ) -> TransferFuture<'a, UploadResult> {
        Box::pin(async { Ok(UploadResult::Unknown) })
    }
    /// Reconcile a durable create intent before allowing another create.
    fn find_landed_upload<'a>(
        &'a self,
        _account: &'a AccountScope,
        _request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, Option<UploadReceipt>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn supports_parallel_parts(&self) -> bool {
        false
    }
    /// LUP-B14/B18: list the children of `target` + `relative_dir` without
    /// creating anything. `Ok(None)` means the directory does not exist on the
    /// server yet; every page is read so the comparison sees the whole folder.
    fn list_upload_target<'a>(
        &'a self,
        _account: &'a AccountScope,
        _target: Option<&'a EntryId>,
        _relative_dir: &'a str,
    ) -> TransferFuture<'a, Option<UploadTargetListing>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn resume_multipart<'a>(
        &'a self,
        _account: &'a AccountScope,
        _request: &'a UploadWrite<'a>,
        _checkpoint: &'a UploadMultipartCheckpoint,
    ) -> TransferFuture<'a, UploadPlan> {
        Box::pin(async { Err(DomainError::CheckpointRejected) })
    }
    fn init_multipart<'a>(
        &'a self,
        _account: &'a AccountScope,
        _request: &'a UploadWrite<'a>,
    ) -> TransferFuture<'a, MultipartSessionInfo> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn put_multipart_part<'a>(
        &'a self,
        _account: &'a AccountScope,
        _request: &'a UploadWrite<'a>,
        _session: &'a str,
        _part_number: u32,
        _bytes: Bytes,
    ) -> TransferFuture<'a, MultipartDonePart> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn complete_multipart<'a>(
        &'a self,
        _account: &'a AccountScope,
        _request: &'a UploadWrite<'a>,
        _session: &'a str,
        _parts: &'a [MultipartDonePart],
    ) -> TransferFuture<'a, UploadReceipt> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn abort_multipart<'a>(
        &'a self,
        _account: &'a AccountScope,
        _request: &'a UploadWrite<'a>,
        _session: &'a str,
    ) -> TransferFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

/// TRF-U06: notified when an upload settles `Completed`, before the Completed
/// view is emitted. Implementations must not block: only enqueue work.
pub trait UploadCompletionObserver: Send + Sync {
    fn upload_settled(
        &self,
        _account: &AccountScope,
        _request_id: &str,
        _outcome: &mypikpak_domain::library::UploadOutcome,
    ) {
    }

    fn upload_completed(&self, account: &AccountScope, target_folder: Option<&EntryId>);

    /// LIB-B68: a folder job ended; its target counts also when no page has
    /// opened it, because the row of the job's folder comes from there.
    fn upload_job_ended(&self, account: &AccountScope, target_folder: Option<&EntryId>) {
        self.upload_completed(account, target_folder);
    }

    /// LIB-B68: read before a folder is listed. `None`: nobody takes the listing.
    fn listing_started(&self, _account: &AccountScope) -> Option<ListingStamp> {
        None
    }

    /// LIB-B68: takes one folder that was listed to its end.
    // reuse-ignore: the port method that ObservedDriveRemote::folder_listed implements
    fn folder_listed<'a>(
        &'a self,
        _account: &'a AccountScope,
        _listing: &'a UploadTargetListing,
        _stamp: ListingStamp,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async {})
    }
}

/// UPL-PR-2: the observer belongs to the currently selected session. The slot
/// is re-pointed on session select and cleared on logout; an empty slot makes
/// `notify` a no-op.
pub struct UploadCompletionSlot(
    Mutex<Option<Arc<dyn UploadCompletionObserver>>>,
    tokio::sync::watch::Sender<()>,
);
impl Default for UploadCompletionSlot {
    fn default() -> Self {
        Self(Mutex::new(None), tokio::sync::watch::channel(()).0)
    }
}

impl UploadCompletionSlot {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, observer: Option<Arc<dyn UploadCompletionObserver>>) {
        *crate::shared::sync::lock(&self.0) = observer;
    }

    pub(in crate::transfers) fn settlements(&self) -> tokio::sync::watch::Receiver<()> {
        self.1.subscribe()
    }

    pub fn upload_settled(
        &self,
        account: &AccountScope,
        request_id: &str,
        outcome: &mypikpak_domain::library::UploadOutcome,
    ) {
        self.1.send_replace(());
        let observer = crate::shared::sync::lock(&self.0).clone();
        if let Some(observer) = observer {
            observer.upload_settled(account, request_id, outcome);
        }
    }

    pub fn notify(&self, account: &AccountScope, target_folder: Option<&EntryId>) {
        let observer = crate::shared::sync::lock(&self.0);
        if let Some(observer) = observer.as_ref() {
            observer.upload_completed(account, target_folder);
        }
    }

    pub fn notify_job_ended(&self, account: &AccountScope, target_folder: Option<&EntryId>) {
        let observer = crate::shared::sync::lock(&self.0);
        if let Some(observer) = observer.as_ref() {
            observer.upload_job_ended(account, target_folder);
        }
    }

    pub(in crate::transfers) fn observer(&self) -> Option<Arc<dyn UploadCompletionObserver>> {
        crate::shared::sync::lock(&self.0).clone()
    }
}

#[derive(Clone)]
pub struct UploadAssembly {
    pub source: Arc<dyn SourceGrants>,
    pub remote: Arc<dyn UploadRemote>,
    pub drive: Arc<DriveService>,
    pub completion: Arc<UploadCompletionSlot>,
    /// LC-35: the cloud task query/delete and permanent-delete ports used to
    /// clean up a removed unfinished upload's server task and placeholder.
    pub cloud: Option<Arc<dyn CloudRemote>>,
    pub trash: Option<Arc<dyn TrashRemote>>,
}
