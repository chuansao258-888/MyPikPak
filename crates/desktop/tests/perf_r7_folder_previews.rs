#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[allow(dead_code, unused_imports)]
#[path = "ipc_common/mod.rs"]
mod ipc_common;
use ipc_common::*;

#[test]
fn perf_l04_ipc_folder_previews_window_and_session_gated() {
    scenario(async {
        let app = drive_app(Some(Arc::new(
            mypikpak_provider_fake::drive::FakeDrive::default(),
        )));
        let workspace = window(&app, "workspace");
        let login = window(&app, "login");
        let sid = drive_session(&workspace).await;
        let input = json!({"input": {"expectedSessionId": sid, "folderIds": ["folder"]}});
        acl_denied(
            "drive_folder_previews",
            invoke(&login, "drive_folder_previews", input.clone())
                .await
                .unwrap_err(),
        );
        let dto = serde_json::from_value(input["input"].clone()).unwrap();
        let error = mypikpak_desktop::commands::drive::drive_folder_previews(
            login.clone(),
            app.state(),
            dto,
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.code, "permission_denied");
        assert!(
            invoke(&workspace, "drive_folder_previews", input)
                .await
                .is_ok()
        );
        let stale = json!({"input": {"expectedSessionId": "stale", "folderIds": []}});
        assert_eq!(
            invoke(&workspace, "drive_folder_previews", stale)
                .await
                .unwrap_err()["code"],
            "session_changed"
        );
        let ids = vec!["folder"; 101];
        let oversized = json!({"input": {"expectedSessionId": sid, "folderIds": ids}});
        assert_eq!(
            invoke(&workspace, "drive_folder_previews", oversized)
                .await
                .unwrap_err()["code"],
            "invalid_input"
        );
    });
}
