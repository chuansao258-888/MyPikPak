use std::{
    future::Future,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize},
    },
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService, CatalogError},
    cloud::{
        ARCHIVE_EXTRACT_OPERATION, ARCHIVE_LIST_OPERATION, ARCHIVE_STATUS_OPERATION,
        CLOUD_CREATE_OPERATION, CLOUD_LIST_OPERATION, CLOUD_REMOVE_OPERATION,
        CLOUD_STATUS_OPERATION, CloudService, TAR_CREATE_OPERATION, TAR_STATUS_OPERATION,
        ports::{ArchiveRemote, CloudClock, CloudFuture, CloudRemote},
    },
    drive::{
        COPY_OPERATION, CREATE_FOLDER_OPERATION, DriveRemote, DriveService, FACET_OPERATION,
        GET_OPERATION, LIST_OPERATION, MOVE_OPERATION, RENAME_OPERATION, STAR_OPERATION,
    },
    ledger::ports::SubmissionLedgerStore,
    search::{SearchClock, SearchIndexSource, SearchIndexStore, SearchRemote, SearchService},
    session::{AuthRemote, CredentialStore, LOGIN_OPERATION, SessionService},
    share::{SHARE_OPERATIONS, ShareRemote, ShareService},
    transfers::{
        ENQUEUE_OPERATION, TransferService, UPLOAD_ENQUEUE_OPERATION, UPLOAD_RESULT_OPERATION,
        UploadAssembly,
        ports::{
            Clock, TransferFileSystem, TransferFuture, TransferRemote, TransferStore, UploadRemote,
        },
    },
    trash::{
        TRASH_EMPTY_OPERATION, TRASH_LIST_OPERATION, TRASH_PURGE_OPERATION, TRASH_REMOVE_OPERATION,
        TRASH_RESTORE_OPERATION, TokenSource, TrashRemote, TrashService,
    },
};
use mypikpak_provider_fake::auth::FakeAuth;

use super::{search as search_wiring, state::AppState, streams::WindowStreams};
use crate::platform::{
    clock::MonotonicClock,
    pickers::{CloudGrants, DestinationRegistry, DirectoryPicker, FakeDirectoryPicker, FakePick},
    transfer_fs::DisabledFs,
    upload_fs::NativeSources,
};

const CATALOG: &str = include_str!("../../../../specs/providers/pikpak/catalog.json");
/// M3 ships the limiter without a rate UI (M7); 0 means unlimited.
const DOWNLOAD_RATE_BYTES_PER_SEC: u64 = 0;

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

    fn disabled() -> Self {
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
    fn disabled() -> Self {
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

struct CloudClockAdapter(Arc<dyn Clock>);

impl CloudClock for CloudClockAdapter {
    fn now_ms(&self) -> u64 {
        self.0.now_ms()
    }

    fn sleep_until<'a>(&'a self, deadline_ms: u64) -> CloudFuture<'a, ()> {
        self.0.sleep_until(deadline_ms)
    }
}

impl AppState {
    pub fn with_share(
        store: Arc<dyn CredentialStore>,
        drive: Arc<dyn DriveRemote>,
        share: Option<Arc<dyn ShareRemote>>,
        token_source: TokenSource,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            "share-test".into(),
            Some(Arc::new(FakeAuth::default())),
            store,
            true,
            Some(drive),
            TransferAssembly::disabled(),
            None,
            Some(token_source),
            share,
            None,
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    pub fn with_session(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            remote,
            store,
            login_enabled,
            None,
            TransferAssembly::disabled(),
            None,
            None,
            None,
            None,
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    pub fn with_drive(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
    ) -> Result<Self, CatalogError> {
        Self::with_services(instance, remote, store, login_enabled, drive, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_services(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
        trash: Option<Arc<dyn TrashRemote>>,
        token_source: Option<TokenSource>,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            remote,
            store,
            login_enabled,
            drive,
            TransferAssembly::disabled(),
            trash,
            token_source,
            None,
            None,
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_transfers(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
        transfers: TransferAssembly,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            remote,
            store,
            login_enabled,
            drive,
            transfers,
            None,
            None,
            None,
            None,
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    pub fn with_upload_services(
        instance: String,
        remote: Arc<dyn AuthRemote>,
        store: Arc<dyn CredentialStore>,
        drive: Arc<dyn DriveRemote>,
        transfers: TransferAssembly,
        uploads: DesktopUploads,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            Some(remote),
            store,
            true,
            Some(drive),
            transfers,
            None,
            None,
            None,
            Some(uploads),
            None,
            None,
            SearchAssembly::disabled(),
        )
    }

    pub fn with_cloud_services(
        instance: String,
        remote: Arc<dyn AuthRemote>,
        store: Arc<dyn CredentialStore>,
        drive: Arc<dyn DriveRemote>,
        transfers: TransferAssembly,
        cloud: Option<Arc<dyn CloudRemote>>,
        archive: Option<Arc<dyn ArchiveRemote>>,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            Some(remote),
            store,
            true,
            Some(drive),
            transfers,
            None,
            None,
            None,
            None,
            cloud,
            archive,
            SearchAssembly::disabled(),
        )
    }

    /// M7a assembly: drive facets plus the generation-based search service.
    pub fn with_search_services(
        instance: String,
        store: Arc<dyn CredentialStore>,
        drive: Arc<dyn DriveRemote>,
        share: Option<Arc<dyn ShareRemote>>,
        search: SearchAssembly,
    ) -> Result<Self, CatalogError> {
        Self::with_full_services(
            instance,
            Some(Arc::new(FakeAuth::default())),
            store,
            true,
            Some(drive),
            TransferAssembly::disabled(),
            None,
            None,
            share,
            None,
            None,
            None,
            search,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_full_services(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
        transfers: TransferAssembly,
        trash: Option<Arc<dyn TrashRemote>>,
        token_source: Option<TokenSource>,
        share: Option<Arc<dyn ShareRemote>>,
        uploads: Option<DesktopUploads>,
        cloud: Option<Arc<dyn CloudRemote>>,
        archive: Option<Arc<dyn ArchiveRemote>>,
        search: SearchAssembly,
    ) -> Result<Self, CatalogError> {
        let mut wired = Vec::new();
        if login_enabled && remote.is_some() {
            wired.push((LOGIN_OPERATION, AdapterKind::Fake));
        }
        if drive.is_some() {
            wired.extend([
                (LIST_OPERATION, AdapterKind::Fake),
                (FACET_OPERATION, AdapterKind::Fake),
                (GET_OPERATION, AdapterKind::Fake),
                (CREATE_FOLDER_OPERATION, AdapterKind::Fake),
                (RENAME_OPERATION, AdapterKind::Fake),
                (STAR_OPERATION, AdapterKind::Fake),
                (MOVE_OPERATION, AdapterKind::Fake),
                (COPY_OPERATION, AdapterKind::Fake),
            ]);
        }
        if trash.is_some() {
            wired.extend([
                (TRASH_LIST_OPERATION, AdapterKind::Fake),
                (TRASH_REMOVE_OPERATION, AdapterKind::Fake),
                (TRASH_RESTORE_OPERATION, AdapterKind::Fake),
                (TRASH_PURGE_OPERATION, AdapterKind::Fake),
                (TRASH_EMPTY_OPERATION, AdapterKind::Fake),
            ]);
        }
        if transfers.remote.is_some() {
            wired.push((ENQUEUE_OPERATION, AdapterKind::Fake));
        }
        if share.is_some() {
            wired.extend(SHARE_OPERATIONS.map(|operation| (operation, AdapterKind::Fake)));
        }
        if uploads.is_some() && transfers.store.is_some() && drive.is_some() {
            wired.extend([
                (UPLOAD_ENQUEUE_OPERATION, AdapterKind::Fake),
                (UPLOAD_RESULT_OPERATION, AdapterKind::Fake),
                ("transfer.upload.probe", AdapterKind::Fake),
                ("transfer.upload.put", AdapterKind::Fake),
                ("transfer.upload.complete", AdapterKind::Fake),
            ]);
        }
        if cloud.is_some() {
            wired.extend([
                (CLOUD_CREATE_OPERATION, AdapterKind::Fake),
                (CLOUD_LIST_OPERATION, AdapterKind::Fake),
                (CLOUD_STATUS_OPERATION, AdapterKind::Fake),
                (CLOUD_REMOVE_OPERATION, AdapterKind::Fake),
            ]);
        }
        if cloud.is_some() && transfers.ledger.is_some() {
            wired.extend([
                (TAR_CREATE_OPERATION, AdapterKind::Fake),
                (TAR_STATUS_OPERATION, AdapterKind::Fake),
            ]);
        }
        if archive.is_some() {
            wired.extend([
                (ARCHIVE_LIST_OPERATION, AdapterKind::Fake),
                (ARCHIVE_EXTRACT_OPERATION, AdapterKind::Fake),
                (ARCHIVE_STATUS_OPERATION, AdapterKind::Fake),
            ]);
        }
        if search.remote.is_some() {
            wired.push(("search.query", AdapterKind::Fake));
        }
        let capability = Arc::new(CapabilityService::new(CATALOG, &wired)?);
        let session = Arc::new(SessionService::new(
            instance,
            capability.clone(),
            remote,
            store,
        ));
        let search_service = Arc::new(SearchService::new(
            capability.clone(),
            session.clone(),
            search.source,
            search.store,
            search.remote,
            search.clock,
        ));
        let (drive, trash) = search_wiring::observe_remotes(drive, trash, &search_service);
        let drive_service = Arc::new(DriveService::new(
            capability.clone(),
            session.clone(),
            drive,
        ));
        let upload_sources = Arc::new(NativeSources::new(
            uploads.as_ref().is_some_and(|upload| upload.source_change),
        ));
        let upload_assembly = uploads.as_ref().map(|upload| UploadAssembly {
            drive: drive_service.clone(),
            remote: upload.remote.clone(),
            source: upload_sources.clone(),
        });
        let transfer = TransferService::with_uploads(
            capability.clone(),
            session.clone(),
            transfers.remote,
            transfers.store,
            transfers.fs,
            transfers.clock.clone(),
            DOWNLOAD_RATE_BYTES_PER_SEC,
            upload_assembly,
        );
        let cloud = CloudService::new(
            capability.clone(),
            session.clone(),
            cloud,
            archive,
            transfers.ledger,
            Arc::new(CloudClockAdapter(transfers.clock.clone())),
        );
        let cloud_grants = Arc::new(CloudGrants::new(transfers.clock.clone()));
        let destinations = Arc::new(DestinationRegistry::new(transfers.clock));
        let token_source =
            token_source.unwrap_or_else(|| Arc::new(crate::platform::token::confirmation_token));
        let share_service = Arc::new(ShareService::new(
            capability.clone(),
            session.clone(),
            drive_service.clone(),
            share,
            token_source.clone(),
        ));
        let trash_service = TrashService::new(
            capability.clone(),
            session.clone(),
            drive_service.clone(),
            trash,
            token_source,
        );
        Ok(Self {
            drive: drive_service,
            search: search_service,
            trash: trash_service,
            share: share_service,
            clipboard_fail_once: AtomicBool::new(false),
            session,
            capability,
            capability_reads: AtomicUsize::new(0),
            streams: WindowStreams::default(),
            transfer,
            cloud,
            cloud_grants,
            destinations,
            picker: transfers.picker,
            default_directory: transfers.default_directory,
            upload_sources,
            upload_picker: uploads.map(|upload| upload.picker),
            close_guard: Mutex::new(mypikpak_core::desktop_policy::CloseGuard::default()),
        })
    }
}
