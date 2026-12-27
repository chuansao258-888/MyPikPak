use crate::ipc_common::*;
use serde_json::json;
use std::{fs, path::Path};

#[test]
fn library_commands_are_workspace_only_and_session_fenced() {
    scenario(async {
        let state = AppState::with_services(
            "library-ipc".into(),
            Some(Arc::new(FakeAuth::default())),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            true,
            None,
            None,
            None,
        )
        .unwrap();
        let app = mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap();
        let login = window(&app, "login");
        let workspace = window(&app, "workspace");
        let commands = [
            ("library_roots_list", json!({"expectedSessionId":"stale"})),
            (
                "library_roots_import",
                json!({"expectedSessionId":"stale","folderIds":["folder"],"contentKind":"jav"}),
            ),
            (
                "library_roots_merge_count",
                json!({"expectedSessionId":"stale","folderIds":["folder"]}),
            ),
            (
                "library_root_remove",
                json!({"expectedSessionId":"stale","rootId":"folder"}),
            ),
            (
                "library_roots_contains",
                json!({"expectedSessionId":"stale","entryIds":["folder"]}),
            ),
            (
                "library_works_page",
                json!({"expectedSessionId":"stale","filter":{"actorIds":[],"tagIds":[],"seriesId":null,"studioId":null,"labelId":null,"state":null},"sort":"added","cursor":null,"limit":20}),
            ),
            (
                "library_facets",
                json!({"expectedSessionId":"stale","filter":{"actorIds":[],"tagIds":[],"seriesId":null,"studioId":null,"labelId":null,"state":null},"kind":"actor","query":null,"limit":20}),
            ),
            (
                "library_entities_page",
                json!({"expectedSessionId":"stale","kind":"actor","sort":"count","cursor":null,"limit":20}),
            ),
            (
                "library_work_detail",
                json!({"expectedSessionId":"stale","folderId":"work"}),
            ),
            (
                "library_work_details",
                json!({"expectedSessionId":"stale","folderIds":["work"]}),
            ),
            (
                "library_tags_edit",
                json!({"expectedSessionId":"stale","requestId":"r","folderIds":["work"],"add":["tag"],"remove":[]}),
            ),
            (
                "library_tag_rename",
                json!({"expectedSessionId":"stale","entityId":1,"name":"tag","confirmMerge":false}),
            ),
            (
                "library_tag_delete",
                json!({"expectedSessionId":"stale","entityId":1}),
            ),
            ("library_sync_now", json!({"expectedSessionId":"stale"})),
            (
                "library_set_manual_code",
                json!({"expectedSessionId":"stale","folderId":"work","code":"ABP-123"}),
            ),
            (
                "library_scrape_preview",
                json!({"expectedSessionId": "stale", "requestId": "r", "folderIds": ["f"], "placement": "back"}),
            ),
            (
                "library_actor_photos_start",
                json!({"expectedSessionId": "stale", "requestId": "r"}),
            ),
            (
                "library_actor_photos_cancel",
                json!({"expectedSessionId": "stale", "jobId": "j"}),
            ),
            (
                "library_actor_photo_urls",
                json!({"expectedSessionId": "stale", "entityIds": [1]}),
            ),
            (
                "library_scrape_choose",
                json!({"expectedSessionId": "stale", "jobId": "j", "folderId": "f", "candidateId": "c"}),
            ),
            ("library_site_open", json!({"expectedSessionId": "stale"})),
            ("library_site_forget", json!({"expectedSessionId": "stale"})),
            ("library_site_state", json!({"expectedSessionId": "stale"})),
            (
                "library_candidate_pictures",
                json!({"expectedSessionId": "stale", "jobId": "j", "folderId": "f"}),
            ),
            (
                "library_work_length",
                json!({"expectedSessionId": "stale", "folderId": "f"}),
            ),
            (
                "library_scrape_retry",
                json!({"expectedSessionId": "stale", "jobId": "j", "folderIds": ["f"]}),
            ),
            (
                "library_scrape_status",
                json!({"expectedSessionId": "stale"}),
            ),
            (
                "library_scrape_results",
                json!({"expectedSessionId": "stale", "jobId": "j", "limit": 25}),
            ),
            (
                "library_scrape_cancel",
                json!({"expectedSessionId": "stale", "jobId": "j"}),
            ),
            (
                "library_scrape_commit",
                json!({"expectedSessionId": "stale", "jobId": "j", "folderIds": ["f"], "overwriteCover": false}),
            ),
            (
                "library_subtitle_enqueue",
                json!({"expectedSessionId": "stale", "folderIds": ["f"]}),
            ),
            (
                "library_subtitle_status",
                json!({"expectedSessionId": "stale", "folderIds": ["f"]}),
            ),
            (
                "library_write_ops_list",
                json!({"expectedSessionId": "stale"}),
            ),
            (
                "library_write_retry",
                json!({"expectedSessionId": "stale", "opId": "o"}),
            ),
            (
                "library_write_discard",
                json!({"expectedSessionId": "stale", "opId": "o"}),
            ),
            (
                "library_organize_plan",
                json!({"expectedSessionId": "stale", "folderIds": ["f"], "destinationId": "d", "allTogether": true}),
            ),
            (
                "library_organize_plan_page",
                json!({"expectedSessionId": "stale", "planId": "p", "cursor": null, "limit": 20}),
            ),
            (
                "library_organize_start",
                json!({"expectedSessionId": "stale", "planId": "p", "selectedRowIds": null}),
            ),
            (
                "library_organize_status",
                json!({"expectedSessionId": "stale"}),
            ),
            (
                "library_organize_stop",
                json!({"expectedSessionId": "stale", "runId": null}),
            ),
            (
                "library_organize_resume",
                json!({"expectedSessionId": "stale"}),
            ),
            (
                "library_organize_undo",
                json!({"expectedSessionId": "stale"}),
            ),
        ];
        for (name, input) in commands {
            let denied = invoke(&login, name, json!({"input":input.clone()}))
                .await
                .unwrap_err();
            acl_denied(name, denied);
            let stale = invoke(&workspace, name, json!({"input":input}))
                .await
                .unwrap_err();
            assert_eq!(stale["code"], "session_changed", "{name}");
        }
    });
}

#[test]
fn sbr_the_site_window_has_no_capability() {
    let capabilities = Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    for entry in fs::read_dir(capabilities).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        let value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        for window in value["windows"].as_array().into_iter().flatten() {
            let window = window.as_str().unwrap();
            assert!(
                window != "*" && !window.starts_with("site-"),
                "{} grants a capability to {window}",
                path.display()
            );
        }
    }
}
