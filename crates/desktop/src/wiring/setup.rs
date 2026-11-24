use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use mypikpak_core::{
    ledger::ports::SubmissionLedgerStore,
    search::SearchIndexStore,
    transfers::ports::{Clock, StorageError, TransferStore},
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use tauri::{Manager, Runtime};

use super::{
    assembly::{SearchAssembly, SearchClockAdapter, TransferAssembly},
    development::development_state,
    power::wire_power,
    state::AppState,
};
use crate::platform::{clock::MonotonicClock, diag};

pub const APP_IDENTIFIER: &str = "com.mypikpak.dev";
const DATABASE_FILE: &str = "mypikpak.sqlite3";
pub(super) const STAGING_DIR: &str = "staging";

pub(super) type PersistedStores = (
    Arc<dyn TransferStore>,
    Arc<dyn SubmissionLedgerStore>,
    Arc<dyn SearchIndexStore>,
);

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
            AppState::with_full_services(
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
                None,
                None,
                None,
                None,
                None,
                None,
                SearchAssembly {
                    source: None,
                    store: stored.map(|(_, _, search)| search),
                    remote: None,
                    clock: Arc::new(SearchClockAdapter(clock)),
                },
            )?
        };
        #[cfg(not(windows))]
        let state = AppState::with_session(
            instance,
            None,
            Arc::new(crate::platform::credentials::FakeCredentialStore::default()),
            false,
        )?;
        state
    };
    let mut commits = state.session.observe_commits();
    let power_port = Arc::new(crate::platform::power::WindowsPowerPort::new());
    wire_power(state.transfer.observe_power(), move |active| {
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

pub(super) fn open_transfer_store(data_dir: &Path) -> Option<PersistedStores> {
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
