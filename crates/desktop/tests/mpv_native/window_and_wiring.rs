use std::sync::Arc;

use mypikpak_desktop::platform::credentials::FakeCredentialStore;
use mypikpak_desktop::windows::viewer::ViewerWindows;
use mypikpak_desktop::wiring::{AppState, PlaybackAssembly};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::playback::EntryId;
use mypikpak_provider_fake::auth::{Account, FakeAuth};
use mypikpak_provider_fake::drive::FakeDrive;
use mypikpak_provider_fake::playback::{FakePlayback, PlaybackScenario};
use serde_json::json;
use tauri::Manager;

use super::kit::{build_playback_app, invoke, open_viewer, scenario, window};

#[test]
fn window_close_releases_before_destroy() {
    scenario(async {
        let (app, _frames, session_id, fake_pb, vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let win_id = opened["windowId"].as_str().unwrap().to_owned();
        let viewer = window(&app, &win_id);

        let res = invoke(&viewer, "playback_close_window", json!({}))
            .await
            .unwrap();
        assert_eq!(res["closed"], true);
        assert_eq!(fake_pb.counts().release, 1);
        assert!(!vw.exists(&win_id));
        assert_eq!(vw.closed.lock().unwrap().as_slice(), &[win_id]);
    });
}

#[test]
fn image_windows_are_not_transparent() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let win_id = opened["windowId"].as_str().unwrap();
        assert_eq!(
            vw.created_transparent.lock().unwrap().get(win_id),
            Some(&false)
        );
    });
}

#[test]
fn video_windows_are_transparent() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let win_id = opened["windowId"].as_str().unwrap();
        assert_eq!(
            vw.created_transparent.lock().unwrap().get(win_id),
            Some(&true)
        );
    });
}

#[test]
fn controller_is_none_without_resolver() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let db = mypikpak_storage_sqlite::SqliteTransferStore::open(&dir.path().join("pb.sqlite3"))
            .unwrap();
        let fake_pb = Arc::new(FakePlayback::new(PlaybackScenario::ImageOk));
        let mut assembly = PlaybackAssembly::disabled(Some(Arc::new(db)), None);
        assembly.remote = Some(fake_pb.clone());
        assembly.film_source = Some(fake_pb);
        let state = AppState::with_playback_services(
            "no-resolver".into(),
            Some(Arc::new(FakeAuth::default())),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            Some(Arc::new(FakeDrive::default())),
            assembly,
        )
        .unwrap();
        assert!(state.mpv_controller.is_none());
        let sid = state
            .session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;
        let err = state
            .playback
            .open(&sid, "viewer-1", EntryId("demo-video".into()))
            .await
            .unwrap_err();
        assert_eq!(err, DomainError::UnsupportedCapability);
    });
}
