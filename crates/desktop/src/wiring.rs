use std::{
    collections::HashMap,
    future::Future,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use mypikpak_core::{
    capability::{AdapterKind, CapabilityService, CatalogError},
    drive::{DriveRemote, DriveService, GET_OPERATION, LIST_OPERATION},
    session::{AuthRemote, CredentialStore, LOGIN_OPERATION, SessionService},
};
use mypikpak_provider_fake::{
    auth::{Account, FakeAuth},
    drive::{DriveScenario, FakeDrive},
};
use tauri::{Manager, Runtime};

use crate::{
    ipc::dto::CapabilitySnapshotDto,
    platform::credentials::{FakeCredentialStore, StoreStep},
};

const CATALOG: &str = include_str!("../../../specs/providers/pikpak/catalog.json");
pub const APP_IDENTIFIER: &str = "com.mypikpak.dev";

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum StreamKind {
    Login(String),
    Session,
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

pub struct AppState {
    capability: Arc<CapabilityService>,
    capability_reads: AtomicUsize,
    pub session: Arc<SessionService>,
    pub drive: DriveService,
    pub streams: WindowStreams,
}

impl AppState {
    pub fn with_session(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
    ) -> Result<Self, CatalogError> {
        Self::with_drive(instance, remote, store, login_enabled, None)
    }

    pub fn with_drive(
        instance: String,
        remote: Option<Arc<dyn AuthRemote>>,
        store: Arc<dyn CredentialStore>,
        login_enabled: bool,
        drive: Option<Arc<dyn DriveRemote>>,
    ) -> Result<Self, CatalogError> {
        let mut wired = Vec::new();
        if login_enabled && remote.is_some() {
            wired.push((LOGIN_OPERATION, AdapterKind::Fake));
        }
        if drive.is_some() {
            wired.extend([
                (LIST_OPERATION, AdapterKind::Fake),
                (GET_OPERATION, AdapterKind::Fake),
            ]);
        }
        let capability = Arc::new(CapabilityService::new(CATALOG, &wired)?);
        let session = Arc::new(SessionService::new(
            instance,
            capability.clone(),
            remote,
            store,
        ));
        Ok(Self {
            drive: DriveService::new(capability.clone(), session.clone(), drive),
            session,
            capability,
            capability_reads: AtomicUsize::new(0),
            streams: WindowStreams::default(),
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
}

pub fn data_dir<R: Runtime>(app: &tauri::App<R>) -> tauri::Result<PathBuf> {
    Ok(app.path().data_dir()?.join(APP_IDENTIFIER))
}

pub fn setup<R: Runtime>(app: &mut tauri::App<R>) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = data_dir(app)?;
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let instance = format!("{:x}-{timestamp:x}", std::process::id());
    let state = if cfg!(debug_assertions) {
        development_state(instance)?
    } else {
        #[cfg(windows)]
        let store = Arc::new(crate::platform::credentials::WindowsCredentialStore::new(
            data_dir,
        ));
        #[cfg(not(windows))]
        let store = {
            let _ = data_dir;
            Arc::new(FakeCredentialStore::default())
        };
        AppState::with_session(instance, None, store, false)?
    };
    let mut commits = state.session.observe_commits();
    app.manage(state);
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        let mut shown = None;
        while let Some(event) = commits.recv().await {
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

fn development_state(instance: String) -> Result<AppState, CatalogError> {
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
        _ => DriveScenario::Normal,
    };
    AppState::with_drive(
        instance,
        Some(auth),
        store,
        true,
        Some(Arc::new(FakeDrive::new(drive_scenario))),
    )
}
