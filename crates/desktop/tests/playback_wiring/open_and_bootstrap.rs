use mypikpak_desktop::windows::viewer::{VIEWER_MAX_WINDOWS, ViewerWindows};
use mypikpak_provider_fake::playback::PlaybackScenario;

use super::kit::*;
use crate::ipc_common::*;

#[test]
fn open_creates_one_window_and_returns_the_session() {
    scenario(async {
        let (app, _frames, session_id, fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();

        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let win_id = opened["windowId"].as_str().unwrap();
        assert!(access::is_valid_viewer_label(win_id));
        assert_eq!(opened["generation"], 1);
        assert!(viewer_windows.exists(win_id));
        assert_eq!(viewer_windows.created.lock().unwrap().len(), 1);
        assert_eq!(fake_pb.counts().start, 1);

        let img_opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let img_win = img_opened["windowId"].as_str().unwrap();
        assert!(viewer_windows.exists(img_win));
        assert_eq!(viewer_windows.created.lock().unwrap().len(), 2);
        assert_eq!(fake_pb.counts().start, 1);
    });
}

#[test]
fn window_creation_failure_closes_the_session() {
    scenario(async {
        let (app, _frames, session_id, fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let state = app.state::<AppState>();
        viewer_windows.fail_next();

        let err = invoke(
            &workspace,
            "playback_open",
            json!({ "input": { "entryId": "demo-video", "expectedSessionId": session_id } }),
        )
        .await
        .expect_err("window failure must surface");
        assert_eq!(err["code"], "window_failed");
        assert_eq!(fake_pb.counts().start, 1);
        assert_eq!(fake_pb.counts().release, 1);
        assert!(!viewer_windows.exists("viewer-1"));
        assert!(!state.playback.has_window("viewer-1"));
    });
}

#[test]
fn open_over_viewer_max_windows_returns_too_many_viewers() {
    scenario(async {
        let (app, _frames, session_id, fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();

        for _ in 0..VIEWER_MAX_WINDOWS {
            let _ = open_viewer(&workspace, &session_id, "demo-image").await;
        }
        assert_eq!(
            viewer_windows.created.lock().unwrap().len(),
            VIEWER_MAX_WINDOWS
        );
        let before = fake_pb.counts();

        let err = invoke(
            &workspace,
            "playback_open",
            json!({ "input": { "entryId": "demo-image", "expectedSessionId": session_id } }),
        )
        .await
        .expect_err("17th viewer must be rejected");
        assert_eq!(err["code"], "too_many_viewers");
        assert_eq!(fake_pb.counts(), before);
        assert_eq!(
            viewer_windows.created.lock().unwrap().len(),
            VIEWER_MAX_WINDOWS
        );
    });
}

#[test]
fn bootstrap_returns_only_this_windows_session() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::CrossWindowOwnership).await;
        let workspace = app.get_webview_window("workspace").unwrap();

        let opened_a = open_viewer(&workspace, &session_id, "demo-image").await;
        let opened_b = open_viewer(&workspace, &session_id, "demo-image-2").await;
        let win_a = window(&app, opened_a["windowId"].as_str().unwrap());
        let win_b = window(&app, opened_b["windowId"].as_str().unwrap());

        let boot_a = invoke(&win_a, "playback_bootstrap", json!({}))
            .await
            .unwrap();
        assert_eq!(boot_a["opened"]["playbackId"], opened_a["playbackId"]);
        assert_eq!(boot_a["opened"]["windowId"], opened_a["windowId"]);
        assert_eq!(boot_a["expectedSessionId"], session_id);

        let boot_b = invoke(&win_b, "playback_bootstrap", json!({}))
            .await
            .unwrap();
        assert_eq!(boot_b["opened"]["playbackId"], opened_b["playbackId"]);
        assert_ne!(
            boot_a["opened"]["playbackId"],
            boot_b["opened"]["playbackId"]
        );

        // An unbound viewer window gets stale_session.
        let orphan = window(&app, "viewer-999");
        let err = invoke(&orphan, "playback_bootstrap", json!({}))
            .await
            .expect_err("orphan viewer must fail");
        assert_eq!(err["code"], "stale_session");
    });
}

#[test]
fn bootstrap_returns_the_login_session() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let viewer = window(&app, opened["windowId"].as_str().unwrap());

        let boot = invoke(&viewer, "playback_bootstrap", json!({}))
            .await
            .unwrap();
        assert_eq!(boot["expectedSessionId"], session_id);
        assert_eq!(boot["opened"]["playbackId"], opened["playbackId"]);
    });
}

#[test]
fn bootstrap_after_login_change_is_session_changed() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let viewer = window(&app, opened["windowId"].as_str().unwrap());

        // Log out via SessionService directly (without closing viewer) to simulate
        // a login session change racing with bootstrap.
        app.state::<AppState>()
            .session
            .logout(mypikpak_core::session::LogoutInput {
                expected_session_id: Some(session_id),
                ..Default::default()
            })
            .await
            .unwrap();

        let err = invoke(&viewer, "playback_bootstrap", json!({}))
            .await
            .expect_err("changed login session must reject bootstrap");
        assert_eq!(err["code"], "session_changed");
    });
}

#[test]
fn control_select_round_trip() {
    scenario(async {
        let (app, _frames, session_id, fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let win_id = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, win_id);

        let selected = invoke(
            &viewer,
            "playback_control",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": win_id,
                    "generation": 1,
                    "action": { "kind": "select", "entryId": "demo-video-2" },
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(selected["generation"], 2);
        let selected_idx = selected["film"]["index"].as_u64().unwrap() as usize;
        assert_eq!(
            selected["film"]["items"][selected_idx]["entryId"],
            "demo-video-2"
        );
        assert_eq!(fake_pb.counts().release, 1);

        let err = invoke(
            &viewer,
            "playback_control",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": win_id,
                    "generation": 2,
                    "action": { "kind": "select", "entryId": "unknown-item" },
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .expect_err("outside queue must fail");
        assert_eq!(err["code"], "invalid_input");
        assert_eq!(fake_pb.counts().release, 1);
    });
}

#[test]
fn stale_key_is_stale_session_and_side_effect_free() {
    scenario(async {
        let (app, _frames, session_id, fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let win_id = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, win_id);

        let step_action = if opened["film"]["index"].as_u64().unwrap_or(0) + 1
            < opened["film"]["total"].as_u64().unwrap_or(1)
        {
            "step_next"
        } else {
            "step_prev"
        };
        let stepped = invoke(
            &viewer,
            "playback_control",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": win_id,
                    "generation": 1,
                    "action": { "kind": step_action },
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(stepped["generation"], 2);
        let before = fake_pb.counts();

        let err = invoke(
            &viewer,
            "playback_control",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": win_id,
                    "generation": 1,
                    "action": { "kind": "pause" },
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .expect_err("stale key must fail");
        assert_eq!(err["code"], "stale_session");
        assert_eq!(fake_pb.counts(), before);
    });
}

#[test]
fn warm_viewer_window_is_reused_on_reopen_and_releases_media_on_hide() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();

        let opened1 = open_viewer(&workspace, &session_id, "demo-image").await;
        let win1 = opened1["windowId"].as_str().unwrap().to_owned();
        assert_eq!(
            viewer_windows
                .new_window_count
                .load(std::sync::atomic::Ordering::Acquire),
            1
        );

        let viewer = window(&app, &win1);
        let media = invoke(
            &viewer,
            "playback_read_image",
            json!({
                "input": {
                    "playbackId": opened1["playbackId"],
                    "windowId": win1,
                    "generation": 1,
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        let media_url = media["url"].as_str().unwrap().to_owned();
        let uri: tauri::http::Uri = media_url.parse().unwrap();
        let handle = mypikpak_desktop::wiring::extract_media_handle(&uri).unwrap();
        let state = app.state::<mypikpak_desktop::wiring::AppState>();
        assert!(state.media_handles.get_for_window(handle, &win1).is_some());

        // Closing the viewer window hides it and releases media handles.
        let _ = invoke(&viewer, "playback_close_window", json!({}))
            .await
            .unwrap();
        assert_eq!(
            viewer_windows.hidden.lock().unwrap().as_slice(),
            std::slice::from_ref(&win1)
        );
        assert!(state.media_handles.get_for_window(handle, &win1).is_none());

        // Second open reuses the warm hidden window without creating a new window.
        let opened2 = open_viewer(&workspace, &session_id, "demo-image").await;
        let win2 = opened2["windowId"].as_str().unwrap().to_owned();
        assert_eq!(win2, win1);
        assert_eq!(
            viewer_windows
                .new_window_count
                .load(std::sync::atomic::Ordering::Acquire),
            1
        );

        // Session logout destroys warm viewer windows.
        let _ = invoke(
            &workspace,
            "session_logout",
            json!({ "input": { "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        assert_eq!(
            viewer_windows
                .destroyed_all
                .load(std::sync::atomic::Ordering::Acquire),
            1
        );
    });
}
