use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use mypikpak_core::{
    capability::{AdapterKind, CatalogError},
    ledger::ports::SubmissionLedgerStore,
    search::SearchIndexStore,
    session::CredentialStore,
    settings::PreferenceStore,
    transfers::ports::{Clock, StorageError, TransferFileSystem, TransferStore},
};
use mypikpak_domain::settings::ProxyConfig;
use mypikpak_storage_sqlite::SqliteTransferStore;
use tauri::{Emitter, Manager, Runtime};

#[cfg(any(debug_assertions, feature = "dev-fake"))]
use super::development::development_state;
use super::{
    assemblies::{SearchAssembly, SearchClockAdapter, TransferAssembly, UploadPicker},
    pikpak::build_pikpak_state,
    power::wire_power,
    settings::{SettingsAssembly, UnavailablePreferenceStore},
    state::AppState,
};
use crate::platform::{
    clock::MonotonicClock,
    diag,
    login_item::WindowsLoginItemPort,
    magnet_protocol::WindowsMagnetProtocolPort,
    notifications::TauriNotificationPort,
    pickers::DirectoryPicker,
    secrets::WindowsSecretStore,
    wallpaper::{WindowsWallpaperStore, make_windows_wallpaper_picker},
};

pub const DEV_APP_IDENTIFIER: &str = "com.mypikpak.dev";
pub const RELEASE_APP_IDENTIFIER: &str = "com.mypikpak.client.v2";

// DSK-REL-1: dev and release use separate identities so both can run side by
// side, each with its own data directory, database and login.
#[cfg(debug_assertions)]
pub const APP_IDENTIFIER: &str = DEV_APP_IDENTIFIER;
#[cfg(not(debug_assertions))]
pub const APP_IDENTIFIER: &str = RELEASE_APP_IDENTIFIER;
pub const DATABASE_FILE: &str = "mypikpak.sqlite3";
pub(super) const STAGING_DIR: &str = "staging";

pub struct HostServices {
    pub credentials: Arc<dyn CredentialStore>,
    pub clock: Arc<dyn Clock>,
    pub transfer_store: Option<Arc<dyn TransferStore>>,
    pub ledger: Option<Arc<dyn SubmissionLedgerStore>>,
    pub transfer_fs: Arc<dyn TransferFileSystem>,
    pub picker: Arc<dyn DirectoryPicker>,
    pub upload_picker: Option<UploadPicker>,
    pub search_store: Option<Arc<dyn SearchIndexStore>>,
    pub duplicates_store: Option<Arc<dyn mypikpak_core::duplicates::DuplicatesStore>>,
    pub page_snapshots: Option<Arc<dyn mypikpak_core::page_snapshot::PageSnapshotStore>>,
    pub display_store: Option<Arc<dyn mypikpak_core::drive::FolderDisplayStore>>,
    pub pin_store: Option<Arc<dyn mypikpak_core::drive::LocalPinStore>>,
    pub collection_store: Option<Arc<dyn mypikpak_core::collections::CollectionStore>>,
    pub library_store: Option<Arc<dyn mypikpak_core::library::LibraryStore>>,
    pub settings: SettingsAssembly,
    pub wallpaper_store: Option<Arc<WindowsWallpaperStore>>,
    pub subtitle_choice_store: Option<Arc<dyn mypikpak_core::playback::ports::SubtitleChoiceStore>>,
    /// THC-B12 (TL-PR-5): the same `SqliteTransferStore` behind the persisted
    /// thumbnail links; `None` keeps the memory-only link behaviour.
    pub thumbnail_link_store: Option<Arc<dyn mypikpak_core::thumbnails::ThumbnailLinkStore>>,
    pub viewer_windows: Option<Arc<dyn crate::windows::viewer::ViewerWindows>>,
    pub subtitle_picker: Option<Arc<dyn mypikpak_core::playback::SubtitlePicker>>,
    pub data_dir: Option<PathBuf>,
    pub mpv_proxy_option:
        Option<Arc<std::sync::RwLock<crate::platform::mpv::proxy_option::MpvProxyOption>>>,
}

pub(super) type PersistedStores = (
    Arc<dyn TransferStore>,
    Arc<dyn SubmissionLedgerStore>,
    Arc<dyn SearchIndexStore>,
    Arc<dyn PreferenceStore>,
    Arc<dyn mypikpak_core::drive::FolderDisplayStore>,
    Arc<dyn mypikpak_core::drive::LocalPinStore>,
    Arc<dyn mypikpak_core::collections::CollectionStore>,
    Arc<dyn mypikpak_core::page_snapshot::PageSnapshotStore>,
    Arc<dyn mypikpak_core::duplicates::DuplicatesStore>,
    Arc<dyn mypikpak_core::playback::ports::SubtitleChoiceStore>,
    Arc<dyn mypikpak_core::thumbnails::ThumbnailLinkStore>,
    Arc<dyn mypikpak_core::library::LibraryStore>,
);

pub fn data_dir<R: Runtime>(app: &tauri::App<R>) -> tauri::Result<PathBuf> {
    Ok(app.path().data_dir()?.join(APP_IDENTIFIER))
}

/// Resolves the database path before `tauri::Builder` exists using the same
/// `MYPIKPAK_FAKE_DATA_DIR` / `APP_IDENTIFIER` / `DATABASE_FILE` rule as `setup`.
pub fn bootstrap_database_path() -> Option<PathBuf> {
    #[cfg(any(debug_assertions, feature = "dev-fake"))]
    if let Some(dir) = std::env::var_os("MYPIKPAK_FAKE_DATA_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        return Some(dir.join(DATABASE_FILE));
    }

    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty())
            .map(|dir| dir.join(APP_IDENTIFIER).join(DATABASE_FILE))
    }

    #[cfg(not(windows))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })
            .map(|dir| dir.join(APP_IDENTIFIER).join(DATABASE_FILE))
    }
}

pub fn production_host_services<R: Runtime>(
    data_dir: &Path,
    handle: &tauri::AppHandle<R>,
) -> HostServices {
    #[cfg(windows)]
    {
        use crate::platform::{
            pickers::WindowsDirectoryPicker,
            transfer_fs::{ShellRevealer, WindowsTransferFs},
        };
        let credentials = Arc::new(crate::platform::credentials::WindowsCredentialStore::new(
            data_dir.to_path_buf(),
        ));
        let clock: Arc<dyn Clock> = Arc::new(MonotonicClock::new());
        let stored = open_transfer_store(data_dir);
        let wallpaper_store = Arc::new(WindowsWallpaperStore::new(
            data_dir.to_path_buf(),
            make_windows_wallpaper_picker(handle.clone()),
        ));
        let pref_store = stored
            .as_ref()
            .map(|(_, _, _, prefs, _, _, _, _, _, _, _, _)| prefs.clone())
            .unwrap_or_else(|| Arc::new(UnavailablePreferenceStore));
        let subtitle_choice_store = stored
            .as_ref()
            .map(|(_, _, _, _, _, _, _, _, _, store, _, _)| store.clone());
        let thumbnail_link_store = stored
            .as_ref()
            .map(|(_, _, _, _, _, _, _, _, _, _, links, _)| links.clone());
        let display_store = stored
            .as_ref()
            .map(|(_, _, _, _, display, _, _, _, _, _, _, _)| display.clone());
        let pin_store = stored
            .as_ref()
            .map(|(_, _, _, _, _, pins, _, _, _, _, _, _)| pins.clone());
        let collection_store = stored
            .as_ref()
            .map(|(_, _, _, _, _, _, collections, _, _, _, _, _)| collections.clone());
        let library_store = stored.as_ref().map(|stores| stores.11.clone());
        let page_snapshots = stored
            .as_ref()
            .map(|(_, _, _, _, _, _, _, snapshots, _, _, _, _)| snapshots.clone());
        let upload_handle = handle.clone();
        let upload_picker: UploadPicker = Arc::new(move |folder| {
            let handle = upload_handle.clone();
            Box::pin(async move {
                let window = handle
                    .get_webview_window("workspace")
                    .ok_or(mypikpak_domain::error::DomainError::SourceUnreadable)?;
                crate::platform::pickers::pick_upload_paths(&window, folder).await
            })
        });
        let subtitle_picker: Arc<dyn mypikpak_core::playback::SubtitlePicker> =
            Arc::new(crate::platform::subtitle_picker::WindowsSubtitlePicker::new(handle.clone()));
        HostServices {
            credentials,
            clock,
            transfer_store: stored
                .as_ref()
                .map(|(store, _, _, _, _, _, _, _, _, _, _, _)| store.clone()),
            ledger: stored
                .as_ref()
                .map(|(_, ledger, _, _, _, _, _, _, _, _, _, _)| ledger.clone()),
            transfer_fs: Arc::new(WindowsTransferFs::new(
                data_dir.join(STAGING_DIR),
                Arc::new(ShellRevealer),
            )),
            picker: Arc::new(WindowsDirectoryPicker::new(handle.clone())),
            upload_picker: Some(upload_picker),
            search_store: stored
                .as_ref()
                .map(|(_, _, search, _, _, _, _, _, _, _, _, _)| search.clone()),
            duplicates_store: stored
                .as_ref()
                .map(|(_, _, _, _, _, _, _, _, duplicates, _, _, _)| duplicates.clone()),
            page_snapshots,
            display_store,
            pin_store,
            collection_store,
            library_store,
            settings: SettingsAssembly {
                store: pref_store,
                secrets: Some(Arc::new(WindowsSecretStore::new())),
                login_item: Some(Arc::new(WindowsLoginItemPort::new())),
                magnet_protocol: Some(Arc::new(WindowsMagnetProtocolPort::new())),
                notifications: Some(Arc::new(TauriNotificationPort::new(handle.clone()))),
                wallpaper: Some(wallpaper_store.clone()),
                proxy_tester: None,
                proxy_consumer: None,
                update_feed: None,
            },
            wallpaper_store: Some(wallpaper_store),
            subtitle_choice_store,
            thumbnail_link_store,
            viewer_windows: Some(Arc::new(crate::windows::viewer::TauriViewerWindows::new(
                handle.clone(),
            ))),
            subtitle_picker: Some(subtitle_picker),
            data_dir: Some(data_dir.to_path_buf()),
            mpv_proxy_option: None,
        }
    }
    #[cfg(not(windows))]
    {
        use crate::platform::{
            pickers::{FakeDirectoryPicker, FakePick},
            transfer_fs::DisabledFs,
        };
        let subtitle_picker: Arc<dyn mypikpak_core::playback::SubtitlePicker> =
            Arc::new(crate::platform::subtitle_picker::WindowsSubtitlePicker::new(handle.clone()));
        HostServices {
            credentials: Arc::new(crate::platform::credentials::FakeCredentialStore::default()),
            clock: Arc::new(MonotonicClock::new()),
            transfer_store: None,
            ledger: None,
            transfer_fs: Arc::new(DisabledFs),
            picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
            upload_picker: None,
            search_store: None,
            duplicates_store: None,
            page_snapshots: None,
            display_store: None,
            pin_store: None,
            collection_store: None,
            library_store: None,
            settings: SettingsAssembly {
                store: Arc::new(UnavailablePreferenceStore),
                secrets: None,
                login_item: None,
                magnet_protocol: None,
                notifications: Some(Arc::new(TauriNotificationPort::new(handle.clone()))),
                wallpaper: None,
                proxy_tester: None,
                proxy_consumer: None,
                update_feed: None,
            },
            wallpaper_store: None,
            subtitle_choice_store: None,
            thumbnail_link_store: None,
            viewer_windows: Some(Arc::new(crate::windows::viewer::TauriViewerWindows::new(
                handle.clone(),
            ))),
            subtitle_picker: None,
            data_dir: Some(data_dir.to_path_buf()),
            mpv_proxy_option: None,
        }
    }
}

pub fn production_state<R: Runtime>(
    instance: String,
    data_dir: &Path,
    handle: &tauri::AppHandle<R>,
    ports: Option<super::pikpak_real::ReleasePorts>,
) -> Result<AppState, CatalogError> {
    let mut host = production_host_services(data_dir, handle);
    if let Some(release) = ports {
        host.mpv_proxy_option = Some(release.mpv_proxy_option.clone());
        let scrape = super::proxy::scrape_client(&release.rule).map_err(|_| CatalogError)?;
        super::proxy::install(
            &mut host.settings,
            release.planes,
            scrape.clone(),
            release.drive_host,
            release.mpv_proxy_option,
        );
        let mut state = build_pikpak_state(instance, host, release.ports)?;
        super::library::install_production_scrape(&mut state, handle, data_dir, &scrape);
        return Ok(state);
    }
    #[cfg(windows)]
    {
        AppState::with_all_services(
            instance,
            Some(super::identity_source::unavailable_auth()),
            host.credentials,
            false,
            None,
            TransferAssembly {
                remote: None,
                store: host.transfer_store,
                ledger: host.ledger,
                fs: host.transfer_fs,
                clock: host.clock.clone(),
                picker: host.picker,
                default_directory: None,
            },
            super::assembly::ServiceAssemblies {
                adapter_kind: AdapterKind::Fake,
                trash: None,
                token_source: None,
                share: None,
                uploads: None,
                cloud: None,
                archive: None,
                search: SearchAssembly {
                    source: None,
                    store: host.search_store,
                    duplicates_store: host.duplicates_store,
                    remote: None,
                    clock: Arc::new(SearchClockAdapter(host.clock)),
                },
                page_snapshots: host.page_snapshots,
                settings: host.settings,
                wallpaper_store: host.wallpaper_store,
                account_remote: None,
                playback: super::playback::PlaybackAssembly::disabled(host.viewer_windows),
                display_store: host.display_store,
                pin_store: host.pin_store,
                collection_store: host.collection_store,
                library_store: host.library_store,
                thumbnail_remote: None,
                thumbnail_link_store: None,
                thumbnail_data_dir: host.data_dir,
            },
        )
    }
    #[cfg(not(windows))]
    {
        AppState::with_session(instance, None, host.credentials, false)
    }
}

pub fn setup<R: Runtime>(
    app: &mut tauri::App<R>,
    boot_proxy: ProxyConfig,
) -> Result<(), Box<dyn std::error::Error>> {
    super::mark_startup_origin();
    let data_dir = data_dir(app)?;
    #[cfg(any(debug_assertions, feature = "dev-fake"))]
    let data_dir = std::env::var_os("MYPIKPAK_FAKE_DATA_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or(data_dir);
    diag::init_file_logger(&data_dir);
    diag::log_event(
        diag::LogLevel::Info,
        "app",
        &diag::DiagEvent {
            op: "app.startup",
            code: "ok",
            elapsed_ms: None,
            fields: &[
                ("version", env!("CARGO_PKG_VERSION")),
                ("identifier", APP_IDENTIFIER),
                (
                    "debug_logging",
                    if diag::is_debug_enabled() {
                        "true"
                    } else {
                        "false"
                    },
                ),
            ],
        },
    );
    let timestamp = MonotonicClock::new().unix_ms();
    let instance = format!("{:x}-{timestamp:x}", std::process::id());
    // Tauri invokes setup on the Windows UI thread. The core transfer actors
    // must be spawned on Tauri's Tokio runtime from that synchronous entry.
    let runtime = tauri::async_runtime::handle();
    let _runtime = runtime.inner().enter();
    // DESIGN-PREF-29: the fake assembly compiles only in debug (or when the
    // dev-fake feature forces it); release binaries take the production path.
    // The real-PikPak debug assembly (MYPIKPAK_REAL_PORTS=1) is dispatched
    // inside development_state, so this stays a pure compile-time gate.
    #[cfg(any(debug_assertions, feature = "dev-fake"))]
    let state = development_state(
        instance,
        &data_dir,
        &app.handle().clone(),
        boot_proxy.clone(),
    )?;
    #[cfg(not(any(debug_assertions, feature = "dev-fake")))]
    let ports = super::pikpak_real::release_ports(app.handle(), &data_dir, boot_proxy.clone());
    #[cfg(not(any(debug_assertions, feature = "dev-fake")))]
    let state = production_state(instance, &data_dir, app.handle(), ports)?;
    super::log_startup_stage("state_assembled");
    state
        .session
        .set_startup_stage_sink(Arc::new(super::log_startup_stage));
    let mut commits = state.session.observe_commits();
    let power_port = Arc::new(crate::platform::power::WindowsPowerPort::new());
    wire_power(state.transfer.observe_power(), move |active| {
        use crate::platform::power::PowerPort;
        power_port.set_active(active);
    });
    state.notifications.start_observers(
        &state.tasks,
        state.transfer.clone(),
        state.cloud.clone(),
        state.library.clone(),
    );
    let settings_service = state.settings.clone();
    let wallpaper_prune = state.wallpaper_store.clone();
    state.tasks.spawn(
        "setup.settings_apply",
        mypikpak_core::tasks::TaskScope::Global,
        async move {
            let _ = settings_service.apply_persisted().await;
            if let Some(wallpaper) = wallpaper_prune {
                prune_wallpapers(&settings_service, &wallpaper).await;
            }
        },
    );
    let session_init = state.session.clone();
    state.tasks.spawn(
        "setup.session_restore",
        mypikpak_core::tasks::TaskScope::Global,
        async move {
            let _ = session_init.restore_or_get_session().await;
        },
    );
    let mut drive_changes = state.search.subscribe_drive_changes();
    let playback = state.playback.clone();
    state.tasks.spawn(
        "playback.drive_changes",
        mypikpak_core::tasks::TaskScope::Global,
        async move {
            while let Some(change) = drive_changes.recv().await {
                playback.folder_changed(&change.account_scope, &change.parents);
            }
        },
    );
    let share = state.share.clone();
    let upload_sources = state.upload_sources.clone();
    // MAG-1b: a cold start through the `magnet:` protocol handler carries the
    // link in argv; the workspace picks it up once the session is ready.
    state.queue_external_magnets(std::env::args().skip(1));
    let handle = app.handle().clone();
    state
        .library_sync_notifier
        .bind(move |finished, requested| {
            let (outcome, discovered, added, rows_written) = match finished.outcome {
                Ok(stats) => ("ok", stats.discovered, stats.added, stats.rows_written),
                Err(()) => ("failed", 0, 0, 0),
            };
            if requested.is_empty() {
                if rows_written > 0 {
                    let _ = handle.emit_to(
                        "workspace",
                        "library://changed",
                        crate::ipc::dto::library::LibraryChangedDto {
                            session_id: None,
                            outcome: outcome.into(),
                            discovered,
                            added,
                            rows_written,
                        },
                    );
                }
            } else {
                for session_id in requested {
                    let _ = handle.emit_to(
                        "workspace",
                        "library://changed",
                        crate::ipc::dto::library::LibraryChangedDto {
                            session_id: Some(session_id.clone()),
                            outcome: outcome.into(),
                            discovered,
                            added,
                            rows_written,
                        },
                    );
                    if outcome == "ok" && discovered > 0 {
                        handle.state::<AppState>().import_nfos(session_id);
                    }
                }
            }
        });
    let watcher_tasks = state.tasks.clone();
    app.manage(state);
    // Config windows are `create: false`: build them once AppState is managed
    // (no command races setup) and before the commit listener below runs, so a
    // fast session restore can still switch login -> workspace.
    for config in app.config().app.windows.clone() {
        tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?.build()?;
    }
    // CLD-POP-1 (R-CLD1b): register the native clipboard listener once; it
    // reads nothing until the switch is on and a session is committed.
    super::clip_popup::install(app.handle());
    #[cfg(debug_assertions)]
    diag::playback_timeline_attach(app.handle());
    // DIAG-2: pump the provider's redacted API/thumb timing rings into the log
    // while debug logging is on; nothing is written otherwise.
    super::start_diag_pump();
    super::control::start(app.handle());
    let handle = app.handle().clone();
    let commit_loop_tasks = watcher_tasks.clone();
    watcher_tasks.spawn(
        "setup.commit_watcher",
        mypikpak_core::tasks::TaskScope::Global,
        async move {
            let watcher_tasks = commit_loop_tasks;
            let mut prewarm_scheduled = false;
            let mut active_session: Option<String> = None;
            let mut active_account: Option<String> = None;
            let mut search_signed_in: Option<String> = None;
            while let Some(event) = commits.recv().await {
                share.clear_ended_session();
                let session = event.projection.session.as_ref();
                let active = session.map(|session| session.session_id.as_str());
                let account = session.map(|session| session.account_scope.as_str());
                // THC-B11: thumbnail handles are scoped to one session/account; a
                // switch must drop them so a stale URL can never answer a lookup
                // for the next account.
                if active != active_session.as_deref() || account != active_account.as_deref() {
                    let phase = format!("{:?}", event.projection.phase);
                    let has_session = if active.is_some() { "true" } else { "false" };
                    diag::log_event(
                        diag::LogLevel::Info,
                        "session",
                        &diag::DiagEvent {
                            op: "session.transition",
                            code: "ok",
                            elapsed_ms: None,
                            fields: &[("phase", &phase), ("has_session", has_session)],
                        },
                    );
                    let previous_account = active_account.clone();
                    let app_state = handle.state::<AppState>();
                    // Account switch fence: mark the old account closed, open
                    // the new one and publish the active scope atomically under
                    // one lock, then await the old scope's cancellation.
                    let transition = app_state
                        .tasks
                        .transition_account(previous_account.as_deref(), account);
                    active_session = active.map(str::to_owned);
                    active_account = account.map(str::to_owned);
                    search_signed_in = None;
                    app_state.cancel_stale_preview(active);
                    app_state.thumbnail_handles.clear_all();
                    app_state.clear_link_preview_cache();
                    transition.cancel_previous().await;
                    if let (Some(account), Some(clear)) = (
                        previous_account.as_deref(),
                        app_state.clear_upload_folder_account.as_ref(),
                    ) {
                        clear(account);
                    }
                    app_state.sync_playback_login_session(active).await;
                }
                if event.projection.phase == mypikpak_domain::session::SessionPhase::Authenticated {
                    super::control::record_captcha_required(false);
                }
                if event.projection.phase == mypikpak_domain::session::SessionPhase::Authenticated
                    && let Some(session_id) = active
                    && search_signed_in.as_deref() != Some(session_id)
                {
                    search_signed_in = Some(session_id.to_owned());
                    let search = Arc::clone(&handle.state::<AppState>().search);
                    let session_id = session_id.to_owned();
                    let _ = crate::ipc::command::run_blocking(move || {
                        search.on_sign_in(&session_id);
                        Ok(())
                    })
                    .await;
                }
                upload_sources.select_session(active);
                // SCRX R2: one subtitle worker per account; a session change stops
                // the old one and starts a fresh one.
                handle
                    .state::<AppState>()
                    .reconcile_subtitle_worker(&handle, active, account);
                // TRF-U06 (UPL-PR-2): the upload completion slot follows the
                // session selection; a cleared session empties it.
                handle
                    .state::<AppState>()
                    .select_upload_observer(active.is_some());
                // DSK-START-01 (PV2-P04): the commit loop records the latest
                // selected main label and never awaits paint. The window shows
                // when its page reports first paint (`window_main_ready`) or when
                // the fallback for exactly this selection fires; a newer
                // selection supersedes the older timer.
                let label = if event.projection.session.is_some() {
                    "workspace"
                } else {
                    "login"
                };
                // M8-R98b-3: once, about 3 s after the workspace was selected,
                // at idle, silently pre-warm the player (no visible window).
                if label == "workspace" && !prewarm_scheduled {
                    prewarm_scheduled = true;
                    if let Some(mpv) = handle
                        .try_state::<AppState>()
                        .and_then(|state| state.mpv_controller.clone())
                    {
                        watcher_tasks.spawn(
                            "setup.prewarm_timer",
                            mypikpak_core::tasks::TaskScope::Global,
                            async move {
                                mypikpak_core::retry::sleep_for(
                                    crate::limits::STARTUP_PREWARM_DELAY,
                                )
                                .await;
                                mpv.prewarm();
                            },
                        );
                    }
                }
                match handle.state::<AppState>().startup_select(label) {
                    super::startup::SelectOutcome::Unchanged => {}
                    super::startup::SelectOutcome::ShowNow => {
                        super::startup::present_main_window(&handle, label);
                    }
                    super::startup::SelectOutcome::Wait { selection } => {
                        let timer_handle = handle.clone();
                        watcher_tasks.spawn(
                            "setup.present_fallback",
                            mypikpak_core::tasks::TaskScope::Global,
                            async move {
                                mypikpak_core::retry::sleep_for(
                                    super::startup::MAIN_PRESENT_FALLBACK,
                                )
                                .await;
                                if let Some(label) = timer_handle
                                    .state::<AppState>()
                                    .startup_fallback_due(selection)
                                {
                                    super::startup::present_main_window(&timer_handle, label);
                                }
                            },
                        );
                    }
                }
            }
        },
    );
    Ok(())
}

/// Shuts down every task registered on the shared host registry (desktop and
/// core services) before the app state and its SQLite store are dropped, then
/// flushes the final upload diagnostic window (`code=final`).
pub(crate) async fn shutdown_state(state: &AppState) {
    state.tasks.shutdown().await;
    super::flush_upload_diag_on_exit();
}

/// Ordered teardown for Tauri's `RunEvent::Exit`: cancels and awaits every
/// desktop and core task before the app (and its SQLite store) is dropped.
pub(crate) fn shutdown_on_exit<R: Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(state) = app.try_state::<AppState>() {
        tauri::async_runtime::block_on(shutdown_state(&state));
    } else {
        super::flush_upload_diag_on_exit();
    }
}

pub async fn prune_wallpapers(
    settings: &mypikpak_core::settings::SettingsService,
    wallpaper: &Arc<crate::platform::wallpaper::WindowsWallpaperStore>,
) {
    if let Ok(keep) = settings.collect_referenced_wallpaper_tokens() {
        let wallpaper = wallpaper.clone();
        let _ =
            mypikpak_core::tasks::spawn_blocking(move || wallpaper.prune_unreferenced(&keep)).await;
    }
}

pub(super) fn open_transfer_store(data_dir: &Path) -> Option<PersistedStores> {
    if std::fs::create_dir_all(data_dir).is_err() {
        diag::record("transfer.storage_open", "storage_failed", 0);
        return None;
    }
    match SqliteTransferStore::open(&data_dir.join(DATABASE_FILE)) {
        Ok(store) => {
            let staging = data_dir.join(STAGING_DIR).join("library");
            let store = Arc::new(store);
            super::log_startup_stage("database_opened");
            if staging.exists()
                && let Ok(guard) = crate::platform::scrape_staging::CLEANUP_GATE.try_lock()
            {
                let database = store.clone();
                super::registry().spawn(
                    "setup.library_staging_cleanup",
                    mypikpak_core::tasks::TaskScope::Global,
                    async move {
                        let _ = mypikpak_core::tasks::spawn_blocking(move || {
                            let _guard = guard;
                            if let Ok(keep) = database.library_staging_hashes() {
                                crate::platform::scrape_staging::cleanup(&staging, &keep);
                            }
                        })
                        .await;
                    },
                );
            }
            Some((
                store.clone() as Arc<dyn TransferStore>,
                store.clone() as Arc<dyn SubmissionLedgerStore>,
                store.clone() as Arc<dyn SearchIndexStore>,
                store.clone() as Arc<dyn PreferenceStore>,
                store.clone() as Arc<dyn mypikpak_core::drive::FolderDisplayStore>,
                store.clone() as Arc<dyn mypikpak_core::drive::LocalPinStore>,
                store.clone() as Arc<dyn mypikpak_core::collections::CollectionStore>,
                store.clone() as Arc<dyn mypikpak_core::page_snapshot::PageSnapshotStore>,
                store.clone() as Arc<dyn mypikpak_core::duplicates::DuplicatesStore>,
                store.clone() as Arc<dyn mypikpak_core::playback::ports::SubtitleChoiceStore>,
                store.clone() as Arc<dyn mypikpak_core::thumbnails::ThumbnailLinkStore>,
                store as Arc<dyn mypikpak_core::library::LibraryStore>,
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

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use mypikpak_core::{
        session::{CredentialStore, test_support::StubCredentialStore},
        tasks::TaskScope,
    };

    use super::super::state::AppState;
    use super::shutdown_state;

    struct Marker {
        name: &'static str,
        order: Arc<Mutex<Vec<&'static str>>>,
    }

    impl Drop for Marker {
        fn drop(&mut self) {
            self.order.lock().unwrap().push(self.name);
        }
    }

    /// `shutdown_state` also ends the upload log of the process, so tests that call it take turns.
    static SHUTDOWN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    async fn shutdown_order_before_store_close() {
        let _turn = SHUTDOWN.lock().await;
        super::super::use_own_registry_for_test();
        let order = Arc::new(Mutex::new(Vec::new()));
        let store: Arc<dyn CredentialStore> =
            Arc::new(StubCredentialStore::default().with_on_drop({
                let order = Arc::clone(&order);
                move || order.lock().unwrap().push("store-closed")
            }));
        let state = AppState::with_session("exit-order-test".into(), None, store.clone(), false)
            .expect("app state");
        // Core service registries share the desktop registry: the transfer
        // engine and observer spawned by core are registered here.
        let names = state.tasks.active_names();
        assert!(
            names.iter().any(|name| name == "transfer.engine"),
            "core transfer engine shares the desktop registry: {names:?}"
        );
        assert!(
            names.iter().any(|name| name == "transfer.observer"),
            "core transfer observer shares the desktop registry: {names:?}"
        );
        for label in ["task-1-stopped", "task-2-stopped"] {
            let store_handle = Arc::clone(&store);
            let task_marker = Marker {
                name: label,
                order: Arc::clone(&order),
            };
            state
                .tasks
                .spawn("exit-task", TaskScope::Global, async move {
                    let _store_handle = store_handle;
                    let _task_marker = task_marker;
                    std::future::pending::<()>().await;
                });
        }
        tokio::task::yield_now().await;
        shutdown_state(&state).await;
        let recorded = order.lock().unwrap().clone();
        assert!(
            recorded.contains(&"task-1-stopped") && recorded.contains(&"task-2-stopped"),
            "desktop tasks stopped during shutdown: {recorded:?}"
        );
        assert!(
            !recorded.contains(&"store-closed"),
            "the store stays open until AppState drops: {recorded:?}"
        );
        let remaining = state.tasks.active_names();
        for stopped in ["transfer.engine", "transfer.observer", "exit-task"] {
            assert!(
                !remaining.iter().any(|name| name == stopped),
                "core/desktop task {stopped} stopped by shutdown: {remaining:?}"
            );
        }
        drop(state);
        drop(store);
        let recorded = order.lock().unwrap().clone();
        assert_eq!(
            recorded.last().copied(),
            Some("store-closed"),
            "the store closes only after every registered task has stopped: {recorded:?}"
        );
    }

    #[test]
    fn lup_b01_shutdown_state_pumps_final_upload_summary() {
        let _turn = SHUTDOWN.blocking_lock();
        super::super::use_own_registry_for_test();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let store: Arc<dyn CredentialStore> = Arc::new(StubCredentialStore::default());
        let state = runtime.block_on(async {
            AppState::with_session("exit-upload-log-test".into(), None, store, false)
                .expect("app state")
        });
        mypikpak_core::transfers::set_upload_open_counts_for_test(2, 1);
        super::super::pump_upload_diag();

        let ((), captured) = crate::platform::diag::capture_events(|| {
            runtime.block_on(shutdown_state(&state));
        });
        mypikpak_core::transfers::set_upload_open_counts_for_test(0, 0);

        assert!(
            captured.iter().any(|(level, target, line)| {
                *level == crate::platform::diag::LogLevel::Info
                    && target == "upload"
                    && line.starts_with("op=upload.summary code=final ")
            }),
            "shutdown_state must flush upload summary with code=final: {captured:?}"
        );
    }
}
