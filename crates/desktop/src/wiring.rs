use std::{
    collections::HashMap,
    future::Future,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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
        Destination, ENQUEUE_OPERATION, TransferService, UPLOAD_ENQUEUE_OPERATION,
        UPLOAD_RESULT_OPERATION, UploadAssembly,
        ports::{
            Clock, StorageError, TransferFileSystem, TransferFuture, TransferRemote, TransferStore,
            UploadRemote,
        },
    },
    trash::{
        TRASH_EMPTY_OPERATION, TRASH_LIST_OPERATION, TRASH_PURGE_OPERATION, TRASH_REMOVE_OPERATION,
        TRASH_RESTORE_OPERATION, TokenSource, TrashRemote, TrashService,
    },
};
use mypikpak_domain::{error::DomainError, transfers::UploadCandidate};
use mypikpak_provider_fake::{
    auth::{Account, FakeAuth},
    cloud::{ArchiveScenario, CloudScenario, FakeArchive, FakeCloud},
    drive::{DriveScenario, FakeDrive},
    search::{FakeSearchSource, SearchScenario},
    share::{FakeShare, ShareScenario},
    transfers::{FakeTransfer, FakeUpload, TransferScenario, UploadScenario},
    trash::{FakeTrash, TrashScenario},
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use tauri::{Manager, Runtime};

use crate::{
    ipc::{dto::CapabilitySnapshotDto, error::IpcError},
    platform::{
        clock::MonotonicClock,
        credentials::{FakeCredentialStore, StoreStep},
        diag,
        pickers::{
            CloudGrants, DestinationRegistry, DirectoryPicker, FakeDirectoryPicker, FakePick,
            ResolvedCloudGrant,
        },
        transfer_fs::DisabledFs,
        upload_fs::{NativeSources, scan_paths},
    },
};

const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");
pub const APP_IDENTIFIER: &str = "com.mypikpak.dev";

#[path = "wiring/search.rs"]
mod search_wiring;

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum StreamKind {
    Login(String),
    Session,
    Transfer,
    Cloud,
}

type StreamKey = (String, StreamKind);
type PersistedStores = (
    Arc<dyn TransferStore>,
    Arc<dyn SubmissionLedgerStore>,
    Arc<dyn SearchIndexStore>,
);
type StreamEntry = (u64, tauri::async_runtime::JoinHandle<()>);

#[derive(Default)]
pub struct WindowStreams {
    slots: Arc<Mutex<HashMap<StreamKey, StreamEntry>>>,
    generation: AtomicU64,
}

impl WindowStreams {
    pub fn next_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::Relaxed)
    }

    pub fn replace(
        &self,
        label: &str,
        kind: StreamKind,
        generation: u64,
        forward: impl Future<Output = ()> + Send + 'static,
    ) {
        let key = (label.to_owned(), kind);
        let finished_key = key.clone();
        let slots = self.slots.clone();
        let mut registered = self.slots.lock().unwrap();
        if registered.get(&key).is_some_and(|(id, _)| *id > generation) {
            return;
        }
        let handle = tauri::async_runtime::spawn(async move {
            forward.await;
            let mut slots = slots.lock().unwrap();
            if slots
                .get(&finished_key)
                .is_some_and(|(id, _)| *id == generation)
            {
                slots.remove(&finished_key);
            }
        });
        if let Some((_, old)) = registered.insert(key, (generation, handle)) {
            old.abort();
        }
    }

    pub fn remove_window(&self, label: &str) {
        self.slots
            .lock()
            .unwrap()
            .retain(|(owner, _), (_, handle)| {
                if owner == label {
                    handle.abort();
                    false
                } else {
                    true
                }
            });
    }

    pub fn replace_ready<F, Fut>(
        &self,
        label: &str,
        kind: StreamKind,
        generation: u64,
        forward: F,
    ) -> tokio::sync::oneshot::Receiver<()>
    where
        F: FnOnce(tokio::sync::oneshot::Sender<()>) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let key = (label.to_owned(), kind);
        let finished_key = key.clone();
        let slots = self.slots.clone();
        let (ready, wait) = tokio::sync::oneshot::channel();
        let mut registered = self.slots.lock().unwrap();
        let handle = tauri::async_runtime::spawn(async move {
            forward(ready).await;
            let mut slots = slots.lock().unwrap();
            if slots
                .get(&finished_key)
                .is_some_and(|(id, _)| *id == generation)
            {
                slots.remove(&finished_key);
            }
        });
        if let Some((_, old)) = registered.insert(key, (generation, handle)) {
            old.abort();
        }
        wait
    }
}

/// M3 ships the limiter without a rate UI (M7); 0 means unlimited.
const DOWNLOAD_RATE_BYTES_PER_SEC: u64 = 0;
const DATABASE_FILE: &str = "mypikpak.sqlite3";
const STAGING_DIR: &str = "staging";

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

struct SearchClockAdapter(Arc<dyn Clock>);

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

type UploadPicker = Arc<dyn Fn(bool) -> TransferFuture<'static, Vec<PathBuf>> + Send + Sync>;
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

pub struct AppState {
    capability: Arc<CapabilityService>,
    capability_reads: AtomicUsize,
    pub session: Arc<SessionService>,
    pub drive: Arc<DriveService>,
    pub trash: TrashService,
    pub share: Arc<ShareService>,
    pub search: Arc<SearchService>,
    clipboard_fail_once: std::sync::atomic::AtomicBool,
    pub streams: WindowStreams,
    pub transfer: Arc<TransferService>,
    pub cloud: Arc<CloudService>,
    pub cloud_grants: Arc<CloudGrants>,
    pub destinations: Arc<DestinationRegistry>,
    pub picker: Arc<dyn DirectoryPicker>,
    default_directory: Option<(PathBuf, String)>,
    upload_sources: Arc<NativeSources>,
    upload_picker: Option<UploadPicker>,
    close_guard: Mutex<mypikpak_core::desktop_policy::CloseGuard>,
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

    pub fn copy_share_text<R: Runtime>(
        &self,
        window: &tauri::WebviewWindow<R>,
        value: &str,
    ) -> bool {
        if cfg!(debug_assertions) && self.clipboard_fail_once.swap(false, Ordering::Relaxed) {
            return false;
        }
        crate::platform::clipboard::write(window, value)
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
            Some(Arc::new(mypikpak_provider_fake::auth::FakeAuth::default())),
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
    fn with_full_services(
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
            clipboard_fail_once: std::sync::atomic::AtomicBool::new(false),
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

    /// Replaces the placeholder search service with a wired assembly
    /// (used by the release path where the store opens after construction).
    pub fn with_search(mut self, search: SearchAssembly) -> Self {
        self.search = Arc::new(SearchService::new(
            self.capability.clone(),
            self.session.clone(),
            search.source,
            search.store,
            search.remote,
            search.clock,
        ));
        self
    }

    pub fn evaluate_close_guard(
        &self,
        active_local: usize,
    ) -> mypikpak_core::desktop_policy::CloseDecision {
        self.close_guard.lock().unwrap().request(active_local)
    }

    pub fn ack_close_request(&self, generation: u64) -> bool {
        self.close_guard.lock().unwrap().acknowledge(generation)
    }

    pub fn confirm_close_request(&self, generation: u64) -> bool {
        self.close_guard.lock().unwrap().confirm(generation)
    }

    pub fn revoke_close_permit(&self) {
        self.close_guard.lock().unwrap().revoke_permit();
    }

    pub fn cancel_close_request(&self, generation: u64) -> bool {
        self.close_guard.lock().unwrap().cancel(generation)
    }

    pub fn mark_close_ui_unavailable(&self, generation: u64, attempt: u64) -> bool {
        self.close_guard
            .lock()
            .unwrap()
            .mark_ui_unavailable(generation, attempt)
    }

    pub fn capability_snapshot(&self) -> CapabilitySnapshotDto {
        self.capability_reads.fetch_add(1, Ordering::Relaxed);
        CapabilitySnapshotDto {
            operations: self
                .capability
                .snapshot()
                .map(|(operation, enabled)| (operation.clone(), enabled).into())
                .collect(),
        }
    }

    pub fn capability_reads(&self) -> usize {
        self.capability_reads.load(Ordering::Relaxed)
    }

    pub fn require_capability(&self, operation: &str) -> Result<(), DomainError> {
        self.capability.require_enabled(operation)
    }

    pub async fn pick_directory(&self) -> Result<Option<PathBuf>, DomainError> {
        self.picker.pick().await
    }

    pub async fn pick_upload_sources(
        &self,
        expected: &str,
        folder: bool,
    ) -> Result<Vec<(UploadCandidate, u32)>, DomainError> {
        let epoch = self
            .transfer
            .require_upload(expected, UPLOAD_ENQUEUE_OPERATION)?;
        let picker = self
            .upload_picker
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let paths = picker(folder).await?;
        let selections = scan_paths(paths, folder).await?;
        self.transfer.with_upload_session(expected, epoch, || {
            self.upload_sources.issue(expected, selections)
        })
    }

    pub fn issue_destination(
        &self,
        window: &str,
        session: &str,
        path: PathBuf,
        label: String,
    ) -> String {
        self.destinations.issue(window, session, path, label)
    }

    pub fn resolve_destination(
        &self,
        token: &str,
        window: &str,
        session: &str,
    ) -> Result<Destination, DomainError> {
        self.destinations.resolve(token, window, session)
    }

    pub fn default_destination(&self) -> Result<(PathBuf, String), DomainError> {
        match self.default_directory.clone() {
            Some(directory) => Ok(directory),
            None => crate::platform::pickers::default_download_directory(),
        }
    }

    pub async fn pick_torrent_display<R: Runtime>(
        &self,
        window: &tauri::WebviewWindow<R>,
    ) -> Result<Option<String>, DomainError> {
        let Some(path) = crate::platform::pickers::pick_torrent(window).await? else {
            return Ok(None);
        };
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .ok_or(DomainError::DriveInvalidResponse)
            .map(Some)
    }

    pub fn issue_torrent_grant(&self, window: &str, session: &str, display_name: String) -> String {
        self.cloud_grants
            .issue_torrent(window, session, display_name)
    }

    pub fn clipboard_magnet_grant(&self, window: &str, session: &str) -> Option<String> {
        let text = crate::platform::clipboard::read_magnet()?;
        Some(self.cloud_grants.issue_magnet(window, session, text))
    }

    pub fn resolve_torrent_grant(
        &self,
        token: &str,
        window: &str,
        session: &str,
    ) -> Result<String, DomainError> {
        match self.cloud_grants.resolve(token, window, session)? {
            ResolvedCloudGrant::Torrent { display_name } => Ok(display_name),
            ResolvedCloudGrant::Magnet { .. } => Err(DomainError::InvalidInput),
        }
    }

    pub fn resolve_magnet_grant(
        &self,
        token: &str,
        window: &str,
        session: &str,
    ) -> Result<String, DomainError> {
        match self.cloud_grants.resolve(token, window, session)? {
            ResolvedCloudGrant::Magnet { text } => Ok(text),
            ResolvedCloudGrant::Torrent { .. } => Err(DomainError::InvalidInput),
        }
    }

    pub fn diag_report<T>(
        &self,
        operation: &'static str,
        started: Instant,
        result: &Result<T, IpcError>,
    ) {
        diag::report(operation, started, result);
    }
}

pub fn data_dir<R: Runtime>(app: &tauri::App<R>) -> tauri::Result<PathBuf> {
    Ok(app.path().data_dir()?.join(APP_IDENTIFIER))
}

pub fn setup<R: Runtime>(app: &mut tauri::App<R>) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = data_dir(app)?;
    #[cfg(debug_assertions)]
    let data_dir = std::env::var_os("MYPIKPAK_FAKE_DATA_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or(data_dir);
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let instance = format!("{:x}-{timestamp:x}", std::process::id());
    // Tauri invokes setup on the Windows UI thread. The core transfer actors
    // must be spawned on Tauri's Tokio runtime from that synchronous entry.
    let runtime = tauri::async_runtime::handle();
    let _runtime = runtime.inner().enter();
    let state = if cfg!(debug_assertions) {
        development_state(instance, &data_dir, &app.handle().clone())?
    } else {
        #[cfg(windows)]
        let state = {
            use crate::platform::{
                pickers::WindowsDirectoryPicker,
                transfer_fs::{ShellRevealer, WindowsTransferFs},
            };
            let credentials = Arc::new(crate::platform::credentials::WindowsCredentialStore::new(
                data_dir.clone(),
            ));
            let clock: Arc<dyn Clock> = Arc::new(MonotonicClock::new());
            let stored = open_transfer_store(&data_dir);
            let state = AppState::with_transfers(
                instance,
                None,
                credentials,
                false,
                None,
                TransferAssembly {
                    remote: None,
                    store: stored.as_ref().map(|(store, _, _)| store.clone()),
                    ledger: stored.as_ref().map(|(_, ledger, _)| ledger.clone()),
                    fs: Arc::new(WindowsTransferFs::new(
                        data_dir.join(STAGING_DIR),
                        Arc::new(ShellRevealer),
                    )),
                    clock: clock.clone(),
                    picker: Arc::new(WindowsDirectoryPicker::new(app.handle().clone())),
                    default_directory: None,
                },
            )?;
            state.with_search(SearchAssembly {
                source: None,
                store: stored.map(|(_, _, search)| search),
                remote: None,
                clock: Arc::new(SearchClockAdapter(clock)),
            })
        };
        #[cfg(not(windows))]
        let state = AppState::with_session(
            instance,
            None,
            Arc::new(FakeCredentialStore::default()),
            false,
        )?;
        state
    };
    let mut commits = state.session.observe_commits();
    let power_port = Arc::new(crate::platform::power::WindowsPowerPort::new());
    crate::wiring_power::wire_power(state.transfer.observe_power(), move |active| {
        use crate::platform::power::PowerPort;
        power_port.set_active(active);
    });
    let share = state.share.clone();
    let upload_sources = state.upload_sources.clone();
    app.manage(state);
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        let mut shown = None;
        while let Some(event) = commits.recv().await {
            share.clear_ended_session();
            let active = event
                .projection
                .session
                .as_ref()
                .map(|session| session.session_id.as_str());
            upload_sources.select_session(active);
            let label = if event.projection.session.is_some() {
                "workspace"
            } else {
                "login"
            };
            if shown == Some(label) {
                continue;
            }
            let other = if label == "login" {
                "workspace"
            } else {
                "login"
            };
            if let Some(window) = handle.get_webview_window(label) {
                let _ = window.show();
                let _ = window.set_focus();
                if let Some(old) = handle.get_webview_window(other) {
                    let _ = old.hide();
                }
                shown = Some(label);
            }
        }
    });
    Ok(())
}

fn open_transfer_store(data_dir: &Path) -> Option<PersistedStores> {
    if std::fs::create_dir_all(data_dir).is_err() {
        diag::record("transfer.storage_open", "storage_failed", 0);
        return None;
    }
    match SqliteTransferStore::open(&data_dir.join(DATABASE_FILE)) {
        Ok(store) => {
            let store = Arc::new(store);
            Some((
                store.clone() as Arc<dyn TransferStore>,
                store.clone() as Arc<dyn SubmissionLedgerStore>,
                store as Arc<dyn SearchIndexStore>,
            ))
        }
        Err(error) => {
            let code = match error {
                StorageError::MigrationFailed => "storage_migration_failed",
                StorageError::Failed => "storage_failed",
            };
            diag::record("transfer.storage_open", code, 0);
            None
        }
    }
}

fn development_state<R: Runtime>(
    instance: String,
    data_dir: &Path,
    handle: &tauri::AppHandle<R>,
) -> Result<AppState, CatalogError> {
    let scenario = std::env::var("MYPIKPAK_FAKE_SCENARIO").unwrap_or_default();
    let seed = match scenario.as_str() {
        "restore" | "restore-logout-double-failure" | "restore-logout-marker" => {
            Some(Account::A.credential())
        }
        _ => None,
    };
    let store = Arc::new(FakeCredentialStore::new(seed));
    if matches!(
        scenario.as_str(),
        "restore-logout-double-failure" | "restore-logout-marker"
    ) {
        store.fail_next(StoreStep::Clear);
    }
    if scenario == "restore-logout-double-failure" {
        store.fail_next(StoreStep::WriteRevocation);
    }
    let auth = Arc::new(FakeAuth::with_browser_return(|| {
        // Gives the development window a chance to exercise cancel with synthetic authorization.
        Box::pin(async { tokio::time::sleep(Duration::from_secs(2)).await })
    }));
    let drive_scenario = match scenario.as_str() {
        "drive-append-fail-once" => DriveScenario::AppendFailOnce,
        "drive-duplicate-cursor" => DriveScenario::DuplicateCursor,
        "drive-name-conflict" => DriveScenario::WriteNameConflict,
        "drive-partial-fail" => DriveScenario::WritePartialFail,
        "drive-timeout-unknown" => DriveScenario::WriteTimeoutUnknown,
        "facet-empty" => DriveScenario::FacetEmpty,
        "facet-duplicate-cursor" => DriveScenario::FacetDuplicateCursor,
        _ => DriveScenario::Normal,
    };
    let transfer_scenario = match scenario.as_str() {
        "transfer-slow" => TransferScenario::Slow,
        "transfer-link-expire" => TransferScenario::LinkExpiredOnce,
        "transfer-midstream-fail" => TransferScenario::MidStreamFailOnce,
        "transfer-429" => TransferScenario::RateLimitedOnce,
        "transfer-partial" => TransferScenario::FolderPartial,
        _ => TransferScenario::Normal,
    };
    let clock: Arc<dyn Clock> = Arc::new(MonotonicClock::new());
    let fake = Arc::new(FakeTransfer::new(transfer_scenario, clock.clone()));
    // Debug-only default destination override for isolated smoke runs.
    let default_directory = std::env::var("MYPIKPAK_FAKE_DOWNLOAD_DIR")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(|value| {
            let path = PathBuf::from(value);
            let label = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "下载".into());
            (path, label)
        });
    #[cfg(windows)]
    let (fs, picker): (Arc<dyn TransferFileSystem>, Arc<dyn DirectoryPicker>) = {
        use crate::platform::{
            pickers::WindowsDirectoryPicker,
            transfer_fs::{ShellRevealer, WindowsTransferFs},
        };
        (
            Arc::new(WindowsTransferFs::new(
                data_dir.join(STAGING_DIR),
                Arc::new(ShellRevealer),
            )),
            Arc::new(WindowsDirectoryPicker::new(handle.clone())),
        )
    };
    #[cfg(not(windows))]
    let (fs, picker): (Arc<dyn TransferFileSystem>, Arc<dyn DirectoryPicker>) = {
        let _ = handle;
        (
            Arc::new(DisabledFs),
            Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
        )
    };
    let trash_scenario = match scenario.as_str() {
        "trash-two-pages" => TrashScenario::TrashTwoPagesSeven,
        "trash-parent-missing" => TrashScenario::TrashRestoreParentMissing,
        "trash-scope-change" => TrashScenario::TrashScopeMutatesDuringConfirm,
        _ => TrashScenario::Normal,
    };
    let tree = FakeDrive::new_shared_tree();
    let share_scenario = match scenario.as_str() {
        "share-password-required" => ShareScenario::CreateWithPasscode,
        "share-expired" => ShareScenario::UpdateRejectedOnExpired,
        "share-revoked" => ShareScenario::RevokeOk,
        "share-timeout-unknown" => ShareScenario::CreateTimeoutUnknown,
        "share-create-ok" => ShareScenario::CreateOk,
        _ => ShareScenario::ListMixedStatuses,
    };
    let upload_scenario =
        UploadScenario::parse(scenario.strip_prefix("upload-").unwrap_or_default());
    #[cfg(windows)]
    let uploads = {
        let handle = handle.clone();
        Some(DesktopUploads {
            remote: Arc::new(FakeUpload::new(tree.clone(), upload_scenario)),
            picker: Arc::new(move |folder| {
                let handle = handle.clone();
                Box::pin(async move {
                    let window = handle
                        .get_webview_window("workspace")
                        .ok_or(DomainError::SourceUnreadable)?;
                    crate::platform::pickers::pick_upload_paths(&window, folder).await
                })
            }),
            source_change: upload_scenario == UploadScenario::SourceChangedBeforePart,
        })
    };
    #[cfg(not(windows))]
    let uploads = {
        let _ = (upload_scenario, FakeUpload::new);
        None
    };
    let token_source: TokenSource = Arc::new(crate::platform::token::confirmation_token);
    let cloud_scenario = CloudScenario::parse(scenario.strip_prefix("cloud-").unwrap_or_default());
    let archive_scenario =
        ArchiveScenario::parse(scenario.strip_prefix("archive-").unwrap_or_default());
    let search_scenario = SearchScenario::parse(&scenario);
    let search_clock: Arc<dyn SearchClock> = Arc::new(SearchClockAdapter(clock.clone()));
    let stored = open_transfer_store(data_dir);
    let state = AppState::with_full_services(
        instance,
        Some(auth),
        store,
        true,
        Some(Arc::new(FakeDrive::with_tree(tree.clone(), drive_scenario))),
        TransferAssembly {
            remote: Some(fake),
            store: stored.as_ref().map(|(store, _, _)| store.clone()),
            ledger: stored.as_ref().map(|(_, ledger, _)| ledger.clone()),
            fs,
            clock,
            picker,
            default_directory,
        },
        Some(Arc::new(FakeTrash::with_tree(tree.clone(), trash_scenario))),
        Some(token_source),
        Some(Arc::new(FakeShare::with_tree(tree.clone(), share_scenario))),
        uploads,
        Some(Arc::new(FakeCloud::new(cloud_scenario))),
        Some(Arc::new(FakeArchive::new(archive_scenario))),
        SearchAssembly {
            source: Some(Arc::new(FakeSearchSource::new(
                search_scenario,
                Some(search_clock.clone()),
            ))),
            store: stored.map(|(_, _, search)| search),
            // 服务端搜索仅在 P01 `PK-SEARCH` 证据后接入（M7-D01）：即使 debug
            // 装配也不注入 remote，普通搜索始终走本地已激活代。
            remote: None,
            clock: search_clock,
        },
    )?;
    state
        .clipboard_fail_once
        .store(scenario == "share-password-required", Ordering::Relaxed);
    Ok(state)
}
