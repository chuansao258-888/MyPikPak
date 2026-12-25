use std::{future::Future, path::PathBuf, sync::Arc};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService},
    cloud::{
        ARCHIVE_EXTRACT_OPERATION, ARCHIVE_LIST_OPERATION, ARCHIVE_STATUS_OPERATION,
        CLOUD_CREATE_OPERATION, CLOUD_LIST_OPERATION, CLOUD_REMOVE_OPERATION,
        CLOUD_RESOURCE_STATUS_OPERATION, CLOUD_STATUS_OPERATION, TAR_CREATE_OPERATION,
        TAR_STATUS_OPERATION, TAR_UNPACK_OPERATION,
        ports::{CloudClock, CloudFuture},
    },
    drive::{
        COPY_OPERATION, CREATE_FOLDER_OPERATION, FACET_OPERATION, GET_OPERATION, LIST_OPERATION,
        MOVE_OPERATION, RENAME_OPERATION, STAR_OPERATION,
    },
    ledger::ports::SubmissionLedgerStore,
    search::{SearchClock, SearchIndexSource, SearchIndexStore, SearchRemote},
    transfers::{
        UPLOAD_ENQUEUE_OPERATION, UPLOAD_RESULT_OPERATION,
        ports::{
            Clock, TransferFileSystem, TransferFuture, TransferRemote, TransferStore, UploadRemote,
        },
    },
    trash::{
        TRASH_EMPTY_OPERATION, TRASH_LIST_OPERATION, TRASH_PURGE_OPERATION, TRASH_REMOVE_OPERATION,
        TRASH_RESTORE_OPERATION,
    },
};

pub(super) const DRIVE_OPERATIONS: &[&str] = &[
    LIST_OPERATION,
    FACET_OPERATION,
    GET_OPERATION,
    CREATE_FOLDER_OPERATION,
    RENAME_OPERATION,
    STAR_OPERATION,
    MOVE_OPERATION,
    COPY_OPERATION,
];
pub(super) const TRASH_OPERATIONS: &[&str] = &[
    TRASH_LIST_OPERATION,
    TRASH_REMOVE_OPERATION,
    TRASH_RESTORE_OPERATION,
    TRASH_PURGE_OPERATION,
    TRASH_EMPTY_OPERATION,
];
pub(super) const UPLOAD_OPERATIONS: &[&str] = &[
    UPLOAD_ENQUEUE_OPERATION,
    UPLOAD_RESULT_OPERATION,
    "transfer.upload.probe",
    "transfer.upload.put",
    "transfer.upload.complete",
];
pub(super) const CLOUD_OPERATIONS: &[&str] = &[
    CLOUD_CREATE_OPERATION,
    CLOUD_LIST_OPERATION,
    CLOUD_STATUS_OPERATION,
    CLOUD_REMOVE_OPERATION,
    CLOUD_RESOURCE_STATUS_OPERATION,
];
pub(super) const TAR_OPERATIONS: &[&str] = &[
    TAR_CREATE_OPERATION,
    TAR_UNPACK_OPERATION,
    TAR_STATUS_OPERATION,
];
pub(super) const CLOUD_AND_TAR_OPERATIONS: &[&str] = &[
    CLOUD_CREATE_OPERATION,
    CLOUD_LIST_OPERATION,
    CLOUD_STATUS_OPERATION,
    CLOUD_REMOVE_OPERATION,
    CLOUD_RESOURCE_STATUS_OPERATION,
    TAR_CREATE_OPERATION,
    TAR_UNPACK_OPERATION,
    TAR_STATUS_OPERATION,
];
pub(super) const ARCHIVE_OPERATIONS: &[&str] = &[
    ARCHIVE_LIST_OPERATION,
    ARCHIVE_EXTRACT_OPERATION,
    ARCHIVE_STATUS_OPERATION,
];

/// PV-46: second gate for background paths (restore, recovery, polling, search
/// index). When every operation of a port is disabled under `AdapterKind::Real`,
/// pass `None` to the owning service. `AdapterKind::Fake` keeps every port.
pub(super) fn gate_port<T>(
    capability: &CapabilityService,
    adapter_kind: AdapterKind,
    port: Option<T>,
    operations: &[&str],
) -> Option<T> {
    if adapter_kind == AdapterKind::Fake
        || operations
            .iter()
            .any(|op| capability.require_enabled(op).is_ok())
    {
        port
    } else {
        None
    }
}

use crate::platform::{
    clock::MonotonicClock,
    pickers::{DirectoryPicker, FakeDirectoryPicker, FakePick},
    transfer_fs::DisabledFs,
};

pub struct SearchAssembly {
    pub source: Option<Arc<dyn SearchIndexSource>>,
    pub store: Option<Arc<dyn SearchIndexStore>>,
    pub duplicates_store: Option<Arc<dyn mypikpak_core::duplicates::DuplicatesStore>>,
    pub remote: Option<Arc<dyn SearchRemote>>,
    pub clock: Arc<dyn SearchClock>,
}

impl SearchAssembly {
    /// Test/assembly constructor: adapts the host clock (wall-clock UTC epoch
    /// ms for persisted/server times, monotonic ms for throttles and sleeps).
    pub fn new(
        source: Option<Arc<dyn SearchIndexSource>>,
        store: Option<Arc<dyn SearchIndexStore>>,
        remote: Option<Arc<dyn SearchRemote>>,
    ) -> Self {
        Self {
            source,
            store,
            duplicates_store: None,
            remote,
            clock: Arc::new(SearchClockAdapter(Arc::new(MonotonicClock::new()))),
        }
    }

    pub fn with_duplicates_store(
        mut self,
        store: Option<Arc<dyn mypikpak_core::duplicates::DuplicatesStore>>,
    ) -> Self {
        self.duplicates_store = store;
        self
    }

    pub(super) fn disabled() -> Self {
        Self {
            source: None,
            store: None,
            duplicates_store: None,
            remote: None,
            clock: Arc::new(SearchClockAdapter(Arc::new(MonotonicClock::new()))),
        }
    }
}

pub(super) struct SearchClockAdapter(pub(super) Arc<dyn Clock>);

impl SearchClock for SearchClockAdapter {
    fn now_ms(&self) -> i64 {
        self.0.unix_ms() as i64
    }

    fn monotonic_ms(&self) -> i64 {
        self.0.now_ms() as i64
    }

    fn sleep(&self, ms: u32) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        let deadline = self.0.now_ms() + u64::from(ms);
        let waiting = self.0.sleep_until(deadline);
        Box::pin(async move {
            let _ = waiting.await;
        })
    }
}

pub struct TransferAssembly {
    pub remote: Option<Arc<dyn TransferRemote>>,
    pub store: Option<Arc<dyn TransferStore>>,
    pub ledger: Option<Arc<dyn SubmissionLedgerStore>>,
    pub fs: Arc<dyn TransferFileSystem>,
    pub clock: Arc<dyn Clock>,
    pub picker: Arc<dyn DirectoryPicker>,
    pub default_directory: Option<(PathBuf, String)>,
}

pub type UploadPicker = Arc<dyn Fn(bool) -> TransferFuture<'static, Vec<PathBuf>> + Send + Sync>;

pub struct DesktopUploads {
    pub remote: Arc<dyn UploadRemote>,
    pub picker: UploadPicker,
    pub source_change: bool,
}

impl TransferAssembly {
    pub(super) fn disabled() -> Self {
        Self {
            remote: None,
            store: None,
            ledger: None,
            fs: Arc::new(DisabledFs),
            clock: Arc::new(MonotonicClock::new()),
            picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
            default_directory: None,
        }
    }
}

pub(super) struct CloudClockAdapter(pub(super) Arc<dyn Clock>);

impl CloudClock for CloudClockAdapter {
    fn now_ms(&self) -> u64 {
        self.0.now_ms()
    }

    fn unix_ms(&self) -> u64 {
        self.0.unix_ms()
    }

    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> CloudFuture<'a, ()> {
        self.0.sleep_until(deadline_ms)
    }
}
