//! VWR-B17a: the player window opens before the network stream resolve, the
//! page's bootstrap waits on a per-window barrier, and a failed/superseded
//! early open releases its window, media and thumbnail state.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use mypikpak_core::{
    playback::{MediaDescriptor, MediaSessionController, PinFuture, PlaybackRemote, ResolvedOpen},
    search::{IndexedEntry, SearchIndexStore},
};
use mypikpak_desktop::{
    platform::credentials::FakeCredentialStore,
    windows::viewer::ViewerWindows,
    wiring::{AppState, PlaybackAssembly, SearchAssembly},
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryId, EntryKind},
    error::DomainError,
    playback::{EntryId as PlaybackEntryId, StreamGrant},
    search::SearchCoverage,
};
use mypikpak_provider_fake::{
    auth::{Account, FakeAuth},
    drive::FakeDrive,
    playback::{FakePlayback, PlaybackScenario},
};
use mypikpak_storage_sqlite::SqliteTransferStore;
use tokio::sync::{Mutex as AsyncMutex, oneshot};

use super::kit::*;

const ACCOUNT: &str = "synthetic-a";

fn seed_videos(store: &Arc<SqliteTransferStore>, entries: &[(&str, &str)]) {
    let generation = store.begin_generation(ACCOUNT, 1).unwrap();
    let rows: Vec<IndexedEntry> = entries
        .iter()
        .map(|(entry_id, name)| IndexedEntry {
            width: None,
            height: None,
            entry_id: (*entry_id).to_owned(),
            parent_id: None,
            display_name: (*name).to_owned(),
            folded_name: name.to_lowercase(),
            entry_kind: EntryKind::File,
            category: EntryCategory::Video,
            size_bytes: Some(1),
            content_hash: Some(format!("hash-{entry_id}")),
            modified_at_ms: Some(1_700_000_000_000),
            created_at_ms: Some(1_700_000_000_000),
            starred: false,
            shared: None,
            uploaded: None,
        })
        .collect();
    store.insert_batch(ACCOUNT, generation, &rows).unwrap();
    store
        .activate_generation(
            ACCOUNT,
            generation,
            SearchCoverage::NOT_BUILT,
            0,
            rows.len() as u64,
            2,
        )
        .unwrap();
}

struct PlaybackTestApp {
    app: tauri::App<MockRuntime>,
    _frames: Frames,
    session_id: String,
    viewer_windows: Arc<RecordingViewerWindows>,
    _dir: tempfile::TempDir,
}

impl PlaybackTestApp {
    fn state(&self) -> tauri::State<'_, AppState> {
        self.app.state::<AppState>()
    }
}

async fn build_app(
    fake: Arc<FakePlayback>,
    remote: Option<Arc<dyn PlaybackRemote>>,
    seeded: &[(&str, &str)],
) -> PlaybackTestApp {
    let controller = fake.clone();
    build_app_with_controller(fake, remote, Some(controller), seeded).await
}

/// `controller: None` is the assembly of an app without its player library.
async fn build_app_with_controller(
    fake: Arc<FakePlayback>,
    remote: Option<Arc<dyn PlaybackRemote>>,
    controller: Option<Arc<dyn MediaSessionController>>,
    seeded: &[(&str, &str)],
) -> PlaybackTestApp {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteTransferStore::open(&dir.path().join("vwr-b17a.sqlite")).unwrap());
    seed_videos(&store, seeded);
    let viewer_windows = Arc::new(RecordingViewerWindows::default());
    let (restart_tx, restart_rx) = mpsc::unbounded_channel();
    fake.set_event_sink(restart_tx);
    let state = AppState::with_playback_and_search_services(
        "vwr-b17a-test".into(),
        Some(Arc::new(FakeAuth::default())),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        Some(Arc::new(FakeDrive::default())),
        SearchAssembly::new(None, Some(store as Arc<dyn SearchIndexStore>), None),
        PlaybackAssembly {
            remote: Some(remote.unwrap_or_else(|| fake.clone())),
            history_remote: Some(fake.clone()),
            film_source: Some(fake.clone()),
            controller,
            controller_events: Some(restart_rx),
            proxy_option: None,
            media_content: Some(fake.clone()),
            subtitle_choice_store: None,
            opener: Some(fake.clone()),
            host_sink: None,
            viewer_windows: Some(viewer_windows.clone()),
            subtitle_picker: Some(fake.clone()),
            subtitle_fetcher: Some(fake.clone()),
            external_launcher: Some(fake.clone()),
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
    PlaybackTestApp {
        app,
        _frames: frame_reader,
        session_id,
        viewer_windows,
        _dir: dir,
    }
}

/// Forwards to the fake, parking the target entry's `resolve` until released.
struct GatedRemote {
    inner: Arc<FakePlayback>,
    target: PlaybackEntryId,
    entered: Arc<AtomicBool>,
    release: AsyncMutex<Option<oneshot::Receiver<()>>>,
    fail: bool,
}

impl PlaybackRemote for GatedRemote {
    fn sound_link<'a>(
        &'a self,
        _account: &'a str,
        _entry: &'a mypikpak_domain::playback::EntryId,
    ) -> mypikpak_core::playback::PinFuture<
        'a,
        Result<mypikpak_core::playback::SoundLink, mypikpak_domain::error::DomainError>,
    > {
        Box::pin(async { Err(mypikpak_domain::error::DomainError::UnsupportedCapability) })
    }

    fn resolve<'a>(
        &'a self,
        account: &'a str,
        entry: &'a PlaybackEntryId,
    ) -> PinFuture<'a, Result<MediaDescriptor, DomainError>> {
        let inner = self.inner.clone();
        let target = entry == &self.target;
        let entered = self.entered.clone();
        let release = &self.release;
        let fail = self.fail;
        Box::pin(async move {
            let resolved = inner.resolve(account, entry).await;
            if target {
                entered.store(true, Ordering::Release);
                let waiter = release.lock().await.take();
                if let Some(waiter) = waiter {
                    let _ = waiter.await;
                }
                if fail {
                    return Err(DomainError::NetworkFailed);
                }
            }
            resolved
        })
    }

    fn refresh<'a>(
        &'a self,
        account: &'a str,
        entry: &'a PlaybackEntryId,
        variant_id: &'a str,
    ) -> PinFuture<'a, Result<StreamGrant, DomainError>> {
        self.inner.refresh(account, entry, variant_id)
    }

    fn resolve_open<'a>(
        &'a self,
        account: &'a str,
        entry: &'a PlaybackEntryId,
    ) -> PinFuture<'a, Result<Option<ResolvedOpen>, DomainError>> {
        self.inner.resolve_open(account, entry)
    }

    fn content_id<'a>(
        &'a self,
        account: &'a str,
        entry: &'a PlaybackEntryId,
    ) -> PinFuture<'a, Result<String, DomainError>> {
        self.inner.content_id(account, entry)
    }

    fn server_subtitles<'a>(
        &'a self,
        account: &'a str,
        gcid: &'a str,
        name: &'a str,
        duration_ms: u64,
    ) -> PinFuture<'a, Result<Vec<mypikpak_domain::playback::ServerSubtitleMatch>, DomainError>>
    {
        self.inner
            .server_subtitles(account, gcid, name, duration_ms)
    }
}

struct Gated {
    entered: Arc<AtomicBool>,
    release: oneshot::Sender<()>,
}

fn gated_remote(
    inner: Arc<FakePlayback>,
    target: &str,
    fail: bool,
) -> (Arc<dyn PlaybackRemote>, Gated) {
    let entered = Arc::new(AtomicBool::new(false));
    let (release_tx, release_rx) = oneshot::channel();
    let remote = Arc::new(GatedRemote {
        inner,
        target: PlaybackEntryId(target.into()),
        entered: entered.clone(),
        release: AsyncMutex::new(Some(release_rx)),
        fail,
    }) as Arc<dyn PlaybackRemote>;
    (
        remote,
        Gated {
            entered,
            release: release_tx,
        },
    )
}

pub(super) async fn wait_until(timeout: std::time::Duration, mut predicate: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + timeout;
    while !predicate() && std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(predicate(), "condition not met within {timeout:?}");
}

fn open_input(entry_id: &str, session_id: &str) -> Value {
    json!({ "input": { "entryId": entry_id, "expectedSessionId": session_id } })
}

#[test]
fn vwr_b17a_early_player_window_created_before_network_resolve() {
    scenario(async {
        let fake = Arc::new(FakePlayback::new(PlaybackScenario::ImageOk));
        let (remote, gate) = gated_remote(fake.clone(), "demo-video", false);
        let app = build_app(
            fake.clone(),
            Some(remote),
            &[("demo-video", "demo-video.mp4")],
        )
        .await;
        let workspace = app.app.get_webview_window("workspace").unwrap();
        let open_task = {
            let workspace = workspace.clone();
            let session_id = app.session_id.clone();
            tokio::spawn(async move {
                invoke(
                    &workspace,
                    "playback_open",
                    open_input("demo-video", &session_id),
                )
                .await
            })
        };
        wait_until(std::time::Duration::from_secs(2), || {
            app.viewer_windows.exists("viewer-1") && gate.entered.load(Ordering::Acquire)
        })
        .await;
        // The early window exists while the network resolve is still parked.
        assert!(gate.entered.load(Ordering::Acquire));
        assert_eq!(
            app.state().playback.active_window_count(),
            0,
            "the core session must not exist before the resolve settles"
        );
        assert_eq!(
            app.viewer_windows
                .created_transparent
                .lock()
                .unwrap()
                .get("viewer-1"),
            Some(&true),
            "the early window is a transparent player window"
        );

        gate.release.send(()).unwrap();
        let opened = open_task
            .await
            .expect("open task")
            .expect("early open succeeds");
        assert_eq!(opened["windowId"], "viewer-1");
        assert!(app.viewer_windows.exists("viewer-1"));
        assert_eq!(fake.counts().start, 1);
    });
}

#[test]
fn vwr_b17a_bootstrap_waits_for_pending_open_and_returns_session() {
    scenario(async {
        let fake = Arc::new(FakePlayback::new(PlaybackScenario::ImageOk));
        let (remote, gate) = gated_remote(fake.clone(), "demo-video", false);
        let app = build_app(fake, Some(remote), &[("demo-video", "demo-video.mp4")]).await;
        let workspace = app.app.get_webview_window("workspace").unwrap();
        let open_task = {
            let workspace = workspace.clone();
            let session_id = app.session_id.clone();
            tokio::spawn(async move {
                invoke(
                    &workspace,
                    "playback_open",
                    open_input("demo-video", &session_id),
                )
                .await
            })
        };
        wait_until(std::time::Duration::from_secs(2), || {
            app.viewer_windows.exists("viewer-1") && gate.entered.load(Ordering::Acquire)
        })
        .await;
        assert!(gate.entered.load(Ordering::Acquire));

        let viewer = window(&app.app, "viewer-1");
        let mut boot_task =
            tokio::spawn(async move { invoke(&viewer, "playback_bootstrap", json!({})).await });
        let premature =
            tokio::time::timeout(std::time::Duration::from_millis(150), &mut boot_task).await;
        assert!(
            premature.is_err(),
            "bootstrap must wait for the pending early open, not fail"
        );

        gate.release.send(()).unwrap();
        open_task.await.expect("open task").expect("open succeeds");
        let boot = boot_task.await.expect("bootstrap task").expect("bootstrap");
        assert_eq!(boot["expectedSessionId"], app.session_id);
        assert_eq!(boot["opened"]["windowId"], "viewer-1");
    });
}

#[test]
fn vwr_b17a_bootstrap_surfaces_error_when_pending_open_fails() {
    scenario(async {
        let fake = Arc::new(FakePlayback::new(PlaybackScenario::ImageOk));
        let (remote, gate) = gated_remote(fake.clone(), "demo-video", true);
        let app = build_app(fake, Some(remote), &[("demo-video", "demo-video.mp4")]).await;
        let workspace = app.app.get_webview_window("workspace").unwrap();
        let open_task = {
            let workspace = workspace.clone();
            let session_id = app.session_id.clone();
            tokio::spawn(async move {
                invoke(
                    &workspace,
                    "playback_open",
                    open_input("demo-video", &session_id),
                )
                .await
            })
        };
        wait_until(std::time::Duration::from_secs(2), || {
            app.viewer_windows.exists("viewer-1") && gate.entered.load(Ordering::Acquire)
        })
        .await;
        assert!(gate.entered.load(Ordering::Acquire));

        let viewer = window(&app.app, "viewer-1");
        let boot_task =
            tokio::spawn(async move { invoke(&viewer, "playback_bootstrap", json!({})).await });
        // Let the bootstrap task subscribe to the barrier before the open fails.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        gate.release.send(()).unwrap();
        let open_err = open_task
            .await
            .expect("open task")
            .expect_err("the gated open must fail");
        let boot_err = boot_task
            .await
            .expect("bootstrap task")
            .expect_err("bootstrap must surface the open error");
        assert_eq!(boot_err["code"], open_err["code"]);
        assert_eq!(boot_err["code"], "network_failed");
        // VWR-B17: the early window is revealed with its error card, not
        // silently destroyed.
        assert_eq!(
            app.viewer_windows
                .revealed_on_error
                .lock()
                .unwrap()
                .as_slice(),
            ["viewer-1"]
        );
        assert!(app.viewer_windows.exists("viewer-1"));
        assert!(!app.state().playback.has_window("viewer-1"));
    });
}

#[test]
fn vwr_b17a_superseded_early_open_cleans_window_and_handles() {
    scenario(async {
        let fake = Arc::new(FakePlayback::new(PlaybackScenario::ImageOk));
        let (remote, gate) = gated_remote(fake.clone(), "demo-video", false);
        let app = build_app(
            fake,
            Some(remote),
            &[
                ("demo-video", "demo-video.mp4"),
                ("demo-video-2", "demo-video-2.mp4"),
            ],
        )
        .await;
        let workspace = app.app.get_webview_window("workspace").unwrap();
        let older = {
            let workspace = workspace.clone();
            let session_id = app.session_id.clone();
            tokio::spawn(async move {
                invoke(
                    &workspace,
                    "playback_open",
                    open_input("demo-video", &session_id),
                )
                .await
            })
        };
        wait_until(std::time::Duration::from_secs(2), || {
            app.viewer_windows.exists("viewer-1") && gate.entered.load(Ordering::Acquire)
        })
        .await;
        assert!(gate.entered.load(Ordering::Acquire));

        let handle = app
            .state()
            .thumbnail_handles
            .insert(
                "viewer-1",
                &app.session_id,
                ACCOUNT.to_owned(),
                EntryId("demo-video".into()),
                None,
                mypikpak_core::thumbnails::ThumbnailCancelToken::default(),
            )
            .expect("poster handle");
        assert!(
            app.state()
                .thumbnail_handles
                .get_for_window(&handle, "viewer-1")
                .is_some()
        );

        // The newer click owns presentation and completes first.
        let newer = open_viewer(&workspace, &app.session_id, "demo-video-2").await;
        assert_eq!(newer["windowId"], "viewer-2");

        gate.release.send(()).unwrap();
        let late = older.await.expect("open task");
        let err = late.expect_err("a superseded early open must not answer");
        assert_eq!(err["code"], "stale_request");

        assert!(!app.viewer_windows.exists("viewer-1"));
        assert!(
            app.viewer_windows
                .closed
                .lock()
                .unwrap()
                .iter()
                .any(|label| label == "viewer-1")
        );
        assert!(app.viewer_windows.exists("viewer-2"));
        assert!(!app.state().playback.has_window("viewer-1"));
        assert!(app.state().playback.has_window("viewer-2"));
        assert_eq!(app.state().playback.active_window_count(), 1);
        assert!(
            app.state()
                .thumbnail_handles
                .get_for_window(&handle, "viewer-1")
                .is_none(),
            "the discarded early window's poster handle is released"
        );
    });
}

/// VWR-B22b (REV-1): a close while the early open is still pending must destroy
/// the window, never park it warm. `RecordingViewerWindows` mirrors
/// `TauriViewerWindows` here: `hide_or_close` hides but keeps the window alive
/// (and warm-reusable), only `close` destroys it. The post-open guard then sees
/// the label gone, closes the late-committed core session, and the open answers
/// `stale_request` instead of Ok.
#[test]
fn vwr_b22b_close_during_pending_open_destroys_and_closes_session() {
    scenario(async {
        let fake = Arc::new(FakePlayback::new(PlaybackScenario::ImageOk));
        let (remote, gate) = gated_remote(fake.clone(), "demo-video", false);
        let app = build_app(
            fake.clone(),
            Some(remote),
            &[("demo-video", "demo-video.mp4")],
        )
        .await;
        let workspace = app.app.get_webview_window("workspace").unwrap();
        let open_task = {
            let workspace = workspace.clone();
            let session_id = app.session_id.clone();
            tokio::spawn(async move {
                invoke(
                    &workspace,
                    "playback_open",
                    open_input("demo-video", &session_id),
                )
                .await
            })
        };
        wait_until(std::time::Duration::from_secs(2), || {
            app.viewer_windows.exists("viewer-1") && gate.entered.load(Ordering::Acquire)
        })
        .await;

        let viewer = window(&app.app, "viewer-1");
        let closed = invoke(&viewer, "playback_close_window", json!({}))
            .await
            .expect("the close command answers");
        assert_eq!(closed["closed"], true);
        assert!(
            !app.viewer_windows.exists("viewer-1"),
            "a close during a pending open must not leave a live window behind"
        );
        assert!(
            app.viewer_windows.hidden.lock().unwrap().is_empty(),
            "the window must not be parked warm for a later reopen to attach to"
        );
        assert!(
            app.viewer_windows
                .closed
                .lock()
                .unwrap()
                .iter()
                .any(|label| label == "viewer-1"),
            "the pending-open close takes the destroy path"
        );

        // The resolve settles afterwards: it must not report a live window.
        gate.release.send(()).unwrap();
        let late = open_task.await.expect("open task");
        let err = late.expect_err("a destroyed early window cannot answer Ok");
        assert_eq!(err["code"], "stale_request");
        assert!(!app.state().playback.has_window("viewer-1"));
        assert_eq!(app.state().playback.active_window_count(), 0);
        assert_eq!(
            fake.counts().start,
            1,
            "the late session was created and torn down again"
        );
    });
}

/// LC-74: a new window whose page asks for its session only after the open has
/// failed gets the reason of that failure, not `stale_session`.
#[test]
fn lc74_new_window_asking_after_the_failure_gets_its_reason() {
    scenario(async {
        let fake = Arc::new(FakePlayback::new(PlaybackScenario::ImageOk));
        let (remote, gate) = gated_remote(fake.clone(), "demo-video", true);
        let app = build_app(fake, Some(remote), &[("demo-video", "demo-video.mp4")]).await;
        let workspace = app.app.get_webview_window("workspace").unwrap();
        gate.release.send(()).unwrap();
        let open_err = invoke(
            &workspace,
            "playback_open",
            open_input("demo-video", &app.session_id),
        )
        .await
        .expect_err("the open must fail");
        assert_eq!(open_err["code"], "network_failed");
        assert!(app.viewer_windows.exists("viewer-1"));

        let viewer = window(&app.app, "viewer-1");
        for _ in 0..2 {
            let boot_err = invoke(&viewer, "playback_bootstrap", json!({}))
                .await
                .expect_err("bootstrap must surface the open error");
            assert_eq!(boot_err["code"], "network_failed");
        }
    });
}

/// LC-74: the same for a window that was used before, whether its page asks
/// before or after the failure; closing the card parks the window and the next
/// open in it starts clean.
#[test]
fn lc74_warm_window_gets_the_reason_and_stays_reusable() {
    scenario(async {
        let fake = Arc::new(FakePlayback::new(PlaybackScenario::ImageOk));
        let (remote, gate) = gated_remote(fake.clone(), "demo-video-2", true);
        let app = build_app(
            fake,
            Some(remote),
            &[
                ("demo-video", "demo-video.mp4"),
                ("demo-video-2", "demo-video-2.mp4"),
            ],
        )
        .await;
        let workspace = app.app.get_webview_window("workspace").unwrap();
        let first = open_viewer(&workspace, &app.session_id, "demo-video").await;
        assert_eq!(first["windowId"], "viewer-1");
        let viewer = window(&app.app, "viewer-1");
        invoke(&viewer, "playback_close_window", json!({}))
            .await
            .expect("the close command answers");

        let open_task = {
            let workspace = workspace.clone();
            let session_id = app.session_id.clone();
            tokio::spawn(async move {
                invoke(
                    &workspace,
                    "playback_open",
                    open_input("demo-video-2", &session_id),
                )
                .await
            })
        };
        wait_until(std::time::Duration::from_secs(2), || {
            gate.entered.load(Ordering::Acquire)
        })
        .await;
        let early_ask = {
            let viewer = viewer.clone();
            tokio::spawn(async move { invoke(&viewer, "playback_bootstrap", json!({})).await })
        };
        // Let the bootstrap task subscribe to the barrier before the open fails.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        gate.release.send(()).unwrap();
        open_task
            .await
            .expect("open task")
            .expect_err("the open must fail");
        let early_err = early_ask
            .await
            .expect("bootstrap task")
            .expect_err("bootstrap must surface the open error");
        assert_eq!(early_err["code"], "network_failed");
        let late_err = invoke(&viewer, "playback_bootstrap", json!({}))
            .await
            .expect_err("a later ask gets the same reason");
        assert_eq!(late_err["code"], "network_failed");
        assert_eq!(
            app.viewer_windows.new_window_count.load(Ordering::Acquire),
            1,
            "the failed open reused the warm window"
        );

        invoke(&viewer, "playback_close_window", json!({}))
            .await
            .expect("the close command answers");
        assert!(
            app.viewer_windows.closed.lock().unwrap().is_empty(),
            "a settled failure is no open in flight: the window is parked, not destroyed"
        );
        let again = open_viewer(&workspace, &app.session_id, "demo-video").await;
        assert_eq!(again["windowId"], "viewer-1");
        let boot = invoke(&viewer, "playback_bootstrap", json!({}))
            .await
            .expect("the old failure does not outlive the next open");
        assert_eq!(boot["opened"]["playbackId"], again["playbackId"]);
    });
}

/// LC-74: without the player library every open fails in the controller; the new
/// window and its warm reuse both answer `unsupported_capability` to the page.
#[test]
fn lc74_missing_player_library_reaches_new_and_warm_window() {
    scenario(async {
        let fake = Arc::new(FakePlayback::new(PlaybackScenario::ImageOk));
        let app =
            build_app_with_controller(fake, None, None, &[("demo-video", "demo-video.mp4")]).await;
        let workspace = app.app.get_webview_window("workspace").unwrap();
        let viewer = window(&app.app, "viewer-1");
        for _ in 0..2 {
            let open_err = invoke(
                &workspace,
                "playback_open",
                open_input("demo-video", &app.session_id),
            )
            .await
            .expect_err("no controller, no playback");
            assert_eq!(open_err["code"], "unsupported_capability");
            let boot_err = invoke(&viewer, "playback_bootstrap", json!({}))
                .await
                .expect_err("bootstrap must surface the open error");
            assert_eq!(boot_err["code"], "unsupported_capability");
            invoke(&viewer, "playback_close_window", json!({}))
                .await
                .expect("the close command answers");
        }
        assert_eq!(
            app.viewer_windows.new_window_count.load(Ordering::Acquire),
            1
        );
        assert_eq!(
            app.viewer_windows
                .revealed_on_error
                .lock()
                .unwrap()
                .as_slice(),
            ["viewer-1", "viewer-1"]
        );
    });
}
