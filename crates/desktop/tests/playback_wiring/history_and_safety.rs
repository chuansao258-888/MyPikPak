use mypikpak_core::{playback::STREAM_RESOLVE_OPERATION, settings::PreferenceStore};
use mypikpak_domain::settings::{PreferenceKey, PreferenceScope};
use mypikpak_provider_fake::playback::PlaybackScenario;

use super::kit::*;
use crate::ipc_common::*;

#[test]
fn history_commands_round_trip_and_fence() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();

        // HS-01 / FB-1c: image opens never enter play history (server TYPE_PLAY is video only).
        let _opened = open_viewer(&workspace, &session_id, "demo-image").await;

        let listed = invoke(
            &workspace,
            "play_history_list",
            json!({ "input": { "filter": "all", "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        assert_eq!(listed["entries"].as_array().unwrap().len(), 0);

        // Wrong session is fenced.
        let err = invoke(
            &workspace,
            "play_history_list",
            json!({ "input": { "filter": "all", "expectedSessionId": "wrong-session" } }),
        )
        .await
        .expect_err("wrong session must fail");
        assert_eq!(err["code"], "session_changed");

        let token_res = invoke(
            &workspace,
            "play_history_issue_clear_token",
            json!({ "input": { "scope": "all", "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        assert_eq!(token_res["affectedCount"], 0);
        let token = token_res["token"].as_str().unwrap().to_owned();

        let cleared = invoke(
            &workspace,
            "play_history_clear",
            json!({ "input": { "scope": "all", "token": token, "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        assert!(cleared["entries"].as_array().unwrap().is_empty());
        assert_eq!(cleared["historyClearEpoch"], 1);
    });
}

#[test]
fn clear_token_replay_is_confirmation_invalidated() {
    scenario(async {
        let (app, _frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let _opened = open_viewer(&workspace, &session_id, "demo-image").await;

        let token_res = invoke(
            &workspace,
            "play_history_issue_clear_token",
            json!({ "input": { "scope": "all", "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        let token = token_res["token"].as_str().unwrap().to_owned();

        // First clear consumes token.
        invoke(
            &workspace,
            "play_history_clear",
            json!({ "input": { "scope": "all", "token": token, "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();

        // Replaying the same token returns confirmation_invalidated.
        let err = invoke(
            &workspace,
            "play_history_clear",
            json!({ "input": { "scope": "all", "token": token, "expectedSessionId": session_id } }),
        )
        .await
        .expect_err("replay must fail");
        assert_eq!(err["code"], "confirmation_invalidated");
    });
}

#[test]
fn history_preferences_round_trip_and_recover_unknown_values() {
    scenario(async {
        let (app, _frames, session_id, sqlite, _dir) = build_settings_app_with_sqlite().await;
        let workspace = app.get_webview_window("workspace").unwrap();

        // Round-trip valid values via settings_update -> settings_get.
        invoke(
            &workspace,
            "settings_update",
            json!({
                "input": {
                    "expectedSessionId": session_id,
                    "key": "history.view_mode",
                    "value": { "kind": "text", "value": "grid" }
                }
            }),
        )
        .await
        .unwrap();
        invoke(
            &workspace,
            "settings_update",
            json!({
                "input": {
                    "expectedSessionId": session_id,
                    "key": "history.filter",
                    "value": { "kind": "text", "value": "resumable" }
                }
            }),
        )
        .await
        .unwrap();

        let snap = invoke(
            &workspace,
            "settings_get",
            json!({ "input": { "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        let entries = snap["entries"].as_array().unwrap();
        let find_val = |k: &str| {
            entries.iter().find(|e| e["key"] == k).unwrap()["value"]["value"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        assert_eq!(find_val("history.view_mode"), "grid");
        assert_eq!(find_val("history.filter"), "resumable");

        // Unknown values in storage fall back to defaults and appear in recoveredKeys.
        sqlite
            .put(
                &PreferenceScope::Device,
                PreferenceKey::HistoryViewMode,
                &mypikpak_domain::settings::StoredPreferenceValue::Text("carousel".into()),
                1,
                1000,
            )
            .unwrap();
        sqlite
            .put(
                &PreferenceScope::Device,
                PreferenceKey::HistoryFilter,
                &mypikpak_domain::settings::StoredPreferenceValue::Text("bogus".into()),
                1,
                1000,
            )
            .unwrap();

        let recovered_snap = invoke(
            &workspace,
            "settings_get",
            json!({ "input": { "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        let recovered: Vec<String> = recovered_snap["recoveredKeys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        assert!(recovered.contains(&"history.view_mode".to_owned()));
        assert!(recovered.contains(&"history.filter".to_owned()));
        let entries2 = recovered_snap["entries"].as_array().unwrap();
        let find_val2 = |k: &str| {
            entries2.iter().find(|e| e["key"] == k).unwrap()["value"]["value"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        assert_eq!(find_val2("history.view_mode"), "list");
        assert_eq!(find_val2("history.filter"), "all");
    });
}

#[tokio::test]
async fn production_assembly_has_no_playback_capability() {
    let state = AppState::with_playback_services(
        "prod-check".into(),
        Some(Arc::new(FakeAuth::default())),
        Arc::new(mypikpak_desktop::platform::credentials::FakeCredentialStore::default()),
        None,
        mypikpak_desktop::wiring::PlaybackAssembly::disabled(None),
    )
    .unwrap();
    let snap = state.capability_snapshot();
    let stream_resolve = snap
        .operations
        .iter()
        .find(|op| op.operation_id.0 == STREAM_RESOLVE_OPERATION)
        .unwrap();
    assert!(!stream_resolve.enabled);

    // Dev assembly without a fake playback scenario also keeps playback disabled.
    let dev_no_scenario = AppState::with_playback_services(
        "dev-no-scenario".into(),
        Some(Arc::new(FakeAuth::default())),
        Arc::new(mypikpak_desktop::platform::credentials::FakeCredentialStore::default()),
        Some(Arc::new(mypikpak_provider_fake::drive::FakeDrive::default())),
        mypikpak_desktop::wiring::PlaybackAssembly::disabled(None),
    )
    .unwrap();
    let dev_snap = dev_no_scenario.capability_snapshot();
    assert!(
        !dev_snap
            .operations
            .iter()
            .find(|op| op.operation_id.0 == STREAM_RESOLVE_OPERATION)
            .unwrap()
            .enabled
    );
}

#[test]
fn dto_snapshots_contain_no_url_path_or_grant() {
    scenario(async {
        let (app, mut frames, session_id, _fake_pb, _vw, _dir) =
            build_playback_app(PlaybackScenario::ImageOk).await;
        let workspace = app.get_webview_window("workspace").unwrap();
        invoke(
            &workspace,
            "workspace_feedback",
            json!({ "input": { "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:60" }),
        )
        .await
        .unwrap();

        let opened = open_viewer(&workspace, &session_id, "demo-image").await;
        let viewer = window(&app, opened["windowId"].as_str().unwrap());
        let boot = invoke(&viewer, "playback_bootstrap", json!({}))
            .await
            .unwrap();
        let history = invoke(
            &workspace,
            "play_history_list",
            json!({ "input": { "filter": "all", "expectedSessionId": session_id } }),
        )
        .await
        .unwrap();
        invoke(
            &viewer,
            "playback_request_host_action",
            json!({
                "input": {
                    "playbackId": opened["playbackId"],
                    "windowId": opened["windowId"],
                    "generation": 1,
                    "action": "showDetails",
                    "expectedSessionId": session_id
                }
            }),
        )
        .await
        .unwrap();
        let (_lbl, _idx, feedback) = frame(&mut frames, 60).await;

        for payload in [opened, boot, history, feedback] {
            let text = payload.to_string();
            assert!(!text.contains("grant"), "grant leaked in {text}");
            assert!(!text.contains("C:\\"), "path leaked in {text}");
            assert!(!text.contains("http://"), "url leaked in {text}");
            assert!(!text.contains("https://"), "url leaked in {text}");
        }
    });
}
