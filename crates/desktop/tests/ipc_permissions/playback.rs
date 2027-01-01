use std::{collections::BTreeSet, fs, path::Path};

use serde_json::Value;

use crate::ipc_common::*;

async fn setup_playback_app() -> (tauri::App<MockRuntime>, Frames, String) {
    let (app, frames) = assemble(
        Arc::new(FakeAuth::default()),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        true,
    );
    let workspace = window(&app, "workspace");
    let session = invoke(&workspace, "session_get", json!({})).await.unwrap();
    let session_id = session["session"]["sessionId"].as_str().unwrap().to_owned();
    (app, frames, session_id)
}

#[test]
fn viewer_label_grammar() {
    let cases = [
        ("viewer", true),
        ("viewer-1", true),
        ("viewer-a", true),
        ("viewer-0f9a", true),
        ("viewer-abc-123-xyz", true),
        ("viewer-", false),
        ("viewer-a-", false),
        ("viewer--x", false),
        ("viewer_1", false),
        ("viewer-A", false),
        ("myviewer-1", false),
        ("workspace", false),
        ("login", false),
        ("", false),
        ("viewer-1/../../etc", false),
    ];
    for (label, allowed) in cases {
        let res = access::require_viewer_window(label);
        assert_eq!(res.is_ok(), allowed, "label={label:?}");
    }
}

#[test]
fn viewer_commands_reject_workspace_and_lookalike_labels() {
    scenario(async {
        let (app, _frames, session_id) = setup_playback_app().await;
        let workspace = app.get_webview_window("workspace").unwrap();
        let lookalike_dash = window(&app, "viewer-");
        let lookalike_upper = window(&app, "viewer-A");
        let lookalike_double = window(&app, "viewer--x");
        let lookalike_under = window(&app, "viewer_1");
        let lookalike_prefix = window(&app, "myviewer-1");

        let bad_windows = [
            &workspace,
            &lookalike_dash,
            &lookalike_upper,
            &lookalike_double,
            &lookalike_under,
            &lookalike_prefix,
        ];

        let viewer_cmds: Vec<(&str, Value)> = vec![
            ("playback_bootstrap", json!({})),
            // VWR-B17 / PV2-P02: the ready carries this attempt's token.
            (
                "playback_viewer_ready",
                json!({ "input": { "attempt": 1 } }),
            ),
            (
                "playback_control",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "action": { "kind": "play" }, "expectedSessionId": session_id } }),
            ),
            (
                "playback_read_image",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "expectedSessionId": session_id } }),
            ),
            (
                "playback_read_text",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "expectedSessionId": session_id } }),
            ),
            (
                "playback_read_thumbnail",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "entryId": "e-1", "expectedSessionId": session_id } }),
            ),
            (
                "playback_release_media",
                json!({ "input": { "url": "http://mypikpak-media.localhost/0", "expectedSessionId": session_id } }),
            ),
            (
                "playback_fit_window",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "width": 1920, "height": 1080, "expectedSessionId": session_id } }),
            ),
            (
                "playback_request_host_action",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "action": "share", "expectedSessionId": session_id } }),
            ),
            (
                "playback_close",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "expectedSessionId": session_id } }),
            ),
            ("playback_close_window", json!({})),
            (
                "subtitle_ai_subscribe",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "expectedSessionId": session_id }, "onState": "__CHANNEL__:1" }),
            ),
            (
                "subtitle_ai_start",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "expectedSessionId": session_id, "sourceLang": null, "targetLang": "zh", "ignoreBattery": false } }),
            ),
            (
                "subtitle_ai_stop",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "expectedSessionId": session_id } }),
            ),
            (
                "subtitle_ai_retry",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "expectedSessionId": session_id } }),
            ),
            (
                "subtitle_ai_download",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "expectedSessionId": session_id, "folderGrant": null, "thenStart": null } }),
            ),
            (
                "subtitle_ai_download_cancel",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "expectedSessionId": session_id } }),
            ),
            (
                "subtitle_ai_pick_file",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "expectedSessionId": session_id } }),
            ),
            (
                "subtitle_ai_pick_folder",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "expectedSessionId": session_id } }),
            ),
            (
                "playback_event",
                json!({ "input": { "playbackId": "p-1", "windowId": "viewer-1", "generation": 1, "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:1" }),
            ),
        ];

        for win in bad_windows {
            for (cmd, body) in &viewer_cmds {
                let err = invoke(win, cmd, body.clone())
                    .await
                    .expect_err("must reject");
                if win.label() == "workspace" {
                    acl_denied(cmd, err);
                } else {
                    // Lookalike windows are not in viewer-* capability or fail require_viewer_window.
                    let denied = err.as_str().is_some_and(|s| s.contains("not allowed"))
                        || err.get("code").and_then(|c| c.as_str()) == Some("permission_denied");
                    assert!(denied, "cmd={cmd} label={} err={err}", win.label());
                }
            }
        }
    });
}

#[test]
fn workspace_commands_reject_viewer() {
    scenario(async {
        let (app, _frames, session_id) = setup_playback_app().await;
        let viewer = window(&app, "viewer-1");

        let workspace_cmds: Vec<(&str, Value)> = vec![
            (
                "playback_open",
                json!({ "input": { "entryId": "demo-image", "expectedSessionId": session_id } }),
            ),
            (
                "media_open_default_app",
                json!({ "input": { "entryId": "demo-doc", "expectedSessionId": session_id } }),
            ),
            (
                "subtitle_ai_run_stop",
                json!({ "input": { "runId": "run-1", "expectedSessionId": session_id } }),
            ),
            (
                "subtitle_ai_parts",
                json!({ "input": { "expectedSessionId": session_id } }),
            ),
            (
                "subtitle_ai_parts_delete",
                json!({ "input": { "expectedSessionId": session_id } }),
            ),
            (
                "play_history_list",
                json!({ "input": { "filter": "all", "expectedSessionId": session_id } }),
            ),
            (
                "play_history_snapshot",
                json!({ "input": { "filter": "all", "expectedSessionId": session_id } }),
            ),
            (
                "play_history_issue_clear_token",
                json!({ "input": { "scope": "all", "expectedSessionId": session_id } }),
            ),
            (
                "play_history_clear",
                json!({ "input": { "scope": "all", "token": "t", "expectedSessionId": session_id } }),
            ),
            (
                "play_history_delete",
                json!({ "input": { "entryIds": ["e-1"], "expectedSessionId": session_id } }),
            ),
            (
                "workspace_feedback",
                json!({ "input": { "expectedSessionId": session_id }, "onEvent": "__CHANNEL__:1" }),
            ),
            (
                "collection_delete_preview",
                json!({"input":{"expectedSessionId":session_id,"collectionId":"c"}}),
            ),
            (
                "collection_restore",
                json!({"input":{"expectedSessionId":session_id,"snapshot":{"root":{"id":"c","parentId":null,"name":"x","createdAt":1,"updatedAt":1},"descendants":[],"items":[]}}}),
            ),
            (
                "collection_move",
                json!({"input":{"expectedSessionId":session_id,"collectionId":"c","newParentId":null,"beforeId":null}}),
            ),
        ];

        for (cmd, body) in workspace_cmds {
            let err = invoke(&viewer, cmd, body).await.expect_err("must reject");
            acl_denied(cmd, err);
        }
    });
}

#[test]
fn capabilities_files_match_the_command_list() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let viewer_json: Value = serde_json::from_str(
        &fs::read_to_string(manifest_dir.join("capabilities/viewer.json")).unwrap(),
    )
    .unwrap();
    let workspace_json: Value = serde_json::from_str(
        &fs::read_to_string(manifest_dir.join("capabilities/workspace.json")).unwrap(),
    )
    .unwrap();
    let tauri_conf: Value =
        serde_json::from_str(&fs::read_to_string(manifest_dir.join("tauri.conf.json")).unwrap())
            .unwrap();

    assert_eq!(viewer_json["identifier"], "viewer");
    assert_eq!(
        viewer_json["windows"],
        serde_json::json!(["viewer", "viewer-*"])
    );
    let viewer_perms: BTreeSet<String> = viewer_json["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    let expected_viewer: BTreeSet<String> = [
        "allow-playback-bootstrap",
        "allow-playback-viewer-ready",
        "allow-playback-control",
        "allow-playback-read-image",
        "allow-playback-read-text",
        "allow-playback-read-thumbnail",
        "allow-playback-release-media",
        "allow-playback-fit-window",
        "allow-playback-request-host-action",
        "allow-playback-close",
        "allow-playback-close-window",
        "allow-playback-event",
        "allow-playback-seek",
        "allow-playback-set-rate",
        "allow-playback-set-volume",
        "allow-playback-switch-variant",
        "allow-playback-select-track",
        "allow-playback-pick-subtitle",
        "allow-playback-list-server-subtitles",
        "allow-playback-load-server-subtitle",
        "allow-playback-subtitle-candidates",
        "allow-playback-select-subtitle-candidate",
        "allow-subtitle-ai-subscribe",
        "allow-subtitle-ai-start",
        "allow-subtitle-ai-stop",
        "allow-subtitle-ai-retry",
        "allow-subtitle-ai-download",
        "allow-subtitle-ai-download-cancel",
        "allow-subtitle-ai-pick-file",
        "allow-subtitle-ai-pick-folder",
        "allow-playback-refresh-stream",
        "allow-playback-list-external-players",
        "allow-playback-launch-external",
        "allow-playback-set-fullscreen",
        "allow-diagnostics-log-ui",
        "core:event:allow-listen",
        "core:event:allow-unlisten",
        "core:window:allow-minimize",
        "core:window:allow-start-dragging",
        "core:window:allow-toggle-maximize",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(viewer_perms, expected_viewer);

    // Viewer must never contain drive/share/transfer/settings/play_history or unapproved core:window permissions.
    let allowed_viewer_window_perms = [
        "core:window:allow-minimize",
        "core:window:allow-start-dragging",
        "core:window:allow-toggle-maximize",
    ];
    for perm in &viewer_perms {
        let forbidden_window_perm = perm.starts_with("core:window:")
            && !allowed_viewer_window_perms.contains(&perm.as_str());
        assert!(
            !perm.starts_with("allow-drive-")
                && !perm.starts_with("allow-share-")
                && !perm.starts_with("allow-transfer-")
                && !perm.starts_with("allow-settings-")
                && !perm.starts_with("allow-play-history-")
                && !forbidden_window_perm,
            "forbidden viewer permission: {perm}"
        );
    }

    let workspace_perms: BTreeSet<String> = workspace_json["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    for required in [
        "allow-playback-open",
        "allow-subtitle-ai-run-stop",
        "allow-subtitle-ai-parts",
        "allow-subtitle-ai-parts-delete",
        "allow-media-open-default-app",
        "allow-play-history-list",
        "allow-play-history-snapshot",
        "allow-drive-subscribe-changes",
        "allow-drive-force-sync",
        "allow-play-history-issue-clear-token",
        "allow-play-history-clear",
        "allow-play-history-delete",
        "allow-workspace-feedback",
        "allow-drive-thumbnail-handles",
        "allow-drive-cancel-thumbnails",
        "allow-collection-restore",
        "allow-collection-delete-preview",
        "allow-collection-work-cover-image",
    ] {
        assert!(workspace_perms.contains(required), "missing {required}");
    }

    let caps = tauri_conf["app"]["security"]["capabilities"]
        .as_array()
        .unwrap();
    assert!(caps.iter().any(|v| v == "viewer"));
    let csp = tauri_conf["app"]["security"]["csp"].as_str().unwrap();
    assert!(csp.contains("http://mypikpak-media.localhost"));
    assert!(csp.contains("mypikpak-media:"));
    assert!(csp.contains("http://mypikpak-thumb.localhost"));
    assert!(csp.contains("mypikpak-thumb:"));
}

#[test]
fn bindings_are_current() {
    let dir = std::env::temp_dir().join(format!("mypikpak-bindings-check-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let tmp = dir.join("bindings.ts");
    export::export(&tmp).unwrap();
    let generated = fs::read_to_string(&tmp).unwrap().replace("\r\n", "\n");
    let _ = fs::remove_file(&tmp);
    let _ = fs::remove_dir(&dir);
    let checked_out = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/ipc/generated/bindings.ts"),
    )
    .unwrap()
    .replace("\r\n", "\n");
    assert_eq!(generated, checked_out, "bindings.ts must be up to date");
}

/// THC-S14 (amended THC-B08): CSP grants the renderer exactly the signed
/// thumbnail CDN hosts — `https://*.mypikpak.com` — and nothing broader.
#[test]
fn thc_s14_csp_img_src_allows_pikpak_cdn_and_nothing_broader() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let tauri_conf: Value =
        serde_json::from_str(&fs::read_to_string(manifest_dir.join("tauri.conf.json")).unwrap())
            .unwrap();
    let csp = tauri_conf["app"]["security"]["csp"].as_str().unwrap();
    let img_src = csp
        .split(';')
        .map(str::trim)
        .find(|directive| directive.starts_with("img-src"))
        .expect("img-src directive");
    let tokens: Vec<&str> = img_src.split_whitespace().collect();
    assert!(
        tokens.contains(&"https://*.mypikpak.com"),
        "direct grid tiles need the signed thumbnail CDN in img-src: {img_src}"
    );
    // The pre-S14 local sources stay.
    for required in [
        "'self'",
        "http://mypikpak-thumb.localhost",
        "mypikpak-thumb:",
    ] {
        assert!(tokens.contains(&required), "img-src lost {required}");
    }
    // Nothing broader anywhere in the directive.
    for token in tokens.iter().skip(1) {
        let token: &str = token;
        assert!(
            token == "'self'"
                || token == "data:"
                || token.starts_with("http://mypikpak-")
                || (token.starts_with("mypikpak-") && token.ends_with(':'))
                || token == "https://*.mypikpak.com",
            "img-src carries an unapproved source: {token}"
        );
    }
}
