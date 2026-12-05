use crate::ipc_common::*;
use mypikpak_core::{search::SearchIndexStore, session::CredentialStore};
use mypikpak_desktop::{platform::credentials::FakeCredentialStore, wiring::SearchAssembly};
use mypikpak_provider_fake::{
    drive::{DriveScenario, FakeDrive},
    search::{FakeSearchSource, SearchScenario},
};
use mypikpak_storage_sqlite::SqliteTransferStore;

fn app() -> (tauri::App<MockRuntime>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let store =
        Arc::new(SqliteTransferStore::open(&dir.path().join("duplicates-ipc.sqlite")).unwrap());
    let drive = Arc::new(FakeDrive::new(DriveScenario::Normal));
    let state = AppState::with_search_services(
        "duplicates-ipc".into(),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential())))
            as Arc<dyn CredentialStore>,
        drive,
        None,
        SearchAssembly::new(
            Some(Arc::new(FakeSearchSource::new(
                SearchScenario::Normal,
                None,
            ))),
            Some(store.clone() as Arc<dyn SearchIndexStore>),
            None,
        )
        .with_duplicates_store(Some(
            store as Arc<dyn mypikpak_core::duplicates::DuplicatesStore>,
        )),
    )
    .unwrap();
    (
        mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap(),
        dir,
    )
}

#[test]
fn duplicates_commands_require_workspace_and_fence_session() {
    scenario(async {
        let (app, _dir) = app();
        let login = window(&app, "login");
        let viewer = window(&app, "viewer");
        let workspace = window(&app, "workspace");
        for origin in [&login, &viewer] {
            for command in ["duplicates_find", "duplicates_verify"] {
                acl_denied(command, invoke(origin, command, json!({"input": {
                    "expectedSessionId":"stale", "scope":{"kind":"all"}, "entryIds":["missing"]
                }})).await.unwrap_err());
            }
        }
        let session_id = drive_session(&workspace).await;
        assert_eq!(
            invoke(
                &workspace,
                "duplicates_find",
                json!({"input": {
                    "expectedSessionId":"stale", "scope":{"kind":"all"}
                }})
            )
            .await
            .unwrap_err()["code"],
            "session_changed"
        );
        assert_eq!(
            invoke(
                &workspace,
                "duplicates_verify",
                json!({"input": {
                    "expectedSessionId":"stale", "entryIds":["missing"]
                }})
            )
            .await
            .unwrap_err()["code"],
            "session_changed"
        );

        let found = invoke(
            &workspace,
            "duplicates_find",
            json!({"input": {
                "expectedSessionId":session_id, "scope":{"kind":"all"}
            }}),
        )
        .await
        .unwrap();
        assert_eq!(found["groups"], json!([]));
        let checked = invoke(
            &workspace,
            "duplicates_verify",
            json!({"input": {
                "expectedSessionId":session_id, "entryIds":["missing"]
            }}),
        )
        .await
        .unwrap();
        assert_eq!(checked[0]["exists"], false);
        assert_eq!(checked[0]["trashed"], true);
    });
}
