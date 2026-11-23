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
    drive::{
        COPY_OPERATION, CREATE_FOLDER_OPERATION, DriveRemote, DriveService, GET_OPERATION,
        LIST_OPERATION, MOVE_OPERATION, RENAME_OPERATION, STAR_OPERATION,
    },
    session::{AuthRemote, CredentialStore, LOGIN_OPERATION, SessionService},
    share::{SHARE_OPERATIONS, ShareRemote, ShareService},
    transfers::{
        Destination, ENQUEUE_OPERATION, TransferService,
        ports::{Clock, StorageError, TransferFileSystem, TransferRemote, TransferStore},
    },
    trash::{
        TRASH_EMPTY_OPERATION, TRASH_LIST_OPERATION, TRASH_PURGE_OPERATION, TRASH_REMOVE_OPERATION,
        TRASH_RESTORE_OPERATION, TokenSource, TrashRemote, TrashService,
    },
};
use mypikpak_domain::error::DomainError;
use mypikpak_provider_fake::{
    auth::{Account, FakeAuth},
    drive::{DriveScenario, FakeDrive},
    share::{FakeShare, ShareScenario},
    transfers::{FakeTransfer, TransferScenario},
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
        pickers::{DestinationRegistry, DirectoryPicker, FakeDirectoryPicker, FakePick},
        transfer_fs::DisabledFs,
    },
};

const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");
pub const APP_IDENTIFIER: &str = "com.mypikpak.dev";

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum StreamKind {
    Login(String),
    Session,
    Transfer,
}

type StreamKey = (String, StreamKind);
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
}

/// M3 ships the limiter without a rate UI (M7); 0 means unlimited.
const DOWNLOAD_RATE_BYTES_PER_SEC: u64 = 0;
const DATABASE_FILE: &str = "mypikpak.sqlite3";
const STAGING_DIR: &str = "staging";

pub struct TransferAssembly {
    pub remote: Option<Arc<dyn TransferRemote>>,
    pub store: Option<Arc<dyn TransferStore>>,
    pub fs: Arc<dyn TransferFileSystem>,
    pub clock: Arc<dyn Clock>,
    pub picker: Arc<dyn DirectoryPicker>,
    pub default_directory: Option<(PathBuf, String)>,
}

impl TransferAssembly {
    fn disabled() -> Self {
        Self {
            remote: None,
            store: None,
            fs: Arc::new(DisabledFs),
            clock: Arc::new(MonotonicClock::new()),
            picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
            default_directory: None,
        }
    }
}

pub struct AppState {
    capability: Arc<CapabilityService>,
    capability_reads: AtomicUsize,
    pub session: Arc<SessionService>,
    pub drive: Arc<DriveService>,
    pub trash: TrashService,
    pub share: Arc<ShareService>,
    clipboard_fail_once: std::sync::atomic::AtomicBool,
    pub streams: WindowStreams,
    pub transfer: Arc<TransferService>,
    pub destinations: Arc<DestinationRegistry>,
    pub picker: Arc<dyn DirectoryPicker>,
    default_directory: Option<(PathBuf, String)>,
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
    ) -> Result<Self, CatalogError> {
        let mut wired = Vec::new();
        if login_enabled && remote.is_some() {
            wired.push((LOGIN_OPERATION, AdapterKind::Fake));
        }
        if drive.is_some() {
            wired.extend([
                (LIST_OPERATION, AdapterKind::Fake),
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
        let capability = Arc::new(CapabilityService::new(CATALOG, &wired)?);
        let session = Arc::new(SessionService::new(
            instance,
            capability.clone(),
            remote,
            store,
        ));
        let transfer = TransferService::new(
            capability.clone(),
            session.clone(),
            transfers.remote,
            transfers.store,
            transfers.fs,
            transfers.clock.clone(),
            DOWNLOAD_RATE_BYTES_PER_SEC,
        );
        let destinations = Arc::new(DestinationRegistry::new(transfers.clock));
        let drive_service = Arc::new(DriveService::new(
            capability.clone(),
            session.clone(),
            drive,
        ));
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
            trash: trash_service,
            share: share_service,
            clipboard_fail_once: std::sync::atomic::AtomicBool::new(false),
            session,
            capability,
            capability_reads: AtomicUsize::new(0),
            streams: WindowStreams::default(),
            transfer,
            destinations,
            picker: transfers.picker,
            default_directory: transfers.default_directory,
        })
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

    pub async fn pick_directory(&self) -> Result<Option<PathBuf>, DomainError> {
        self.picker.pick().await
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
                pickers::WindowsDirectoryPicker, transfer_fs::WindowsTransferFs,
            };
            let credentials = Arc::new(crate::platform::credentials::WindowsCredentialStore::new(
                data_dir.clone(),
            ));
            let clock: Arc<dyn Clock> = Arc::new(MonotonicClock::new());
            AppState::with_transfers(
                instance,
                None,
                credentials,
                false,
                None,
                TransferAssembly {
                    remote: None,
                    store: open_transfer_store(&data_dir),
                    fs: Arc::new(WindowsTransferFs::new(data_dir.join(STAGING_DIR))),
                    clock,
                    picker: Arc::new(WindowsDirectoryPicker::new(app.handle().clone())),
                    default_directory: None,
                },
            )?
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
    let share = state.share.clone();
    app.manage(state);
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        let mut shown = None;
        while let Some(event) = commits.recv().await {
            share.clear_ended_session();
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

fn open_transfer_store(data_dir: &Path) -> Option<Arc<dyn TransferStore>> {
    if std::fs::create_dir_all(data_dir).is_err() {
        diag::record("transfer.storage_open", "storage_failed", 0);
        return None;
    }
    match SqliteTransferStore::open(&data_dir.join(DATABASE_FILE)) {
        Ok(store) => Some(Arc::new(store) as Arc<dyn TransferStore>),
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
        use crate::platform::{pickers::WindowsDirectoryPicker, transfer_fs::WindowsTransferFs};
        (
            Arc::new(WindowsTransferFs::new(data_dir.join(STAGING_DIR))),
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
    let token_source: TokenSource = Arc::new(crate::platform::token::confirmation_token);
    let state = AppState::with_full_services(
        instance,
        Some(auth),
        store,
        true,
        Some(Arc::new(FakeDrive::with_tree(tree.clone(), drive_scenario))),
        TransferAssembly {
            remote: Some(fake),
            store: open_transfer_store(data_dir),
            fs,
            clock,
            picker,
            default_directory,
        },
        Some(Arc::new(FakeTrash::with_tree(tree.clone(), trash_scenario))),
        Some(token_source),
        Some(Arc::new(FakeShare::with_tree(tree, share_scenario))),
    )?;
    state
        .clipboard_fail_once
        .store(scenario == "share-password-required", Ordering::Relaxed);
    Ok(state)
}
