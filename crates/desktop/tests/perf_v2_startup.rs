#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! PERF-V2 Part 2 (DSK-START-01): the app starts with no white window.
//! Both main windows are built hidden with a native background matching the
//! page's first paint, and `window_main_ready` (PV2-P06) is granted only to
//! the login/workspace capability with caller-label validation.

#[allow(unused)]
#[path = "ipc_common/mod.rs"]
mod ipc_common;

use std::{fs, path::Path};

use ipc_common::{acl_denied, assemble, invoke, scenario, window};
use mypikpak_desktop::platform::credentials::FakeCredentialStore;
use mypikpak_desktop::{
    ipc::export,
    windows::workspace,
    wiring::{AppState, startup},
};
use mypikpak_provider_fake::auth::FakeAuth;
use serde_json::{Value, json};
use std::sync::Arc;
use tauri::{LogicalSize, Manager, test::mock_builder};

fn manifest_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn conf_windows(name: &str) -> Vec<Value> {
    let content = fs::read_to_string(manifest_dir().join(name)).unwrap();
    let json: Value = serde_json::from_str(&content).unwrap();
    json["app"]["windows"].as_array().unwrap().clone()
}

fn window_conf<'a>(windows: &'a [Value], label: &str) -> &'a Value {
    windows
        .iter()
        .find(|w| w["label"] == label)
        .unwrap_or_else(|| panic!("no {label} window"))
}

fn is_non_white(color: &Value) -> bool {
    match color {
        Value::String(hex) => {
            let digits = hex.trim_start_matches('#').to_lowercase();
            let rgb = match digits.len() {
                3 => {
                    let r = u8::from_str_radix(&digits[0..1], 16).unwrap() * 17;
                    let g = u8::from_str_radix(&digits[1..2], 16).unwrap() * 17;
                    let b = u8::from_str_radix(&digits[2..3], 16).unwrap() * 17;
                    (r, g, b)
                }
                6 | 8 => (
                    u8::from_str_radix(&digits[0..2], 16).unwrap(),
                    u8::from_str_radix(&digits[2..4], 16).unwrap(),
                    u8::from_str_radix(&digits[4..6], 16).unwrap(),
                ),
                _ => panic!("unexpected background color {hex}"),
            };
            rgb != (255, 255, 255)
        }
        Value::Array(parts) => {
            let parts: Vec<u64> = parts.iter().map(|v| v.as_u64().unwrap()).collect();
            (parts[0], parts[1], parts[2]) != (255, 255, 255)
        }
        other => panic!("unexpected background color {other}"),
    }
}

// Part 2: `login` must be built hidden (only the commit loop / ready signal
// shows it), and both main windows must carry a non-white native background
// equal to the page first paint, in BOTH conf files.
#[test]
fn login_window_not_visible_at_build() {
    for name in ["tauri.conf.json", "tauri.release.conf.json"] {
        let windows = conf_windows(name);
        for label in ["login", "workspace"] {
            let conf = window_conf(&windows, label);
            assert_eq!(
                conf["visible"],
                Value::Bool(false),
                "{name}: {label} must be created hidden (DSK-START-01)"
            );
            assert!(
                conf["backgroundColor"] != Value::Null && is_non_white(&conf["backgroundColor"]),
                "{name}: {label} needs a non-white native background (DSK-START-01)"
            );
        }
    }
}

// DSK-START-01: every first-paint background is the page's wall colour
// (#e7ecf1, tokens.css --color-wall-solid), never WebView2's white default.
#[test]
fn startup_backgrounds_match_the_page_first_paint() {
    let tokens =
        fs::read_to_string(manifest_dir().join("../../ui/src/components/styles/tokens.css"))
            .unwrap();
    assert!(tokens.contains("--color-wall-solid: #e7ecf1"));
    for name in ["tauri.conf.json", "tauri.release.conf.json"] {
        for window in conf_windows(name) {
            assert_eq!(window["backgroundColor"], "#e7ecf1", "{name}");
        }
    }
}

// PV2-P06: `window_main_ready` is granted only to the login/workspace
// capability; viewer windows are rejected.
#[test]
fn window_main_ready_is_main_windows_only() {
    scenario(async {
        let (app, _frames) = assemble(
            Arc::new(FakeAuth::default()),
            Arc::new(FakeCredentialStore::new(None)),
            true,
        );
        let login = window(&app, "login");
        invoke(&login, "window_main_ready", json!({}))
            .await
            .expect("login may report its first paint");
        let workspace = window(&app, "workspace");
        invoke(&workspace, "window_main_ready", json!({}))
            .await
            .expect("workspace may report its first paint");

        let viewer = window(&app, "viewer-1");
        let err = invoke(&viewer, "window_main_ready", json!({}))
            .await
            .expect_err("viewers must not report a main paint");
        acl_denied("window_main_ready", err);
    });
}

// The command's caller validation is the second lock even if the capability
// files are edited: only the two main labels map through.
#[test]
fn window_main_ready_caller_validation_rejects_other_labels() {
    use mypikpak_desktop::ipc::access;
    assert!(access::require_window("login", &["login", "workspace"]).is_ok());
    assert!(access::require_window("workspace", &["login", "workspace"]).is_ok());
    for other in ["viewer-1", "main", "login-2", ""] {
        assert!(
            access::require_window(other, &["login", "workspace"]).is_err(),
            "{other}"
        );
    }
}

// PV2-P04: `workspace::activate` must not show a main window before the
// initial presentation; after it, activation behaves as before. The Tauri
// mock runtime always reports `is_visible == true`, so the gate itself
// (`activation_allowed`, the only branch `activate` consults first) is what
// this asserts; the immediate-show body is unchanged code behind it.
#[test]
fn activate_before_presentation_is_a_noop() {
    scenario(async {
        let app = mock_builder()
            .manage(
                AppState::with_session(
                    "startup-test".into(),
                    Some(Arc::new(FakeAuth::default())),
                    Arc::new(FakeCredentialStore::new(None)),
                    false,
                )
                .unwrap(),
            )
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap();

        assert!(
            !workspace::activation_allowed(app.handle()),
            "PV2-P04: activation is a no-op before the initial presentation"
        );

        {
            let state = app.state::<AppState>();
            assert_eq!(
                state.startup_select("login"),
                startup::SelectOutcome::Wait { selection: 1 }
            );
            assert!(state.startup_main_painted("login"));
            assert!(state.main_window_presented());
        }

        assert!(
            workspace::activation_allowed(app.handle()),
            "after the initial presentation activation is allowed again"
        );
    });
}

// PV2-P04 / DESK-R4: after the initial presentation the handover body runs
// immediately on both main windows and never destroys or hides the incoming
// one (mock windows do not model native geometry; the packaged-build manual
// gate of PV2-P05 owns the visual proof).
#[test]
fn startup_handover_presents_the_selected_window_in_place() {
    let app = mock_builder().build(tauri::generate_context!()).unwrap();
    let login = window(&app, "login");
    window(&app, "workspace");
    login.show().unwrap();
    login
        .set_size(LogicalSize::<f64>::new(1000.0, 600.0))
        .unwrap();

    startup::present_main_window(app.handle(), "workspace");

    assert!(
        app.get_webview_window("workspace").is_some(),
        "the incoming window survives the handover (DESK-R4 take_place_of, show, focus)"
    );
    assert!(
        app.get_webview_window("login").is_some(),
        "only hidden, never destroyed (DSK-START-01)"
    );
}
