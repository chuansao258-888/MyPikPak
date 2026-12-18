#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! M8-R98 step 1: the ACL boundary of the debug-only playback timeline channel.
//!
//! The UI sends its `click` / `cover_hidden` marks over a webview-to-host
//! event. `core:event:allow-emit` deliberately stays out of the release
//! capability files, so emitting must be denied until the debug host attaches
//! the timeline, and only for the windows that actually send marks.
//!
//! R98-B: production attaches at setup — BEFORE any viewer window exists —
//! and viewer windows are created per open afterwards. The delivery test
//! reproduces that exact order and asserts the marks actually reach the
//! host listener, not merely pass the ACL.

#[allow(unused)]
#[path = "ipc_common/mod.rs"]
mod ipc_common;

#[allow(unused)]
#[path = "mpv_native/waiting.rs"]
mod waiting;

#[allow(unused)]
#[path = "mpv_native/fake_track_node.rs"]
mod fake_track_node;

#[allow(unused)]
#[path = "mpv_native/fake_ffi.rs"]
mod fake_ffi;

/// VWR-B13 switch-timeline proofs (debug-only channel).
#[cfg(debug_assertions)]
#[path = "playback_timeline/switch.rs"]
mod switch;

#[cfg(debug_assertions)]
#[path = "playback_timeline/retirement.rs"]
mod retirement;

use std::sync::{Mutex, MutexGuard, OnceLock};

use ipc_common::*;

const MARK_EVENT: &str = "diag:playback-mark";
const EMIT_COMMAND: &str = "plugin:event|emit";

/// The timeline is one process-wide debug channel; its tests share the state.
fn timeline_lock() -> MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn ui_mark_body(mark: &str) -> Value {
    json!({
        "event": MARK_EVENT,
        "payload": { "mark": mark, "markAt": 1.0, "sentAt": 2.0 },
    })
}

fn mark_body() -> Value {
    ui_mark_body("click")
}

fn acl_refused(error: &Value) -> bool {
    error
        .as_str()
        .is_some_and(|message| message.contains("not allowed"))
}

#[cfg(debug_assertions)]
#[test]
fn ui_marks_need_the_runtime_debug_grant() {
    let _serial = timeline_lock();
    scenario(async {
        let (app, _frames) = assemble(
            Arc::new(FakeAuth::default()),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            true,
        );
        let workspace = window(&app, "workspace");
        let viewer = window(&app, "viewer-1");
        let login = window(&app, "login");

        let err = invoke(&workspace, EMIT_COMMAND, mark_body())
            .await
            .expect_err("no release capability grants emit");
        assert!(acl_refused(&err), "{err}");
        let err = invoke(&viewer, EMIT_COMMAND, mark_body())
            .await
            .expect_err("no release capability grants emit");
        assert!(acl_refused(&err), "{err}");

        mypikpak_desktop::platform::diag::playback_timeline_attach(app.handle());

        invoke(&workspace, EMIT_COMMAND, mark_body())
            .await
            .expect("workspace sends the click mark");
        invoke(&viewer, EMIT_COMMAND, mark_body())
            .await
            .expect("viewer windows send the cover mark");
        let err = invoke(&login, EMIT_COMMAND, mark_body())
            .await
            .expect_err("the grant stays scoped to the marking windows");
        assert!(acl_refused(&err), "{err}");
    });
}

/// R98-B regression: attach runs at setup, viewer windows only exist later.
/// The marks must still reach the app-level listener AND a click that lands
/// after `open_ipc_start` (what happens in production, because the UI emits
/// it asynchronously next to the open IPC) must be printed for its own open.
/// Without the fix, the `mark=click` line is never emitted.
#[cfg(debug_assertions)]
#[test]
fn marks_delivered_from_windows_created_after_attach_reach_the_host_lines() {
    let _serial = timeline_lock();
    scenario(async {
        let (app, _frames) = assemble(
            Arc::new(FakeAuth::default()),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            true,
        );
        // Production order: setup-time attach, then windows per open.
        mypikpak_desktop::platform::diag::playback_timeline_attach(app.handle());
        mypikpak_desktop::platform::diag::playback_timeline_reset();
        let workspace = window(&app, "workspace");
        let viewer = window(&app, "viewer-8");

        // An open starts BEFORE the UI marks arrive (the live race).
        mypikpak_desktop::platform::diag::playback_timeline_open_start();
        invoke(&workspace, EMIT_COMMAND, ui_mark_body("click"))
            .await
            .expect("a window created after attach may send the click mark");
        invoke(&viewer, EMIT_COMMAND, ui_mark_body("cover_hidden"))
            .await
            .expect("a viewer created after attach may send the cover mark");

        let lines = mypikpak_desktop::platform::diag::playback_timeline_lines();
        assert!(
            lines.iter().any(|line| line.contains("mark=click")),
            "the late click was never printed: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.contains("mark=cover_hidden")),
            "the cover mark never reached the host: {lines:?}"
        );
    });
}
