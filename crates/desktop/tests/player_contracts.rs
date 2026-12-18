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

use std::{collections::BTreeSet, fs, path::Path};

use kit::{build_playback_app, frame, invoke, open_viewer, scenario, window};
use mypikpak_desktop::{
    ipc::{
        dto::{
            ExternalPlayerDto, PickedSubtitleDto, PlaybackExternalPlayersResultDto,
            PlaybackLaunchExternalResultDto, PlaybackSwitchVariantResultDto,
            SwitchVariantFellBackDto,
        },
        error::IpcError,
    },
    wiring::{AppState, PlaybackAssembly},
};
use mypikpak_domain::{
    error::{DomainError, RetryPolicy},
    playback::{
        MediaTrack, PlaybackEvent, PlaybackEventKind, PlaybackId, SessionKey, SubtitleFormat,
        TrackKind, WindowLabel,
    },
};
use mypikpak_provider_fake::{
    auth::{Account, FakeAuth},
    drive::FakeDrive,
    playback::{FakePlayback, PlaybackScenario},
};
use serde_json::{Value, json};
use tauri::{Manager, test::mock_builder};

#[test]
fn external_list_is_empty_in_production() {
    scenario(async {
        let fake_pb = std::sync::Arc::new(FakePlayback::new(PlaybackScenario::ImageOk));
        let vw = std::sync::Arc::new(kit::RecordingViewerWindows::default());
        let state = AppState::with_playback_services(
            "prod-ext-test".into(),
            Some(std::sync::Arc::new(FakeAuth::default())),
            std::sync::Arc::new(
                mypikpak_desktop::platform::credentials::FakeCredentialStore::new(Some(
                    Account::A.credential(),
                )),
            ),
            Some(std::sync::Arc::new(FakeDrive::default())),
            PlaybackAssembly {
                remote: Some(fake_pb.clone()),
                history_remote: None,
                film_source: Some(fake_pb.clone()),
                controller: Some(fake_pb.clone()),
                media_content: Some(fake_pb.clone()),
                subtitle_choice_store: None,
                opener: Some(fake_pb),
                host_sink: None,
                viewer_windows: Some(vw),
                subtitle_picker: None,
                subtitle_fetcher: None,
                external_launcher: None,
                grant_resolver: None,
                allow_file_in_debug: false,
                controller_events: None,
                proxy_option: None,
            },
        )
        .unwrap();
        let app = mock_builder()
            .manage(state)
            .invoke_handler(mypikpak_desktop::ipc::export::builder().invoke_handler())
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
            "playback_list_external_players",
            json!({ "input": { "playbackId": opened["playbackId"], "windowId": opened["windowId"], "generation": 1, "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        assert_eq!(res["candidates"], json!([]));
    });
}

#[test]
fn error_code_table() {
    let cases = [
        (
            DomainError::InvalidInput,
            "invalid_input",
            RetryPolicy::None,
        ),
        (
            DomainError::StaleSession,
            "stale_session",
            RetryPolicy::None,
        ),
        (
            DomainError::SessionChanged,
            "session_changed",
            RetryPolicy::None,
        ),
        (
            DomainError::UnsupportedCapability,
            "unsupported_capability",
            RetryPolicy::None,
        ),
        (
            DomainError::DriveNotFound,
            "media_unavailable",
            RetryPolicy::None,
        ),
        (
            DomainError::SubtitleUnavailable,
            "subtitle_unavailable",
            RetryPolicy::None,
        ),
        (
            DomainError::LaunchFailed,
            "launch_failed",
            RetryPolicy::Manual,
        ),
        (
            DomainError::NetworkFailed,
            "network_failed",
            RetryPolicy::Manual,
        ),
    ];
    for (err, expected_code, expected_retry) in cases {
        let mapped = IpcError::playback(err, "playback_seek");
        assert_eq!(mapped.code, expected_code);
        assert_eq!(mapped.retry, expected_retry);
    }
}

#[test]
fn player_dtos_never_contain_secrets() {
    let picked = PickedSubtitleDto {
        grant_id: "sub-1".into(),
        file_name: "movie.srt".into(),
        format: SubtitleFormat::Srt,
    };
    let ext = PlaybackExternalPlayersResultDto {
        candidates: vec![ExternalPlayerDto {
            app_id: "mpv".into(),
            display_name: "mpv".into(),
        }],
    };
    let launched = PlaybackLaunchExternalResultDto { launched: true };
    let fb = SwitchVariantFellBackDto {
        occurred: true,
        to_variant_id: "original".into(),
    };
    let _ = std::mem::size_of::<PlaybackSwitchVariantResultDto>();
    let serialized = format!(
        "{}{}{}{}",
        serde_json::to_string(&picked).unwrap(),
        serde_json::to_string(&ext).unwrap(),
        serde_json::to_string(&launched).unwrap(),
        serde_json::to_string(&fb).unwrap(),
    );
    for forbidden in ["path", "url", "bytes", "text", "grantSecret"] {
        assert!(!serialized.contains(forbidden), "forbidden key {forbidden}");
    }
}

#[test]
fn bindings_and_specs_match_commands() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let bindings =
        fs::read_to_string(manifest_dir.join("../../ui/src/ipc/generated/bindings.ts")).unwrap();
    let spec =
        fs::read_to_string(manifest_dir.join("../../specs/ipc/commands/playback.md")).unwrap();
    let build_rs = fs::read_to_string(manifest_dir.join("build.rs")).unwrap();
    for cmd in [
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
    ] {
        assert!(spec.contains(cmd), "spec missing {cmd}");
        assert!(build_rs.contains(cmd), "build.rs missing {cmd}");
        let camel = cmd
            .split('_')
            .enumerate()
            .map(|(i, p)| {
                if i == 0 {
                    p.to_owned()
                } else {
                    let mut c = p.chars();
                    c.next().unwrap().to_uppercase().to_string() + c.as_str()
                }
            })
            .collect::<String>();
        assert!(bindings.contains(&camel), "bindings missing {camel}");
    }
}

#[test]
fn tracks_event_reaches_only_the_owner() {
    scenario(async {
        let (app, mut frames, session_id, _fake, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let a = open_viewer(&workspace, &session_id, "demo-video").await;
        let b = open_viewer(&workspace, &session_id, "demo-video-2").await;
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
                kind: PlaybackEventKind::TracksChanged,
                state: None,
                position_ms: None,
                tracks: Some(vec![MediaTrack {
                    track_id: "a1".into(),
                    kind: TrackKind::Audio,
                    label: "DEMO-Audio".into(),
                    language: Some("zh".into()),
                    embedded: true,
                    ff_index: Some(1),
                    forced: false,
                }]),
                film: None,
            })
            .await;

        let (label, _idx, body) = frame(&mut frames, 1).await;
        assert_eq!(label, a["windowId"].as_str().unwrap());
        assert_eq!(body["kind"], "tracksChanged");
        assert_eq!(body["tracks"][0]["trackId"], "a1");
        assert!(frames.try_recv().is_err());
    });
}

#[test]
fn viewer_json_has_exactly_the_new_commands() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let viewer_json: Value = serde_json::from_str(
        &fs::read_to_string(manifest_dir.join("capabilities/viewer.json")).unwrap(),
    )
    .unwrap();
    let perms: BTreeSet<String> = viewer_json["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    for perm in [
        "allow-playback-seek",
        "allow-playback-set-rate",
        "allow-playback-set-volume",
        "allow-playback-switch-variant",
        "allow-playback-select-track",
        "allow-playback-pick-subtitle",
        "allow-playback-refresh-stream",
        "allow-playback-list-external-players",
        "allow-playback-launch-external",
        "allow-playback-set-fullscreen",
    ] {
        assert!(perms.contains(perm), "viewer.json missing {perm}");
    }
}

#[test]
fn fullscreen_only_for_own_window() {
    scenario(async {
        let (app, _frames, session_id, _fake, vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let a = open_viewer(&workspace, &session_id, "demo-video").await;
        let b = open_viewer(&workspace, &session_id, "demo-video-2").await;
        let win_a = window(&app, a["windowId"].as_str().unwrap());

        // Viewer A cannot toggle fullscreen for Viewer B's window.
        let err = invoke(
            &win_a,
            "playback_set_fullscreen",
            json!({ "input": { "playbackId": b["playbackId"], "windowId": b["windowId"], "generation": 1, "fullscreen": true, "expectedSessionId": session_id } }),
        )
        .await
        .unwrap_err();
        assert_eq!(err["code"], "stale_session");
        assert!(vw.fullscreen_calls.lock().unwrap().is_empty());

        let ok = invoke(
            &win_a,
            "playback_set_fullscreen",
            json!({ "input": { "playbackId": a["playbackId"], "windowId": a["windowId"], "generation": 1, "fullscreen": true, "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        assert_eq!(ok["fullscreen"], true);
        assert_eq!(
            *vw.fullscreen_calls.lock().unwrap(),
            vec![(a["windowId"].as_str().unwrap().to_owned(), true)]
        );
    });
}

#[test]
fn fullscreen_returns_actual_state() {
    scenario(async {
        let (app, _frames, session_id, _fake, vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let viewer = window(&app, opened["windowId"].as_str().unwrap());
        vw.refuse_fullscreen
            .store(true, std::sync::atomic::Ordering::Release);

        let res = invoke(
            &viewer,
            "playback_set_fullscreen",
            json!({ "input": { "playbackId": opened["playbackId"], "windowId": opened["windowId"], "generation": 1, "fullscreen": true, "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        assert_eq!(res["fullscreen"], false);
    });
}

#[test]
fn fullscreen_requires_session_and_triple() {
    scenario(async {
        let (app, _frames, session_id, _fake, vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let opened = open_viewer(&workspace, &session_id, "demo-video").await;
        let pid = opened["playbackId"].as_str().unwrap();
        let wid = opened["windowId"].as_str().unwrap();
        let viewer = window(&app, wid);

        let bad_sid = invoke(
            &viewer,
            "playback_set_fullscreen",
            json!({ "input": { "playbackId": pid, "windowId": wid, "generation": 1, "fullscreen": true, "expectedSessionId": "wrong" } }),
        )
        .await
        .unwrap_err();
        assert_eq!(bad_sid["code"], "session_changed");

        let bad_gen = invoke(
            &viewer,
            "playback_set_fullscreen",
            json!({ "input": { "playbackId": pid, "windowId": wid, "generation": 99, "fullscreen": true, "expectedSessionId": session_id } }),
        )
        .await
        .unwrap_err();
        assert_eq!(bad_gen["code"], "stale_session");
        assert!(vw.fullscreen_calls.lock().unwrap().is_empty());
    });
}
