use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use mypikpak_core::{
    playback::{MediaContent, PlaybackRemote},
    transfers::ports::Clock,
};
use mypikpak_desktop::{
    ipc::error::IpcError,
    platform::{clock::MonotonicClock, credentials::FakeCredentialStore},
    windows::viewer::{ViewerKind, ViewerWindows, WindowFitInput, compute_fit_logical_size},
    wiring::{AppState, PlaybackAssembly, SearchAssembly, SettingsAssembly},
};
use mypikpak_provider_fake::{
    auth::{Account, FakeAuth},
    drive::FakeDrive,
    playback::{FakePlayback, PlaybackScenario},
};
use mypikpak_storage_sqlite::SqliteTransferStore;

pub use crate::ipc_common::*;

#[derive(Default)]
pub struct RecordingViewerWindows {
    pub created: Mutex<HashMap<String, String>>,
    pub created_transparent: Mutex<HashMap<String, bool>>,
    pub created_poster: Mutex<HashMap<String, Option<String>>>,
    pub revealed_on_error: Mutex<Vec<String>>,
    pub closed: Mutex<Vec<String>>,
    pub hidden: Mutex<Vec<String>>,
    pub warm_media: Mutex<Option<String>>,
    pub warm_player: Mutex<Option<String>>,
    pub new_window_count: AtomicUsize,
    pub destroyed_all: AtomicUsize,
    pub resizes: Mutex<Vec<(String, (f64, f64))>>,
    pub fullscreen_calls: Mutex<Vec<(String, bool)>>,
    pub refuse_fullscreen: AtomicBool,
    pub workspace_focuses: AtomicUsize,
    pub fail_next: AtomicBool,
}

impl RecordingViewerWindows {
    pub fn fail_next(&self) {
        self.fail_next.store(true, Ordering::Release);
    }

    pub fn last_resize(&self) -> Option<(String, (f64, f64))> {
        self.resizes.lock().unwrap().last().cloned()
    }
}

impl ViewerWindows for RecordingViewerWindows {
    fn create(
        &self,
        label: &str,
        title: &str,
        transparent: bool,
        _attempt: u64,
        poster_handle: Option<&str>,
    ) -> Result<(), IpcError> {
        if self.fail_next.swap(false, Ordering::AcqRel) {
            return Err(IpcError::window_failed());
        }
        let is_new = !self.created.lock().unwrap().contains_key(label);
        if is_new {
            self.new_window_count.fetch_add(1, Ordering::AcqRel);
        }
        if self.warm_media.lock().unwrap().as_deref() == Some(label) {
            *self.warm_media.lock().unwrap() = None;
        }
        if self.warm_player.lock().unwrap().as_deref() == Some(label) {
            *self.warm_player.lock().unwrap() = None;
        }
        self.created
            .lock()
            .unwrap()
            .insert(label.to_owned(), title.to_owned());
        self.created_transparent
            .lock()
            .unwrap()
            .insert(label.to_owned(), transparent);
        self.created_poster
            .lock()
            .unwrap()
            .insert(label.to_owned(), poster_handle.map(str::to_owned));
        Ok(())
    }

    fn reveal_on_open_error(&self, label: &str) {
        self.revealed_on_error
            .lock()
            .unwrap()
            .push(label.to_owned());
    }

    fn exists(&self, label: &str) -> bool {
        self.created.lock().unwrap().contains_key(label)
    }

    fn take_warm(&self, kind: ViewerKind) -> Option<String> {
        let mut slot = match kind {
            ViewerKind::Media => self.warm_media.lock().unwrap(),
            ViewerKind::Player => self.warm_player.lock().unwrap(),
        };
        let label = slot.take()?;
        drop(slot);
        self.exists(&label).then_some(label)
    }

    fn hide_or_close(&self, label: &str) {
        let transparent = self
            .created_transparent
            .lock()
            .unwrap()
            .get(label)
            .copied()
            .unwrap_or(false);
        let mut slot = if transparent {
            self.warm_player.lock().unwrap()
        } else {
            self.warm_media.lock().unwrap()
        };
        if slot.is_none() || slot.as_deref() == Some(label) {
            *slot = Some(label.to_owned());
            self.hidden.lock().unwrap().push(label.to_owned());
        } else {
            drop(slot);
            self.close(label);
        }
    }

    fn close(&self, label: &str) {
        if self.warm_media.lock().unwrap().as_deref() == Some(label) {
            *self.warm_media.lock().unwrap() = None;
        }
        if self.warm_player.lock().unwrap().as_deref() == Some(label) {
            *self.warm_player.lock().unwrap() = None;
        }
        self.created.lock().unwrap().remove(label);
        self.closed.lock().unwrap().push(label.to_owned());
    }

    fn destroy_all(&self) {
        self.destroyed_all.fetch_add(1, Ordering::AcqRel);
        *self.warm_media.lock().unwrap() = None;
        *self.warm_player.lock().unwrap() = None;
        self.created.lock().unwrap().clear();
    }

    fn resize(&self, label: &str, media_width: u32, media_height: u32) -> Option<(f64, f64)> {
        if !self.exists(label) {
            return None;
        }
        let size = compute_fit_logical_size(WindowFitInput {
            current_physical_width: 1320,
            current_physical_height: 860,
            scale_factor: 1.0,
            work_area_physical_width: 1920,
            work_area_physical_height: 1080,
            media_width,
            media_height,
        })?;
        self.resizes.lock().unwrap().push((label.to_owned(), size));
        Some(size)
    }

    fn set_fullscreen(&self, label: &str, fullscreen: bool) -> Result<bool, IpcError> {
        self.fullscreen_calls
            .lock()
            .unwrap()
            .push((label.to_owned(), fullscreen));
        if self.refuse_fullscreen.load(Ordering::Relaxed) {
            return Ok(false);
        }
        Ok(fullscreen)
    }

    fn focus_workspace(&self) {
        self.workspace_focuses.fetch_add(1, Ordering::Relaxed);
    }
}

pub async fn build_playback_app(
    scenario: PlaybackScenario,
) -> (
    tauri::App<MockRuntime>,
    Frames,
    String,
    Arc<FakePlayback>,
    Arc<RecordingViewerWindows>,
    tempfile::TempDir,
) {
    build_playback_app_with_media(scenario, None).await
}

pub async fn build_playback_app_with_media(
    scenario: PlaybackScenario,
    media_override: Option<Arc<dyn MediaContent>>,
) -> (
    tauri::App<MockRuntime>,
    Frames,
    String,
    Arc<FakePlayback>,
    Arc<RecordingViewerWindows>,
    tempfile::TempDir,
) {
    build_playback_app_with_remote_on(
        media_override,
        None,
        Arc::new(FakePlayback::new(scenario)),
        None,
    )
    .await
}

/// Same assembly, with the playback remote port replaced. `remote_for` receives
/// the very `FakePlayback` the other ports use, so one `counts()` snapshot still
/// covers the whole open (a gated remote parks one open while another lands).
pub async fn build_playback_app_with_remote(
    scenario: PlaybackScenario,
    remote_for: impl FnOnce(Arc<FakePlayback>) -> Arc<dyn PlaybackRemote>,
) -> (
    tauri::App<MockRuntime>,
    Frames,
    String,
    Arc<FakePlayback>,
    Arc<RecordingViewerWindows>,
    tempfile::TempDir,
) {
    let fake = Arc::new(FakePlayback::new(scenario));
    let remote = remote_for(fake.clone());
    build_playback_app_with_remote_on(None, Some(remote), fake, None).await
}

/// Same assembly with the history remote replaced (TOP-1: the delete tests count
/// the scan / batch / refresh traffic of `play_history_delete`).
pub async fn build_playback_app_with_history_remote(
    scenario: PlaybackScenario,
    history_override: Option<Arc<dyn mypikpak_core::playback::PlayHistoryRemote>>,
) -> (
    tauri::App<MockRuntime>,
    Frames,
    String,
    Arc<FakePlayback>,
    Arc<RecordingViewerWindows>,
    tempfile::TempDir,
) {
    let fake = Arc::new(FakePlayback::new(scenario));
    build_playback_app_with_remote_on(None, None, fake, history_override).await
}

#[allow(clippy::type_complexity)]
async fn build_playback_app_with_remote_on(
    media_override: Option<Arc<dyn MediaContent>>,
    remote_override: Option<Arc<dyn PlaybackRemote>>,
    fake_pb: Arc<FakePlayback>,
    history_override: Option<Arc<dyn mypikpak_core::playback::PlayHistoryRemote>>,
) -> (
    tauri::App<MockRuntime>,
    Frames,
    String,
    Arc<FakePlayback>,
    Arc<RecordingViewerWindows>,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().unwrap();
    let viewer_windows = Arc::new(RecordingViewerWindows::default());
    // M8-R98b F2: the fake's first-restart events flow through the real
    // pump, exactly like the mpv controller's stream.
    let (restart_tx, restart_rx) = mpsc::unbounded_channel();
    fake_pb.set_event_sink(restart_tx);
    let state = AppState::with_playback_services(
        "playback-test".into(),
        Some(Arc::new(FakeAuth::default())),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        Some(Arc::new(FakeDrive::default())),
        PlaybackAssembly {
            remote: Some(remote_override.unwrap_or_else(|| fake_pb.clone())),
            history_remote: Some(history_override.unwrap_or_else(|| fake_pb.clone())), // HIST-SYNC: same as development/pikpak wiring
            film_source: Some(fake_pb.clone()),
            controller: Some(fake_pb.clone()),
            controller_events: Some(restart_rx),
            proxy_option: None,
            media_content: Some(media_override.unwrap_or_else(|| fake_pb.clone())),
            subtitle_choice_store: None,
            opener: Some(fake_pb.clone()),
            host_sink: None,
            viewer_windows: Some(viewer_windows.clone()),
            subtitle_picker: Some(fake_pb.clone()),
            subtitle_fetcher: Some(fake_pb.clone()),
            external_launcher: Some(fake_pb.clone()),
            grant_resolver: None,
            allow_file_in_debug: false,
        },
    )
    .unwrap();

    let (send, frames) = mpsc::unbounded_channel();
    let app = mock_builder()
        .manage(state)
        .invoke_handler(export::builder().invoke_handler())
        .channel_interceptor(move |window, callback, index, body| {
            let body = body.clone().deserialize().unwrap();
            let _ = send.send((window.label().into(), callback.0, index, body));
            true
        })
        .build(tauri::generate_context!())
        .unwrap();

    let frame_reader = Frames {
        receiver: frames,
        buffered: VecDeque::new(),
    };
    let workspace = window(&app, "workspace");
    let session = invoke(&workspace, "session_get", json!({})).await.unwrap();
    let session_id = session["session"]["sessionId"].as_str().unwrap().to_owned();
    (app, frame_reader, session_id, fake_pb, viewer_windows, dir)
}

pub async fn build_settings_app_with_sqlite() -> (
    tauri::App<MockRuntime>,
    Frames,
    String,
    Arc<SqliteTransferStore>,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().unwrap();
    let sqlite = Arc::new(SqliteTransferStore::open(&dir.path().join("prefs.sqlite3")).unwrap());
    let _clock: Arc<dyn Clock> = Arc::new(MonotonicClock::new());
    let state = AppState::with_settings_services(
        "settings-history-test".into(),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        SearchAssembly::new(None, None, None),
        SettingsAssembly {
            store: sqlite.clone(),
            secrets: None,
            login_item: None,
            magnet_protocol: None,
            cli_switch: None,
            notifications: None,
            wallpaper: None,
            proxy_tester: None,
            proxy_consumer: None,
            update_feed: None,
        },
        None,
        None,
    )
    .unwrap();
    let (send, frames) = mpsc::unbounded_channel();
    let app = mock_builder()
        .manage(state)
        .invoke_handler(export::builder().invoke_handler())
        .channel_interceptor(move |window, callback, index, body| {
            let body = body.clone().deserialize().unwrap();
            let _ = send.send((window.label().into(), callback.0, index, body));
            true
        })
        .build(tauri::generate_context!())
        .unwrap();
    let frame_reader = Frames {
        receiver: frames,
        buffered: VecDeque::new(),
    };
    let workspace = window(&app, "workspace");
    let session = invoke(&workspace, "session_get", json!({})).await.unwrap();
    let session_id = session["session"]["sessionId"].as_str().unwrap().to_owned();
    (app, frame_reader, session_id, sqlite, dir)
}

pub async fn open_viewer(workspace: &Window, session_id: &str, entry_id: &str) -> Value {
    let opened = invoke(
        workspace,
        "playback_open",
        json!({ "input": { "entryId": entry_id, "expectedSessionId": session_id } }),
    )
    .await
    .unwrap();
    // M8-R98b F2: FakePlayback behaves like mpv — the first-restart
    // `StateChanged` travels the controller channel and the event pump.
    // Let it land so a following command sees the started phase, exactly as
    // a real player would. (Sessions that never report Loading skip ahead.)
    if let Some(label) = opened["windowId"].as_str() {
        let app = workspace.app_handle().clone();
        for _ in 0..256 {
            let started = {
                let state = app.state::<AppState>();
                match state.playback.bootstrap(label) {
                    Ok(boot) => {
                        boot.opened.state.phase != mypikpak_domain::playback::PlaybackPhase::Loading
                    }
                    Err(_) => true,
                }
            };
            if started {
                break;
            }
            tokio::task::yield_now().await;
        }
    }
    opened
}
