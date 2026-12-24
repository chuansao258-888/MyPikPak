#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! PERF-V2 Part 1 (VWR-B17 / PV2-P02) at the window-layer level: every open
//! attempt flows a fresh reveal token through `TauriViewerWindows` (arm →
//! create → page-paint ready), and a warm reopen re-arms without destroying
//! or hiding the existing window. The reveal decision itself — which signal
//! and which token shows a window, and the once-per-attempt R98b-2
//! announce — is the gate's unit coverage in `windows/viewer_reveal.rs`; the
//! Tauri mock runtime does not model native visibility, so this file proves
//! the wiring end to end. (Native reveal is the PV2-P05 manual gate.)

#[allow(unused)]
#[path = "ipc_common/mod.rs"]
mod ipc_common;

use mypikpak_desktop::windows::viewer::{TauriViewerWindows, ViewerWindows};
use std::sync::{Arc, Mutex};
use tauri::{Listener, Manager, WebviewWindowBuilder, test::mock_builder};

fn app() -> tauri::App<tauri::test::MockRuntime> {
    mock_builder().build(tauri::generate_context!()).unwrap()
}

// VWR-B17 / PV2-P02: each open attempt gets a fresh token from the command's
// arm, `create` accepts it for the cold build (URL `kind=player&attempt=`)
// and the reveal calls run to completion for that token.
#[test]
fn open_attempts_flow_fresh_reveal_tokens_through_the_window_layer() {
    let app = app();
    let windows = TauriViewerWindows::new(app.handle().clone());
    let attempt_1 = windows.arm_reveal_for_open("viewer-1", true);
    assert!(attempt_1 > 0, "every attempt carries a token");
    windows
        .create("viewer-1", "movie.mp4", true, attempt_1, None)
        .expect("mock player window");
    assert!(app.get_webview_window("viewer-1").is_some());
    windows.show_when_ready_attempt("viewer-1", attempt_1.wrapping_add(50));
    windows.show_when_ready_attempt("viewer-1", attempt_1);
    windows.reveal_on_first_frame("viewer-1");

    let attempt_2 = windows.arm_reveal_for_open("viewer-1", true);
    assert!(
        attempt_2 > attempt_1,
        "a newer attempt never reuses the old token (PV2-P02)"
    );
}

// VWR-B17 warm-reuse clause: the reopen path (set title + `viewer:reopen`
// with the new attempt) keeps the existing window alive — the window layer
// has no hide/destroy call in `create`.
#[test]
fn warm_player_reopen_reuses_the_window_without_hiding() {
    let app = app();
    let windows = TauriViewerWindows::new(app.handle().clone());
    let attempt_1 = windows.arm_reveal_for_open("viewer-1", true);
    windows
        .create("viewer-1", "movie.mp4", true, attempt_1, None)
        .unwrap();
    windows.show_when_ready_attempt("viewer-1", attempt_1);

    let attempt_2 = windows.arm_reveal_for_open("viewer-1", true);
    windows
        .create("viewer-1", "movie-2.mp4", true, attempt_2, None)
        .unwrap();
    assert!(
        app.get_webview_window("viewer-1").is_some(),
        "the warm window is reused, not rebuilt"
    );
    // The old attempt's late ready and the first frame are inert now.
    windows.show_when_ready_attempt("viewer-1", attempt_1);
    windows.show_when_ready_attempt("viewer-1", attempt_2);
    windows.reveal_on_first_frame("viewer-1");
    assert!(app.get_webview_window("viewer-1").is_some());
}

/// LC-9: in Tauri 2 `emit` reaches every window. The listeners below use the
/// target kind of the page's `getCurrentWebviewWindow().listen`, so what they
/// record is what each page would have acted on.
#[test]
fn viewer_events_reach_only_the_window_they_are_about() {
    let app = app();
    let windows = TauriViewerWindows::new(app.handle().clone());
    let attempt = windows.arm_reveal_for_open("viewer-1", true);
    windows
        .create("viewer-1", "movie.mp4", true, attempt, None)
        .unwrap();
    let other = windows.arm_reveal_for_open("viewer-2", true);
    windows
        .create("viewer-2", "other.mp4", true, other, None)
        .unwrap();
    WebviewWindowBuilder::new(&app, "workspace", Default::default())
        .build()
        .unwrap();
    let heard = Arc::new(Mutex::new(Vec::new()));
    for label in ["viewer-1", "viewer-2", "workspace"] {
        for event in ["viewer:reset", "viewer:reopen"] {
            let heard = heard.clone();
            app.get_webview_window(label)
                .unwrap()
                .listen(event, move |_| heard.lock().unwrap().push((label, event)));
        }
    }

    windows.hide_or_close("viewer-1");
    assert_eq!(
        std::mem::take(&mut *heard.lock().unwrap()),
        [("viewer-1", "viewer:reset")]
    );

    let reopened = windows.arm_reveal_for_open("viewer-1", true);
    windows
        .create("viewer-1", "movie-2.mp4", true, reopened, None)
        .unwrap();
    assert_eq!(
        std::mem::take(&mut *heard.lock().unwrap()),
        [("viewer-1", "viewer:reopen")]
    );
}
