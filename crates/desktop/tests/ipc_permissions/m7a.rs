use crate::ipc_common::*;

use mypikpak_core::search::SearchIndexStore;
use mypikpak_desktop::wiring::SearchAssembly;
use mypikpak_provider_fake::{
    drive::{DriveScenario, FakeDrive},
    search::{FakeSearchSource, SearchScenario},
    share::{FakeShare, ShareScenario},
};
use mypikpak_storage_sqlite::SqliteTransferStore;

fn app() -> (tauri::App<MockRuntime>, Arc<FakeShare>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SqliteTransferStore::open(&dir.path().join("m7a.sqlite")).unwrap());
    let tree = FakeDrive::new_shared_tree();
    let share = Arc::new(FakeShare::with_tree(tree.clone(), ShareScenario::default()));
    let state = AppState::with_search_services(
        "m7a-ipc".into(),
        Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
        Arc::new(FakeDrive::with_tree(tree, DriveScenario::Normal)),
        Some(share.clone() as Arc<dyn mypikpak_core::share::ShareRemote>),
        SearchAssembly::new(
            Some(Arc::new(FakeSearchSource::new(
                SearchScenario::Normal,
                None,
            ))),
            Some(store as Arc<dyn SearchIndexStore>),
            None,
        ),
    )
    .unwrap();
    (
        mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap(),
        share,
        dir,
    )
}

const M7_COMMANDS: [&str; 10] = [
    "drive_list_facet",
    "search_query",
    "search_history_list",
    "search_history_remove",
    "search_history_clear",
    "search_index_status",
    "search_rebuild",
    "search_cancel_rebuild",
    "search_sibling_names",
    "search_names_taken",
];

fn fenced(cmd: &str, stale: bool) -> Value {
    let sid = if stale { "stale" } else { "current" };
    json!({"input": match cmd {
        "drive_list_facet" => json!({"facet":"recent","expectedSessionId":sid}),
        "search_query" => json!({"keyword":"海边","expectedSessionId":sid}),
        "search_sibling_names" => json!({"entryIds":["fixture-doc-1"],"expectedSessionId":sid}),
        "search_names_taken" => json!({"parentId":null,"renameEntryId":null,"items":[{"name":"新建","kind":"folder"}],"expectedSessionId":sid}),
        "search_history_remove" => json!({"keyword":"海边","expectedSessionId":sid}),
        _ => json!({"expectedSessionId":sid}),
    }})
}

#[test]
fn m7a_commands_require_workspace_and_fence_the_session() {
    scenario(async {
        let (app, share, _dir) = app();
        let login = window(&app, "login");
        let viewer = window(&app, "viewer");
        let workspace = window(&app, "workspace");
        for origin in [&login, &viewer] {
            for cmd in M7_COMMANDS {
                acl_denied(
                    cmd,
                    invoke(origin, cmd, fenced(cmd, true)).await.unwrap_err(),
                );
            }
        }
        drive_session(&workspace).await;
        for cmd in M7_COMMANDS {
            assert_eq!(
                invoke(&workspace, cmd, fenced(cmd, true))
                    .await
                    .unwrap_err()["code"],
                "session_changed",
                "{cmd}"
            );
        }
        assert_eq!(share.resolve_calls(), 0);
        assert_eq!(share.write_calls(), 0);
        assert_eq!(share.list_calls(), 0);
    });
}

#[test]
fn local_index_facets_escapes_history_and_share_isolation_end_to_end() {
    scenario(async {
        let (app, share, _dir) = app();
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let body = |extra: Value| json!({"input": extra});

        // The first status auto-builds once; poll until the generation activates.
        let mut phase = String::new();
        for _ in 0..400 {
            let status = invoke(
                &workspace,
                "search_index_status",
                body(json!({"expectedSessionId": sid})),
            )
            .await
            .unwrap();
            phase = status["phase"].as_str().unwrap().to_owned();
            if phase == "active" {
                assert!(
                    status["supportedFilters"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("uploaded"))
                );
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(phase, "active");

        // Literal metacharacters through the real SQL LIKE ESCAPE path.
        let percent = invoke(
            &workspace,
            "search_query",
            body(json!({"keyword": "%", "expectedSessionId": sid})),
        )
        .await
        .unwrap();
        let names: Vec<_> = percent["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["name"].as_str().unwrap().to_owned())
            .collect();
        let literal = |name: &str| name.contains('%');
        assert!(names.iter().all(|name| literal(name)), "{names:?}");
        assert!(names.contains(&"100%完成照片.jpg".to_owned()));
        let underscore = invoke(
            &workspace,
            "search_query",
            body(json!({"keyword": "a_b", "expectedSessionId": sid})),
        )
        .await
        .unwrap();
        assert_eq!(underscore["items"].as_array().unwrap().len(), 1);
        let backslash = invoke(
            &workspace,
            "search_query",
            body(json!({"keyword": "c\\d", "expectedSessionId": sid})),
        )
        .await
        .unwrap();
        assert_eq!(backslash["items"].as_array().unwrap().len(), 1);
        // Case-folded latin matching with UTF-16 ranges.
        let folded = invoke(
            &workspace,
            "search_query",
            body(json!({"keyword": "coastal", "expectedSessionId": sid})),
        )
        .await
        .unwrap();
        assert_eq!(folded["items"][0]["name"], "Coastal-ROUTES.pdf");
        assert_eq!(folded["items"][0]["matchedRanges"][0]["start"], 0);
        assert_eq!(folded["items"][0]["matchedRanges"][0]["end"], 7);
        assert_eq!(folded["coverage"]["source"], "local");
        assert_eq!(folded["coverage"]["completeness"], "complete");
        // The account-scoped index answers its own rows only.
        let b_only = invoke(
            &workspace,
            "search_query",
            body(json!({"keyword": "账号B私有文件", "expectedSessionId": sid})),
        )
        .await
        .unwrap();
        assert_eq!(b_only["items"].as_array().unwrap().len(), 0);
        // Empty keyword never reaches the store.
        assert_eq!(
            invoke(
                &workspace,
                "search_query",
                body(json!({"keyword": "   ", "expectedSessionId": sid})),
            )
            .await
            .unwrap_err()["code"],
            "invalid_input"
        );
        // Foreign-generation cursors expire and only allow first-page reload.
        assert_eq!(
            invoke(
                &workspace,
                "search_query",
                body(json!({"keyword":"海边","cursor":"sc1:99:0000000000000000:0:x","expectedSessionId":sid})),
            )
            .await
            .unwrap_err(),
            json!({"code":"search_cursor_expired","messageKey":"search.cursor_expired","retry":"none","operationId":"search_query"})
        );

        // History: records submitted keywords, dedupes, removes and clears.
        let mut keywords = json!([]);
        for _ in 0..100 {
            keywords = invoke(
                &workspace,
                "search_history_list",
                body(json!({"expectedSessionId": sid})),
            )
            .await
            .unwrap()["keywords"]
                .clone();
            if !keywords.as_array().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(keywords.as_array().unwrap().contains(&json!("%")));
        let removed = invoke(
            &workspace,
            "search_history_remove",
            body(json!({"keyword": "%", "expectedSessionId": sid})),
        )
        .await
        .unwrap();
        assert!(
            !removed["keywords"]
                .as_array()
                .unwrap()
                .contains(&json!("%"))
        );
        // Idempotent removal of a never-submitted keyword.
        invoke(
            &workspace,
            "search_history_remove",
            body(json!({"keyword": "从未搜索", "expectedSessionId": sid})),
        )
        .await
        .unwrap();
        let cleared = invoke(
            &workspace,
            "search_history_clear",
            body(json!({"expectedSessionId": sid})),
        )
        .await
        .unwrap();
        assert_eq!(cleared["keywords"], json!([]));

        // Rebuild/cancel are registered, single-flight and cancel is idempotent.
        let rebuilt = invoke(
            &workspace,
            "search_rebuild",
            body(json!({"expectedSessionId": sid})),
        )
        .await
        .unwrap();
        assert!(["building", "active"].contains(&rebuilt["phase"].as_str().unwrap()));
        invoke(
            &workspace,
            "search_cancel_rebuild",
            body(json!({"expectedSessionId": sid})),
        )
        .await
        .unwrap();
        invoke(
            &workspace,
            "search_cancel_rebuild",
            body(json!({"expectedSessionId": sid})),
        )
        .await
        .unwrap();

        // Drive facets (M7-D02 / R1): `tree.tsv` includes `s-null-meta` without `created_at`,
        // so Recent legitimately falls back to the remote 8/page path and issues a cursor token.
        let recent = invoke(
            &workspace,
            "drive_list_facet",
            body(json!({"facet": "recent", "expectedSessionId": sid})),
        )
        .await
        .unwrap();
        let recent_items = recent["items"].as_array().unwrap();
        assert!(recent_items.len() >= 8);
        assert!(recent_items.iter().all(|item| {
            let obj = item.as_object().unwrap();
            !obj.contains_key("thumbnailLink")
                && !obj.contains_key("thumbnail_link")
                && !obj.contains_key("thumbnailUrl")
        }));
        assert!(recent["nextCursor"].is_string());
        assert_eq!(
            invoke(
                &workspace,
                "drive_list_facet",
                body(json!({"facet":"recent","cursor":"999","expectedSessionId":sid})),
            )
            .await
            .unwrap_err()["code"],
            "invalid_input"
        );
        let starred = invoke(
            &workspace,
            "drive_list_facet",
            body(json!({"facet": "starred", "expectedSessionId": sid})),
        )
        .await
        .unwrap();
        assert!(starred["items"].as_array().unwrap().len() >= 2);
        assert!(
            starred["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["starred"] == true)
        );

        // AC-02: a full local search flow performs zero share calls.
        assert_eq!(share.resolve_calls(), 0);
        assert_eq!(share.write_calls(), 0);
        assert_eq!(share.list_calls(), 0);
    });
}
