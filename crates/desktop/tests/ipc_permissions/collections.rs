use crate::ipc_common::*;
use mypikpak_provider_fake::{drive::DriveScenario, trash::TrashScenario};

fn collections_app(
    path: &std::path::Path,
) -> (
    tauri::App<MockRuntime>,
    Arc<mypikpak_storage_sqlite::SqliteTransferStore>,
) {
    let (drive, trash) = shared_fakes(DriveScenario::Normal, TrashScenario::Normal);
    let db = Arc::new(mypikpak_storage_sqlite::SqliteTransferStore::open(path).unwrap());
    let state = AppState::with_services(
        "col3g-ipc".into(),
        Some(Arc::new(FakeAuth::default())),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        true,
        Some(drive),
        Some(trash),
        None,
    )
    .unwrap();
    (
        mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap(),
        db,
    )
}

/// COL-3g-4: `collection_work_cover_image` is workspace-only and fences the
/// committed login session both before the media read and after the handle
/// insert; no signed URL ever crosses IPC (THC-B08).
#[test]
fn col3g_cover_image_command_fences_window_and_session() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let (app, _db) = collections_app(&dir.path().join("col3g.sqlite"));
        let login = window(&app, "login");
        let viewer = window(&app, "viewer");
        let workspace = window(&app, "workspace");
        for origin in [&login, &viewer] {
            acl_denied(
                "collection_work_cover_image",
                invoke(
                    origin,
                    "collection_work_cover_image",
                    json!({"input": {"expectedSessionId": "x", "entryId": "e1", "modifiedAt": null}}),
                )
                .await
                .unwrap_err(),
            );
        }
        let sid = drive_session(&workspace).await;
        let stale = invoke(
            &workspace,
            "collection_work_cover_image",
            json!({"input": {"expectedSessionId": "stale", "entryId": "e1", "modifiedAt": null}}),
        )
        .await
        .unwrap_err();
        assert_eq!(stale["messageKey"], "session.stale");
        // Live session, empty entry id: the fences pass and input validation
        // answers — the command is wired to the workspace window for real.
        let invalid = invoke(
            &workspace,
            "collection_work_cover_image",
            json!({"input": {"expectedSessionId": sid, "entryId": " ", "modifiedAt": null}}),
        )
        .await
        .unwrap_err();
        assert_eq!(invalid["messageKey"], "collections.invalid_input");
        assert_eq!(invalid["code"], "invalid_input");
    });
}
