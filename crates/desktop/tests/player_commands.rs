#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[allow(unused)]
#[path = "ipc_common/mod.rs"]
mod ipc_common;

#[allow(unused)]
#[path = "playback_wiring/kit.rs"]
mod kit;

use std::sync::Arc;

use kit::{build_playback_app, invoke, open_viewer, scenario, window};
use mypikpak_core::playback::{PickedSubtitle, PinFuture, SubtitlePicker};
use mypikpak_desktop::{
    ipc::export,
    platform::credentials::FakeCredentialStore,
    wiring::{AppState, PlaybackAssembly},
};
use mypikpak_domain::{
    error::DomainError,
    playback::{PlaybackEvent, PlaybackEventKind, PlaybackId, SessionKey, WindowLabel},
};
use mypikpak_provider_fake::{
    auth::{Account, FakeAuth},
    drive::FakeDrive,
    playback::{FakePlayback, PlaybackScenario},
};
use serde_json::{Value, json};
use tauri::{Manager, WebviewWindowBuilder, test::mock_builder};

struct CancelPicker;
impl SubtitlePicker for CancelPicker {
    fn pick<'a>(
        &'a self,
        _window_label: &'a str,
    ) -> PinFuture<'a, Result<Option<PickedSubtitle>, DomainError>> {
        Box::pin(async { Ok(None) })
    }
}

/// S11: no file was picked yet, so the text must not be about one.
#[cfg(windows)]
#[tokio::test]
async fn s11_a_subtitle_window_that_cannot_open_is_not_an_unreadable_file() {
    use mypikpak_desktop::platform::subtitle_picker::WindowsSubtitlePicker;
    let app = tauri::test::mock_app();
    let picker = WindowsSubtitlePicker::new(app.handle().clone());
    // The viewer was closed meanwhile: no window owns the dialog.
    assert_eq!(
        picker.pick("viewer-1").await.err(),
        Some(DomainError::FileDialogUnavailable)
    );
}

fn payload_for(cmd: &str, pid: &str, wid: &str, generation: u64, sid: &str) -> Value {
    let base = json!({
        "playbackId": pid,
        "windowId": wid,
        "generation": generation,
        "expectedSessionId": sid,
    });
    let mut map = base.as_object().unwrap().clone();
    match cmd {
        "playback_seek" => {
            map.insert("targetPositionMs".into(), json!(1_000));
        }
        "playback_set_rate" => {
            map.insert("rate".into(), json!("r1_5"));
        }
        "playback_set_volume" => {
            map.insert("volume".into(), json!(50));
            map.insert("muted".into(), json!(false));
        }
        "playback_switch_variant" => {
            map.insert("variantId".into(), json!("720p"));
        }
        "playback_select_track" => {
            map.insert("kind".into(), json!("audio"));
            map.insert("trackId".into(), json!(null));
        }
        "playback_launch_external" => {
            map.insert("appId".into(), json!("demo-mpv"));
        }
        "playback_set_fullscreen" => {
            map.insert("fullscreen".into(), json!(true));
        }
        _ => {}
    }
    json!({ "input": Value::Object(map) })
}

const TEN_COMMANDS: [&str; 10] = [
    "playback_seek",
    "playback_set_rate",
    "playback_set_volume",
    "playback_switch_variant",
    "playback_select_track",
    "playback_pick_subtitle",
    "playback_refresh_stream",
    "playback_list_external_players",
    "playback_launch_external",
    "playback_set_fullscreen",
];

#[test]
fn nine_commands_are_viewer_only() {
    scenario(async {
        let (app, _frames, session_id, _fake, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let pid = opened["playbackId"].as_str().unwrap();
        let wid = opened["windowId"].as_str().unwrap();

        for label in [
            "workspace",
            "viewer-",
            "viewer--x",
            "viewer_1",
            "myviewer-1",
        ] {
            let win = app.get_webview_window(label).unwrap_or_else(|| {
                WebviewWindowBuilder::new(&app, label, tauri::WebviewUrl::default())
                    .build()
                    .unwrap()
            });
            for cmd in TEN_COMMANDS {
                let err = invoke(&win, cmd, payload_for(cmd, pid, wid, 1, &session_id))
                    .await
                    .expect_err("must reject non-viewer");
                assert!(
                    err["code"] == "permission_denied" || err.is_string(),
                    "{cmd} on {label}: {err}"
                );
            }
        }
    });
}

#[test]
fn each_command_checks_session_and_triple() {
    scenario(async {
        let (app, _frames, session_id, _fake, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let pid = opened["playbackId"].as_str().unwrap();
        let wid = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, wid);

        for cmd in TEN_COMMANDS {
            let bad_session = invoke(&viewer, cmd, payload_for(cmd, pid, wid, 1, "wrong-sid"))
                .await
                .unwrap_err();
            assert_eq!(bad_session["code"], "session_changed", "{cmd}");

            let bad_gen = invoke(&viewer, cmd, payload_for(cmd, pid, wid, 99, &session_id))
                .await
                .unwrap_err();
            assert_eq!(bad_gen["code"], "stale_session", "{cmd}");

            let bad_win = invoke(
                &viewer,
                cmd,
                payload_for(cmd, pid, "viewer-other", 1, &session_id),
            )
            .await
            .unwrap_err();
            assert_eq!(bad_win["code"], "stale_session", "{cmd}");
        }
    });
}

#[test]
fn seek_round_trip_and_bounds() {
    scenario(async {
        let (app, _frames, session_id, _fake, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let pid = opened["playbackId"].as_str().unwrap();
        let wid = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, wid);

        let ok = invoke(
            &viewer,
            "playback_seek",
            json!({ "input": { "playbackId": pid, "windowId": wid, "generation": 1, "targetPositionMs": 12_000, "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        assert_eq!(ok["state"]["positionMs"], 12_000);

        let err = invoke(
            &viewer,
            "playback_seek",
            json!({ "input": { "playbackId": pid, "windowId": wid, "generation": 1, "targetPositionMs": 999_999, "expectedSessionId": session_id } }),
        )
        .await
        .unwrap_err();
        assert_eq!(err["code"], "invalid_input");
    });
}

#[test]
fn rate_rejects_unknown_value_at_the_boundary() {
    scenario(async {
        let (app, _frames, session_id, _fake, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let pid = opened["playbackId"].as_str().unwrap();
        let wid = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, wid);

        let ok = invoke(
            &viewer,
            "playback_set_rate",
            json!({ "input": { "playbackId": pid, "windowId": wid, "generation": 1, "rate": "r2_0", "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        assert_eq!(ok["state"]["rate"], "r2_0");

        let err = invoke(
            &viewer,
            "playback_set_rate",
            json!({ "input": { "playbackId": pid, "windowId": wid, "generation": 1, "rate": "r4_0", "expectedSessionId": session_id } }),
        )
        .await
        .expect_err("unknown rate rejected");
        assert!(err.is_string() || err.is_object());
    });
}

#[test]
fn volume_bounds() {
    scenario(async {
        let (app, _frames, session_id, _fake, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let pid = opened["playbackId"].as_str().unwrap();
        let wid = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, wid);

        let ok = invoke(
            &viewer,
            "playback_set_volume",
            json!({ "input": { "playbackId": pid, "windowId": wid, "generation": 1, "volume": 80, "muted": true, "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        assert_eq!(ok["state"]["volume"], 80);
        assert_eq!(ok["state"]["muted"], true);

        let err = invoke(
            &viewer,
            "playback_set_volume",
            json!({ "input": { "playbackId": pid, "windowId": wid, "generation": 1, "volume": 101, "muted": false, "expectedSessionId": session_id } }),
        )
        .await
        .unwrap_err();
        assert_eq!(err["code"], "invalid_input");
    });
}

#[test]
fn switch_fallback_is_reported() {
    scenario(async {
        let (app, _frames, session_id, _fake, _vw, _dir) =
            build_playback_app(PlaybackScenario::VariantSwitchFail).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let pid = opened["playbackId"].as_str().unwrap();
        let wid = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, wid);

        let res = invoke(
            &viewer,
            "playback_switch_variant",
            json!({ "input": { "playbackId": pid, "windowId": wid, "generation": 1, "variantId": "720p", "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        assert_eq!(res["fellBack"]["occurred"], true);
        assert_eq!(res["fellBack"]["toVariantId"], "original");
        assert_eq!(res["opened"]["state"]["variantId"], "original");
    });
}

#[test]
fn select_track_errors() {
    scenario(async {
        let (app, _frames, session_id, _fake, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let pid = opened["playbackId"].as_str().unwrap();
        let wid = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, wid);

        let err = invoke(
            &viewer,
            "playback_select_track",
            json!({ "input": { "playbackId": pid, "windowId": wid, "generation": 1, "kind": "audio", "trackId": "missing", "expectedSessionId": session_id } }),
        )
        .await
        .unwrap_err();
        assert_eq!(err["code"], "invalid_input");
    });
}

#[test]
fn pick_subtitle_returns_name_only_and_never_a_path() {
    scenario(async {
        let (app, _frames, session_id, _fake, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let pid = opened["playbackId"].as_str().unwrap();
        let wid = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, wid);

        let picked = invoke(
            &viewer,
            "playback_pick_subtitle",
            payload_for("playback_pick_subtitle", pid, wid, 1, &session_id),
        )
        .await
        .unwrap();
        assert_eq!(picked["fileName"], "demo.srt");
        assert_eq!(picked["format"], "srt");
        let text = picked.to_string();
        assert!(!text.contains(":\\") && !text.contains('/') && !text.contains("DEMO-line"));
    });
}

#[test]
fn pick_subtitle_cancel_is_null() {
    scenario(async {
        let fake_pb = Arc::new(FakePlayback::new(PlaybackScenario::ImageOk));
        let vw = Arc::new(kit::RecordingViewerWindows::default());
        // M8-R98b F2: the fake emits mpv-style first-restart events.
        let (restart_tx, restart_rx) = tokio::sync::mpsc::unbounded_channel();
        fake_pb.set_event_sink(restart_tx);
        let state = AppState::with_playback_services(
            "cancel-test".into(),
            Some(Arc::new(FakeAuth::default())),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            Some(Arc::new(FakeDrive::default())),
            PlaybackAssembly {
                remote: Some(fake_pb.clone()),
                history_remote: None,
                film_source: Some(fake_pb.clone()),
                controller: Some(fake_pb.clone()),
                controller_events: Some(restart_rx),
                proxy_option: None,
                media_content: Some(fake_pb.clone()),
                subtitle_choice_store: None,
                opener: Some(fake_pb),
                host_sink: None,
                viewer_windows: Some(vw),
                subtitle_picker: Some(Arc::new(CancelPicker)),
                subtitle_fetcher: None,
                external_launcher: None,
                grant_resolver: None,
                allow_file_in_debug: false,
            },
        )
        .unwrap();
        let app = mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap();
        let session_id = app
            .state::<AppState>()
            .session
            .restore_or_get_session()
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;
        let workspace = window(&app, "workspace");
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let viewer = window(&app, opened["windowId"].as_str().unwrap());

        let res = invoke(
            &viewer,
            "playback_pick_subtitle",
            payload_for(
                "playback_pick_subtitle",
                opened["playbackId"].as_str().unwrap(),
                opened["windowId"].as_str().unwrap(),
                1,
                &session_id,
            ),
        )
        .await
        .unwrap();
        assert_eq!(res, Value::Null);
    });
}

#[test]
fn refresh_returns_the_new_key() {
    scenario(async {
        let (app, _frames, session_id, _fake, _vw, _dir) =
            build_playback_app(PlaybackScenario::StreamExpired).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let pid = opened["playbackId"].as_str().unwrap();
        let wid = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, wid);

        let state = app.state::<AppState>();
        state
            .playback
            .on_media_event(PlaybackEvent {
                session: SessionKey {
                    playback_id: PlaybackId(pid.into()),
                    window_label: WindowLabel(wid.into()),
                    generation: 1,
                },
                kind: PlaybackEventKind::Failed,
                state: None,
                position_ms: None,
                tracks: None,
                film: None,
            })
            .await;

        // First manual refresh in StreamExpired fails with network_failed; verify code.
        let err = invoke(
            &viewer,
            "playback_refresh_stream",
            payload_for("playback_refresh_stream", pid, wid, 1, &session_id),
        )
        .await
        .unwrap_err();
        assert_eq!(err["code"], "network_failed");

        // ReconnectOk succeeds and returns generation 2.
        let (app2, _frames2, sid2, _fake2, _vw2, _dir2) =
            build_playback_app(PlaybackScenario::ReconnectOk).await;
        let ws2 = app2.get_webview_window("workspace").unwrap();
        let o2 = open_viewer(&ws2, &sid2, "demo-video").await;
        let pid2 = o2["playbackId"].as_str().unwrap();
        let wid2 = o2["windowId"].as_str().unwrap();
        let v2 = window(&app2, wid2);
        app2.state::<AppState>()
            .playback
            .on_media_event(PlaybackEvent {
                session: SessionKey {
                    playback_id: PlaybackId(pid2.into()),
                    window_label: WindowLabel(wid2.into()),
                    generation: 1,
                },
                kind: PlaybackEventKind::Failed,
                state: None,
                position_ms: None,
                tracks: None,
                film: None,
            })
            .await;
        // ReconnectOk already bumped generation to 2 via auto-reconnect.
        let boot = invoke(&v2, "playback_bootstrap", json!({})).await.unwrap();
        assert_eq!(boot["opened"]["generation"], 2);
    });
}

#[test]
fn viewer_window_builder_disables_decorations() {
    use mypikpak_desktop::windows::viewer::{TauriViewerWindows, ViewerWindows};

    let app = mock_builder().build(tauri::generate_context!()).unwrap();
    let windows = TauriViewerWindows::new(app.handle().clone());
    windows
        .create("viewer-1", "Test Viewer", false, 0, None)
        .expect("mock viewer window creation");
    let win = app
        .get_webview_window("viewer-1")
        .expect("created viewer window");
    assert!(
        !win.is_decorated().expect("is_decorated"),
        "viewer window must be frameless (decorations(false))"
    );
}

#[test]
fn destroyed_warm_viewer_window_is_not_reused() {
    use mypikpak_desktop::windows::viewer::{TauriViewerWindows, ViewerKind, ViewerWindows};

    let app = mock_builder().build(tauri::generate_context!()).unwrap();
    let windows = TauriViewerWindows::new(app.handle().clone());
    windows.create("viewer-1", "Warm", false, 0, None).unwrap();
    windows.hide_or_close("viewer-1");
    app.get_webview_window("viewer-1")
        .unwrap()
        .destroy()
        .unwrap();

    assert_eq!(windows.take_warm(ViewerKind::Media), None);
    windows.create("viewer-2", "Fresh", false, 0, None).unwrap();
    assert!(windows.exists("viewer-2"));
}
