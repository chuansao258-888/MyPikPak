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
use mypikpak_core::drive::{LocalPinService, LocalPinStore};
use mypikpak_domain::drive::LocalPin;
use std::sync::atomic::{AtomicBool, Ordering};

struct Store {
    db: mypikpak_storage_sqlite::SqliteTransferStore,
    fail: AtomicBool,
}
impl LocalPinStore for Store {
    fn list(&self, account: &str) -> Result<Vec<LocalPin>, DomainError> {
        self.db.list(account)
    }
    fn apply_defaults(
        &self,
        account: &str,
    ) -> Result<mypikpak_core::drive::DefaultPins, DomainError> {
        self.db.apply_defaults(account)
    }
    fn pin(&self, account: &str, pin: &LocalPin) -> Result<(), DomainError> {
        self.db.pin(account, pin)
    }
    fn unpin(&self, account: &str, id: &str) -> Result<(), DomainError> {
        if self.fail.load(Ordering::SeqCst) {
            Err(DomainError::StorageFailed)
        } else {
            self.db.unpin(account, id)
        }
    }
    fn rename(&self, account: &str, id: &str, name: &str) -> Result<(), DomainError> {
        if self.fail.load(Ordering::SeqCst) {
            Err(DomainError::StorageFailed)
        } else {
            self.db.rename(account, id, name)
        }
    }
    fn move_to(&self, account: &str, id: &str, parent: Option<&str>) -> Result<(), DomainError> {
        if self.fail.load(Ordering::SeqCst) {
            Err(DomainError::StorageFailed)
        } else {
            self.db.move_to(account, id, parent)
        }
    }
}

#[test]
fn pin_1b_ipc_window_session_and_lifecycle_sync() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store {
            db: mypikpak_storage_sqlite::SqliteTransferStore::open(&dir.path().join("pins.sqlite"))
                .unwrap(),
            fail: AtomicBool::new(false),
        });
        let (drive, trash) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            mypikpak_provider_fake::trash::TrashScenario::Normal,
        );
        let mut state = AppState::with_services(
            "pin-test".into(),
            Some(Arc::new(FakeAuth::default())),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            true,
            Some(drive.clone()),
            Some(trash),
            None,
        )
        .unwrap();
        state.pins = Some(Arc::new(LocalPinService::new(
            state.session.clone(),
            store.clone(),
        )));
        let app = mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap();
        let workspace = window(&app, "workspace");
        let viewer = window(&app, "viewer");
        let sid = drive_session(&workspace).await;
        let session = json!({"input":{"expectedSessionId":sid}});
        assert!(
            invoke(&viewer, "drive_list_pins", session.clone())
                .await
                .is_err()
        );
        assert!(
            invoke(
                &workspace,
                "drive_list_pins",
                json!({"input":{"expectedSessionId":"stale"}})
            )
            .await
            .is_err()
        );
        let pin = json!({"entryId":"fixture-doc-1","parentId":null,"name":"original","entryKind":"file","category":"other","pinnedAt":1});
        let calls = drive.calls();
        for (command, body) in [
            (
                "drive_pin_entry",
                json!({"input":{"expectedSessionId":sid,"pin":pin}}),
            ),
            (
                "drive_unpin_entry",
                json!({"input":{"expectedSessionId":sid,"entryId":"fixture-doc-1"}}),
            ),
        ] {
            assert!(invoke(&viewer, command, body).await.is_err());
        }
        for (command, body) in [
            (
                "drive_pin_entry",
                json!({"input":{"expectedSessionId":"stale","pin":pin}}),
            ),
            (
                "drive_unpin_entry",
                json!({"input":{"expectedSessionId":"stale","entryId":"fixture-doc-1"}}),
            ),
        ] {
            assert!(invoke(&workspace, command, body).await.is_err());
        }
        invoke(
            &workspace,
            "drive_pin_entry",
            json!({"input":{"expectedSessionId":sid,"pin":pin}}),
        )
        .await
        .unwrap();
        assert_eq!(
            invoke(&workspace, "drive_list_pins", session.clone())
                .await
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(drive.calls(), calls);
        invoke(&workspace, "drive_rename", json!({"input":{"entryId":"fixture-doc-1","newName":"renamed.pdf","expectedSessionId":sid,"requestId":"rename"}})).await.unwrap();
        assert_eq!(
            invoke(&workspace, "drive_list_pins", session.clone())
                .await
                .unwrap()[0]["name"],
            "renamed.pdf"
        );
        invoke(&workspace, "drive_move", json!({"input":{"entryIds":["fixture-doc-1"],"targetFolderId":"fixture-folder-travel","expectedSessionId":sid,"requestId":"move"}})).await.unwrap();
        assert_eq!(
            invoke(&workspace, "drive_list_pins", session.clone())
                .await
                .unwrap()[0]["parentId"],
            "fixture-folder-travel"
        );
        let other = json!({"entryId":"fixture-image-1","parentId":null,"name":"image","entryKind":"file","category":"other","pinnedAt":2});
        invoke(
            &workspace,
            "drive_pin_entry",
            json!({"input":{"expectedSessionId":sid,"pin":other}}),
        )
        .await
        .unwrap();
        let trashed = invoke(&workspace, "trash_move", json!({"input":{"entryIds":["fixture-image-1"],"expectedSessionId":sid,"requestId":"trash-ok"}})).await.unwrap();
        assert_eq!(trashed["results"][0]["outcome"], "succeeded");
        assert_eq!(
            invoke(&workspace, "drive_list_pins", session.clone())
                .await
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            1
        );
        store.fail.store(true, Ordering::SeqCst);
        let result = invoke(&workspace, "drive_rename", json!({"input":{"entryId":"fixture-doc-1","newName":"again.pdf","expectedSessionId":sid,"requestId":"rename-fail"}})).await.unwrap();
        assert_eq!(result["status"], "renamed");
        let result = invoke(&workspace, "drive_move", json!({"input":{"entryIds":["fixture-doc-1"],"targetFolderId":null,"expectedSessionId":sid,"requestId":"move-fail"}})).await.unwrap();
        assert_eq!(result["results"][0]["outcome"], "succeeded");
        let result = invoke(&workspace, "trash_move", json!({"input":{"entryIds":["fixture-doc-1"],"expectedSessionId":sid,"requestId":"trash-fail"}})).await.unwrap();
        assert_eq!(result["results"][0]["outcome"], "succeeded");
        store.fail.store(false, Ordering::SeqCst);
        invoke(
            &workspace,
            "drive_unpin_entry",
            json!({"input":{"expectedSessionId":sid,"entryId":"fixture-doc-1"}}),
        )
        .await
        .unwrap();
        assert_eq!(
            invoke(&workspace, "drive_list_pins", session)
                .await
                .unwrap(),
            json!([])
        );
    });
}

#[test]
fn pin_1g_default_pins_command_checks_window_session_and_returns_changed() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("default-pins.sqlite");
        let db = mypikpak_storage_sqlite::SqliteTransferStore::open(&path).unwrap();
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "INSERT INTO search_index_generations
                (account_scope, generation, state, started_at)
             VALUES ('synthetic-a', 1, 'active', 0);
             INSERT INTO search_index_entries
                (account_scope, generation, entry_id, parent_id, display_name,
                 folded_name, entry_kind, category)
             VALUES
                ('synthetic-a', 1, 'shared', NULL, 'Pack From Shared',
                 'pack from shared', 'folder', 'folder'),
                ('synthetic-a', 1, 'mine', NULL, 'My Pack',
                 'my pack', 'folder', 'folder');",
        )
        .unwrap();
        drop(conn);

        let store = Arc::new(Store {
            db,
            fail: AtomicBool::new(false),
        });
        let (drive, trash) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            mypikpak_provider_fake::trash::TrashScenario::Normal,
        );
        let mut state = AppState::with_services(
            "default-pin-test".into(),
            Some(Arc::new(FakeAuth::default())),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            true,
            Some(drive),
            Some(trash),
            None,
        )
        .unwrap();
        state.pins = Some(Arc::new(LocalPinService::new(state.session.clone(), store)));
        let app = mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap();
        let workspace = window(&app, "workspace");
        let viewer = window(&app, "viewer");
        let sid = drive_session(&workspace).await;

        let body = json!({"input":{"expectedSessionId":sid}});
        let denied = invoke(&viewer, "drive_apply_default_pins", body.clone())
            .await
            .unwrap_err();
        assert!(denied.as_str().unwrap().contains("not allowed"));
        assert_eq!(
            invoke(
                &workspace,
                "drive_apply_default_pins",
                json!({"input":{"expectedSessionId":"stale"}})
            )
            .await
            .unwrap_err()["code"],
            "session_changed"
        );
        assert_eq!(
            invoke(&workspace, "drive_apply_default_pins", body.clone())
                .await
                .unwrap(),
            json!({"changed": true, "pending": false})
        );
        let pins = invoke(
            &workspace,
            "drive_list_pins",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(
            pins.as_array()
                .unwrap()
                .iter()
                .map(|pin| pin["name"].as_str().unwrap())
                .collect::<Vec<_>>(),
            vec!["Pack From Shared", "My Pack"]
        );
        assert_eq!(
            invoke(&workspace, "drive_apply_default_pins", body)
                .await
                .unwrap(),
            json!({"changed": false, "pending": false})
        );
    });
}
