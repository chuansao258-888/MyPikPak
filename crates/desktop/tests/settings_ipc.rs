#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::{Arc, Mutex};

use mypikpak_desktop::{
    ipc::export,
    platform::{
        credentials::FakeCredentialStore, secrets::InMemorySecretStore,
        wallpaper::WindowsWallpaperStore,
    },
    wiring::{AppState, SearchAssembly, SettingsAssembly, settings::InMemoryPreferenceStore},
};
use mypikpak_provider_fake::{
    auth::Account,
    settings::{
        FakeCliSwitchPort, FakeLoginItemPort, FakeMagnetProtocolPort, FakeNotificationPort,
        FakeProxyConsumer, FakeProxyTester, FakeUpdateFeed,
    },
};
use serde_json::{Value, json};
use tauri::{
    Manager, WebviewWindowBuilder,
    ipc::{CallbackFn, InvokeResponseBody},
    test::{INVOKE_KEY, MockRuntime, mock_builder},
    webview::InvokeRequest,
};

fn build_app(state: AppState) -> tauri::App<MockRuntime> {
    let builder = export::builder::<MockRuntime>();
    let app = mock_builder()
        .invoke_handler(builder.invoke_handler())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    app.manage(state);
    WebviewWindowBuilder::new(&app, "workspace", Default::default())
        .build()
        .unwrap();
    WebviewWindowBuilder::new(&app, "login", Default::default())
        .build()
        .unwrap();
    WebviewWindowBuilder::new(&app, "third", Default::default())
        .build()
        .unwrap();
    app
}

fn invoke(
    window: &tauri::WebviewWindow<MockRuntime>,
    cmd: &str,
    payload: Value,
) -> Result<Value, Value> {
    tauri::test::get_ipc_response(
        window,
        InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "http://tauri.localhost".parse().unwrap(),
            body: tauri::ipc::InvokeBody::Json(payload),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        },
    )
    .map(|resp| match resp {
        InvokeResponseBody::Json(json) => serde_json::from_str(&json).unwrap(),
        InvokeResponseBody::Raw(bytes) => serde_json::from_slice(&bytes).unwrap(),
    })
}

#[test]
fn settings_ipc_commands_enforce_window_and_redact_passwords_and_paths() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let img_path = dir.path().join("sample.png");
    std::fs::write(&img_path, b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR").unwrap();

    let picked = Arc::new(Mutex::new(Some(img_path.clone())));
    let picked_clone = picked.clone();
    let wallpaper_store = Arc::new(WindowsWallpaperStore::new(
        dir.path().to_path_buf(),
        Arc::new(move || {
            let next = picked_clone.lock().unwrap().take();
            Box::pin(async move { Ok(next) })
        }),
    ));
    let db_store = Arc::new(
        mypikpak_storage_sqlite::SqliteTransferStore::open(&dir.path().join("search.sqlite"))
            .unwrap(),
    );
    let state = runtime.block_on(async {
        AppState::with_settings_services(
            "settings-ipc-test".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            SearchAssembly::new(
                None,
                Some(db_store as Arc<dyn mypikpak_core::search::SearchIndexStore>),
                None,
            ),
            SettingsAssembly {
                store: Arc::new(InMemoryPreferenceStore::default()),
                secrets: Some(Arc::new(InMemorySecretStore::default())),
                login_item: Some(Arc::new(FakeLoginItemPort::default())),
                magnet_protocol: Some(Arc::new(FakeMagnetProtocolPort::default())),
                cli_switch: Some(Arc::new(FakeCliSwitchPort::default())),
                notifications: Some(Arc::new(FakeNotificationPort::default())),
                wallpaper: Some(wallpaper_store.clone()),
                proxy_tester: Some(Arc::new(FakeProxyTester::default())),
                proxy_consumer: Some(Arc::new(FakeProxyConsumer::default())),
                update_feed: Some(Arc::new(FakeUpdateFeed::default())),
            },
            Some(wallpaper_store),
            None,
        )
        .unwrap()
    });
    let sid = runtime
        .block_on(state.session.restore_or_get_session())
        .unwrap()
        .session
        .unwrap()
        .session_id;

    let app = build_app(state);
    let workspace = app.get_webview_window("workspace").unwrap();
    let login = app.get_webview_window("login").unwrap();
    let third = app.get_webview_window("third").unwrap();

    // Every settings command is workspace-only, and every command fences a stale session.
    let commands = [
        (
            "settings_get",
            json!({ "input": { "expectedSessionId": sid } }),
        ),
        (
            "settings_pick_wallpaper",
            json!({ "input": { "expectedSessionId": sid } }),
        ),
        (
            "settings_clear_cache",
            json!({ "input": { "expectedSessionId": sid } }),
        ),
        (
            "desktop_check_update",
            json!({ "input": { "expectedSessionId": sid } }),
        ),
        (
            "settings_update",
            json!({ "input": { "expectedSessionId": sid, "key": "network.proxy", "value": { "kind": "proxy", "value": { "mode": "system", "custom": null, "password": null, "clearPassword": false } } } }),
        ),
        (
            "settings_test_proxy",
            json!({ "input": { "expectedSessionId": sid, "proxy": { "mode": "system", "custom": null, "password": null, "clearPassword": false } } }),
        ),
    ];
    for (command, payload) in &commands {
        for denied_window in [&login, &third] {
            let denied = invoke(denied_window, command, payload.clone()).unwrap_err();
            assert_eq!(denied["code"], "permission_denied", "{command}");
        }
        let mut stale = payload.clone();
        stale["input"]["expectedSessionId"] = json!("stale-session");
        let denied = invoke(&workspace, command, stale).unwrap_err();
        assert_eq!(denied["code"], "session_changed", "{command}");
    }

    // Proxy test & save with password: password never echoed outbound.
    let test_res = invoke(
        &workspace,
        "settings_test_proxy",
        json!({
            "input": {
                "expectedSessionId": sid,
                "proxy": {
                    "mode": "custom",
                    "custom": { "protocol": "http", "host": "127.0.0.1", "port": 8080, "username": "u" },
                    "password": "super-secret-password",
                    "clearPassword": false
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(test_res["ok"], true);
    assert!(!test_res.to_string().contains("super-secret-password"));

    let update_res = invoke(
        &workspace,
        "settings_update",
        json!({
            "input": {
                "expectedSessionId": sid,
                "key": "network.proxy",
                "value": {
                    "kind": "proxy",
                    "value": {
                        "mode": "custom",
                        "custom": { "protocol": "http", "host": "127.0.0.1", "port": 8080, "username": "u" },
                        "password": "super-secret-password",
                        "clearPassword": false
                    }
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(update_res["status"], "applied");

    let snap = invoke(
        &workspace,
        "settings_get",
        json!({ "input": { "expectedSessionId": sid } }),
    )
    .unwrap();
    let snap_text = snap.to_string();
    assert!(!snap_text.contains("super-secret-password"));
    assert!(!snap_text.contains(&dir.path().to_string_lossy().to_string()));
    assert_eq!(snap["summary"]["proxyHasPassword"], true);

    // Wallpaper pick returns opaque token + previewUrl without filesystem path.
    let pick_res = invoke(
        &workspace,
        "settings_pick_wallpaper",
        json!({ "input": { "expectedSessionId": sid } }),
    )
    .unwrap();
    assert_eq!(pick_res["cancelled"], false);
    let expected_prefix = if cfg!(windows) {
        "http://mypikpak-wallpaper.localhost/"
    } else {
        "mypikpak-wallpaper://localhost/"
    };
    assert!(
        pick_res["previewUrl"]
            .as_str()
            .unwrap()
            .starts_with(expected_prefix)
    );
    assert!(
        !pick_res
            .to_string()
            .contains(&dir.path().to_string_lossy().to_string())
    );

    // Save custom wallpaper and verify settings_get also includes previewUrl and loginItemState.
    let save_wp = invoke(
        &workspace,
        "settings_update",
        json!({
            "input": {
                "expectedSessionId": sid,
                "key": "appearance.wallpaper",
                "value": {
                    "kind": "wallpaper",
                    "value": {
                        "kind": "custom",
                        "token": pick_res["token"],
                        "display_name": pick_res["displayName"]
                    }
                }
            }
        }),
    )
    .unwrap();
    assert_eq!(save_wp["status"], "applied");

    let snap_after = invoke(
        &workspace,
        "settings_get",
        json!({ "input": { "expectedSessionId": sid } }),
    )
    .unwrap();
    assert_eq!(snap_after["summary"]["loginItemState"], "disabled");
    // MAG-1E: the DTO carries the protocol state next to the login item and a
    // bool row for the new device-scoped key.
    assert_eq!(snap_after["summary"]["magnetProtocolState"], "disabled");
    let magnet_protocol_entry = snap_after["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["key"] == "desktop.magnet_protocol")
        .expect("settings_get exposes desktop.magnet_protocol");
    assert_eq!(magnet_protocol_entry["value"]["kind"], "bool");
    assert_eq!(magnet_protocol_entry["value"]["value"], false);
    let wp_entry = snap_after["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["key"] == "appearance.wallpaper")
        .unwrap();
    assert_eq!(
        wp_entry["value"]["value"]["previewUrl"],
        pick_res["previewUrl"]
    );

    // Cancel returns cancelled: true.
    let cancel_res = invoke(
        &workspace,
        "settings_pick_wallpaper",
        json!({ "input": { "expectedSessionId": sid } }),
    )
    .unwrap();
    assert_eq!(cancel_res["cancelled"], true);

    // Update check and clear cache.
    let upd = invoke(
        &workspace,
        "desktop_check_update",
        json!({ "input": { "expectedSessionId": sid } }),
    )
    .unwrap();
    assert_eq!(upd["status"], "up_to_date");

    let cleared = invoke(
        &workspace,
        "settings_clear_cache",
        json!({ "input": { "expectedSessionId": sid } }),
    )
    .unwrap();
    assert_eq!(cleared["cleared"], true);
}

#[test]
fn lc112_the_viewer_window_may_not_set_a_wallpaper() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let wallpaper_store = Arc::new(WindowsWallpaperStore::with_disabled_picker(
        dir.path().to_path_buf(),
    ));
    let state = runtime.block_on(async {
        AppState::with_settings_services(
            "settings-wallpaper-scope-test".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            SearchAssembly::new(None, None, None),
            SettingsAssembly {
                store: Arc::new(InMemoryPreferenceStore::default()),
                secrets: Some(Arc::new(InMemorySecretStore::default())),
                login_item: Some(Arc::new(FakeLoginItemPort::default())),
                magnet_protocol: Some(Arc::new(FakeMagnetProtocolPort::default())),
                cli_switch: Some(Arc::new(FakeCliSwitchPort::default())),
                notifications: Some(Arc::new(FakeNotificationPort::default())),
                wallpaper: Some(wallpaper_store.clone()),
                proxy_tester: Some(Arc::new(FakeProxyTester::default())),
                proxy_consumer: Some(Arc::new(FakeProxyConsumer::default())),
                update_feed: Some(Arc::new(FakeUpdateFeed::default())),
            },
            Some(wallpaper_store),
            None,
        )
        .unwrap()
    });
    let sid = runtime
        .block_on(state.session.restore_or_get_session())
        .unwrap()
        .session
        .unwrap()
        .session_id;

    let app = build_app(state);
    WebviewWindowBuilder::new(&app, "viewer", Default::default())
        .build()
        .unwrap();
    WebviewWindowBuilder::new(&app, "viewer-1", Default::default())
        .build()
        .unwrap();
    let payload = json!({
        "input": {
            "expectedSessionId": sid,
            "entryId": "entry-1"
        }
    });
    for label in ["viewer", "viewer-1", "login", "third"] {
        let window = app.get_webview_window(label).unwrap();
        let denied = invoke(&window, "settings_wallpaper_from_entry", payload.clone()).unwrap_err();
        assert_eq!(denied["code"], "permission_denied", "{label}");
    }

    let workspace = app.get_webview_window("workspace").unwrap();
    let stale = invoke(
        &workspace,
        "settings_wallpaper_from_entry",
        json!({
            "input": {
                "expectedSessionId": "stale-session",
                "entryId": "entry-1"
            }
        }),
    )
    .unwrap_err();
    assert_eq!(stale["code"], "session_changed");
}
