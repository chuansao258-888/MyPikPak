use std::{future::Future, path::PathBuf, sync::Arc};

use mypikpak_core::{
    cloud::ports::{CloudClock, CloudFuture},
    ledger::ports::SubmissionLedgerStore,
    search::{SearchClock, SearchIndexSource, SearchIndexStore, SearchRemote},
    transfers::ports::{
        Clock, TransferFileSystem, TransferFuture, TransferRemote, TransferStore, UploadRemote,
    },
};

use crate::platform::{
    clock::MonotonicClock,
    pickers::{DirectoryPicker, FakeDirectoryPicker, FakePick},
    transfer_fs::DisabledFs,
};

pub struct SearchAssembly {
    pub source: Option<Arc<dyn SearchIndexSource>>,
    pub store: Option<Arc<dyn SearchIndexStore>>,
    pub remote: Option<Arc<dyn SearchRemote>>,
    pub clock: Arc<dyn SearchClock>,
}

impl SearchAssembly {
    /// Test/assembly constructor: the clock seam adapts the monotonic host clock.
    pub fn new(
        source: Option<Arc<dyn SearchIndexSource>>,
        store: Option<Arc<dyn SearchIndexStore>>,
        remote: Option<Arc<dyn SearchRemote>>,
    ) -> Self {
        Self {
            source,
            store,
            remote,
            clock: Arc::new(SearchClockAdapter(Arc::new(MonotonicClock::new()))),
        }
    }

    pub(super) fn disabled() -> Self {
        Self {
            source: None,
            store: None,
            remote: None,
            clock: Arc::new(SearchClockAdapter(Arc::new(MonotonicClock::new()))),
        }
    }
}

pub(super) struct SearchClockAdapter(pub(super) Arc<dyn Clock>);

impl SearchClock for SearchClockAdapter {
    fn now_ms(&self) -> i64 {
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

pub(super) type UploadPicker =
    Arc<dyn Fn(bool) -> TransferFuture<'static, Vec<PathBuf>> + Send + Sync>;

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

    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> CloudFuture<'a, ()> {
        self.0.sleep_until(deadline_ms)
    }
}
