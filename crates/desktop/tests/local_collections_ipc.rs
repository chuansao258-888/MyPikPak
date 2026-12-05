#[allow(dead_code, unused_imports)]
#[path = "ipc_common/mod.rs"]
mod ipc_common;
use ipc_common::*;
use mypikpak_core::collections::CollectionService;
use mypikpak_core::search::{IndexedEntry, SearchIndexStore};
use mypikpak_domain::drive::{EntryCategory, EntryKind};

fn app(
    path: &std::path::Path,
) -> (
    tauri::App<MockRuntime>,
    Arc<mypikpak_storage_sqlite::SqliteTransferStore>,
) {
    let db = Arc::new(mypikpak_storage_sqlite::SqliteTransferStore::open(path).unwrap());
    let (drive, trash) = shared_fakes(
        mypikpak_provider_fake::drive::DriveScenario::Normal,
        mypikpak_provider_fake::trash::TrashScenario::Normal,
    );
    let mut state = AppState::with_services(
        "collection-test".into(),
        Some(Arc::new(FakeAuth::default())),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        true,
        Some(drive),
        Some(trash),
        None,
    )
    .unwrap();
    state.collections = Some(Arc::new(CollectionService::new(
        state.session.clone(),
        db.clone(),
    )));
    let app = mock_builder()
        .manage(state)
        .invoke_handler(export::builder().invoke_handler())
        .build(tauri::generate_context!())
        .unwrap();
    (app, db)
}

#[test]
fn col_1b_ipc_window_session_and_live_metadata_join() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collections.sqlite");
        let (app, db) = app(&path);
        let workspace = window(&app, "workspace");
        let viewer = window(&app, "viewer");
        let sid = drive_session(&workspace).await;
        assert!(
            invoke(
                &viewer,
                "collection_list_tree",
                json!({"input":{"expectedSessionId":sid}})
            )
            .await
            .is_err()
        );
        assert!(
            invoke(
                &workspace,
                "collection_list_tree",
                json!({"input":{"expectedSessionId":"stale"}})
            )
            .await
            .is_err()
        );
        let created = invoke(
            &workspace,
            "collection_create",
            json!({"input":{"expectedSessionId":sid,"parentId":null,"name":"one"}}),
        )
        .await
        .unwrap();
        let id = created["collectionId"].as_str().unwrap();
        let child = invoke(
            &workspace,
            "collection_create",
            json!({"input":{"expectedSessionId":sid,"parentId":id,"name":"child"}}),
        )
        .await
        .unwrap();
        let child_id = child["collectionId"].as_str().unwrap();
        invoke(
            &workspace,
            "collection_rename",
            json!({"input":{"expectedSessionId":sid,"collectionId":id,"name":"renamed"}}),
        )
        .await
        .unwrap();
        assert_eq!(
            invoke(
                &workspace,
                "collection_list_tree",
                json!({"input":{"expectedSessionId":sid}})
            )
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
            2
        );
        invoke(&workspace,"collection_set_memberships",json!({"input":{"expectedSessionId":sid,"entryIds":["e1","missing"],"addCollectionIds":[id,child_id],"removeCollectionIds":[]}})).await.unwrap();
        let account = app
            .state::<AppState>()
            .session
            .committed_account(sid.as_str().unwrap())
            .unwrap();
        let generation = db.begin_generation(&account, 1).unwrap();
        let mut entry = IndexedEntry {
            width: None,
            height: None,
            entry_id: "e1".into(),
            parent_id: None,
            display_name: "old".into(),
            folded_name: "old".into(),
            entry_kind: EntryKind::File,
            category: EntryCategory::Video,
            size_bytes: None,
            content_hash: None,
            modified_at_ms: None,
            created_at_ms: None,
            starred: false,
            shared: None,
            uploaded: None,
        };
        db.insert_batch(&account, generation, &[entry.clone()])
            .unwrap();
        let input =
            json!({"input":{"expectedSessionId":sid,"collectionId":id,"includeDescendants":false}});
        let items = invoke(&workspace, "collection_list_items", input.clone())
            .await
            .unwrap();
        assert_eq!(items[0]["entry"]["name"], "old");
        assert!(items[1]["entry"].is_null());
        entry.display_name = "new".into();
        entry.folded_name = "new".into();
        db.insert_batch(&account, generation, &[entry]).unwrap();
        assert_eq!(
            invoke(&workspace, "collection_list_items", input.clone())
                .await
                .unwrap()[0]["entry"]["name"],
            "new"
        );
        assert_eq!(
            invoke(
                &workspace,
                "collection_entry_memberships",
                json!({"input":{"expectedSessionId":sid,"entryIds":["e1"]}})
            )
            .await
            .unwrap()[0]["collectionIds"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        invoke(
            &workspace,
            "collection_remove_items",
            json!({"input":{"expectedSessionId":sid,"collectionId":id,"entryIds":["e1"]}}),
        )
        .await
        .unwrap();
        assert_eq!(
            invoke(&workspace, "collection_list_items", input)
                .await
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            1
        );
        invoke(
            &workspace,
            "collection_delete",
            json!({"input":{"expectedSessionId":sid,"collectionId":id}}),
        )
        .await
        .unwrap();
        assert_eq!(
            invoke(
                &workspace,
                "collection_list_tree",
                json!({"input":{"expectedSessionId":sid}})
            )
            .await
            .unwrap(),
            json!([])
        );
    });
}

#[test]
fn col_2_commands_registered() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let (app, _db) = app(&dir.path().join("commands.sqlite"));
        let workspace = window(&app, "workspace");
        let login = window(&app, "login");
        let viewer = window(&app, "viewer");
        let sid = drive_session(&workspace).await;
        let root = invoke(
            &workspace,
            "collection_create",
            json!({"input":{"expectedSessionId":sid,"parentId":null,"name":"root"}}),
        )
        .await
        .unwrap();
        let id = root["collectionId"].as_str().unwrap();
        let second = invoke(
            &workspace,
            "collection_create",
            json!({"input":{"expectedSessionId":sid,"parentId":null,"name":"second"}}),
        )
        .await
        .unwrap();
        invoke(&workspace, "collection_move", json!({"input":{"expectedSessionId":sid,"collectionId":id,"newParentId":null,"beforeId":second["collectionId"]}})).await.unwrap();
        let list_input =
            json!({"input":{"expectedSessionId":sid,"collectionId":id,"includeDescendants":true}});
        assert!(
            invoke(&workspace, "collection_list_items", list_input)
                .await
                .is_ok()
        );
        assert_eq!(
            invoke(
                &workspace,
                "collection_delete_preview",
                json!({"input":{"expectedSessionId":sid,"collectionId":id}})
            )
            .await
            .unwrap(),
            json!({"descendants":0,"distinctItems":0})
        );
        let snapshot = invoke(
            &workspace,
            "collection_delete",
            json!({"input":{"expectedSessionId":sid,"collectionId":id}}),
        )
        .await
        .unwrap();
        assert_eq!(snapshot["root"]["id"], id);
        invoke(
            &workspace,
            "collection_restore",
            json!({"input":{"expectedSessionId":sid,"snapshot":snapshot}}),
        )
        .await
        .unwrap();
        let preview = json!({"input":{"expectedSessionId":sid,"collectionId":id}});
        let move_input = json!({"input":{"expectedSessionId":sid,"collectionId":id,"newParentId":null,"beforeId":null}});
        let restore = json!({"input":{"expectedSessionId":sid,"snapshot":{"root":{"id":"x","parentId":null,"name":"x","createdAt":1,"updatedAt":1},"descendants":[],"items":[]}}});
        for denied in [&login, &viewer] {
            assert!(
                invoke(denied, "collection_delete_preview", preview.clone())
                    .await
                    .is_err()
            );
            assert!(
                invoke(denied, "collection_restore", restore.clone())
                    .await
                    .is_err()
            );
            assert!(
                invoke(denied, "collection_move", move_input.clone())
                    .await
                    .is_err()
            );
        }
    });
}
#[test]
fn col_1f_trash_purges_memberships() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collections.sqlite");
        let (app, _db) = app(&path);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let node = invoke(
            &workspace,
            "collection_create",
            json!({"input":{"expectedSessionId":sid,"parentId":null,"name":"one"}}),
        )
        .await
        .unwrap();
        let id = node["collectionId"].as_str().unwrap();
        invoke(&workspace,"collection_set_memberships",json!({"input":{"expectedSessionId":sid,"entryIds":["fixture-image-1","fixture-doc-1"],"addCollectionIds":[id],"removeCollectionIds":[]}})).await.unwrap();
        let result=invoke(&workspace,"trash_move",json!({"input":{"expectedSessionId":sid,"entryIds":["fixture-image-1"],"requestId":"trash-ok"}})).await.unwrap();
        assert_eq!(result["results"][0]["outcome"], "succeeded");
        let input =
            json!({"input":{"expectedSessionId":sid,"collectionId":id,"includeDescendants":false}});
        assert_eq!(
            invoke(&workspace, "collection_list_items", input.clone())
                .await
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let locking_store =
            Arc::new(mypikpak_storage_sqlite::SqliteTransferStore::open(&path).unwrap());
        let locker = std::thread::spawn(move || {
            locking_store
                .hold_write_tx_for_test(Duration::from_secs(7))
                .unwrap()
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        let result=invoke(&workspace,"trash_move",json!({"input":{"expectedSessionId":sid,"entryIds":["fixture-doc-1"],"requestId":"trash-fail-local"}})).await.unwrap();
        assert_eq!(result["results"][0]["outcome"], "succeeded");
        locker.join().unwrap();
        assert_eq!(
            invoke(&workspace, "collection_list_items", input)
                .await
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            1
        );
    });
}
