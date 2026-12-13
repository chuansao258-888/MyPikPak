use crate::ipc_common::*;
use serde_json::json;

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
            ("library_sync_now", json!({"expectedSessionId":"stale"})),
            (
                "library_set_manual_code",
                json!({"expectedSessionId":"stale","folderId":"work","code":"ABP-123"}),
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
