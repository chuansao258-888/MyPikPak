use mypikpak_desktop::windows::viewer::{WindowFitInput, compute_fit_logical_size};
use mypikpak_provider_fake::playback::PlaybackScenario;

use super::kit::*;

#[test]
fn compute_fit_logical_size_table() {
    let cases = [
        // (name, input, expected)
        (
            "landscape_dpi_1",
            WindowFitInput {
                current_physical_width: 1320,
                current_physical_height: 860,
                scale_factor: 1.0,
                work_area_physical_width: 1920,
                work_area_physical_height: 1080,
                media_width: 1920,
                media_height: 1080,
            },
            Some((1320.0, 743.0)),
        ),
        (
            "portrait_dpi_1_5_clamped_to_work_area",
            WindowFitInput {
                current_physical_width: 1980,
                current_physical_height: 1290,
                scale_factor: 1.5,
                work_area_physical_width: 1920,
                work_area_physical_height: 1500,
                media_width: 1080,
                media_height: 1920,
            },
            // Logical long edge = 1320, work_area max_h = 1000 -> clamped h=1000, w=563
            Some((563.0, 1000.0)),
        ),
        (
            "landscape_dpi_2_0_minimum_480",
            WindowFitInput {
                current_physical_width: 2640,
                current_physical_height: 1720,
                scale_factor: 2.0,
                work_area_physical_width: 3840,
                work_area_physical_height: 2160,
                media_width: 4000,
                media_height: 1000,
            },
            // 1320 * (1000/4000) = 330 -> clamped to minimum 480
            Some((1320.0, 480.0)),
        ),
        (
            "zero_media_rejected",
            WindowFitInput {
                current_physical_width: 1320,
                current_physical_height: 860,
                scale_factor: 1.0,
                work_area_physical_width: 1920,
                work_area_physical_height: 1080,
                media_width: 0,
                media_height: 1080,
            },
            None,
        ),
    ];
    for (name, input, expected) in cases {
        assert_eq!(compute_fit_logical_size(input), expected, "case={name}");
    }
}

#[test]
fn playback_fit_window_round_trip_and_keep_long_edge_only_emits() {
    scenario(async {
        let (app, mut frames, session_id, _fake_pb, viewer_windows, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        invoke(
            &workspace,
            "workspace_feedback",
            json!({ "input": { "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:40" }),
        )
        .await
        .unwrap();

        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let win_id = opened["windowId"].as_str().unwrap().to_owned();
        let viewer = window(&app, &win_id);

        // KeepLongEdge only emits the event to the viewer and does not resize.
        invoke(
            &viewer,
            "playback_event",
            json!({ "input": { "playbackId": opened["playbackId"], "windowId": win_id, "generation": 1, "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:41" }),
        )
        .await
        .unwrap();
        let res = invoke(
            &viewer,
            "playback_request_host_action",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": win_id,
                    "generation": 1,
                    "action": { "keepLongEdge": true },
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(res["accepted"], true);
        assert_eq!(res["route"], "viewer");
        assert!(viewer_windows.last_resize().is_none());
        let (_lbl, _idx, ev) = frame(&mut frames, 41).await;
        assert_eq!(ev["kind"]["keepLongEdge"]["keep"], true);
        assert!(frames.try_recv().is_err());

        // playback_fit_window performs the actual resize.
        let fit = invoke(
            &viewer,
            "playback_fit_window",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": win_id,
                    "generation": 1,
                    "width": 1920,
                    "height": 1080,
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(fit["width"], 1320);
        assert_eq!(fit["height"], 743);
        assert_eq!(
            viewer_windows.last_resize(),
            Some((win_id, (1320.0, 743.0)))
        );
    });
}

#[test]
fn default_app_open_is_local() {
    scenario(async {
        let (app, mut frames, session_id, fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        invoke(
            &workspace,
            "workspace_feedback",
            json!({ "input": { "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:50" }),
        )
        .await
        .unwrap();

        let res = invoke(
            &workspace,
            "media_open_default_app",
            json!({ "input": { "entryId": "doc-1", "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        assert_eq!(res, json!({ "opened": true }));
        assert_eq!(fake_pb.counts().default_app, 1);
        assert_eq!(fake_pb.counts().resolve, 0);
        assert_eq!(fake_pb.counts().entry, 0);

        let (label, _idx, body) = frame(&mut frames, 50).await;
        assert_eq!(label, "workspace");
        assert_eq!(body["kind"], "default_app_opened");
    });
}
