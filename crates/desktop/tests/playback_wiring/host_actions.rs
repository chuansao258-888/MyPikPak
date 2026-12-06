use mypikpak_provider_fake::playback::PlaybackScenario;

use super::kit::*;
use crate::ipc_common::*;

#[test]
fn host_action_carries_the_entry() {
    scenario(async {
        let (app, mut frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        invoke(
            &workspace,
            "workspace_feedback",
            json!({ "input": { "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:30" }),
        )
        .await
        .unwrap();

        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let viewer = window(&app, opened["windowId"].as_str().unwrap());

        let res = invoke(
            &viewer,
            "playback_request_host_action",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": opened["windowId"],
                    "generation": 1,
                    "action": "rename",
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(res["accepted"], true);
        assert_eq!(res["route"], "workspace");

        let (label, _idx, body) = frame(&mut frames, 30).await;
        assert_eq!(label, "workspace");
        let serialized = body.to_string();
        assert!(!serialized.contains("C:\\"));
        assert!(!serialized.contains("/Users/"));
        assert!(!serialized.contains("http://"));
        assert_eq!(body["kind"], "host_action_requested");
        assert_eq!(body["action"], "rename");
        assert_eq!(body["entryId"], "demo-image");
        assert_eq!(body["entryName"], "Synthetic Image");
    });
}

#[test]
fn host_action_without_subscriber_is_not_accepted() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let viewer = window(&app, opened["windowId"].as_str().unwrap());

        let res = invoke(
            &viewer,
            "playback_request_host_action",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": opened["windowId"],
                    "generation": 1,
                    "action": "rename",
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(res["accepted"], false);
        assert_eq!(res["route"], "workspace");
    });
}

#[test]
fn subscriber_of_another_login_session_gets_nothing() {
    scenario(async {
        let (app, mut frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let viewer = window(&app, opened["windowId"].as_str().unwrap());

        // Subscribe a foreign login session directly on feedback_hub.
        let mut foreign_rx = app.state::<AppState>().feedback_hub.subscribe(
            "workspace",
            "other-login-session",
            "acc-b",
            99,
        );

        let res = invoke(
            &viewer,
            "playback_request_host_action",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": opened["windowId"],
                    "generation": 1,
                    "action": "star",
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(res["accepted"], false);
        assert!(foreign_rx.try_recv().is_err());
        assert!(frames.try_recv().is_err());
    });
}

#[test]
fn host_actions_follow_capabilities() {
    use mypikpak_desktop::wiring::PlaybackAssembly;
    use mypikpak_provider_fake::{
        drive::FakeDrive,
        share::{FakeShare, ShareScenario},
        trash::{FakeTrash, TrashScenario},
    };
    use std::sync::Arc;

    let cases: [(&str, bool, bool, bool, &[&str]); 3] = [
        (
            "none",
            false,
            false,
            false,
            &["openDefaultApp", "keepLongEdge"],
        ),
        (
            "drive-only",
            true,
            false,
            false,
            &[
                "star",
                "showDetails",
                "move",
                "copy",
                "rename",
                "openDefaultApp",
                "keepLongEdge",
            ],
        ),
        (
            "drive-share-trash",
            true,
            true,
            true,
            &[
                "share",
                "star",
                "showDetails",
                "move",
                "copy",
                "rename",
                "moveToTrash",
                "openDefaultApp",
                "keepLongEdge",
            ],
        ),
    ];

    for (name, has_drive, has_share, has_trash, expected_actions) in cases {
        scenario(async move {
            let dir = tempfile::tempdir().unwrap();
            let sqlite = Arc::new(
                mypikpak_storage_sqlite::SqliteTransferStore::open(
                    &dir.path().join("caps.sqlite3"),
                )
                .unwrap(),
            );
            let fake_pb = Arc::new(mypikpak_provider_fake::playback::FakePlayback::new(
                PlaybackScenario::ImageOk,
            ));
            let viewer_windows = Arc::new(RecordingViewerWindows::default());
            // M8-R98b F2: the fake emits mpv-style first-restart events.
            let (restart_tx, restart_rx) = mpsc::unbounded_channel();
            fake_pb.set_event_sink(restart_tx);
            let state = AppState::with_playback_and_host_services(
                format!("caps-{name}"),
                Some(Arc::new(FakeAuth::default())),
                Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
                has_drive.then(|| Arc::new(FakeDrive::default()) as _),
                has_share.then(|| Arc::new(FakeShare::new(ShareScenario::CreateOk)) as _),
                has_trash.then(|| Arc::new(FakeTrash::new(TrashScenario::Normal)) as _),
                PlaybackAssembly {
                    remote: Some(fake_pb.clone()),
                    history_remote: None,
                    film_source: Some(fake_pb.clone()),
                    controller: Some(fake_pb.clone()),
                    controller_events: Some(restart_rx),
                    media_content: Some(fake_pb.clone()),
                    history_store: Some(sqlite),
                    opener: Some(fake_pb.clone()),
                    host_sink: None,
                    viewer_windows: Some(viewer_windows),
                    subtitle_picker: None,
                    subtitle_fetcher: None,
                    external_launcher: None,
                    grant_resolver: None,
                    allow_file_in_debug: false,
                    proxy_option: None,
                },
            )
            .unwrap();

            let (send, _frames) = mpsc::unbounded_channel();
            let app = mock_builder()
                .manage(state)
                .invoke_handler(export::builder().invoke_handler())
                .channel_interceptor(move |window, callback, index, body| {
                    let body = body.clone().deserialize::<serde_json::Value>().unwrap();
                    let _ = send.send((window.label().to_owned(), callback.0, index, body));
                    true
                })
                .build(tauri::generate_context!())
                .unwrap();

            let workspace = window(&app, "workspace");
            let session = invoke(&workspace, "session_get", json!({})).await.unwrap();
            let session_id = session["session"]["sessionId"].as_str().unwrap().to_owned();
            let opened = open_viewer(&workspace, &session_id, "demo-image").await;
            let viewer = window(&app, opened["windowId"].as_str().unwrap());

            let boot = invoke(&viewer, "playback_bootstrap", json!({}))
                .await
                .unwrap();
            let got: Vec<&str> = boot["hostActions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();
            assert_eq!(got, expected_actions, "case={name}");
        });
    }
}

#[test]
fn host_action_focuses_workspace_only_when_accepted_and_routed_to_workspace() {
    use std::sync::atomic::Ordering;

    scenario(async {
        let (app, _frames, session_id, _fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let viewer = window(&app, opened["windowId"].as_str().unwrap());

        // No workspace_feedback subscriber -> accepted: false -> no focus.
        let res1 = invoke(
            &viewer,
            "playback_request_host_action",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": opened["windowId"],
                    "generation": 1,
                    "action": "star",
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(res1["accepted"], false);
        assert_eq!(viewer_windows.workspace_focuses.load(Ordering::Relaxed), 0);

        // Subscribe workspace_feedback.
        invoke(
            &workspace,
            "workspace_feedback",
            json!({ "input": { "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:61" }),
        )
        .await
        .unwrap();

        // keepLongEdge routes to viewer -> accepted: true, but does NOT focus workspace.
        let res2 = invoke(
            &viewer,
            "playback_request_host_action",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": opened["windowId"],
                    "generation": 1,
                    "action": { "keepLongEdge": true },
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(res2["accepted"], true);
        assert_eq!(viewer_windows.workspace_focuses.load(Ordering::Relaxed), 0);

        // Silent workspace-routed action (star) -> accepted: true -> does not steal focus.
        let res3 = invoke(
            &viewer,
            "playback_request_host_action",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": opened["windowId"],
                    "generation": 1,
                    "action": "star",
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(res3["accepted"], true);
        assert_eq!(viewer_windows.workspace_focuses.load(Ordering::Relaxed), 0);

        // Interactive workspace-routed action (rename) -> accepted: true -> focuses workspace.
        let res4 = invoke(
            &viewer,
            "playback_request_host_action",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": opened["windowId"],
                    "generation": 1,
                    "action": "rename",
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(res4["accepted"], true);
        assert_eq!(viewer_windows.workspace_focuses.load(Ordering::Relaxed), 1);
    });
}
