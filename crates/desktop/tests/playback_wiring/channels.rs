use mypikpak_domain::playback::{
    PlaybackEvent, PlaybackEventKind, PlaybackId, SessionKey, WindowLabel,
};
use mypikpak_provider_fake::playback::PlaybackScenario;

use super::kit::*;
use crate::ipc_common::*;

#[test]
fn playback_event_reaches_only_the_owner() {
    scenario(async {
        let (app, mut frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::CrossWindowOwnership).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let a = open_viewer(&workspace, &session_id, "demo-image").await;
        let b = open_viewer(&workspace, &session_id, "demo-image-2").await;
        let win_a = window(&app, a["windowId"].as_str().unwrap());
        let win_b = window(&app, b["windowId"].as_str().unwrap());

        invoke(
            &win_a,
            "playback_event",
            json!({ "input": { "playbackId": a["playbackId"], "windowId": a["windowId"], "generation": 1, "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:1" }),
        )
        .await
        .unwrap();
        invoke(
            &win_b,
            "playback_event",
            json!({ "input": { "playbackId": b["playbackId"], "windowId": b["windowId"], "generation": 1, "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:2" }),
        )
        .await
        .unwrap();

        let state = app.state::<AppState>();
        state
            .playback
            .on_media_event(PlaybackEvent {
                session: SessionKey {
                    playback_id: PlaybackId(a["playbackId"].as_str().unwrap().into()),
                    window_label: WindowLabel(a["windowId"].as_str().unwrap().into()),
                    generation: 1,
                },
                kind: PlaybackEventKind::PositionTick,
                state: None,
                position_ms: Some(1234),
                tracks: None,
                film: None,
            })
            .await;

        let (label, _idx, body) = frame(&mut frames, 1).await;
        assert_eq!(label, a["windowId"].as_str().unwrap());
        assert_eq!(body["positionMs"], 1234);
        assert!(frames.try_recv().is_err());
    });
}

#[test]
fn replaced_subscription_gets_nothing() {
    scenario(async {
        let (app, mut frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let a = open_viewer(&workspace, &session_id, "demo-image").await;
        let win_a = window(&app, a["windowId"].as_str().unwrap());

        invoke(
            &win_a,
            "playback_event",
            json!({ "input": { "playbackId": a["playbackId"], "windowId": a["windowId"], "generation": 1, "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:10" }),
        )
        .await
        .unwrap();
        invoke(
            &win_a,
            "playback_event",
            json!({ "input": { "playbackId": a["playbackId"], "windowId": a["windowId"], "generation": 1, "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:11" }),
        )
        .await
        .unwrap();

        let state = app.state::<AppState>();
        state
            .playback
            .on_media_event(PlaybackEvent {
                session: SessionKey {
                    playback_id: PlaybackId(a["playbackId"].as_str().unwrap().into()),
                    window_label: WindowLabel(a["windowId"].as_str().unwrap().into()),
                    generation: 1,
                },
                kind: PlaybackEventKind::PositionTick,
                state: None,
                position_ms: Some(555),
                tracks: None,
                film: None,
            })
            .await;

        let (_label, _idx, body) = frame(&mut frames, 11).await;
        assert_eq!(body["positionMs"], 555);
        assert!(frames.try_recv().is_err());
    });
}

#[test]
fn workspace_feedback_is_fenced() {
    scenario(async {
        let (app, mut frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();

        let err = invoke(
            &workspace,
            "workspace_feedback",
            json!({ "input": { "expectedSessionId": "wrong-session" }, "onEvent": "__CHANNEL__:20" }),
        )
        .await
        .expect_err("wrong session must fail");
        assert_eq!(err["code"], "session_changed");

        invoke(
            &workspace,
            "workspace_feedback",
            json!({ "input": { "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:21" }),
        )
        .await
        .unwrap();
        invoke(
            &workspace,
            "workspace_feedback",
            json!({ "input": { "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:22" }),
        )
        .await
        .unwrap();

        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let viewer = window(&app, opened["windowId"].as_str().unwrap());
        invoke(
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

        let (label, _idx, body) = frame(&mut frames, 22).await;
        assert_eq!(label, "workspace");
        assert_eq!(body["action"], "star");
        assert!(frames.try_recv().is_err());

        mypikpak_desktop::windows::viewer::on_window_destroyed_async(app.handle(), "workspace")
            .await;
        app.state::<AppState>()
            .feedback_hub
            .emit_default_app(&session_id, "acc-a");
        assert!(frames.try_recv().is_err());
    });
}

#[test]
fn open_outcome_feedback_reaches_the_workspace_channel() {
    // M8-R98b-2: the reveal/failure/timeout announcement travels the typed
    // workspace-feedback channel with the viewer window and entry it belongs to.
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

        let state = app.state::<AppState>();
        state.feedback_hub.emit_open_outcome(
            &state.session,
            "viewer-7",
            Some("demo-video"),
            "revealed",
        );
        state.feedback_hub.emit_open_outcome(
            &state.session,
            "viewer-8",
            Some("demo-video-2"),
            "timeout",
        );

        let (label, _idx, body) = frame(&mut frames, 30).await;
        assert_eq!(label, "workspace");
        assert_eq!(body["kind"], "player_window_opened");
        assert_eq!(body["viewerWindowId"], "viewer-7");
        assert_eq!(body["entryId"], "demo-video");
        assert_eq!(body["outcomeCode"], "revealed");
        let (_label, _idx, body) = frame(&mut frames, 30).await;
        assert_eq!(body["outcomeCode"], "timeout");
        assert!(frames.try_recv().is_err());
    });
}
