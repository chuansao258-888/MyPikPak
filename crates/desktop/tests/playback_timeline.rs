//! M8-R98 step 1: the ACL boundary of the debug-only playback timeline channel.
//!
//! The UI sends its `click` / `cover_hidden` marks over a webview-to-host
//! event. `core:event:allow-emit` deliberately stays out of the release
//! capability files, so emitting must be denied until the debug host attaches
//! the timeline, and only for the windows that actually send marks.

#[allow(unused)]
#[path = "ipc_common/mod.rs"]
mod ipc_common;

use ipc_common::*;

const MARK_EVENT: &str = "diag:playback-mark";
const EMIT_COMMAND: &str = "plugin:event|emit";

fn mark_body() -> Value {
    json!({
        "event": MARK_EVENT,
        "payload": { "mark": "click", "markAt": 1.0, "sentAt": 2.0 },
    })
}

fn acl_refused(error: &Value) -> bool {
    error
        .as_str()
        .is_some_and(|message| message.contains("not allowed"))
}

#[cfg(debug_assertions)]
#[test]
fn ui_marks_need_the_runtime_debug_grant() {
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
