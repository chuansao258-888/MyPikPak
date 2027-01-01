#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
use std::sync::Arc;

use mypikpak_desktop::{
    ipc::{dto::SessionProjectionDto, export},
    platform::credentials::FakeCredentialStore,
    wiring::{AppState, SearchAssembly, SettingsAssembly, settings::InMemoryPreferenceStore},
};
use mypikpak_provider_fake::{
    account::{FakeAccountRemote, FakeAccountScenario},
    auth::Account,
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
fn account_ipc_returns_masked_summary_and_signed_out_reason_on_logout() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let fake_remote = Arc::new(FakeAccountRemote::default());
    fake_remote.set_scenario("acc-a", FakeAccountScenario::AllValues);

    let state = runtime.block_on(async {
        AppState::with_settings_services(
            "account-ipc-test".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            SearchAssembly::new(None, None, None),
            SettingsAssembly {
                store: Arc::new(InMemoryPreferenceStore::default()),
                secrets: None,
                login_item: None,
                magnet_protocol: None,
                cli_switch: None,
                notifications: None,
                wallpaper: None,
                proxy_tester: None,
                proxy_consumer: None,
                update_feed: None,
            },
            None,
            Some(fake_remote),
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

    let denied = invoke(
        &login,
        "account_get_security_summary",
        json!({ "input": { "expectedSessionId": sid } }),
    )
    .unwrap_err();
    assert_eq!(denied["code"], "permission_denied");

    let summary = invoke(
        &workspace,
        "account_get_security_summary",
        json!({ "input": { "expectedSessionId": sid } }),
    )
    .unwrap();
    assert_eq!(summary["summaryAvailable"], true);
    assert_eq!(summary["emailMasked"], "s***@example.com");
    assert_eq!(summary["phoneMasked"], "***42");
    assert!(!summary.to_string().contains("synthetic@example.com"));
    assert!(!summary.to_string().contains("+8613800138042"));

    let stale = invoke(
        &workspace,
        "account_get_security_summary",
        json!({ "input": { "expectedSessionId": "stale-session" } }),
    )
    .unwrap_err();
    assert_eq!(stale["code"], "session_changed");

    // Explicit logout sets signedOutReason = "explicit_logout" in SessionProjectionDto.
    invoke(
        &workspace,
        "session_logout",
        json!({ "input": { "expectedSessionId": sid } }),
    )
    .unwrap();

    let proj = invoke(&login, "session_get", json!({})).unwrap();
    assert_eq!(proj["signedOutReason"], "explicit_logout");
    let _ = std::mem::size_of::<SessionProjectionDto>();
}
